use std::collections::HashMap;
use std::mem::size_of;

use wasmtime::{Caller, Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

use crate::model::{ModProject, StaticStructureAsset};

pub const SIM_WASM_GENERATE_FUEL: u64 = 5_000_000;
pub const SIM_WASM_EVENT_FUEL: u64 = 1_000_000;
pub const SIM_MAX_MEMORY_BYTES: usize = 16 * 1024 * 1024;
pub const SIM_MAX_EMITTED_VOXELS: usize = 32_768;
pub const SIM_MAX_EVENT_MUTATIONS: usize = 4_096;
pub const SIM_MAX_KEY_BYTES: usize = 256;
pub const SIM_MAX_LOG_BYTES: usize = 512;

pub const SIM_EVENT_SPAWNED: u32 = 0;
pub const SIM_EVENT_VOXEL_BROKEN: u32 = 1;
pub const SIM_EVENT_VOXEL_REPLACED: u32 = 2;
pub const SIM_EVENT_TICK: u32 = 3;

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
pub struct SimRunContext {
    pub anchor: [i32; 3],
    pub anchor_offset: [i32; 3],
    pub rotation_yaw: u32,
    pub seed: u32,
    pub palette: HashMap<String, u16>,
    pub params: HashMap<String, f32>,
    pub local_voxels: HashMap<[i32; 3], u16>,
    pub block_ids: HashMap<String, u16>,
}

#[derive(Clone, Debug, Default)]
pub struct SimExecutionOutput {
    pub emitted_voxels: Vec<([i32; 3], u16)>,
    pub world_mutations: Vec<([i32; 3], u16)>,
    pub scheduled_tick_delay_ms: Option<u32>,
    pub logs: Vec<String>,
}

pub struct StudioWasmSimulator {
    engine: Engine,
    linker: Linker<SimHostState>,
}

struct SimHostState {
    context: SimRunContext,
    emitted_voxels: Vec<([i32; 3], u16)>,
    world_mutations: Vec<([i32; 3], u16)>,
    scheduled_tick_delay_ms: Option<u32>,
    logs: Vec<String>,
    limits: StoreLimits,
}

impl StudioWasmSimulator {
    pub fn new() -> Result<Self, String> {
        let mut config = Config::new();
        config.consume_fuel(true);
        let engine = Engine::new(&config).map_err(|error| error.to_string())?;
        let mut linker = Linker::<SimHostState>::new(&engine);
        register_sim_host_functions(&mut linker).map_err(|error| error.to_string())?;
        Ok(Self { engine, linker })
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
            world_mutations: data.world_mutations,
            scheduled_tick_delay_ms: data.scheduled_tick_delay_ms,
            logs: data.logs,
        })
    }

    pub fn run_event(
        &self,
        wasm_bytes: &[u8],
        context: SimRunContext,
        event_kind: u32,
        world_voxel: [i32; 3],
        old_block_id: u16,
        new_block_id: u16,
    ) -> Result<SimExecutionOutput, String> {
        let module = Module::new(&self.engine, wasm_bytes).map_err(|error| error.to_string())?;
        let mut store = self.create_store(context, SIM_WASM_EVENT_FUEL)?;
        let instance = self
            .linker
            .instantiate(&mut store, &module)
            .map_err(|error| error.to_string())?;
        let function = instance
            .get_typed_func::<(u32, i32, i32, i32, u32, u32), ()>(&mut store, "mod_on_event")
            .map_err(|_| "Modulo .wasm nao exporta 'mod_on_event'".to_string())?;
        function
            .call(
                &mut store,
                (
                    event_kind,
                    world_voxel[0],
                    world_voxel[1],
                    world_voxel[2],
                    old_block_id as u32,
                    new_block_id as u32,
                ),
            )
            .map_err(|error| error.to_string())?;
        let data = store.into_data();
        Ok(SimExecutionOutput {
            emitted_voxels: data.emitted_voxels,
            world_mutations: data.world_mutations,
            scheduled_tick_delay_ms: data.scheduled_tick_delay_ms,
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
            world_mutations: Vec::new(),
            scheduled_tick_delay_ms: None,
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
        "host_get_voxel",
        |caller: Caller<'_, SimHostState>, world_x: i32, world_y: i32, world_z: i32| -> u32 {
            let coord = [world_x, world_y, world_z];
            let state = caller.data();
            if let Some((_, block_id)) = state
                .world_mutations
                .iter()
                .rev()
                .find(|(mutated_coord, _)| *mutated_coord == coord)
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
        "host_set_world_voxel",
        |mut caller: Caller<'_, SimHostState>,
         world_x: i32,
         world_y: i32,
         world_z: i32,
         block_id: u32| {
            if block_id > (u16::MAX as u32) {
                return;
            }
            let host = caller.data_mut();
            if host.world_mutations.len() >= SIM_MAX_EVENT_MUTATIONS {
                return;
            }
            host.world_mutations
                .push(([world_x, world_y, world_z], block_id as u16));
        },
    )?;

    linker.func_wrap(
        "env",
        "host_schedule_tick",
        |mut caller: Caller<'_, SimHostState>, delay_ms: u32| {
            caller.data_mut().scheduled_tick_delay_ms = Some(delay_ms);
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

    let _ = size_of::<u32>();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ScriptLanguage;
    use crate::wasm_compiler::{compile_script_to_wasm, starter_template};

    #[test]
    fn simulator_runs_compiled_c_generate_and_broken_event() {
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
            local_voxels: HashMap::new(),
            block_ids: table.entries().clone(),
        };
        context
            .palette
            .insert("main".to_string(), table.id_for_name("pedra"));
        context.params.insert("height".to_string(), 4.0);

        let gen_out = simulator
            .run_generate(&wasm_bytes, context.clone())
            .expect("run_generate");
        let mut canvas = StaticStructureAsset::default_new("sim_pillar".to_string(), [9, 10, 9]);
        let placed = apply_emitted_to_canvas(&mut canvas, &gen_out.emitted_voxels, &table);
        assert_eq!(placed, 4);
        assert_eq!(canvas.get(4, 0, 4), Some("pedra"));
        assert_eq!(canvas.get(4, 1, 4), Some("pedra"));

        let ev_out = simulator
            .run_event(
                &wasm_bytes,
                context,
                SIM_EVENT_VOXEL_BROKEN,
                [4, 0, 4],
                table.id_for_name("pedra"),
                0,
            )
            .expect("run_event");
        apply_mutations_to_canvas(&mut canvas, &ev_out.world_mutations, &table);
        assert_eq!(canvas.get(4, 1, 4), None);
    }

    #[test]
    fn simulator_cactus_breaks_only_cactus_blocks_above() {
        let mut project = ModProject::new_starter();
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

        let source = r#"
#[link(wasm_import_module = "env")]
extern "C" {
    fn host_block_id(name_ptr: *const u8, name_len: i32) -> u32;
    fn host_get_voxel(world_x: i32, world_y: i32, world_z: i32) -> u32;
    fn host_set_world_voxel(world_x: i32, world_y: i32, world_z: i32, block_id: u32);
}

#[no_mangle]
pub extern "C" fn mod_on_event(
    event_kind: u32,
    x: i32,
    y: i32,
    z: i32,
    _old_block_id: u32,
    _new_block_id: u32,
) {
    if event_kind != 1 {
        return;
    }
    let cactus_bottom = unsafe { host_block_id("cactus_bottom".as_ptr(), "cactus_bottom".len() as i32) };
    let cactus_top = unsafe { host_block_id("cactus_top".as_ptr(), "cactus_top".len() as i32) };
    let mut current_y = y + 1;
    loop {
        let block_id = unsafe { host_get_voxel(x, current_y, z) };
        if block_id == 0 || (block_id != cactus_bottom && block_id != cactus_top) {
            break;
        }
        unsafe { host_set_world_voxel(x, current_y, z, 0) };
        current_y += 1;
    }
}
"#;
        let compiled = compile_script_to_wasm(ScriptLanguage::Rust, "cactus_break_test", source);
        assert!(compiled.success, "{}", compiled.log);
        let wasm_bytes = compiled.wasm_bytes.unwrap();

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

        let context = SimRunContext {
            anchor: [0, 0, 0],
            anchor_offset: [0, 0, 0],
            rotation_yaw: 0,
            seed: 1,
            palette: HashMap::new(),
            params: HashMap::new(),
            local_voxels,
            block_ids: table.entries().clone(),
        };

        let simulator = StudioWasmSimulator::new().expect("simulador wasmtime");
        let output = simulator
            .run_event(
                &wasm_bytes,
                context,
                SIM_EVENT_VOXEL_BROKEN,
                [0, 1, 0],
                table.id_for_name("cactus_bottom"),
                0,
            )
            .expect("run_event");
        apply_mutations_to_canvas(&mut canvas, &output.world_mutations, &table);

        assert_eq!(canvas.get(0, 0, 0), Some("cactus_bottom"));
        assert_eq!(canvas.get(0, 1, 0), None);
        assert_eq!(canvas.get(0, 2, 0), None);
        assert_eq!(canvas.get(0, 3, 0), None);
        assert_eq!(canvas.get(0, 4, 0), Some("pedra"));
    }
}
