use std::collections::HashMap;
use std::mem::size_of;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use thiserror::Error;
use tracing::{error, info, warn};
use wasmtime::{
    Caller, Config, Engine, ExternType, Linker, Module, Store, StoreLimits, StoreLimitsBuilder,
    ValType,
};

pub const DEFAULT_WASM_GENERATE_FUEL: u64 = 5_000_000;
pub const DEFAULT_WASM_EVENT_FUEL: u64 = 1_000_000;
pub const DEFAULT_WASM_UNLOAD_FUEL: u64 = 500_000;
pub const MAX_WASM_MEMORY_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_WASM_EMITTED_VOXELS: usize = 32_768;
pub const MAX_WASM_EVENT_MUTATIONS: usize = 4_096;
pub const MAX_WASM_KEY_BYTES: usize = 256;
pub const MAX_WASM_LOG_BYTES: usize = 512;

pub const WASM_EVENT_KIND_SPAWNED: u32 = 0;
pub const WASM_EVENT_KIND_VOXEL_BROKEN: u32 = 1;
pub const WASM_EVENT_KIND_VOXEL_REPLACED: u32 = 2;
pub const WASM_EVENT_KIND_TICK: u32 = 3;

const _: () = assert!(size_of::<EmittedVoxel>() == 16);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct EmittedVoxel {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block_id: u16,
    pub padding: u16,
}

#[derive(Debug, Error)]
pub enum WasmRuntimeError {
    #[error("falha ao inicializar engine wasmtime: {0}")]
    EngineInit(String),
    #[error("falha ao compilar modulo wasm '{handler}': {message}")]
    Compile { handler: String, message: String },
    #[error("modulo wasm '{handler}' nao exporta memoria linear 'memory'")]
    MissingMemory { handler: String },
    #[error("modulo wasm '{handler}' possui assinatura invalida para '{export}': {details}")]
    InvalidExportSignature {
        handler: String,
        export: &'static str,
        details: &'static str,
    },
    #[error("falha ao instanciar modulo wasm '{handler}': {message}")]
    Instantiate { handler: String, message: String },
    #[error("execucao wasm '{handler}' falhou em '{export}': {message}")]
    Execution {
        handler: String,
        export: &'static str,
        message: String,
    },
}

#[derive(Clone, Debug, Default)]
pub struct WasmInvocationContext {
    pub anchor: [i32; 3],
    pub anchor_offset: [i32; 3],
    pub rotation_yaw: u32,
    pub instance_seed: u32,
    pub palette: HashMap<String, u16>,
    pub params: HashMap<String, f32>,
    pub local_voxels: HashMap<[i32; 3], u16>,
    pub block_ids: HashMap<String, u16>,
}

#[derive(Clone, Debug, Default)]
pub struct WasmEventOutcome {
    pub world_mutations: Vec<([i32; 3], u16)>,
    pub scheduled_tick_delay_ms: Option<u32>,
}

pub struct WasmModRuntime {
    engine: Arc<Engine>,
    linker: Arc<Linker<WasmHostState>>,
}

#[derive(Clone)]
pub struct WasmStructureHandler {
    handler_name: Arc<str>,
    engine: Arc<Engine>,
    linker: Arc<Linker<WasmHostState>>,
    module: Arc<Module>,
    has_on_generate: bool,
    has_on_event: bool,
    has_on_unload: bool,
}

struct WasmHostState {
    handler_name: Arc<str>,
    context: WasmInvocationContext,
    emitted_voxels: Vec<([i32; 3], u16)>,
    world_mutations: Vec<([i32; 3], u16)>,
    scheduled_tick_delay_ms: Option<u32>,
    limits: StoreLimits,
}

impl WasmModRuntime {
    pub fn new() -> Result<Self, WasmRuntimeError> {
        let mut config = Config::new();
        config.consume_fuel(true);
        let engine = Engine::new(&config)
            .map_err(|error| WasmRuntimeError::EngineInit(error.to_string()))?;
        let mut linker = Linker::<WasmHostState>::new(&engine);
        register_host_functions(&mut linker)
            .map_err(|error| WasmRuntimeError::EngineInit(error.to_string()))?;
        Ok(Self {
            engine: Arc::new(engine),
            linker: Arc::new(linker),
        })
    }

    pub fn compile_handler(
        &self,
        handler_name: &str,
        wasm_bytes: &[u8],
    ) -> Result<WasmStructureHandler, WasmRuntimeError> {
        let _zone = vox_tracy::zone_span("wasm_compile_module");
        let module =
            Module::new(&self.engine, wasm_bytes).map_err(|error| WasmRuntimeError::Compile {
                handler: handler_name.to_owned(),
                message: error.to_string(),
            })?;

        let has_memory = module
            .get_export("memory")
            .is_some_and(|export| matches!(export, ExternType::Memory(_)));
        if !has_memory {
            return Err(WasmRuntimeError::MissingMemory {
                handler: handler_name.to_owned(),
            });
        }

        let has_on_generate = validate_optional_export(
            &module,
            handler_name,
            "mod_on_generate",
            &[
                ValType::I32,
                ValType::I32,
                ValType::I32,
                ValType::I32,
                ValType::I32,
            ],
            "(u32, u32, i32, i32, i32) -> ()",
        )?;
        let has_on_event = validate_optional_export(
            &module,
            handler_name,
            "mod_on_event",
            &[
                ValType::I32,
                ValType::I32,
                ValType::I32,
                ValType::I32,
                ValType::I32,
                ValType::I32,
            ],
            "(u32, i32, i32, i32, u32, u32) -> ()",
        )?;
        let has_on_unload = validate_optional_export(
            &module,
            handler_name,
            "mod_on_unload",
            &[ValType::I32, ValType::I32, ValType::I32],
            "(i32, i32, i32) -> ()",
        )?;

        Ok(WasmStructureHandler {
            handler_name: Arc::from(handler_name),
            engine: Arc::clone(&self.engine),
            linker: Arc::clone(&self.linker),
            module: Arc::new(module),
            has_on_generate,
            has_on_event,
            has_on_unload,
        })
    }
}

impl WasmStructureHandler {
    pub fn handler_name(&self) -> &str {
        &self.handler_name
    }

    pub fn has_on_generate(&self) -> bool {
        self.has_on_generate
    }

    pub fn has_on_event(&self) -> bool {
        self.has_on_event
    }

    pub fn has_on_unload(&self) -> bool {
        self.has_on_unload
    }

    pub fn invoke_generate(
        &self,
        context: WasmInvocationContext,
        fuel: u64,
    ) -> Result<Vec<([i32; 3], u16)>, WasmRuntimeError> {
        let _zone = vox_tracy::zone_span("wasm_on_generate");
        if !self.has_on_generate {
            return Ok(Vec::new());
        }
        let anchor = context.anchor;
        let rotation_yaw = context.rotation_yaw;
        let instance_seed = context.instance_seed;
        let mut store = self.create_store(context, fuel)?;
        let instance = self
            .linker
            .instantiate(&mut store, &self.module)
            .map_err(|error| WasmRuntimeError::Instantiate {
                handler: self.handler_name.to_string(),
                message: error.to_string(),
            })?;
        let function = instance
            .get_typed_func::<(u32, u32, i32, i32, i32), ()>(&mut store, "mod_on_generate")
            .map_err(|error| WasmRuntimeError::Execution {
                handler: self.handler_name.to_string(),
                export: "mod_on_generate",
                message: error.to_string(),
            })?;
        function
            .call(
                &mut store,
                (instance_seed, rotation_yaw, anchor[0], anchor[1], anchor[2]),
            )
            .map_err(|error| WasmRuntimeError::Execution {
                handler: self.handler_name.to_string(),
                export: "mod_on_generate",
                message: error.to_string(),
            })?;
        Ok(store.into_data().emitted_voxels)
    }

    pub fn invoke_event(
        &self,
        context: WasmInvocationContext,
        event_kind: u32,
        world_voxel: [i32; 3],
        old_block_id: u16,
        new_block_id: u16,
        fuel: u64,
    ) -> Result<WasmEventOutcome, WasmRuntimeError> {
        let _zone = vox_tracy::zone_span("wasm_on_event");
        if !self.has_on_event {
            return Ok(WasmEventOutcome::default());
        }
        let mut store = self.create_store(context, fuel)?;
        let instance = self
            .linker
            .instantiate(&mut store, &self.module)
            .map_err(|error| WasmRuntimeError::Instantiate {
                handler: self.handler_name.to_string(),
                message: error.to_string(),
            })?;
        let function = instance
            .get_typed_func::<(u32, i32, i32, i32, u32, u32), ()>(&mut store, "mod_on_event")
            .map_err(|error| WasmRuntimeError::Execution {
                handler: self.handler_name.to_string(),
                export: "mod_on_event",
                message: error.to_string(),
            })?;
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
            .map_err(|error| WasmRuntimeError::Execution {
                handler: self.handler_name.to_string(),
                export: "mod_on_event",
                message: error.to_string(),
            })?;
        let data = store.into_data();
        Ok(WasmEventOutcome {
            world_mutations: data.world_mutations,
            scheduled_tick_delay_ms: data.scheduled_tick_delay_ms,
        })
    }

    pub fn invoke_unload(
        &self,
        context: WasmInvocationContext,
        fuel: u64,
    ) -> Result<(), WasmRuntimeError> {
        let _zone = vox_tracy::zone_span("wasm_on_unload");
        if !self.has_on_unload {
            return Ok(());
        }
        let anchor = context.anchor;
        let mut store = self.create_store(context, fuel)?;
        let instance = self
            .linker
            .instantiate(&mut store, &self.module)
            .map_err(|error| WasmRuntimeError::Instantiate {
                handler: self.handler_name.to_string(),
                message: error.to_string(),
            })?;
        let function = instance
            .get_typed_func::<(i32, i32, i32), ()>(&mut store, "mod_on_unload")
            .map_err(|error| WasmRuntimeError::Execution {
                handler: self.handler_name.to_string(),
                export: "mod_on_unload",
                message: error.to_string(),
            })?;
        function
            .call(&mut store, (anchor[0], anchor[1], anchor[2]))
            .map_err(|error| WasmRuntimeError::Execution {
                handler: self.handler_name.to_string(),
                export: "mod_on_unload",
                message: error.to_string(),
            })?;
        Ok(())
    }

    fn create_store(
        &self,
        context: WasmInvocationContext,
        fuel: u64,
    ) -> Result<Store<WasmHostState>, WasmRuntimeError> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(MAX_WASM_MEMORY_BYTES)
            .instances(1)
            .build();
        let state = WasmHostState {
            handler_name: Arc::clone(&self.handler_name),
            context,
            emitted_voxels: Vec::new(),
            world_mutations: Vec::new(),
            scheduled_tick_delay_ms: None,
            limits,
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|host_state| &mut host_state.limits);
        store
            .set_fuel(fuel)
            .map_err(|error| WasmRuntimeError::Instantiate {
                handler: self.handler_name.to_string(),
                message: error.to_string(),
            })?;
        Ok(store)
    }
}

fn validate_optional_export(
    module: &Module,
    handler_name: &str,
    export_name: &'static str,
    expected_params: &[ValType],
    signature_label: &'static str,
) -> Result<bool, WasmRuntimeError> {
    let Some(export_type) = module.get_export(export_name) else {
        return Ok(false);
    };
    let ExternType::Func(func_type) = export_type else {
        return Err(WasmRuntimeError::InvalidExportSignature {
            handler: handler_name.to_owned(),
            export: export_name,
            details: signature_label,
        });
    };
    let params: Vec<ValType> = func_type.params().collect();
    let params_match = params.len() == expected_params.len()
        && params
            .iter()
            .zip(expected_params.iter())
            .all(|(actual, expected)| matches!((actual, expected), (ValType::I32, ValType::I32)));
    if !params_match || func_type.results().len() != 0 {
        return Err(WasmRuntimeError::InvalidExportSignature {
            handler: handler_name.to_owned(),
            export: export_name,
            details: signature_label,
        });
    }
    Ok(true)
}

fn register_host_functions(linker: &mut Linker<WasmHostState>) -> Result<(), wasmtime::Error> {
    linker.func_wrap(
        "env",
        "host_palette_block",
        |mut caller: Caller<'_, WasmHostState>, key_ptr: i32, key_len: i32| -> u32 {
            let Some(key) = read_guest_utf8(&mut caller, key_ptr, key_len, MAX_WASM_KEY_BYTES)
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
        |mut caller: Caller<'_, WasmHostState>, name_ptr: i32, name_len: i32| -> u32 {
            let Some(name) = read_guest_utf8(&mut caller, name_ptr, name_len, MAX_WASM_KEY_BYTES)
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
        |caller: Caller<'_, WasmHostState>, world_x: i32, world_y: i32, world_z: i32| -> u32 {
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
        |mut caller: Caller<'_, WasmHostState>,
         key_ptr: i32,
         key_len: i32,
         default_value: f32|
         -> f32 {
            let Some(key) = read_guest_utf8(&mut caller, key_ptr, key_len, MAX_WASM_KEY_BYTES)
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
        |mut caller: Caller<'_, WasmHostState>,
         rel_x: i32,
         rel_y: i32,
         rel_z: i32,
         block_id: u32| {
            if block_id == 0 || block_id > (u16::MAX as u32) {
                return;
            }
            let host = caller.data_mut();
            if host.emitted_voxels.len() >= MAX_WASM_EMITTED_VOXELS {
                return;
            }
            let world_voxel = transform_relative_voxel(&host.context, [rel_x, rel_y, rel_z]);
            host.emitted_voxels.push((world_voxel, block_id as u16));
        },
    )?;

    linker.func_wrap(
        "env",
        "host_emit_voxels_batch",
        |mut caller: Caller<'_, WasmHostState>, pointer: i32, count: i32| {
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
            let requested = (count as usize).min(MAX_WASM_EMITTED_VOXELS);
            let Some(byte_len) = requested.checked_mul(size_of::<EmittedVoxel>()) else {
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
            for chunk in data[start..end]
                .as_chunks::<{ size_of::<EmittedVoxel>() }>()
                .0
            {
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
                if host.emitted_voxels.len() >= MAX_WASM_EMITTED_VOXELS {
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
        |mut caller: Caller<'_, WasmHostState>,
         world_x: i32,
         world_y: i32,
         world_z: i32,
         block_id: u32| {
            if block_id > (u16::MAX as u32) {
                return;
            }
            let host = caller.data_mut();
            if host.world_mutations.len() >= MAX_WASM_EVENT_MUTATIONS {
                return;
            }
            host.world_mutations
                .push(([world_x, world_y, world_z], block_id as u16));
        },
    )?;

    linker.func_wrap(
        "env",
        "host_schedule_tick",
        |mut caller: Caller<'_, WasmHostState>, delay_ms: u32| {
            caller.data_mut().scheduled_tick_delay_ms = Some(delay_ms);
        },
    )?;

    linker.func_wrap(
        "env",
        "host_log",
        |mut caller: Caller<'_, WasmHostState>, level: u32, msg_ptr: i32, msg_len: i32| {
            let Some(message) = read_guest_utf8(&mut caller, msg_ptr, msg_len, MAX_WASM_LOG_BYTES)
            else {
                return;
            };
            let handler_name = caller.data().handler_name.as_ref();
            match level {
                1 => warn!("[wasm:{}] {}", handler_name, message),
                2 => error!("[wasm:{}] {}", handler_name, message),
                _ => info!("[wasm:{}] {}", handler_name, message),
            }
        },
    )?;

    Ok(())
}

fn read_guest_utf8(
    caller: &mut Caller<'_, WasmHostState>,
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

fn transform_relative_voxel(context: &WasmInvocationContext, relative_voxel: [i32; 3]) -> [i32; 3] {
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

    #[test]
    fn wasm_generate_batch_reads_palette_param_and_rotates() {
        let wat_source = r#"
            (module
              (import "env" "host_palette_block" (func $palette (param i32 i32) (result i32)))
              (import "env" "host_param" (func $param (param i32 i32 f32) (result f32)))
              (import "env" "host_emit_voxels_batch" (func $emit_batch (param i32 i32)))
              (memory (export "memory") 1)
              (data (i32.const 0) "main")
              (data (i32.const 16) "height")
              (func (export "mod_on_generate") (param i32 i32 i32 i32 i32)
                (local $block i32)
                (local $h i32)
                (local.set $block (call $palette (i32.const 0) (i32.const 4)))
                (local.set $h (i32.trunc_f32_s (call $param (i32.const 16) (i32.const 6) (f32.const 2.0))))
                (i32.store (i32.const 64) (i32.const 1))
                (i32.store (i32.const 68) (i32.const 0))
                (i32.store (i32.const 72) (i32.const 0))
                (i32.store16 (i32.const 76) (local.get $block))
                (i32.store (i32.const 80) (i32.const 0))
                (i32.store (i32.const 84) (local.get $h))
                (i32.store (i32.const 88) (i32.const 2))
                (i32.store16 (i32.const 92) (local.get $block))
                (call $emit_batch (i32.const 64) (i32.const 2))
              )
            )
        "#;
        let wasm_bytes = wat::parse_str(wat_source).expect("wat valido");
        let runtime = WasmModRuntime::new().expect("runtime wasmtime");
        let handler = runtime
            .compile_handler("test_mod:pillar", &wasm_bytes)
            .expect("compilacao wasm");
        assert!(handler.has_on_generate());
        assert!(!handler.has_on_event());

        let mut context = WasmInvocationContext {
            anchor: [10, 20, 30],
            anchor_offset: [0, 1, 0],
            rotation_yaw: 1,
            instance_seed: 42,
            palette: HashMap::new(),
            params: HashMap::new(),
            ..Default::default()
        };
        context.palette.insert("main".to_owned(), 7);
        context.params.insert("height".to_owned(), 5.0);

        let emitted = handler
            .invoke_generate(context, DEFAULT_WASM_GENERATE_FUEL)
            .expect("execucao mod_on_generate");
        assert_eq!(emitted.len(), 2);
        assert_eq!(emitted[0], ([10, 21, 31], 7));
        assert_eq!(emitted[1], ([8, 26, 30], 7));
    }

    #[test]
    fn wasm_event_queues_world_mutation_and_tick() {
        let wat_source = r#"
            (module
              (import "env" "host_set_world_voxel" (func $set_voxel (param i32 i32 i32 i32)))
              (import "env" "host_schedule_tick" (func $schedule_tick (param i32)))
              (memory (export "memory") 1)
              (func (export "mod_on_event") (param $kind i32) (param $x i32) (param $y i32) (param $z i32) (param $old i32) (param $new i32)
                (call $set_voxel (local.get $x) (i32.add (local.get $y) (i32.const 1)) (local.get $z) (i32.const 0))
                (call $schedule_tick (i32.const 250))
              )
            )
        "#;
        let wasm_bytes = wat::parse_str(wat_source).expect("wat valido");
        let runtime = WasmModRuntime::new().expect("runtime wasmtime");
        let handler = runtime
            .compile_handler("test_mod:reactive", &wasm_bytes)
            .expect("compilacao wasm");
        assert!(handler.has_on_event());

        let outcome = handler
            .invoke_event(
                WasmInvocationContext::default(),
                WASM_EVENT_KIND_VOXEL_BROKEN,
                [4, 8, 12],
                5,
                0,
                DEFAULT_WASM_EVENT_FUEL,
            )
            .expect("execucao mod_on_event");
        assert_eq!(outcome.world_mutations, vec![([4, 9, 12], 0)]);
        assert_eq!(outcome.scheduled_tick_delay_ms, Some(250));
    }

    #[test]
    fn wasm_infinite_loop_stops_on_fuel_exhaustion() {
        let wat_source = r#"
            (module
              (memory (export "memory") 1)
              (func (export "mod_on_generate") (param i32 i32 i32 i32 i32)
                (loop $forever
                  (br $forever)
                )
              )
            )
        "#;
        let wasm_bytes = wat::parse_str(wat_source).expect("wat valido");
        let runtime = WasmModRuntime::new().expect("runtime wasmtime");
        let handler = runtime
            .compile_handler("test_mod:infinite", &wasm_bytes)
            .expect("compilacao wasm");

        let result = handler.invoke_generate(WasmInvocationContext::default(), 10_000);
        assert!(matches!(result, Err(WasmRuntimeError::Execution { .. })));
    }

    #[test]
    fn wasm_missing_memory_export_is_rejected() {
        let wat_source = r#"
            (module
              (func (export "mod_on_generate") (param i32 i32 i32 i32 i32))
            )
        "#;
        let wasm_bytes = wat::parse_str(wat_source).expect("wat valido");
        let runtime = WasmModRuntime::new().expect("runtime wasmtime");
        let result = runtime.compile_handler("test_mod:no_mem", &wasm_bytes);
        assert!(matches!(
            result,
            Err(WasmRuntimeError::MissingMemory { .. })
        ));
    }
}
