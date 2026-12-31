use std::collections::HashMap;
use std::mem::size_of;

use vox_mod_abi::{
    ABI_VERSION, BatchColumnDesc, BatchHeader, CMD_ALIGNMENT, CMD_OP_DESPAWN, CMD_OP_INSERT,
    CMD_OP_QUEUE_VOXEL_EDIT, CMD_OP_REMOVE, COLUMN_ACCESS_READ, COLUMN_ACCESS_WITH,
    COLUMN_ACCESS_WITHOUT, COLUMN_ACCESS_WRITE, COMPONENT_DYNAMIC_VOXEL_LIGHT,
    COMPONENT_LAST_SIMULATED_TICK, COMPONENT_MOB_ANIMATION_INTENT, COMPONENT_MOB_BRAIN_STATE,
    COMPONENT_MOB_HERBIVORE_AI, COMPONENT_MOB_LOCOMOTION, COMPONENT_MOB_MOVEMENT_CONFIG,
    COMPONENT_MOB_SPECIES_ID, COMPONENT_MOB_VITALS, COMPONENT_PLAYER_TAG,
    COMPONENT_STRUCTURE_INSTANCE, COMPONENT_TRANSFORM, COMPONENT_VELOCITY,
    COMPONENT_VOXEL_BLOCK_ID, COMPONENT_VOXEL_POSITION,
    COMPONENT_EXPLOSIVE_FUSE, COMPONENT_FUEL_BURNER, COMPONENT_LIGHT_ANIMATOR,
    COMPONENT_MOB_AERIAL_LOCOMOTION, COMPONENT_MOB_BRAIN_OVERRIDE, COMPONENT_MOB_DIET,
    COMPONENT_MOB_FEAR, COMPONENT_MOB_GROUND_LOCOMOTION, COMPONENT_MOB_PERCEPTION,
    COMPONENT_AUDIO_TRIGGER_BOX, COMPONENT_WIND_RESISTANCE, COMPONENT_WIND_SOURCE,
    ColumnAccess, CommandHeader,
    EVENT_MATCH_ANY, EVENT_MATCH_BLOCK_TAG_AT_U32, EVENT_MATCH_FIELD_U32, EVENT_MATCH_FIELD_U64,
    EVENT_ROUTE_FLAG_REACTIVE_ONLY, EntityId, EventRecordHeader, EventRouteRule, FrameHeader,
    INVALID_BLOCK_ID, INVALID_ENTITY_BITS, INVALID_STRUCTURE_ID, INVALID_SURFACE_Y,
    MAX_EVENT_ROUTE_RULES, MAX_QUERY_COLUMNS, MESSAGE_BLOCK_BROKEN, MESSAGE_BLOCK_PLACED,
    MESSAGE_CHUNK_LOADED, MESSAGE_CHUNK_UNLOADED, MESSAGE_STRUCTURE_SPAWNED,
    MESSAGE_STRUCTURE_UNLOADED, MESSAGE_STRUCTURE_VOXEL_BROKEN, MESSAGE_STRUCTURE_VOXEL_REPLACED,
    SCRATCH_ALIGNMENT, STAGE_FIXED_CUSTOM_INTERVAL, STAGE_FIXED_EVERY_TICK, STAGE_FIXED_FAST,
    STAGE_FIXED_MEDIUM, STAGE_FIXED_SLOW, STAGE_FIXED_VERY_SLOW, VoxelCoordBatchEntry,
};
use vox_vpack::wasm_reflect::{
    ReflectFieldKind, ReflectedComponentSchema, ReflectedFieldSchema, parse_wasm_reflection,
    serialize_component_json,
};
use wasmtime::{Caller, Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

use crate::model::{ModProject, StaticStructureAsset};

pub const SIM_WASM_GENERATE_FUEL: u64 = 5_000_000;
pub const SIM_WASM_ECS_FUEL: u64 = 1_000_000;
const SIMULATED_TIME_OF_DAY: f32 = 0.5;
pub const SIM_MAX_MEMORY_BYTES: usize = 16 * 1024 * 1024;
pub const SIM_MAX_EMITTED_VOXELS: usize = 32_768;
pub const SIM_MAX_EVENT_MUTATIONS: usize = 4_096;
pub const SIM_MAX_COMMANDS_PER_TICK: usize = 4_096;
pub const SIM_MAX_KEY_BYTES: usize = 256;
pub const SIM_MAX_LOG_BYTES: usize = 512;

#[derive(Clone, Debug, Default)]
pub struct SimBlockTable {
    id_to_name: Vec<String>,
    name_to_id: HashMap<String, u16>,
}

impl SimBlockTable {
    pub fn id_for_name(&self, name: &str) -> u16 {
        self.name_to_id.get(name).copied().unwrap_or(0)
    }

    pub fn name_for_id(&self, block_id: u16) -> Option<&str> {
        if block_id == 0 {
            return None;
        }
        self.id_to_name.get(block_id as usize).map(String::as_str)
    }

    pub fn entries(&self) -> &HashMap<String, u16> {
        &self.name_to_id
    }
}

#[derive(Clone, Debug, Default)]
pub struct SimStructureTable {
    name_to_id: HashMap<String, u32>,
}

impl SimStructureTable {
    pub fn id_for_name(&self, name: &str) -> u32 {
        self.name_to_id
            .get(name)
            .copied()
            .unwrap_or(INVALID_STRUCTURE_ID)
    }

    pub fn entries(&self) -> &HashMap<String, u32> {
        &self.name_to_id
    }
}

#[derive(Clone, Debug, Default)]
pub struct SimRunContext {
    pub anchor: [i32; 3],
    pub anchor_offset: [i32; 3],
    pub rotation_yaw: u32,
    pub seed: u32,
    pub palette: HashMap<String, u16>,
    pub params: HashMap<String, f32>,
    pub block_ids: HashMap<String, u16>,
}

#[derive(Clone, Debug, Default)]
pub struct SimExecutionOutput {
    pub emitted_voxels: Vec<([i32; 3], u16)>,
    pub logs: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SimPrefabEntity {
    pub voxel: Option<[i32; 3]>,
    pub is_structure: bool,
    pub components: Vec<(String, Vec<u8>)>,
}

#[derive(Clone, Debug, Default)]
pub struct SimEcsContext {
    pub structure_id: u32,
    pub anchor: [i32; 3],
    pub rotation_yaw: u32,
    pub tick: u64,
    pub seed: u64,
    pub local_voxels: HashMap<[i32; 3], u16>,
    pub block_ids: HashMap<String, u32>,
    pub block_tags: HashMap<u64, Vec<u32>>,
    pub structure_ids: HashMap<String, u32>,
    pub initial_entities: Vec<SimPrefabEntity>,
}

#[derive(Clone, Debug, Default)]
pub struct SimEcsOutput {
    pub world_mutations: Vec<([i32; 3], u16)>,
    pub logs: Vec<String>,
}

#[derive(Clone, Debug)]
struct SimEcsSystemDecl {
    system_id: u32,
    stage_id: u32,
    wants_entity: bool,
    columns: Vec<ColumnAccess>,
    msg_reads: Vec<u32>,
    route_flags: u32,
    route_rules: Vec<EventRouteRule>,
}

#[derive(Clone, Debug)]
struct SimEcsEntity {
    entity_bits: u64,
    alive: bool,
    components: HashMap<u32, Vec<u8>>,
}

struct SimHostState {
    context: SimRunContext,
    emitted_voxels: Vec<([i32; 3], u16)>,
    logs: Vec<String>,
    limits: StoreLimits,
}

struct SimEcsHostState {
    context: SimEcsContext,
    init_phase: bool,
    pending_component_count: u32,
    component_name_to_local: HashMap<String, (u32, usize)>,
    component_local_to_size: HashMap<u32, usize>,
    message_name_to_local: HashMap<String, u32>,
    pending_systems: Vec<SimEcsSystemDecl>,
    entities: Vec<SimEcsEntity>,
    voxel_entities: HashMap<[i32; 3], u64>,
    structure_entity: u64,
    flushed_cmd_bytes: Vec<u8>,
    queued_voxel_edits: Vec<([i32; 3], u16)>,
    logs: Vec<String>,
    limits: StoreLimits,
}

pub struct StudioWasmSimulator {
    engine: Engine,
    linker: Linker<SimHostState>,
    ecs_linker: Linker<SimEcsHostState>,
}

impl StudioWasmSimulator {
    pub fn new() -> Result<Self, String> {
        let mut config = Config::new();
        config.consume_fuel(true);
        let engine = Engine::new(&config).map_err(|error| error.to_string())?;
        let mut linker = Linker::<SimHostState>::new(&engine);
        register_sim_host_functions(&mut linker).map_err(|error| error.to_string())?;
        let mut ecs_linker = Linker::<SimEcsHostState>::new(&engine);
        register_sim_ecs_host_functions(&mut ecs_linker).map_err(|error| error.to_string())?;
        Ok(Self {
            engine,
            linker,
            ecs_linker,
        })
    }

    pub fn run_generate(
        &self,
        wasm_bytes: &[u8],
        context: SimRunContext,
    ) -> Result<SimExecutionOutput, String> {
        let module = Module::new(&self.engine, wasm_bytes).map_err(|error| error.to_string())?;
        let anchor = context.anchor;
        let rotation_yaw = context.rotation_yaw;
        let seed = context.seed;
        let mut store = self.create_store(context, SIM_WASM_GENERATE_FUEL)?;
        let instance = self
            .linker
            .instantiate(&mut store, &module)
            .map_err(|error| error.to_string())?;
        let function = instance
            .get_typed_func::<(u32, u32, i32, i32, i32), ()>(&mut store, "mod_on_generate")
            .map_err(|_| "Modulo .wasm nao exporta 'mod_on_generate'".to_string())?;
        function
            .call(
                &mut store,
                (seed, rotation_yaw, anchor[0], anchor[1], anchor[2]),
            )
            .map_err(|error| error.to_string())?;
        let data = store.into_data();
        Ok(SimExecutionOutput {
            emitted_voxels: data.emitted_voxels,
            logs: data.logs,
        })
    }

    pub fn run_ecs_messages(
        &self,
        wasm_bytes: &[u8],
        context: SimEcsContext,
        messages: &[(&str, Vec<u8>)],
    ) -> Result<SimEcsOutput, String> {
        self.execute_ecs(wasm_bytes, context, Some(messages), 1)
    }

    pub fn run_ecs_tick(
        &self,
        wasm_bytes: &[u8],
        context: SimEcsContext,
    ) -> Result<SimEcsOutput, String> {
        self.execute_ecs(wasm_bytes, context, None, 1)
    }

    #[cfg(test)]
    pub fn run_ecs_ticks(
        &self,
        wasm_bytes: &[u8],
        context: SimEcsContext,
        tick_count: u64,
    ) -> Result<SimEcsOutput, String> {
        self.execute_ecs(wasm_bytes, context, None, tick_count.max(1))
    }

    fn execute_ecs(
        &self,
        wasm_bytes: &[u8],
        context: SimEcsContext,
        messages: Option<&[(&str, Vec<u8>)]>,
        tick_count: u64,
    ) -> Result<SimEcsOutput, String> {
        let module = Module::new(&self.engine, wasm_bytes).map_err(|error| error.to_string())?;
        let limits = StoreLimitsBuilder::new()
            .memory_size(SIM_MAX_MEMORY_BYTES)
            .instances(1)
            .build();
        let state = SimEcsHostState {
            context,
            init_phase: true,
            pending_component_count: 0,
            component_name_to_local: HashMap::new(),
            component_local_to_size: HashMap::new(),
            message_name_to_local: HashMap::new(),
            pending_systems: Vec::new(),
            entities: Vec::new(),
            voxel_entities: HashMap::new(),
            structure_entity: INVALID_ENTITY_BITS,
            flushed_cmd_bytes: Vec::new(),
            queued_voxel_edits: Vec::new(),
            logs: Vec::new(),
            limits,
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|host| &mut host.limits);
        store
            .set_fuel(SIM_WASM_ECS_FUEL)
            .map_err(|error| error.to_string())?;

        let instance = self
            .ecs_linker
            .instantiate(&mut store, &module)
            .map_err(|error| error.to_string())?;
        let memory = instance
            .get_memory(&mut store, "memory")
            .ok_or_else(|| "Modulo ECS .wasm nao exporta 'memory'".to_string())?;

        let abi_version = call_ecs_u32_export(&instance, &mut store, "mod_abi_version")?;
        if abi_version != ABI_VERSION {
            return Err(format!(
                "Versao ABI incompativel: encontrado {}, esperado {}",
                abi_version, ABI_VERSION
            ));
        }

        let scratch_ptr = call_ecs_u32_export(&instance, &mut store, "mod_scratch_ptr")? as usize;
        let scratch_cap = call_ecs_u32_export(&instance, &mut store, "mod_scratch_cap")? as usize;
        let cmd_ptr = call_ecs_u32_export(&instance, &mut store, "mod_cmd_ptr")? as usize;
        let cmd_cap = call_ecs_u32_export(&instance, &mut store, "mod_cmd_cap")? as usize;
        let event_ptr = call_ecs_u32_export(&instance, &mut store, "mod_event_ptr")? as usize;
        let event_cap = call_ecs_u32_export(&instance, &mut store, "mod_event_cap")? as usize;
        let frame_ptr = call_ecs_u32_export(&instance, &mut store, "mod_frame_ptr")? as usize;

        let mod_init = instance
            .get_typed_func::<(), ()>(&mut store, "mod_init")
            .map_err(|_| "Modulo ECS .wasm nao exporta 'mod_init'".to_string())?;
        let run_system = instance
            .get_typed_func::<(u32, u32), u32>(&mut store, "mod_run_system")
            .map_err(|_| "Modulo ECS .wasm nao exporta 'mod_run_system'".to_string())?;

        mod_init
            .call(&mut store, ())
            .map_err(|error| error.to_string())?;
        hydrate_sim_initial_entities(store.data_mut());
        store.data_mut().init_phase = false;

        let start_tick = store.data().context.tick;
        let seed = store.data().context.seed;
        let systems = store.data().pending_systems.clone();
        let message_map = store.data().message_name_to_local.clone();
        let mut world_mutations = Vec::new();

        let incoming_local_handles: Vec<(u32, &[u8])> = messages
            .unwrap_or(&[])
            .iter()
            .filter_map(|(name, payload)| {
                message_map
                    .get(*name)
                    .copied()
                    .map(|local_handle| (local_handle, payload.as_slice()))
            })
            .collect();

        for step in 0..tick_count {
            let tick = start_tick.saturating_add(step);
            let frame_header = FrameHeader {
                dt: 1.0 / 60.0,
                fixed_delta_seconds: 1.0 / 60.0,
                elapsed_seconds: (tick as f64) / 60.0,
                tick,
                world_seed: seed,
            };
            {
                let mem = memory.data_mut(&mut store);
                if frame_ptr + size_of::<FrameHeader>() <= mem.len() {
                    mem[frame_ptr..frame_ptr + size_of::<FrameHeader>()]
                        .copy_from_slice(bytemuck::bytes_of(&frame_header));
                }
            }

            for sys in &systems {
                let matched_events: Vec<(u32, &[u8])> = if messages.is_some() {
                    filter_sim_events_for_system(
                        sys,
                        &incoming_local_handles,
                        &store.data().context.block_tags,
                    )
                } else {
                    Vec::new()
                };
                let should_run = match messages {
                    Some(_) => {
                        if !sys.route_rules.is_empty()
                            && (sys.route_flags & EVENT_ROUTE_FLAG_REACTIVE_ONLY) != 0
                        {
                            !matched_events.is_empty()
                        } else {
                            sys.msg_reads.iter().any(|wanted| {
                                incoming_local_handles.iter().any(|(h, _)| h == wanted)
                            })
                        }
                    }
                    None => is_fixed_stage(sys.stage_id),
                };
                if !should_run {
                    continue;
                }

                let event_bytes_len = if messages.is_some() {
                    pack_sim_events(
                        memory,
                        &mut store,
                        event_ptr,
                        event_cap,
                        &sys.msg_reads,
                        &matched_events,
                    )
                } else {
                    0
                };

                let matching_indices = collect_matching_sim_entities(store.data(), &sys.columns);
                let packed = pack_sim_soa_batch(
                    memory,
                    &mut store,
                    scratch_ptr,
                    scratch_cap,
                    sys.wants_entity,
                    &matching_indices,
                    &sys.columns,
                    event_bytes_len,
                );
                if !packed {
                    continue;
                }

                store
                    .set_fuel(SIM_WASM_ECS_FUEL)
                    .map_err(|error| error.to_string())?;
                let cmd_len = run_system
                    .call(&mut store, (sys.system_id, scratch_ptr as u32))
                    .map_err(|error| error.to_string())?;

                writeback_sim_soa_batch(
                    memory,
                    &mut store,
                    scratch_ptr,
                    scratch_cap,
                    &matching_indices,
                    &sys.columns,
                );

                let mut queued = std::mem::take(&mut store.data_mut().queued_voxel_edits);
                world_mutations.append(&mut queued);
                drain_sim_ecs_commands(
                    memory,
                    &mut store,
                    cmd_ptr,
                    cmd_cap,
                    cmd_len as usize,
                    &mut world_mutations,
                );
            }
        }

        if world_mutations.len() > SIM_MAX_EVENT_MUTATIONS {
            world_mutations.truncate(SIM_MAX_EVENT_MUTATIONS);
        }
        let data = store.into_data();
        Ok(SimEcsOutput {
            world_mutations,
            logs: data.logs,
        })
    }

    fn create_store(
        &self,
        context: SimRunContext,
        fuel: u64,
    ) -> Result<Store<SimHostState>, String> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(SIM_MAX_MEMORY_BYTES)
            .instances(1)
            .build();
        let state = SimHostState {
            context,
            emitted_voxels: Vec::new(),
            logs: Vec::new(),
            limits,
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|host| &mut host.limits);
        store.set_fuel(fuel).map_err(|error| error.to_string())?;
        Ok(store)
    }
}

pub fn build_block_table(project: &ModProject) -> SimBlockTable {
    let mut id_to_name = Vec::with_capacity(project.blocks.len() + 1);
    let mut name_to_id = HashMap::new();
    id_to_name.push("core:air".to_string());
    name_to_id.insert("air".to_string(), 0);
    name_to_id.insert("core:air".to_string(), 0);

    for (index, block) in project.blocks.iter().enumerate() {
        let block_id = (index + 1) as u16;
        id_to_name.push(block.name.clone());
        name_to_id.insert(block.name.clone(), block_id);
        name_to_id.insert(format!("{}:{}", project.manifest.id, block.name), block_id);
    }

    SimBlockTable {
        id_to_name,
        name_to_id,
    }
}

pub fn build_structure_table(project: &ModProject) -> SimStructureTable {
    let mut name_to_id = HashMap::new();
    let mut next_id = 0u32;
    for structure in &project.static_structures {
        name_to_id.insert(structure.name.clone(), next_id);
        name_to_id.insert(format!("{}:{}", project.manifest.id, structure.name), next_id);
        next_id += 1;
    }
    for structure in &project.procedural_structures {
        name_to_id.insert(structure.name.clone(), next_id);
        name_to_id.insert(format!("{}:{}", project.manifest.id, structure.name), next_id);
        next_id += 1;
    }
    for area in &project.wfc_structures {
        name_to_id.insert(area.name.clone(), next_id);
        name_to_id.insert(format!("{}:{}", project.manifest.id, area.name), next_id);
        next_id += 1;
    }
    SimStructureTable { name_to_id }
}

pub fn apply_emitted_to_canvas(
    canvas: &mut StaticStructureAsset,
    emitted: &[([i32; 3], u16)],
    table: &SimBlockTable,
) -> usize {
    let mut applied = 0usize;
    for &(coord, block_id) in emitted {
        if let Some(block_name) = table.name_for_id(block_id)
            && canvas.set(coord[0], coord[1], coord[2], Some(block_name.to_string()))
        {
            applied += 1;
        }
    }
    applied
}

pub fn apply_mutations_to_canvas(
    canvas: &mut StaticStructureAsset,
    mutations: &[([i32; 3], u16)],
    table: &SimBlockTable,
) -> usize {
    let mut applied = 0usize;
    for &(coord, block_id) in mutations {
        let value = table.name_for_id(block_id).map(ToString::to_string);
        if canvas.set(coord[0], coord[1], coord[2], value) {
            applied += 1;
        }
    }
    applied
}

fn filter_sim_events_for_system<'a>(
    sys: &SimEcsSystemDecl,
    incoming: &[(u32, &'a [u8])],
    block_tags: &HashMap<u64, Vec<u32>>,
) -> Vec<(u32, &'a [u8])> {
    if sys.route_rules.is_empty() {
        return incoming
            .iter()
            .copied()
            .filter(|(handle, _)| sys.msg_reads.contains(handle))
            .collect();
    }
    let mut matched = Vec::new();
    for &(handle, payload) in incoming {
        let is_match = sys.route_rules.iter().any(|rule| {
            if rule.message_handle != handle {
                return false;
            }
            match rule.match_kind {
                EVENT_MATCH_ANY => true,
                EVENT_MATCH_FIELD_U32 => {
                    let target = rule.match_value as u32;
                    if target == INVALID_BLOCK_ID {
                        return false;
                    }
                    let start = rule.field_offset as usize;
                    payload
                        .get(start..start + 4)
                        .is_some_and(|s| u32::from_le_bytes(s.try_into().unwrap()) == target)
                }
                EVENT_MATCH_FIELD_U64 => {
                    let start = rule.field_offset as usize;
                    payload.get(start..start + 8).is_some_and(|s| {
                        u64::from_le_bytes(s.try_into().unwrap()) == rule.match_value
                    })
                }
                EVENT_MATCH_BLOCK_TAG_AT_U32 => {
                    let start = rule.field_offset as usize;
                    let Some(slice) = payload.get(start..start + 4) else {
                        return false;
                    };
                    let block_id = u32::from_le_bytes(slice.try_into().unwrap());
                    block_tags
                        .get(&rule.match_value)
                        .is_some_and(|ids| ids.contains(&block_id))
                }
                _ => false,
            }
        });
        if is_match {
            matched.push((handle, payload));
        }
    }
    matched
}

fn is_fixed_stage(stage_id: u32) -> bool {
    matches!(
        stage_id,
        STAGE_FIXED_EVERY_TICK
            | STAGE_FIXED_FAST
            | STAGE_FIXED_MEDIUM
            | STAGE_FIXED_SLOW
            | STAGE_FIXED_VERY_SLOW
            | STAGE_FIXED_CUSTOM_INTERVAL
    )
}

fn call_ecs_u32_export(
    instance: &wasmtime::Instance,
    store: &mut Store<SimEcsHostState>,
    export_name: &str,
) -> Result<u32, String> {
    let func = instance
        .get_typed_func::<(), u32>(&mut *store, export_name)
        .map_err(|_| format!("Modulo ECS .wasm nao exporta '{}'", export_name))?;
    func.call(&mut *store, ()).map_err(|error| error.to_string())
}

fn pack_sim_events(
    memory: wasmtime::Memory,
    store: &mut Store<SimEcsHostState>,
    event_ptr: usize,
    event_cap: usize,
    wanted_handles: &[u32],
    incoming: &[(u32, &[u8])],
) -> usize {
    let mem = memory.data_mut(store);
    if event_ptr + event_cap > mem.len() || wanted_handles.is_empty() {
        return 0;
    }
    let out = &mut mem[event_ptr..event_ptr + event_cap];
    let mut cursor = 0usize;
    let header_size = size_of::<EventRecordHeader>();
    for &(local_handle, payload) in incoming {
        if !wanted_handles.contains(&local_handle) {
            continue;
        }
        let aligned_len = align_up(payload.len(), 8);
        let total = header_size + aligned_len;
        if cursor + total > out.len() {
            break;
        }
        let header = EventRecordHeader {
            message_handle: local_handle,
            payload_len: payload.len() as u32,
        };
        out[cursor..cursor + header_size].copy_from_slice(bytemuck::bytes_of(&header));
        out[cursor + header_size..cursor + header_size + payload.len()].copy_from_slice(payload);
        for byte in &mut out[cursor + header_size + payload.len()..cursor + total] {
            *byte = 0;
        }
        cursor += total;
    }
    cursor
}

fn drain_sim_ecs_commands(
    memory: wasmtime::Memory,
    store: &mut Store<SimEcsHostState>,
    cmd_ptr: usize,
    cmd_cap: usize,
    cmd_len: usize,
    out_mutations: &mut Vec<([i32; 3], u16)>,
) {
    let mut flushed = std::mem::take(&mut store.data_mut().flushed_cmd_bytes);
    let tail_len = cmd_len.min(cmd_cap);
    if tail_len > 0 {
        let mem = memory.data(&*store);
        if cmd_ptr + tail_len <= mem.len() {
            flushed.extend_from_slice(&mem[cmd_ptr..cmd_ptr + tail_len]);
        }
    }
    if flushed.is_empty() {
        return;
    }
    let header_size = size_of::<CommandHeader>();
    let mut cursor = 0usize;
    let mut parsed = 0usize;
    while cursor + header_size <= flushed.len() && parsed < SIM_MAX_COMMANDS_PER_TICK {
        let header: CommandHeader =
            bytemuck::pod_read_unaligned(&flushed[cursor..cursor + header_size]);
        let payload_start = cursor + header_size;
        let payload_end = payload_start.saturating_add(header.payload_len as usize);
        let next_cursor = align_up(payload_end, CMD_ALIGNMENT);
        if payload_end > flushed.len() || next_cursor > flushed.len() {
            break;
        }
        let payload = &flushed[payload_start..payload_end];
        cursor = next_cursor;
        parsed += 1;

        if header.opcode == CMD_OP_QUEUE_VOXEL_EDIT
            && payload.len() == size_of::<VoxelCoordBatchEntry>()
            && out_mutations.len() < SIM_MAX_EVENT_MUTATIONS
        {
            let entry: VoxelCoordBatchEntry = bytemuck::pod_read_unaligned(payload);
            let block_id = header.component_or_message_handle.min(u16::MAX as u32) as u16;
            out_mutations.push(([entry.x, entry.y, entry.z], block_id));
        } else if header.opcode == CMD_OP_DESPAWN {
            let state = store.data_mut();
            if let Some(entity) = state
                .entities
                .iter_mut()
                .find(|item| item.entity_bits == header.target_entity)
            {
                entity.alive = false;
            }
        } else if header.opcode == CMD_OP_INSERT {
            let state = store.data_mut();
            if let Some(entity) = state
                .entities
                .iter_mut()
                .find(|item| item.entity_bits == header.target_entity && item.alive)
            {
                entity
                    .components
                    .insert(header.component_or_message_handle, payload.to_vec());
            }
        } else if header.opcode == CMD_OP_REMOVE {
            let state = store.data_mut();
            if let Some(entity) = state
                .entities
                .iter_mut()
                .find(|item| item.entity_bits == header.target_entity && item.alive)
            {
                entity
                    .components
                    .remove(&header.component_or_message_handle);
            }
        }
    }
}

fn register_sim_host_functions(linker: &mut Linker<SimHostState>) -> Result<(), wasmtime::Error> {
    linker.func_wrap(
        "env",
        "host_palette_block",
        |mut caller: Caller<'_, SimHostState>, key_ptr: i32, key_len: i32| -> u32 {
            let Some(key) = read_guest_utf8(&mut caller, key_ptr, key_len, SIM_MAX_KEY_BYTES)
            else {
                return 0;
            };
            caller
                .data()
                .context
                .palette
                .get(&key)
                .copied()
                .map(u32::from)
                .unwrap_or(0)
        },
    )?;

    linker.func_wrap(
        "env",
        "host_block_id",
        |mut caller: Caller<'_, SimHostState>, name_ptr: i32, name_len: i32| -> u32 {
            let Some(name) = read_guest_utf8(&mut caller, name_ptr, name_len, SIM_MAX_KEY_BYTES)
            else {
                return 0;
            };
            caller
                .data()
                .context
                .block_ids
                .get(&name)
                .copied()
                .map(u32::from)
                .unwrap_or(0)
        },
    )?;

    linker.func_wrap(
        "env",
        "host_param",
        |mut caller: Caller<'_, SimHostState>,
         key_ptr: i32,
         key_len: i32,
         default_value: f32|
         -> f32 {
            let Some(key) = read_guest_utf8(&mut caller, key_ptr, key_len, SIM_MAX_KEY_BYTES)
            else {
                return default_value;
            };
            caller
                .data()
                .context
                .params
                .get(&key)
                .copied()
                .unwrap_or(default_value)
        },
    )?;

    linker.func_wrap(
        "env",
        "host_emit_voxel",
        |mut caller: Caller<'_, SimHostState>,
         rel_x: i32,
         rel_y: i32,
         rel_z: i32,
         block_id: u32| {
            if block_id == 0 || block_id > (u16::MAX as u32) {
                return;
            }
            let host = caller.data_mut();
            if host.emitted_voxels.len() >= SIM_MAX_EMITTED_VOXELS {
                return;
            }
            let world_voxel = transform_relative_voxel(&host.context, [rel_x, rel_y, rel_z]);
            host.emitted_voxels.push((world_voxel, block_id as u16));
        },
    )?;

    linker.func_wrap(
        "env",
        "host_emit_voxels_batch",
        |mut caller: Caller<'_, SimHostState>, pointer: i32, count: i32| {
            if pointer < 0 || count <= 0 {
                return;
            }
            let Some(memory) = caller
                .get_export("memory")
                .and_then(|ext| ext.into_memory())
            else {
                return;
            };
            let start = pointer as usize;
            let requested = (count as usize).min(SIM_MAX_EMITTED_VOXELS);
            let Some(byte_len) = requested.checked_mul(16) else {
                return;
            };
            let Some(end) = start.checked_add(byte_len) else {
                return;
            };
            let data = memory.data(&caller);
            if end > data.len() {
                return;
            }
            let mut batch = Vec::with_capacity(requested);
            for chunk in data[start..end].as_chunks::<16>().0 {
                let x = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                let y = i32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
                let z = i32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]);
                let block_id = u16::from_le_bytes([chunk[12], chunk[13]]);
                if block_id != 0 {
                    batch.push(([x, y, z], block_id));
                }
            }
            let host = caller.data_mut();
            for (relative_voxel, block_id) in batch {
                if host.emitted_voxels.len() >= SIM_MAX_EMITTED_VOXELS {
                    break;
                }
                let world_voxel = transform_relative_voxel(&host.context, relative_voxel);
                host.emitted_voxels.push((world_voxel, block_id));
            }
        },
    )?;

    linker.func_wrap(
        "env",
        "host_log",
        |mut caller: Caller<'_, SimHostState>, level: u32, msg_ptr: i32, msg_len: i32| {
            let Some(message) = read_guest_utf8(&mut caller, msg_ptr, msg_len, SIM_MAX_LOG_BYTES)
            else {
                return;
            };
            let prefix = match level {
                1 => "[WARN]",
                2 => "[ERR]",
                _ => "[INFO]",
            };
            caller
                .data_mut()
                .logs
                .push(format!("{} {}", prefix, message));
        },
    )?;

    Ok(())
}

fn register_sim_ecs_host_functions(
    linker: &mut Linker<SimEcsHostState>,
) -> Result<(), wasmtime::Error> {
    linker.func_wrap(
        "engine",
        "register_component",
        |mut caller: Caller<'_, SimEcsHostState>,
         name_ptr: u32,
         name_len: u32,
         size: u32,
         _align: u32|
         -> u32 {
            let name = read_ecs_guest_utf8(&mut caller, name_ptr, name_len, SIM_MAX_KEY_BYTES);
            let state = caller.data_mut();
            if let Some(ref name_str) = name
                && let Some(&(existing, _)) = state.component_name_to_local.get(name_str)
            {
                return existing;
            }
            if !state.init_phase {
                return 0;
            }
            state.pending_component_count += 1;
            let handle = state.pending_component_count;
            let byte_size = size as usize;
            state.component_local_to_size.insert(handle, byte_size);
            if let Some(name_str) = name {
                state
                    .component_name_to_local
                    .insert(name_str, (handle, byte_size));
            }
            handle
        },
    )?;

    linker.func_wrap(
        "engine",
        "register_message",
        |mut caller: Caller<'_, SimEcsHostState>,
         name_ptr: u32,
         name_len: u32,
         _size: u32,
         _align: u32|
         -> u32 {
            let Some(name) =
                read_ecs_guest_utf8(&mut caller, name_ptr, name_len, SIM_MAX_KEY_BYTES)
            else {
                return 0;
            };
            let state = caller.data_mut();
            if let Some(&existing) = state.message_name_to_local.get(&name) {
                return existing;
            }
            if !state.init_phase {
                return 0;
            }
            let next_id = (state.message_name_to_local.len() as u32) + 1;
            state.message_name_to_local.insert(name, next_id);
            next_id
        },
    )?;

    linker.func_wrap(
        "engine",
        "register_system",
        |mut caller: Caller<'_, SimEcsHostState>,
         system_id: u32,
         stage_id: u32,
         _tick_period: u32,
         _tick_phase: u32,
         wants_entity: u32,
         cols_ptr: u32,
         cols_len: u32,
         msg_reads_ptr: u32,
         msg_reads_len: u32| {
            let mut columns = Vec::new();
            let clamped_cols = (cols_len as usize).min(MAX_QUERY_COLUMNS);
            if clamped_cols > 0
                && let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory())
            {
                let start = cols_ptr as usize;
                let byte_len = clamped_cols * size_of::<ColumnAccess>();
                if let Some(slice) = memory.data(&caller).get(start..start + byte_len) {
                    for chunk in slice.chunks_exact(size_of::<ColumnAccess>()) {
                        columns.push(bytemuck::pod_read_unaligned(chunk));
                    }
                }
            }
            let mut msg_reads = Vec::new();
            if msg_reads_len > 0 && msg_reads_len <= 64 {
                if let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) {
                    let start = msg_reads_ptr as usize;
                    let byte_len = (msg_reads_len as usize) * size_of::<u32>();
                    if let Some(slice) = memory.data(&caller).get(start..start + byte_len) {
                        for chunk in slice.chunks_exact(4) {
                            msg_reads.push(u32::from_le_bytes(chunk.try_into().unwrap()));
                        }
                    }
                }
            }
            caller.data_mut().pending_systems.push(SimEcsSystemDecl {
                system_id,
                stage_id,
                wants_entity: wants_entity != 0,
                columns,
                msg_reads,
                route_flags: 0,
                route_rules: Vec::new(),
            });
        },
    )?;

    linker.func_wrap(
        "engine",
        "register_event_routes",
        |mut caller: Caller<'_, SimEcsHostState>,
         system_id: u32,
         flags: u32,
         rules_ptr: u32,
         rules_len: u32| {
            let mut rules = Vec::new();
            if rules_len > 0 && (rules_len as usize) <= MAX_EVENT_ROUTE_RULES {
                if let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) {
                    let start = rules_ptr as usize;
                    let byte_len = (rules_len as usize) * size_of::<EventRouteRule>();
                    if let Some(slice) = memory.data(&caller).get(start..start + byte_len) {
                        for chunk in slice.chunks_exact(size_of::<EventRouteRule>()) {
                            rules.push(bytemuck::pod_read_unaligned(chunk));
                        }
                    }
                }
            }
            if !caller.data().init_phase {
                return;
            }
            if let Some(sys) = caller
                .data_mut()
                .pending_systems
                .iter_mut()
                .find(|s| s.system_id == system_id)
            {
                sys.route_flags = flags;
                sys.route_rules = rules;
            }
        },
    )?;

    linker.func_wrap(
        "engine",
        "resolve_block_id",
        |mut caller: Caller<'_, SimEcsHostState>, name_ptr: u32, name_len: u32| -> u32 {
            let Some(name) =
                read_ecs_guest_utf8(&mut caller, name_ptr, name_len, SIM_MAX_KEY_BYTES)
            else {
                return INVALID_BLOCK_ID;
            };
            caller
                .data()
                .context
                .block_ids
                .get(&name)
                .copied()
                .unwrap_or(INVALID_BLOCK_ID)
        },
    )?;

    linker.func_wrap(
        "engine",
        "resolve_structure_id",
        |mut caller: Caller<'_, SimEcsHostState>, name_ptr: u32, name_len: u32| -> u32 {
            let Some(name) =
                read_ecs_guest_utf8(&mut caller, name_ptr, name_len, SIM_MAX_KEY_BYTES)
            else {
                return INVALID_STRUCTURE_ID;
            };
            caller
                .data()
                .context
                .structure_ids
                .get(&name)
                .copied()
                .unwrap_or(INVALID_STRUCTURE_ID)
        },
    )?;

    linker.func_wrap(
        "engine",
        "flush_commands",
        |mut caller: Caller<'_, SimEcsHostState>, cmd_len: u32| -> u32 {
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let len = cmd_len as usize;
            if len == 0 {
                return 1;
            }
            if caller.data().flushed_cmd_bytes.len() + len > SIM_MAX_COMMANDS_PER_TICK * 64 {
                return 0;
            }
            if let Some(cmd_ptr_fn) = caller
                .get_export("mod_cmd_ptr")
                .and_then(|e| e.into_func())
                .and_then(|f| f.typed::<(), u32>(&caller).ok())
                && let Ok(cmd_ptr) = cmd_ptr_fn.call(&mut caller, ())
            {
                let start = cmd_ptr as usize;
                let end = start.saturating_add(len);
                let bytes = memory.data(&caller).get(start..end).map(|s| s.to_vec());
                if let Some(b) = bytes {
                    caller.data_mut().flushed_cmd_bytes.extend_from_slice(&b);
                    return 1;
                }
            }
            0
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_get_block",
        |caller: Caller<'_, SimEcsHostState>, x: i32, y: i32, z: i32| -> u32 {
            let coord = [x, y, z];
            let state = caller.data();
            if let Some((_, block_id)) = state
                .queued_voxel_edits
                .iter()
                .rev()
                .find(|(edit_coord, _)| *edit_coord == coord)
            {
                return u32::from(*block_id);
            }
            state
                .context
                .local_voxels
                .get(&coord)
                .copied()
                .map(u32::from)
                .unwrap_or(0)
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_get_blocks_batch",
        |mut caller: Caller<'_, SimEcsHostState>,
         coords_ptr: u32,
         out_ids_ptr: u32,
         count: u32|
         -> u32 {
            let n = (count as usize).min(256);
            if n == 0 {
                return 0;
            }
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let coords_start = coords_ptr as usize;
            let coords_bytes = n * size_of::<VoxelCoordBatchEntry>();
            let coords: Vec<VoxelCoordBatchEntry> = {
                let Some(slice) = memory
                    .data(&caller)
                    .get(coords_start..coords_start + coords_bytes)
                else {
                    return 0;
                };
                slice
                    .chunks_exact(size_of::<VoxelCoordBatchEntry>())
                    .map(bytemuck::pod_read_unaligned)
                    .collect()
            };
            let ids: Vec<u32> = {
                let state = caller.data();
                coords
                    .iter()
                    .map(|c| {
                        state
                            .context
                            .local_voxels
                            .get(&[c.x, c.y, c.z])
                            .copied()
                            .map(u32::from)
                            .unwrap_or(0)
                    })
                    .collect()
            };
            let out_start = out_ids_ptr as usize;
            let out_bytes = n * size_of::<u32>();
            let mem = memory.data_mut(&mut caller);
            if out_start + out_bytes > mem.len() {
                return 0;
            }
            for (idx, id) in ids.iter().enumerate() {
                let pos = out_start + idx * 4;
                mem[pos..pos + 4].copy_from_slice(&id.to_le_bytes());
            }
            n as u32
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_get_surface_y",
        |caller: Caller<'_, SimEcsHostState>, x: i32, z: i32, y_from: i32| -> i32 {
            caller
                .data()
                .context
                .local_voxels
                .keys()
                .filter(|c| c[0] == x && c[2] == z && c[1] <= y_from)
                .map(|c| c[1])
                .max()
                .unwrap_or(INVALID_SURFACE_Y)
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_get_entity",
        |caller: Caller<'_, SimEcsHostState>, x: i32, y: i32, z: i32| -> u64 {
            caller
                .data()
                .voxel_entities
                .get(&[x, y, z])
                .copied()
                .unwrap_or(INVALID_ENTITY_BITS)
        },
    )?;

    linker.func_wrap(
        "engine",
        "structure_get_entity",
        |caller: Caller<'_, SimEcsHostState>, _structure_id: u32, _instance_index: u32| -> u64 {
            caller.data().structure_entity
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_queue_set_block",
        |mut caller: Caller<'_, SimEcsHostState>, x: i32, y: i32, z: i32, block_id: u32| -> u32 {
            let edits = &mut caller.data_mut().queued_voxel_edits;
            if edits.len() >= SIM_MAX_EVENT_MUTATIONS {
                return 0;
            }
            edits.push(([x, y, z], block_id.min(u16::MAX as u32) as u16));
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "log_message",
        |mut caller: Caller<'_, SimEcsHostState>, level: u32, msg_ptr: u32, msg_len: u32| {
            let Some(message) =
                read_ecs_guest_utf8(&mut caller, msg_ptr, msg_len, SIM_MAX_LOG_BYTES)
            else {
                return;
            };
            let prefix = match level {
                1 => "[WARN]",
                2 => "[ERR]",
                _ => "[INFO]",
            };
            caller
                .data_mut()
                .logs
                .push(format!("{} {}", prefix, message));
        },
    )?;

    linker.func_wrap("engine", "voxel_get_provenance", |_c: Caller<'_, SimEcsHostState>, _x: i32, _y: i32, _z: i32| -> u32 { vox_mod_abi::VOXEL_PROVENANCE_NATURAL })?;
    linker.func_wrap("engine", "world_time_of_day", |_c: Caller<'_, SimEcsHostState>| -> f32 { SIMULATED_TIME_OF_DAY })?;
    linker.func_wrap("engine", "world_wind_sample", |_c: Caller<'_, SimEcsHostState>, _x: f32, _y: f32, _z: f32, _out: u32| -> u32 { 0 })?;
    linker.func_wrap("engine", "world_fluid_get", |_c: Caller<'_, SimEcsHostState>, _x: i32, _y: i32, _z: i32, _out: u32| -> u32 { 0 })?;
    linker.func_wrap("engine", "world_fluid_add_mass", |_c: Caller<'_, SimEcsHostState>, _x: i32, _y: i32, _z: i32, _fid: u32, _dm: i32| -> i32 { 0 })?;
    linker.func_wrap("engine", "voxel_block_has_tag", |_c: Caller<'_, SimEcsHostState>, _b: u32, _t: u64| -> u32 { 0 })?;
    linker.func_wrap("engine", "voxel_find_nearest_with_tag", |_c: Caller<'_, SimEcsHostState>, _x: i32, _y: i32, _z: i32, _rx: i32, _ry: i32, _t: u64, _ch: i32, _out: u32| -> u32 { 0 })?;
    linker.func_wrap("engine", "voxel_count_with_tag_in_box", |_c: Caller<'_, SimEcsHostState>, _ax: i32, _ay: i32, _az: i32, _bx: i32, _by: i32, _bz: i32, _t: u64| -> u32 { 0 })?;
    linker.func_wrap("engine", "voxel_check_clearance", |_c: Caller<'_, SimEcsHostState>, _x: i32, _y: i32, _z: i32, _sx: i32, _sy: i32, _sz: i32, _t: u64| -> u32 { 1 })?;
    linker.func_wrap("engine", "voxel_raycast", |_c: Caller<'_, SimEcsHostState>, _o: u32, _d: u32, _m: f32, _out: u32| -> u32 { 0 })?;
    linker.func_wrap("engine", "voxel_bfs_connected", |_c: Caller<'_, SimEcsHostState>, _x: i32, _y: i32, _z: i32, _mn: u32, _fk: u32, _fv: u64, _out: u32, _cap: u32| -> u32 { 0 })?;
    linker.func_wrap("engine", "spatial_query_entities_in_sphere", |_c: Caller<'_, SimEcsHostState>, _cp: u32, _r: f32, _fk: u32, _fv: u64, _out: u32, _cap: u32| -> u32 { 0 })?;
    linker.func_wrap("engine", "spatial_find_nearest_entity", |_c: Caller<'_, SimEcsHostState>, _cp: u32, _r: f32, _fk: u32, _fv: u64, _out: u32| -> u32 { 0 })?;
    linker.func_wrap("engine", "spatial_apply_radial_impulse", |_c: Caller<'_, SimEcsHostState>, _cp: u32, _r: f32, _imp: f32, _dmg: f32| -> u32 { 1 })?;
    linker.func_wrap("engine", "world_eval_condition", |_c: Caller<'_, SimEcsHostState>, _x: i32, _y: i32, _z: i32, _cid: u32| -> u32 { 1 })?;
    linker.func_wrap("engine", "world_detonate", |_c: Caller<'_, SimEcsHostState>, _p: u32| -> u32 { 1 })?;
    linker.func_wrap("engine", "audio_play", |_c: Caller<'_, SimEcsHostState>, _np: u32, _nl: u32, _x: f32, _y: f32, _z: f32, _i: f32| -> u32 { 1 })?;
    linker.func_wrap("engine", "audio_trigger_event", |_c: Caller<'_, SimEcsHostState>, _np: u32, _nl: u32, _t: u32, _x: f32, _y: f32, _z: f32, _i: f32| -> u32 { 1 })?;
    linker.func_wrap("engine", "audio_sound_id", |_c: Caller<'_, SimEcsHostState>, _np: u32, _nl: u32| -> u32 { 1 })?;
    linker.func_wrap("engine", "audio_zone_id", |_c: Caller<'_, SimEcsHostState>, _np: u32, _nl: u32| -> u32 { 1 })?;
    linker.func_wrap("engine", "particles_emit", |_c: Caller<'_, SimEcsHostState>, _np: u32, _nl: u32, _x: f32, _y: f32, _z: f32, _vx: f32, _vy: f32, _vz: f32, count: u32| -> u32 { count.min(256) })?;
    linker.func_wrap("engine", "world_spawn_structure", |_c: Caller<'_, SimEcsHostState>, _sid: u32, _x: i32, _y: i32, _z: i32, _yaw: u32, _rt: u64| -> u32 { 1 })?;
    linker.func_wrap("engine", "nav_request_path", |_c: Caller<'_, SimEcsHostState>, _e: u64, _x: i32, _y: i32, _z: i32, _su: i32, _sd: i32| -> u32 { 1 })?;
    linker.func_wrap("engine", "nav_compute_context_flee", |_c: Caller<'_, SimEcsHostState>, _o: u32, _t: u32, _sd: i32, _out: u32| -> u32 { 0 })?;
    linker.func_wrap("engine", "nav_reserve_voxel", |_c: Caller<'_, SimEcsHostState>, _e: u64, _x: i32, _y: i32, _z: i32, _ttl: u64| -> u32 { 1 })?;
    linker.func_wrap("engine", "nav_release_reservations", |_c: Caller<'_, SimEcsHostState>, _e: u64| {})?;
    linker.func_wrap("engine", "register_edit_guard", |_c: Caller<'_, SimEcsHostState>, _gid: u32, _ek: u32, _rp: u32, _rl: u32| {})?;
    linker.func_wrap("engine", "register_chunk_ticker", |_c: Caller<'_, SimEcsHostState>, _dp: u32| {})?;
    linker.func_wrap("engine", "sampler_pick_surface_in_chunk", |_c: Caller<'_, SimEcsHostState>, _cx: i32, _cy: i32, _cz: i32, _s: u64, _out: u32| -> u32 { 0 })?;
    linker.func_wrap("engine", "sampler_pick_entity_in_chunk", |_c: Caller<'_, SimEcsHostState>, _cx: i32, _cy: i32, _cz: i32, _s: u64, _th: u64| -> u64 { 0 })?;
    linker.func_wrap("engine", "sampler_pick_voxel_with_tag", |_c: Caller<'_, SimEcsHostState>, _cx: i32, _cy: i32, _cz: i32, _s: u64, _th: u64, _out: u32| -> u32 { 0 })?;

    let _ = (
        MESSAGE_BLOCK_BROKEN,
        MESSAGE_BLOCK_PLACED,
        MESSAGE_CHUNK_LOADED,
        MESSAGE_CHUNK_UNLOADED,
        MESSAGE_STRUCTURE_SPAWNED,
        MESSAGE_STRUCTURE_UNLOADED,
        MESSAGE_STRUCTURE_VOXEL_BROKEN,
        MESSAGE_STRUCTURE_VOXEL_REPLACED,
    );
    Ok(())
}

fn read_guest_utf8(
    caller: &mut Caller<'_, SimHostState>,
    pointer: i32,
    length: i32,
    max_bytes: usize,
) -> Option<String> {
    if pointer < 0 || length <= 0 {
        return None;
    }
    let byte_length = (length as usize).min(max_bytes);
    let start = pointer as usize;
    let end = start.checked_add(byte_length)?;
    let memory = caller.get_export("memory")?.into_memory()?;
    let slice = memory.data(&*caller).get(start..end)?;
    std::str::from_utf8(slice).ok().map(str::to_owned)
}

fn read_ecs_guest_utf8(
    caller: &mut Caller<'_, SimEcsHostState>,
    pointer: u32,
    length: u32,
    max_bytes: usize,
) -> Option<String> {
    if length == 0 {
        return None;
    }
    let byte_length = (length as usize).min(max_bytes);
    let start = pointer as usize;
    let end = start.checked_add(byte_length)?;
    let memory = caller.get_export("memory")?.into_memory()?;
    let slice = memory.data(&*caller).get(start..end)?;
    std::str::from_utf8(slice).ok().map(str::to_owned)
}

fn transform_relative_voxel(context: &SimRunContext, relative_voxel: [i32; 3]) -> [i32; 3] {
    let rotated = match context.rotation_yaw & 3 {
        1 => [-relative_voxel[2], relative_voxel[1], relative_voxel[0]],
        2 => [-relative_voxel[0], relative_voxel[1], -relative_voxel[2]],
        3 => [relative_voxel[2], relative_voxel[1], -relative_voxel[0]],
        _ => relative_voxel,
    };
    [
        context.anchor[0] + context.anchor_offset[0] + rotated[0],
        context.anchor[1] + context.anchor_offset[1] + rotated[1],
        context.anchor[2] + context.anchor_offset[2] + rotated[2],
    ]
}

const fn align_up(value: usize, align: usize) -> usize {
    (value + (align - 1)) & !(align - 1)
}

pub fn build_sim_prefab_entities(
    project: &ModProject,
    local_voxels: &HashMap<[i32; 3], u16>,
    block_table: &SimBlockTable,
    structure_table: &SimStructureTable,
    structure_id: u32,
    anchor: [i32; 3],
    rotation_yaw: u32,
    initial_tick: u64,
    structure_components: &std::collections::BTreeMap<String, serde_json::Value>,
    wasm_modules: &[Vec<u8>],
) -> Vec<SimPrefabEntity> {
    let mut schemas: HashMap<String, ReflectedComponentSchema> = native_sim_component_schemas();
    for wasm_bytes in wasm_modules {
        for schema in parse_wasm_reflection(wasm_bytes) {
            schemas.insert(schema.name.clone(), schema);
        }
    }

    let mut entities = Vec::new();
    for (&coord, &block_id) in local_voxels {
        let Some(block_name) = block_table.name_for_id(block_id) else {
            continue;
        };
        let Some(block) = project.blocks.iter().find(|item| item.name == block_name) else {
            continue;
        };
        if block.custom_components.is_empty() {
            continue;
        }
        let mut components = Vec::new();
        let mut pos_bytes = Vec::with_capacity(12);
        pos_bytes.extend_from_slice(&coord[0].to_le_bytes());
        pos_bytes.extend_from_slice(&coord[1].to_le_bytes());
        pos_bytes.extend_from_slice(&coord[2].to_le_bytes());
        components.push((COMPONENT_VOXEL_POSITION.to_string(), pos_bytes));
        components.push((
            COMPONENT_VOXEL_BLOCK_ID.to_string(),
            u32::from(block_id).to_le_bytes().to_vec(),
        ));
        components.push((
            COMPONENT_LAST_SIMULATED_TICK.to_string(),
            initial_tick.to_le_bytes().to_vec(),
        ));
        for (comp_id, raw_value) in &block.custom_components {
            if let Some(bytes) = serialize_sim_component_value(
                project,
                &schemas,
                block_table,
                structure_table,
                comp_id,
                raw_value,
            ) {
                components.push((comp_id.clone(), bytes));
            }
        }
        entities.push(SimPrefabEntity {
            voxel: Some(coord),
            is_structure: false,
            components,
        });
    }

    if !structure_components.is_empty() {
        let mut components = Vec::new();
        let mut instance_bytes = Vec::with_capacity(28);
        instance_bytes.extend_from_slice(&structure_id.to_le_bytes());
        instance_bytes.extend_from_slice(&0u32.to_le_bytes());
        instance_bytes.extend_from_slice(&1u32.to_le_bytes());
        instance_bytes.extend_from_slice(&rotation_yaw.to_le_bytes());
        instance_bytes.extend_from_slice(&anchor[0].to_le_bytes());
        instance_bytes.extend_from_slice(&anchor[1].to_le_bytes());
        instance_bytes.extend_from_slice(&anchor[2].to_le_bytes());
        components.push((COMPONENT_STRUCTURE_INSTANCE.to_string(), instance_bytes));
        components.push((
            COMPONENT_LAST_SIMULATED_TICK.to_string(),
            initial_tick.to_le_bytes().to_vec(),
        ));
        for (comp_id, raw_value) in structure_components {
            if let Some(bytes) = serialize_sim_component_value(
                project,
                &schemas,
                block_table,
                structure_table,
                comp_id,
                raw_value,
            ) {
                components.push((comp_id.clone(), bytes));
            }
        }
        entities.push(SimPrefabEntity {
            voxel: None,
            is_structure: true,
            components,
        });
    }
    entities
}

fn serialize_sim_component_value(
    project: &ModProject,
    schemas: &HashMap<String, ReflectedComponentSchema>,
    block_table: &SimBlockTable,
    structure_table: &SimStructureTable,
    comp_id: &str,
    raw_value: &serde_json::Value,
) -> Option<Vec<u8>> {
    let schema = schemas.get(comp_id)?;
    let mut merged = serde_json::Map::new();
    let catalog_schema = project.find_component_schema(comp_id);
    if let Some(cat) = catalog_schema.as_ref() {
        for field in &cat.fields {
            merged.insert(field.name.clone(), field.default.clone());
        }
    }
    if let Some(obj) = raw_value.as_object() {
        for (key, value) in obj {
            merged.insert(key.clone(), value.clone());
        }
    }
    if let Some(cat) = catalog_schema.as_ref() {
        for field in &cat.fields {
            if let Some(val) = merged.get_mut(&field.name) {
                resolve_semantic_sim_value(val, field, block_table, structure_table);
            }
        }
    }
    serialize_component_json(schema, &serde_json::Value::Object(merged)).ok()
}

fn resolve_semantic_sim_value(
    value: &mut serde_json::Value,
    field: &crate::model::ComponentFieldSpec,
    block_table: &SimBlockTable,
    structure_table: &SimStructureTable,
) {
    match field.kind {
        crate::model::ComponentFieldKind::BlockRef => {
            if let Some(name) = value.as_str() {
                let id = if name.is_empty() || name.eq_ignore_ascii_case("none") {
                    INVALID_BLOCK_ID
                } else {
                    u32::from(block_table.id_for_name(name))
                };
                *value = serde_json::json!(id);
            }
        }
        crate::model::ComponentFieldKind::StructureRef => {
            if let Some(name) = value.as_str() {
                *value = serde_json::json!(structure_table.id_for_name(name));
            }
        }
        crate::model::ComponentFieldKind::BlockTagRef
        | crate::model::ComponentFieldKind::MobTagRef
        | crate::model::ComponentFieldKind::StructureTagRef => {
            if let Some(tag) = value.as_str() {
                *value = serde_json::json!(fnv1a_64(tag.as_bytes()));
            }
        }
        crate::model::ComponentFieldKind::Enum => {
            if let Some(variant) = value.as_str()
                && let Some(idx) = field.enum_variants.iter().position(|item| item == variant)
            {
                *value = serde_json::json!(idx as u64);
            }
        }
        _ => {}
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3u64);
    }
    hash
}

fn native_sim_component_schemas() -> HashMap<String, ReflectedComponentSchema> {
    let mut map = HashMap::new();
    let f = |name: &str, kind: ReflectFieldKind, offset: u16, size: u16| ReflectedFieldSchema {
        name: name.to_string(),
        kind,
        offset,
        size,
    };
    map.insert(
        COMPONENT_TRANSFORM.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_TRANSFORM.to_string(),
            size: 24,
            align: 4,
            fields: vec![
                f("position", ReflectFieldKind::Vec3F32, 0, 12),
                f("rotation", ReflectFieldKind::Vec3F32, 12, 12),
            ],
        },
    );
    map.insert(
        COMPONENT_VELOCITY.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_VELOCITY.to_string(),
            size: 12,
            align: 4,
            fields: vec![f("linear", ReflectFieldKind::Vec3F32, 0, 12)],
        },
    );
    map.insert(
        COMPONENT_VOXEL_POSITION.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_VOXEL_POSITION.to_string(),
            size: 12,
            align: 4,
            fields: vec![f("coord", ReflectFieldKind::Vec3I32, 0, 12)],
        },
    );
    map.insert(
        COMPONENT_VOXEL_BLOCK_ID.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_VOXEL_BLOCK_ID.to_string(),
            size: 4,
            align: 4,
            fields: vec![f("block_id", ReflectFieldKind::U32, 0, 4)],
        },
    );
    map.insert(
        COMPONENT_LAST_SIMULATED_TICK.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_LAST_SIMULATED_TICK.to_string(),
            size: 8,
            align: 8,
            fields: vec![f("tick", ReflectFieldKind::U64, 0, 8)],
        },
    );
    map.insert(
        COMPONENT_DYNAMIC_VOXEL_LIGHT.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_DYNAMIC_VOXEL_LIGHT.to_string(),
            size: 16,
            align: 4,
            fields: vec![
                f("intensity_scale", ReflectFieldKind::F32, 0, 4),
                f("range_scale", ReflectFieldKind::F32, 4, 4),
                f("flicker_boost", ReflectFieldKind::F32, 8, 4),
                f("active", ReflectFieldKind::U32, 12, 4),
            ],
        },
    );
    map.insert(
        COMPONENT_STRUCTURE_INSTANCE.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_STRUCTURE_INSTANCE.to_string(),
            size: 28,
            align: 4,
            fields: vec![
                f("structure_id", ReflectFieldKind::U32, 0, 4),
                f("instance_index", ReflectFieldKind::U32, 4, 4),
                f("instance_generation", ReflectFieldKind::U32, 8, 4),
                f("rotation_yaw", ReflectFieldKind::U32, 12, 4),
                f("anchor_x", ReflectFieldKind::I32, 16, 4),
                f("anchor_y", ReflectFieldKind::I32, 20, 4),
                f("anchor_z", ReflectFieldKind::I32, 24, 4),
            ],
        },
    );
    map.insert(
        COMPONENT_PLAYER_TAG.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_PLAYER_TAG.to_string(),
            size: 0,
            align: 1,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_MOB_SPECIES_ID.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_SPECIES_ID.to_string(),
            size: 2,
            align: 2,
            fields: vec![f("species_id", ReflectFieldKind::U16, 0, 2)],
        },
    );
    map.insert(
        COMPONENT_MOB_VITALS.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_VITALS.to_string(),
            size: 20,
            align: 4,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_MOB_BRAIN_STATE.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_BRAIN_STATE.to_string(),
            size: 40,
            align: 8,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_MOB_ANIMATION_INTENT.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_ANIMATION_INTENT.to_string(),
            size: 24,
            align: 4,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_MOB_LOCOMOTION.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_LOCOMOTION.to_string(),
            size: 52,
            align: 4,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_MOB_MOVEMENT_CONFIG.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_MOVEMENT_CONFIG.to_string(),
            size: 24,
            align: 4,
            fields: vec![
                f("walk_speed", ReflectFieldKind::F32, 0, 4),
                f("flee_speed", ReflectFieldKind::F32, 4, 4),
                f("half_extents", ReflectFieldKind::Vec3F32, 8, 12),
                f("max_step_up", ReflectFieldKind::U8, 20, 1),
                f("max_safe_drop", ReflectFieldKind::U8, 21, 1),
                f("reserved", ReflectFieldKind::U16, 22, 2),
            ],
        },
    );
    map.insert(
        COMPONENT_MOB_HERBIVORE_AI.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_HERBIVORE_AI.to_string(),
            size: 40,
            align: 8,
            fields: vec![
                f("edible_tag_hash", ReflectFieldKind::U64, 0, 8),
                f("perception_radius", ReflectFieldKind::I32, 8, 4),
                f("flee_trigger_distance", ReflectFieldKind::F32, 12, 4),
                f("flee_safe_distance", ReflectFieldKind::F32, 16, 4),
                f("hysteresis_bonus", ReflectFieldKind::F32, 20, 4),
                f("hunger_decay_per_second", ReflectFieldKind::F32, 24, 4),
                f("graze_duration_seconds", ReflectFieldKind::F32, 28, 4),
                f("graze_satiety_gain", ReflectFieldKind::F32, 32, 4),
                f("grazed_replacement_block_id", ReflectFieldKind::U32, 36, 4),
            ],
        },
    );
    map.insert(
        COMPONENT_MOB_PERCEPTION.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_PERCEPTION.to_string(),
            size: 48,
            align: 8,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_MOB_DIET.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_DIET.to_string(),
            size: 72,
            align: 8,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_MOB_FEAR.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_FEAR.to_string(),
            size: 88,
            align: 8,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_MOB_GROUND_LOCOMOTION.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_GROUND_LOCOMOTION.to_string(),
            size: 64,
            align: 8,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_MOB_AERIAL_LOCOMOTION.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_AERIAL_LOCOMOTION.to_string(),
            size: 64,
            align: 8,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_MOB_BRAIN_OVERRIDE.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_MOB_BRAIN_OVERRIDE.to_string(),
            size: 32,
            align: 8,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_EXPLOSIVE_FUSE.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_EXPLOSIVE_FUSE.to_string(),
            size: 32,
            align: 4,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_FUEL_BURNER.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_FUEL_BURNER.to_string(),
            size: 24,
            align: 4,
            fields: Vec::new(),
        },
    );
    map.insert(
        COMPONENT_LIGHT_ANIMATOR.to_string(),
        ReflectedComponentSchema {
            name: COMPONENT_LIGHT_ANIMATOR.to_string(),
            size: 24,
            align: 4,
            fields: Vec::new(),
        },
    );
    for (name, size) in [
        (COMPONENT_WIND_SOURCE, 28),
        (COMPONENT_WIND_RESISTANCE, 4),
        (COMPONENT_AUDIO_TRIGGER_BOX, 44),
    ] {
        map.insert(
            name.to_string(),
            ReflectedComponentSchema {
                name: name.to_string(),
                size,
                align: 4,
                fields: Vec::new(),
            },
        );
    }
    map
}

fn hydrate_sim_initial_entities(state: &mut SimEcsHostState) {
    let prefabs = state.context.initial_entities.clone();
    for (idx, prefab) in prefabs.into_iter().enumerate() {
        let entity_bits = (idx as u64) + 1;
        let mut components = HashMap::new();
        for (name, bytes) in prefab.components {
            if let Some(&(handle, expected_size)) = state.component_name_to_local.get(&name)
                && (expected_size == 0 || bytes.len() == expected_size)
            {
                components.insert(handle, bytes);
            }
        }
        if let Some(voxel) = prefab.voxel {
            state.voxel_entities.insert(voxel, entity_bits);
        }
        if prefab.is_structure {
            state.structure_entity = entity_bits;
        }
        state.entities.push(SimEcsEntity {
            entity_bits,
            alive: true,
            components,
        });
    }
}

fn collect_matching_sim_entities(state: &SimEcsHostState, cols: &[ColumnAccess]) -> Vec<usize> {
    let mut matches = Vec::new();
    for (idx, entity) in state.entities.iter().enumerate() {
        if !entity.alive {
            continue;
        }
        let ok = cols.iter().all(|col| match col.mode {
            COLUMN_ACCESS_READ | COLUMN_ACCESS_WRITE | COLUMN_ACCESS_WITH => {
                entity.components.contains_key(&col.component_handle)
            }
            COLUMN_ACCESS_WITHOUT => !entity.components.contains_key(&col.component_handle),
            _ => true,
        });
        if ok {
            matches.push(idx);
        }
    }
    matches
}

#[allow(clippy::too_many_arguments)]
fn pack_sim_soa_batch(
    memory: wasmtime::Memory,
    store: &mut Store<SimEcsHostState>,
    scratch_ptr: usize,
    scratch_cap: usize,
    wants_entity: bool,
    entity_indices: &[usize],
    cols: &[ColumnAccess],
    event_bytes_len: usize,
) -> bool {
    let snapshot: Vec<(u64, HashMap<u32, Vec<u8>>)> = {
        let state = store.data();
        entity_indices
            .iter()
            .filter_map(|&idx| state.entities.get(idx))
            .map(|entity| (entity.entity_bits, entity.components.clone()))
            .collect()
    };
    let sizes = store.data().component_local_to_size.clone();
    let mem = memory.data_mut(store);
    if scratch_ptr + scratch_cap > mem.len() || scratch_cap < size_of::<BatchHeader>() {
        return false;
    }
    let buf = &mut mem[scratch_ptr..scratch_ptr + scratch_cap];
    let mut cursor = align_up(size_of::<BatchHeader>(), SCRATCH_ALIGNMENT);

    let entities_offset = if wants_entity {
        let off = cursor;
        let bytes_needed = snapshot.len() * size_of::<EntityId>();
        if off + bytes_needed > buf.len() {
            return false;
        }
        for (row, (bits, _)) in snapshot.iter().enumerate() {
            let id = EntityId(*bits);
            let pos = off + row * size_of::<EntityId>();
            buf[pos..pos + size_of::<EntityId>()].copy_from_slice(bytemuck::bytes_of(&id));
        }
        cursor = align_up(off + bytes_needed, SCRATCH_ALIGNMENT);
        off as u32
    } else {
        0
    };

    let mut header = BatchHeader {
        entity_count: snapshot.len() as u32,
        column_count: 0,
        entities_offset,
        event_bytes_len: event_bytes_len as u32,
        columns: [BatchColumnDesc::default(); MAX_QUERY_COLUMNS],
    };

    let mut data_col_idx = 0usize;
    for col in cols {
        if col.mode != COLUMN_ACCESS_READ && col.mode != COLUMN_ACCESS_WRITE {
            continue;
        }
        let stride = sizes.get(&col.component_handle).copied().unwrap_or(0);
        if stride == 0 {
            header.columns[data_col_idx] = BatchColumnDesc {
                offset: 0,
                stride: 0,
                access_mode: col.mode,
                reserved: 0,
            };
            data_col_idx += 1;
            continue;
        }
        let col_offset = cursor;
        let col_bytes = snapshot.len() * stride;
        if col_offset + col_bytes > buf.len() {
            return false;
        }
        for (row, (_, components)) in snapshot.iter().enumerate() {
            if let Some(bytes) = components.get(&col.component_handle)
                && bytes.len() == stride
            {
                let dst_pos = col_offset + row * stride;
                buf[dst_pos..dst_pos + stride].copy_from_slice(bytes);
            }
        }
        header.columns[data_col_idx] = BatchColumnDesc {
            offset: col_offset as u32,
            stride: stride as u32,
            access_mode: col.mode,
            reserved: 0,
        };
        cursor = align_up(col_offset + col_bytes, SCRATCH_ALIGNMENT);
        data_col_idx += 1;
    }
    header.column_count = data_col_idx as u32;
    buf[..size_of::<BatchHeader>()].copy_from_slice(bytemuck::bytes_of(&header));
    true
}

fn writeback_sim_soa_batch(
    memory: wasmtime::Memory,
    store: &mut Store<SimEcsHostState>,
    scratch_ptr: usize,
    scratch_cap: usize,
    entity_indices: &[usize],
    cols: &[ColumnAccess],
) {
    let mut updates: Vec<(usize, u32, Vec<u8>)> = Vec::new();
    {
        let mem = memory.data(&*store);
        if scratch_ptr + scratch_cap > mem.len() || scratch_cap < size_of::<BatchHeader>() {
            return;
        }
        let buf = &mem[scratch_ptr..scratch_ptr + scratch_cap];
        let header: BatchHeader = bytemuck::pod_read_unaligned(&buf[..size_of::<BatchHeader>()]);
        let mut data_col_idx = 0usize;
        for col in cols {
            if col.mode != COLUMN_ACCESS_READ && col.mode != COLUMN_ACCESS_WRITE {
                continue;
            }
            let desc = header.columns[data_col_idx];
            data_col_idx += 1;
            if col.mode != COLUMN_ACCESS_WRITE || desc.stride == 0 {
                continue;
            }
            let stride = desc.stride as usize;
            let col_offset = desc.offset as usize;
            if col_offset + entity_indices.len() * stride > buf.len() {
                continue;
            }
            for (row, &entity_idx) in entity_indices.iter().enumerate() {
                let src_pos = col_offset + row * stride;
                updates.push((
                    entity_idx,
                    col.component_handle,
                    buf[src_pos..src_pos + stride].to_vec(),
                ));
            }
        }
    }
    let state = store.data_mut();
    for (entity_idx, handle, bytes) in updates {
        if let Some(entity) = state.entities.get_mut(entity_idx)
            && entity.alive
        {
            entity.components.insert(handle, bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ScriptLanguage;
    use crate::wasm_compiler::{compile_script_to_wasm, starter_template};

    #[test]
    fn simulator_runs_compiled_c_generate() {
        let project = ModProject::new_starter();
        let table = build_block_table(&project);
        let source = starter_template(ScriptLanguage::C, "sim_pillar");
        let compiled = compile_script_to_wasm(ScriptLanguage::C, "sim_pillar", &source);
        assert!(compiled.success, "{}", compiled.log);
        let wasm_bytes = compiled.wasm_bytes.unwrap();

        let simulator = StudioWasmSimulator::new().expect("simulador wasmtime");
        let mut context = SimRunContext {
            anchor: [4, 0, 4],
            anchor_offset: [0, 0, 0],
            rotation_yaw: 0,
            seed: 1337,
            palette: HashMap::new(),
            params: HashMap::new(),
            block_ids: table.entries().clone(),
        };
        context
            .palette
            .insert("main".to_string(), table.id_for_name("pedra"));
        context.params.insert("height".to_string(), 4.0);

        let gen_out = simulator
            .run_generate(&wasm_bytes, context)
            .expect("run_generate");
        let mut canvas = StaticStructureAsset::default_new("sim_pillar".to_string(), [9, 10, 9]);
        let placed = apply_emitted_to_canvas(&mut canvas, &gen_out.emitted_voxels, &table);
        assert_eq!(placed, 4);
        assert_eq!(canvas.get(4, 0, 4), Some("pedra"));
        assert_eq!(canvas.get(4, 1, 4), Some("pedra"));
    }

    #[test]
    fn simulator_cactus_ecs_breaks_only_cactus_blocks_above() {
        let wasm_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core/ecs/core.wasm");
        let wasm_bytes = std::fs::read(&wasm_path).expect("mods/core/ecs/core.wasm presente");

        let mut project = ModProject::new_starter();
        project.manifest.id = "core".to_string();
        project.blocks.clear();
        project.blocks.push(crate::model::BlockAsset::default_new(
            "cactus_bottom".to_string(),
            String::new(),
        ));
        project.blocks.push(crate::model::BlockAsset::default_new(
            "cactus_top".to_string(),
            String::new(),
        ));
        project.blocks.push(crate::model::BlockAsset::default_new(
            "pedra".to_string(),
            String::new(),
        ));
        let table = build_block_table(&project);

        let mut canvas = StaticStructureAsset::default_new("cacto".to_string(), [1, 6, 1]);
        canvas.set(0, 0, 0, Some("cactus_bottom".to_string()));
        canvas.set(0, 1, 0, None);
        canvas.set(0, 2, 0, Some("cactus_bottom".to_string()));
        canvas.set(0, 3, 0, Some("cactus_top".to_string()));
        canvas.set(0, 4, 0, Some("pedra".to_string()));

        let mut local_voxels = HashMap::new();
        for y in 0..canvas.size[1] as i32 {
            if let Some(name) = canvas.get(0, y, 0) {
                let block_id = table.id_for_name(name);
                if block_id != 0 {
                    local_voxels.insert([0, y, 0], block_id);
                }
            }
        }
        let block_ids = table
            .entries()
            .iter()
            .map(|(k, &v)| (k.clone(), u32::from(v)))
            .collect();
        let mut structure_ids = HashMap::new();
        structure_ids.insert("core:cacto".to_string(), 7);

        let context = SimEcsContext {
            structure_id: 7,
            anchor: [0, 0, 0],
            rotation_yaw: 0,
            tick: 1,
            seed: 1,
            local_voxels,
            block_ids,
            block_tags: HashMap::new(),
            structure_ids,
            initial_entities: Vec::new(),
        };
        let message = vox_mod_abi::StructureVoxelEventMessage {
            structure_id: 7,
            voxel_x: 0,
            voxel_y: 1,
            voxel_z: 0,
            old_block_id: u32::from(table.id_for_name("cactus_bottom")),
            new_block_id: 0,
            ..Default::default()
        };

        let simulator = StudioWasmSimulator::new().expect("simulador wasmtime");
        let output = simulator
            .run_ecs_messages(
                &wasm_bytes,
                context,
                &[(
                    MESSAGE_STRUCTURE_VOXEL_BROKEN,
                    bytemuck::bytes_of(&message).to_vec(),
                )],
            )
            .expect("run_ecs_messages");
        apply_mutations_to_canvas(&mut canvas, &output.world_mutations, &table);

        assert_eq!(canvas.get(0, 0, 0), Some("cactus_bottom"));
        assert_eq!(canvas.get(0, 1, 0), None);
        assert_eq!(canvas.get(0, 2, 0), None);
        assert_eq!(canvas.get(0, 3, 0), None);
        assert_eq!(canvas.get(0, 4, 0), Some("pedra"));
    }

    #[test]
    fn simulator_hydrates_torch_prefab_and_depletes_to_extinguished_block() {
        let wasm_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core/ecs/core.wasm");
        let wasm_bytes = std::fs::read(&wasm_path).expect("mods/core/ecs/core.wasm presente");

        let mut project = ModProject::new_starter();
        project.manifest.id = "core".to_string();
        project.blocks.clear();

        let mut torch_block = crate::model::BlockAsset::default_new("tocha".to_string(), String::new());
        torch_block.custom_components.insert(
            "vox:dynamic_voxel_light".to_string(),
            serde_json::json!({
                "intensity_scale": 1.0,
                "range_scale": 1.0,
                "flicker_boost": 0.0,
                "active": 1
            }),
        );
        torch_block.custom_components.insert(
            "core:torch_fuel".to_string(),
            serde_json::json!({
                "remaining": 5.0,
                "capacity": 10.0,
                "burn_rate_per_tick": 1.0,
                "low_fuel_threshold": 0.25,
                "min_light_scale": 0.2,
                "depleted_block_id": 2
            }),
        );
        project.blocks.push(torch_block);
        project.blocks.push(crate::model::BlockAsset::default_new(
            "tocha_apagada".to_string(),
            String::new(),
        ));

        let block_table = build_block_table(&project);
        let structure_table = build_structure_table(&project);
        let mut local_voxels = HashMap::new();
        local_voxels.insert([0, 1, 0], block_table.id_for_name("tocha"));
        let initial_entities = build_sim_prefab_entities(
            &project,
            &local_voxels,
            &block_table,
            &structure_table,
            INVALID_STRUCTURE_ID,
            [0, 0, 0],
            0,
            0,
            &std::collections::BTreeMap::new(),
            &[wasm_bytes.clone()],
        );
        assert_eq!(initial_entities.len(), 1);

        let context = SimEcsContext {
            structure_id: INVALID_STRUCTURE_ID,
            anchor: [0, 0, 0],
            rotation_yaw: 0,
            tick: 1,
            seed: 1,
            local_voxels,
            block_ids: block_table
                .entries()
                .iter()
                .map(|(k, &v)| (k.clone(), u32::from(v)))
                .collect(),
            block_tags: HashMap::new(),
            structure_ids: structure_table.entries().clone(),
            initial_entities,
        };

        let simulator = StudioWasmSimulator::new().expect("simulador wasmtime");
        let output = simulator
            .run_ecs_ticks(&wasm_bytes, context, 6)
            .expect("run_ecs_ticks");
        assert!(
            output
                .world_mutations
                .contains(&([0, 1, 0], block_table.id_for_name("tocha_apagada"))),
            "mutacoes esperavam core:tocha_apagada, recebido: {:?}",
            output.world_mutations
        );
    }
}
