use std::collections::HashMap;
use std::mem::size_of;

use vox_mod_abi::{
    ABI_VERSION, BatchColumnDesc, BatchHeader, CMD_ALIGNMENT, CMD_OP_QUEUE_VOXEL_EDIT,
    CommandHeader, EventRecordHeader, FrameHeader, INVALID_BLOCK_ID, INVALID_ENTITY_BITS,
    INVALID_STRUCTURE_ID, INVALID_SURFACE_Y, MAX_QUERY_COLUMNS, MESSAGE_BLOCK_BROKEN,
    MESSAGE_BLOCK_PLACED, MESSAGE_CHUNK_LOADED, MESSAGE_CHUNK_UNLOADED, MESSAGE_STRUCTURE_SPAWNED,
    MESSAGE_STRUCTURE_UNLOADED, MESSAGE_STRUCTURE_VOXEL_BROKEN, MESSAGE_STRUCTURE_VOXEL_REPLACED,
    STAGE_FIXED_CUSTOM_INTERVAL, STAGE_FIXED_EVERY_TICK, STAGE_FIXED_FAST, STAGE_FIXED_MEDIUM,
    STAGE_FIXED_SLOW, STAGE_FIXED_VERY_SLOW, VoxelCoordBatchEntry,
};
use wasmtime::{Caller, Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

use crate::model::{ModProject, StaticStructureAsset};

pub const SIM_WASM_GENERATE_FUEL: u64 = 5_000_000;
pub const SIM_WASM_ECS_FUEL: u64 = 1_000_000;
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
pub struct SimEcsContext {
    pub structure_id: u32,
    pub anchor: [i32; 3],
    pub rotation_yaw: u32,
    pub tick: u64,
    pub seed: u64,
    pub local_voxels: HashMap<[i32; 3], u16>,
    pub block_ids: HashMap<String, u32>,
    pub structure_ids: HashMap<String, u32>,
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
    msg_reads: Vec<u32>,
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
    message_name_to_local: HashMap<String, u32>,
    pending_systems: Vec<SimEcsSystemDecl>,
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
        self.execute_ecs(wasm_bytes, context, Some(messages))
    }

    pub fn run_ecs_tick(
        &self,
        wasm_bytes: &[u8],
        context: SimEcsContext,
    ) -> Result<SimEcsOutput, String> {
        self.execute_ecs(wasm_bytes, context, None)
    }

    fn execute_ecs(
        &self,
        wasm_bytes: &[u8],
        context: SimEcsContext,
        messages: Option<&[(&str, Vec<u8>)]>,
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
            message_name_to_local: HashMap::new(),
            pending_systems: Vec::new(),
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
        store.data_mut().init_phase = false;

        let tick = store.data().context.tick;
        let seed = store.data().context.seed;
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

        for sys in systems {
            let should_run = match messages {
                Some(_) => sys
                    .msg_reads
                    .iter()
                    .any(|wanted| incoming_local_handles.iter().any(|(h, _)| h == wanted)),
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
                    &incoming_local_handles,
                )
            } else {
                0
            };

            if scratch_cap >= size_of::<BatchHeader>() {
                let batch_header = BatchHeader {
                    entity_count: 0,
                    column_count: 0,
                    entities_offset: 0,
                    event_bytes_len: event_bytes_len as u32,
                    columns: [BatchColumnDesc::default(); MAX_QUERY_COLUMNS],
                };
                let mem = memory.data_mut(&mut store);
                if scratch_ptr + size_of::<BatchHeader>() <= mem.len() {
                    mem[scratch_ptr..scratch_ptr + size_of::<BatchHeader>()]
                        .copy_from_slice(bytemuck::bytes_of(&batch_header));
                }
            }

            store
                .set_fuel(SIM_WASM_ECS_FUEL)
                .map_err(|error| error.to_string())?;
            let cmd_len = run_system
                .call(&mut store, (sys.system_id, scratch_ptr as u32))
                .map_err(|error| error.to_string())?;

            let mut queued = std::mem::take(&mut store.data_mut().queued_voxel_edits);
            world_mutations.append(&mut queued);
            drain_sim_ecs_commands(memory, &mut store, cmd_ptr, cmd_cap, cmd_len as usize, &mut world_mutations);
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
         _name_ptr: u32,
         _name_len: u32,
         _size: u32,
         _align: u32|
         -> u32 {
            let state = caller.data_mut();
            if !state.init_phase {
                return 0;
            }
            state.pending_component_count += 1;
            state.pending_component_count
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
         _wants_entity: u32,
         _cols_ptr: u32,
         _cols_len: u32,
         msg_reads_ptr: u32,
         msg_reads_len: u32| {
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
                msg_reads,
            });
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
        |_caller: Caller<'_, SimEcsHostState>, _x: i32, _y: i32, _z: i32| -> u64 {
            INVALID_ENTITY_BITS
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
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core/ecs/cacto.wasm");
        let wasm_bytes = std::fs::read(&wasm_path).expect("mods/core/ecs/cacto.wasm presente");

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
            structure_ids,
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
}
