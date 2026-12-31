use std::alloc::{Layout, alloc, dealloc};
use std::collections::{HashMap, HashSet};
use std::mem::{align_of, size_of};
use std::ptr::NonNull;
use std::sync::Arc;

use bevy_ecs::component::{ComponentCloneBehavior, ComponentDescriptor, ComponentId, StorageType};
use bevy_ecs::prelude::{
    Commands, Entity, IntoScheduleConfigs, Local, Res, ResMut, Resource, Schedule, With, World,
};
use bevy_ecs::ptr::OwningPtr;
use bevy_ecs::system::{
    IntoSystem, ParamBuilder, QueryParamBuilder, SystemParamBuilder, SystemState,
};
use bevy_ecs::world::FilteredEntityMut;
use glam::Vec3;
use parking_lot::{Mutex, RwLock};
use thiserror::Error;
use tracing::{error, info, warn};
use vox_mod_abi::{
    ABI_VERSION, BatchColumnDesc, BatchHeader, CMD_ALIGNMENT, CMD_OP_DESPAWN, CMD_OP_EMIT_MESSAGE,
    CMD_OP_INSERT, CMD_OP_QUEUE_VOXEL_EDIT, CMD_OP_REMOVE, CMD_OP_SPAWN,
    CMD_OP_SPAWN_MOB, COLUMN_ACCESS_READ,
    COLUMN_ACCESS_WITH, COLUMN_ACCESS_WITHOUT, COLUMN_ACCESS_WRITE, COMPONENT_DYNAMIC_VOXEL_LIGHT,
    COMPONENT_LAST_SIMULATED_TICK, COMPONENT_PLAYER_TAG, COMPONENT_TRANSFORM, COMPONENT_VELOCITY,
    COMPONENT_VOXEL_BLOCK_ID, COMPONENT_VOXEL_POSITION, CommandHeader, ENTITY_TARGET_TEMP,
    EVENT_MATCH_ANY, EVENT_MATCH_BLOCK_TAG_AT_U32, EVENT_MATCH_ENTITY_HAS_COMPONENT_AT_U64,
    EVENT_MATCH_FIELD_U32, EVENT_MATCH_FIELD_U64, EVENT_MATCH_MOB_TAG_AT_U32,
    EVENT_MATCH_STRUCTURE_TAG_AT_U32, EVENT_ROUTE_FLAG_REACTIVE_ONLY, EntityId,
    EventRecordHeader, EventRouteRule, FrameHeader, INVALID_BLOCK_ID, INVALID_ENTITY_BITS,
    INVALID_STRUCTURE_ID, INVALID_SURFACE_Y, MAX_EVENT_ROUTE_RULES, MAX_QUERY_COLUMNS,
    MESSAGE_BLOCK_BROKEN, MESSAGE_BLOCK_PLACED, MESSAGE_CHUNK_LOADED, MESSAGE_CHUNK_UNLOADED,
    MESSAGE_NEIGHBOR_CHANGED, MESSAGE_RANDOM_CHUNK_TICK, MESSAGE_RANDOM_MOB_TICK,
    MESSAGE_RANDOM_STRUCTURE_TICK, MESSAGE_RANDOM_SURFACE_TICK, MESSAGE_RANDOM_VOXEL_TICK,
    MESSAGE_STRUCTURE_SPAWNED, MESSAGE_STRUCTURE_UNLOADED, MESSAGE_STRUCTURE_VOXEL_BROKEN,
    MESSAGE_STRUCTURE_VOXEL_REPLACED, SCRATCH_ALIGNMENT, STAGE_FIXED_CUSTOM_INTERVAL,
    STAGE_FIXED_EVERY_TICK, STAGE_FIXED_FAST, STAGE_FIXED_MEDIUM, STAGE_FIXED_SLOW,
    STAGE_FIXED_VERY_SLOW, STAGE_POST_FIXED, VoxelCoordBatchEntry,
};
use wasmtime::{
    Caller, Config, Engine, ExternType, Linker, Memory, Store, StoreLimits, StoreLimitsBuilder,
    TypedFunc,
};

use crate::ecs::{PendingWorldCommands, PlayerTag, Transform, Velocity};
use crate::audio_events::{
    AudioCatalogHandle, AudioRequest, AudioTrigger, queue_module_sound,
};
use crate::particle_emitters::{ParticleEffectLookup, ParticleSpawnRequest};
use vox_vpack::particles::PARTICLE_SPEED_LIMIT;
use crate::stateful_voxel::{
    DynamicVoxelLight, LastSimulatedTick, StructureEntityIndex, StructureInstance, VoxelBlockId,
    VoxelEntityIndex, VoxelPosition,
};
use crate::tick_schedule::{FixedTickSet, on_tick_interval};
use crate::voxel_mirror::MirrorManager;

pub const DEFAULT_ECS_WASM_FUEL_PER_TICK: u64 = 1_000_000;
pub const DEFAULT_ECS_WASM_MEMORY_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_COMPONENT_SIZE_BYTES: usize = 4_096;
pub const MAX_COMMANDS_PER_TICK: usize = 4_096;
const MAX_MOB_SPAWNS_PER_RUN: usize = 16;
pub const MAX_VOXEL_MUTATIONS_PER_TICK: usize = 1_024;
pub const MAX_BATCH_VOXEL_READS: usize = 1_024;
pub const DEFAULT_BATCH_CAPACITY: usize = 256;
pub const MAX_GUARD_FUEL_PER_CALL: u64 = 50_000;
const DENSE_ROUTE_LIMIT: usize = 65_536;
const MAX_WASM_KEY_BYTES: usize = 256;
const MAX_WASM_LOG_BYTES: usize = 512;

#[derive(Debug, Error)]
pub enum WasmEcsError {
    #[error("falha ao inicializar wasmtime para ECS: {0}")]
    EngineInit(String),
    #[error("falha ao compilar modulo ECS '{module}': {message}")]
    Compile { module: String, message: String },
    #[error("modulo ECS '{module}' nao exporta memoria linear 'memory'")]
    MissingMemory { module: String },
    #[error("modulo ECS '{module}' exporta '{export}' invalido ou ausente: {details}")]
    InvalidExport {
        module: String,
        export: &'static str,
        details: String,
    },
    #[error("versao de ABI incompativel em '{module}': encontrado {found}, esperado {expected}")]
    AbiMismatch {
        module: String,
        found: u32,
        expected: u32,
    },
    #[error("falha ao instanciar modulo ECS '{module}': {message}")]
    Instantiate { module: String, message: String },
    #[error("falha durante mod_init de '{module}': {message}")]
    InitFailed { module: String, message: String },
}

#[derive(Clone, Debug)]
pub struct WasmEcsConfig {
    pub fuel_per_tick: u64,
    pub max_memory_bytes: usize,
    pub batch_capacity: usize,
}

impl Default for WasmEcsConfig {
    fn default() -> Self {
        Self {
            fuel_per_tick: DEFAULT_ECS_WASM_FUEL_PER_TICK,
            max_memory_bytes: DEFAULT_ECS_WASM_MEMORY_BYTES,
            batch_capacity: DEFAULT_BATCH_CAPACITY,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RegisteredComponent {
    pub name: String,
    pub component_id: ComponentId,
    pub layout: Layout,
    pub is_native: bool,
    pub is_zst: bool,
}

#[derive(Resource, Default, Debug)]
pub struct ComponentReflectionCatalog {
    by_name: HashMap<String, vox_vpack::wasm_reflect::ReflectedComponentSchema>,
}

impl ComponentReflectionCatalog {
    pub fn with_native_schemas() -> Self {
        use vox_vpack::wasm_reflect::{
            ReflectFieldKind, ReflectedComponentSchema, ReflectedFieldSchema,
        };

        let mut catalog = Self::default();
        catalog.register_schema(ReflectedComponentSchema {
            name: COMPONENT_TRANSFORM.to_owned(),
            size: size_of::<Transform>() as u32,
            align: align_of::<Transform>() as u32,
            fields: vec![
                ReflectedFieldSchema {
                    name: "position".to_owned(),
                    kind: ReflectFieldKind::Vec3F32,
                    offset: core::mem::offset_of!(Transform, position) as u16,
                    size: 12,
                },
                ReflectedFieldSchema {
                    name: "rotation".to_owned(),
                    kind: ReflectFieldKind::Vec3F32,
                    offset: core::mem::offset_of!(Transform, rotation) as u16,
                    size: 12,
                },
            ],
        });
        catalog.register_schema(ReflectedComponentSchema {
            name: COMPONENT_VELOCITY.to_owned(),
            size: size_of::<Velocity>() as u32,
            align: align_of::<Velocity>() as u32,
            fields: vec![ReflectedFieldSchema {
                name: "linear".to_owned(),
                kind: ReflectFieldKind::Vec3F32,
                offset: 0,
                size: 12,
            }],
        });
        catalog.register_schema(ReflectedComponentSchema {
            name: COMPONENT_VOXEL_POSITION.to_owned(),
            size: size_of::<VoxelPosition>() as u32,
            align: align_of::<VoxelPosition>() as u32,
            fields: vec![ReflectedFieldSchema {
                name: "coord".to_owned(),
                kind: ReflectFieldKind::Vec3I32,
                offset: 0,
                size: 12,
            }],
        });
        catalog.register_schema(ReflectedComponentSchema {
            name: COMPONENT_VOXEL_BLOCK_ID.to_owned(),
            size: size_of::<VoxelBlockId>() as u32,
            align: align_of::<VoxelBlockId>() as u32,
            fields: vec![ReflectedFieldSchema {
                name: "block_id".to_owned(),
                kind: ReflectFieldKind::U32,
                offset: 0,
                size: 4,
            }],
        });
        catalog.register_schema(ReflectedComponentSchema {
            name: vox_mod_abi::COMPONENT_MOB_VITALS.to_owned(),
            size: size_of::<crate::mob::MobVitals>() as u32,
            align: align_of::<crate::mob::MobVitals>() as u32,
            fields: vec![
                ReflectedFieldSchema {
                    name: "health".to_owned(),
                    kind: ReflectFieldKind::F32,
                    offset: core::mem::offset_of!(crate::mob::MobVitals, health) as u16,
                    size: 4,
                },
                ReflectedFieldSchema {
                    name: "hunger".to_owned(),
                    kind: ReflectFieldKind::F32,
                    offset: core::mem::offset_of!(crate::mob::MobVitals, hunger) as u16,
                    size: 4,
                },
            ],
        });
        catalog
    }

    pub fn register_schema(&mut self, schema: vox_vpack::wasm_reflect::ReflectedComponentSchema) {
        self.by_name.insert(schema.name.clone(), schema);
    }

    pub fn register_from_wasm(&mut self, wasm_bytes: &[u8]) {
        for schema in vox_vpack::wasm_reflect::parse_wasm_reflection(wasm_bytes) {
            self.register_schema(schema);
        }
    }

    pub fn get(&self, name: &str) -> Option<&vox_vpack::wasm_reflect::ReflectedComponentSchema> {
        self.by_name.get(name)
    }
}

pub fn read_reflected_component_field(
    world: &World,
    entity: Entity,
    component_name: &str,
    field_path: &str,
) -> Option<vox_ui::UiValue> {
    use vox_vpack::wasm_reflect::ReflectFieldKind;

    let registry = world.get_resource::<ComponentRegistry>()?;
    let registered = registry.by_name(component_name)?;
    let catalog = world.get_resource::<ComponentReflectionCatalog>()?;
    let schema = catalog.get(component_name)?;

    let (field_name, sub_component) = match field_path.split_once('.') {
        Some((head, tail)) => (head, Some(tail)),
        None => (field_path, None),
    };
    let field = schema.fields.iter().find(|item| item.name == field_name)?;
    let ptr = world.get_by_id(entity, registered.component_id)?;
    let base = field.offset as usize;
    let size = field.size as usize;
    if base.saturating_add(size) > schema.size as usize {
        return None;
    }
    let raw = unsafe { core::slice::from_raw_parts(ptr.as_ptr(), schema.size as usize) };
    let slice = &raw[base..base + size];

    match field.kind {
        ReflectFieldKind::U8 => slice
            .first()
            .map(|&value| vox_ui::UiValue::Int(i64::from(value))),
        ReflectFieldKind::I8 => slice
            .first()
            .map(|&value| vox_ui::UiValue::Int(i64::from(value as i8))),
        ReflectFieldKind::U16 => slice
            .get(0..2)
            .map(|b| vox_ui::UiValue::Int(i64::from(u16::from_le_bytes([b[0], b[1]])))),
        ReflectFieldKind::I16 => slice
            .get(0..2)
            .map(|b| vox_ui::UiValue::Int(i64::from(i16::from_le_bytes([b[0], b[1]])))),
        ReflectFieldKind::U32 => slice.get(0..4).map(|b| {
            vox_ui::UiValue::Int(i64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])))
        }),
        ReflectFieldKind::I32 => slice.get(0..4).map(|b| {
            vox_ui::UiValue::Int(i64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]])))
        }),
        ReflectFieldKind::U64 => read_u64_le(slice, 0)
            .map(|value| vox_ui::UiValue::Int(value as i64)),
        ReflectFieldKind::I64 => read_i64_le(slice, 0)
            .map(|value| vox_ui::UiValue::Int(value)),
        ReflectFieldKind::F32 => read_f32_le(slice, 0)
            .map(|value| vox_ui::UiValue::Float(f64::from(value))),
        ReflectFieldKind::F64 => read_f64_le(slice, 0)
            .map(|value| vox_ui::UiValue::Float(value)),
        ReflectFieldKind::Bool => slice
            .first()
            .map(|&value| vox_ui::UiValue::Bool(value != 0)),
        ReflectFieldKind::Vec2F32 => {
            let x = read_f32_le(slice, 0)?;
            let y = read_f32_le(slice, 4)?;
            match sub_component {
                Some("x") => Some(vox_ui::UiValue::Float(f64::from(x))),
                Some("y") => Some(vox_ui::UiValue::Float(f64::from(y))),
                _ => Some(vox_ui::UiValue::Text(format!("{x:.2}, {y:.2}"))),
            }
        }
        ReflectFieldKind::Vec3F32 => {
            let x = read_f32_le(slice, 0)?;
            let y = read_f32_le(slice, 4)?;
            let z = read_f32_le(slice, 8)?;
            match sub_component {
                Some("x") => Some(vox_ui::UiValue::Float(f64::from(x))),
                Some("y") => Some(vox_ui::UiValue::Float(f64::from(y))),
                Some("z") => Some(vox_ui::UiValue::Float(f64::from(z))),
                _ => Some(vox_ui::UiValue::Text(format!("{x:.2}, {y:.2}, {z:.2}"))),
            }
        }
        ReflectFieldKind::Vec4F32 => {
            let x = read_f32_le(slice, 0)?;
            let y = read_f32_le(slice, 4)?;
            let z = read_f32_le(slice, 8)?;
            let w = read_f32_le(slice, 12)?;
            match sub_component {
                Some("x") => Some(vox_ui::UiValue::Float(f64::from(x))),
                Some("y") => Some(vox_ui::UiValue::Float(f64::from(y))),
                Some("z") => Some(vox_ui::UiValue::Float(f64::from(z))),
                Some("w") => Some(vox_ui::UiValue::Float(f64::from(w))),
                _ => Some(vox_ui::UiValue::Text(format!(
                    "{x:.2}, {y:.2}, {z:.2}, {w:.2}"
                ))),
            }
        }
        ReflectFieldKind::Vec3I32 => {
            let x = read_i32_le(slice, 0)?;
            let y = read_i32_le(slice, 4)?;
            let z = read_i32_le(slice, 8)?;
            match sub_component {
                Some("x") => Some(vox_ui::UiValue::Int(i64::from(x))),
                Some("y") => Some(vox_ui::UiValue::Int(i64::from(y))),
                Some("z") => Some(vox_ui::UiValue::Int(i64::from(z))),
                _ => Some(vox_ui::UiValue::Text(format!("{x}, {y}, {z}"))),
            }
        }
    }
}

#[derive(Resource, Default, Debug)]
pub struct ComponentRegistry {
    by_name: HashMap<String, RegisteredComponent>,
    by_id: HashMap<ComponentId, RegisteredComponent>,
}

impl ComponentRegistry {
    pub fn with_native_components(world: &mut World) -> Self {
        let mut registry = Self::default();
        registry.register_native::<Transform>(world, COMPONENT_TRANSFORM, false);
        registry.register_native::<Velocity>(world, COMPONENT_VELOCITY, false);
        registry.register_native::<VoxelPosition>(world, COMPONENT_VOXEL_POSITION, false);
        registry.register_native::<VoxelBlockId>(world, COMPONENT_VOXEL_BLOCK_ID, false);
        registry.register_native::<LastSimulatedTick>(world, COMPONENT_LAST_SIMULATED_TICK, false);
        registry.register_native::<DynamicVoxelLight>(world, COMPONENT_DYNAMIC_VOXEL_LIGHT, false);
        registry.register_native::<PlayerTag>(world, COMPONENT_PLAYER_TAG, true);
        registry.register_native::<crate::mob::MobSpeciesId>(
            world,
            vox_mod_abi::COMPONENT_MOB_SPECIES_ID,
            false,
        );
        registry.register_native::<crate::mob::MobVitals>(
            world,
            vox_mod_abi::COMPONENT_MOB_VITALS,
            false,
        );
        registry.register_native::<crate::mob::MobBrainState>(
            world,
            vox_mod_abi::COMPONENT_MOB_BRAIN_STATE,
            false,
        );
        registry.register_native::<crate::mob::MobAnimationIntent>(
            world,
            vox_mod_abi::COMPONENT_MOB_ANIMATION_INTENT,
            false,
        );
        registry.register_native::<crate::mob::MobLocomotion>(
            world,
            vox_mod_abi::COMPONENT_MOB_LOCOMOTION,
            false,
        );
        registry.register_native::<crate::mob::MobMovementConfig>(
            world,
            vox_mod_abi::COMPONENT_MOB_MOVEMENT_CONFIG,
            false,
        );
        registry.register_native::<crate::mob::MobHerbivoreAi>(
            world,
            vox_mod_abi::COMPONENT_MOB_HERBIVORE_AI,
            false,
        );
        registry.register_native::<crate::mob::MobPerception>(
            world,
            vox_mod_abi::COMPONENT_MOB_PERCEPTION,
            false,
        );
        registry.register_native::<crate::mob::MobDiet>(
            world,
            vox_mod_abi::COMPONENT_MOB_DIET,
            false,
        );
        registry.register_native::<crate::mob::MobFear>(
            world,
            vox_mod_abi::COMPONENT_MOB_FEAR,
            false,
        );
        registry.register_native::<crate::mob::MobGroundLocomotion>(
            world,
            vox_mod_abi::COMPONENT_MOB_GROUND_LOCOMOTION,
            false,
        );
        registry.register_native::<crate::mob::MobAerialLocomotion>(
            world,
            vox_mod_abi::COMPONENT_MOB_AERIAL_LOCOMOTION,
            false,
        );
        registry.register_native::<crate::mob::MobBrainOverride>(
            world,
            vox_mod_abi::COMPONENT_MOB_BRAIN_OVERRIDE,
            false,
        );
        registry.register_native::<crate::mob_components::MobLifecycle>(
            world,
            vox_mod_abi::COMPONENT_MOB_LIFECYCLE,
            false,
        );
        registry.register_native::<crate::mob_components::MobPredation>(
            world,
            vox_mod_abi::COMPONENT_MOB_PREDATION,
            false,
        );
        registry.register_native::<crate::mob_components::MobHerd>(
            world,
            vox_mod_abi::COMPONENT_MOB_HERD,
            false,
        );
        registry.register_native::<crate::mob_components::MobNeeds>(
            world,
            vox_mod_abi::COMPONENT_MOB_NEEDS,
            false,
        );
        registry.register_native::<crate::mob_components::MobHome>(
            world,
            vox_mod_abi::COMPONENT_MOB_HOME,
            false,
        );
        registry.register_native::<crate::mob_components::MobAquaticLocomotion>(
            world,
            vox_mod_abi::COMPONENT_MOB_AQUATIC_LOCOMOTION,
            false,
        );
        registry.register_native::<crate::voxel_explosion::ExplosiveFuse>(
            world,
            vox_mod_abi::COMPONENT_EXPLOSIVE_FUSE,
            false,
        );
        registry.register_native::<crate::block_behaviors::FuelBurner>(
            world,
            vox_mod_abi::COMPONENT_FUEL_BURNER,
            false,
        );
        registry.register_native::<crate::block_behaviors::LightAnimator>(
            world,
            vox_mod_abi::COMPONENT_LIGHT_ANIMATOR,
            false,
        );
        registry.register_native::<crate::audio_zones::AudioTriggerVolume>(
            world,
            vox_mod_abi::COMPONENT_AUDIO_TRIGGER_BOX,
            false,
        );
        registry.register_native::<crate::wind::WindSource>(
            world,
            vox_mod_abi::COMPONENT_WIND_SOURCE,
            false,
        );
        registry.register_native::<crate::wind::WindResistance>(
            world,
            vox_mod_abi::COMPONENT_WIND_RESISTANCE,
            false,
        );
        registry.register_native::<StructureInstance>(
            world,
            vox_mod_abi::COMPONENT_STRUCTURE_INSTANCE,
            false,
        );
        registry.register_native::<crate::subvoxel_render::SubvoxelRecipe>(
            world,
            vox_mod_abi::COMPONENT_SUBVOXEL_RECIPE,
            false,
        );
        registry
    }

    pub fn by_name(&self, name: &str) -> Option<&RegisteredComponent> {
        self.by_name.get(name)
    }

    pub fn by_id(&self, component_id: ComponentId) -> Option<&RegisteredComponent> {
        self.by_id.get(&component_id)
    }

    #[cfg(debug_assertions)]
    pub(crate) fn non_native_components(&self) -> impl Iterator<Item = &RegisteredComponent> {
        self.by_id.values().filter(|component| !component.is_native)
    }

    pub fn register_or_resolve(
        &mut self,
        world: &mut World,
        name: &str,
        size: usize,
        align: usize,
    ) -> Result<RegisteredComponent, String> {
        if size > MAX_COMPONENT_SIZE_BYTES {
            return Err(format!(
                "componente '{}' excede tamanho maximo ({} > {})",
                name, size, MAX_COMPONENT_SIZE_BYTES
            ));
        }
        if !align.is_power_of_two() || (size > 0 && size % align != 0) {
            return Err(format!(
                "layout invalido para componente '{}': size={}, align={}",
                name, size, align
            ));
        }
        let layout = Layout::from_size_align(size, align)
            .map_err(|error| format!("layout invalido para '{}': {}", name, error))?;

        if let Some(existing) = self.by_name.get(name) {
            if existing.layout != layout {
                return Err(format!(
                    "conflito de layout para '{}': existente {:?}, solicitado {:?}",
                    name, existing.layout, layout
                ));
            }
            return Ok(existing.clone());
        }

        let descriptor = unsafe {
            ComponentDescriptor::new_with_layout(
                name.to_owned(),
                StorageType::Table,
                layout,
                None,
                true,
                false,
                ComponentCloneBehavior::Default,
                None,
            )
        };
        let component_id = world.register_component_with_descriptor(descriptor);
        let entry = RegisteredComponent {
            name: name.to_owned(),
            component_id,
            layout,
            is_native: false,
            is_zst: size == 0,
        };
        self.by_name.insert(name.to_owned(), entry.clone());
        self.by_id.insert(component_id, entry.clone());
        Ok(entry)
    }

    fn register_native<T: bevy_ecs::prelude::Component>(
        &mut self,
        world: &mut World,
        name: &str,
        is_zst: bool,
    ) {
        let component_id = world.register_component::<T>();
        let layout = Layout::new::<T>();
        let entry = RegisteredComponent {
            name: name.to_owned(),
            component_id,
            layout,
            is_native: true,
            is_zst,
        };
        self.by_name.insert(name.to_owned(), entry.clone());
        self.by_id.insert(component_id, entry);
    }
}

pub fn apply_prefab_components(
    world: &mut World,
    entity: Entity,
    prefabs: &[vox_vpack::VpackEntityPrefab],
) {
    if prefabs.is_empty() {
        return;
    }
    let resolved: Vec<(ComponentId, Layout, Vec<u8>)> = world
        .get_resource::<ComponentRegistry>()
        .map(|registry| {
            prefabs
                .iter()
                .filter_map(|prefab| {
                    let registered = registry.by_name(&prefab.component_name)?;
                    if registered.is_zst {
                        Some((registered.component_id, registered.layout, Vec::new()))
                    } else if prefab.raw_bytes.len() == registered.layout.size() {
                        Some((
                            registered.component_id,
                            registered.layout,
                            prefab.raw_bytes.clone(),
                        ))
                    } else {
                        warn!(
                            "prefab '{}': tamanho divergente (recebido {}, esperado {})",
                            prefab.component_name,
                            prefab.raw_bytes.len(),
                            registered.layout.size()
                        );
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    if let Ok(mut entity_mut) = world.get_entity_mut(entity) {
        for (component_id, layout, bytes) in resolved {
            let aligned = AlignedRawBytes::new(layout, &bytes);
            unsafe {
                entity_mut.insert_by_id(component_id, aligned.into_owning_ptr());
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct RegisteredMessage {
    pub handle: u32,
    pub name: String,
    pub size: usize,
    pub align: usize,
}

#[derive(Clone, Debug, Default)]
struct EventFrameBuffer {
    handles: Vec<u32>,
    offsets: Vec<u32>,
    lengths: Vec<u32>,
    bytes: Vec<u8>,
}

impl EventFrameBuffer {
    fn clear(&mut self) {
        self.handles.clear();
        self.offsets.clear();
        self.lengths.clear();
        self.bytes.clear();
    }

    fn push(&mut self, handle: u32, payload: &[u8]) {
        let offset = self.bytes.len() as u32;
        self.bytes.extend_from_slice(payload);
        self.handles.push(handle);
        self.offsets.push(offset);
        self.lengths.push(payload.len() as u32);
    }

    fn len(&self) -> usize {
        self.handles.len()
    }

    fn is_empty(&self) -> bool {
        self.handles.is_empty()
    }

    fn record(&self, index: usize) -> Option<(u32, &[u8])> {
        let handle = *self.handles.get(index)?;
        let start = *self.offsets.get(index)? as usize;
        let length = *self.lengths.get(index)? as usize;
        Some((handle, self.bytes.get(start..start + length)?))
    }
}

#[derive(Resource, Debug)]
pub struct DynamicMessageBus {
    by_name: HashMap<String, RegisteredMessage>,
    by_handle: Vec<RegisteredMessage>,
    current_frame_records: EventFrameBuffer,
    next_frame_records: EventFrameBuffer,
    generation: u64,
}

impl Default for DynamicMessageBus {
    fn default() -> Self {
        let mut bus = Self {
            by_name: HashMap::new(),
            by_handle: Vec::new(),
            current_frame_records: EventFrameBuffer::default(),
            next_frame_records: EventFrameBuffer::default(),
            generation: 1,
        };
        bus.register_builtin(MESSAGE_BLOCK_PLACED, 24, 4);
        bus.register_builtin(MESSAGE_BLOCK_BROKEN, 24, 4);
        bus.register_builtin(
            vox_mod_abi::MESSAGE_VOXEL_EDIT_REFUSED,
            size_of::<vox_mod_abi::VoxelEditRefusedMessage>(),
            4,
        );
        bus.register_builtin(MESSAGE_NEIGHBOR_CHANGED, 32, 4);
        bus.register_builtin(MESSAGE_CHUNK_LOADED, 16, 4);
        bus.register_builtin(MESSAGE_CHUNK_UNLOADED, 16, 4);
        bus.register_builtin(MESSAGE_STRUCTURE_SPAWNED, 32, 4);
        bus.register_builtin(MESSAGE_STRUCTURE_UNLOADED, 32, 4);
        bus.register_builtin(MESSAGE_STRUCTURE_VOXEL_BROKEN, 48, 4);
        bus.register_builtin(MESSAGE_STRUCTURE_VOXEL_REPLACED, 48, 4);
        bus.register_builtin(MESSAGE_RANDOM_VOXEL_TICK, 40, 8);
        bus.register_builtin(MESSAGE_RANDOM_SURFACE_TICK, 40, 8);
        bus.register_builtin(MESSAGE_RANDOM_MOB_TICK, 48, 8);
        bus.register_builtin(MESSAGE_RANDOM_STRUCTURE_TICK, 56, 8);
        bus.register_builtin(MESSAGE_RANDOM_CHUNK_TICK, 40, 8);
        bus.register_builtin(
            vox_mod_abi::MESSAGE_MOB_SPAWNED,
            size_of::<vox_mod_abi::MobSpawnedMessage>(),
            8,
        );
        bus.register_builtin(
            vox_mod_abi::MESSAGE_MOB_SPAWN_REFUSED,
            size_of::<vox_mod_abi::MobSpawnRefusedMessage>(),
            8,
        );
        bus.register_builtin(
            vox_mod_abi::MESSAGE_MOB_GREW_UP,
            size_of::<vox_mod_abi::MobGrewUpMessage>(),
            8,
        );
        bus.register_builtin(
            vox_mod_abi::MESSAGE_MOB_DIED,
            size_of::<vox_mod_abi::MobDiedMessage>(),
            8,
        );
        bus.register_builtin(
            vox_mod_abi::MESSAGE_MOB_ATTACKED,
            size_of::<vox_mod_abi::MobAttackedMessage>(),
            8,
        );
        bus.register_builtin(
            vox_mod_abi::MESSAGE_MOB_ALERTED,
            size_of::<vox_mod_abi::MobAlertedMessage>(),
            8,
        );
        bus.register_builtin(vox_mod_abi::MESSAGE_DAY_PHASE_CHANGED, 16, 8);
        bus.register_builtin(
            vox_mod_abi::MESSAGE_UI_ACTION,
            size_of::<vox_mod_abi::UiActionMessage>(),
            align_of::<vox_mod_abi::UiActionMessage>(),
        );
        bus.register_builtin(vox_mod_abi::MESSAGE_WIND_CHANGED, 16, 4);
        for name in [
            vox_mod_abi::MESSAGE_AUDIO_ZONE_ENTERED,
            vox_mod_abi::MESSAGE_AUDIO_ZONE_EXITED,
        ] {
            bus.register_builtin(
                name,
                size_of::<vox_mod_abi::AudioZoneMessage>(),
                align_of::<vox_mod_abi::AudioZoneMessage>(),
            );
        }
        bus
    }
}

impl DynamicMessageBus {
    fn register_builtin(&mut self, name: &str, size: usize, align: usize) {
        if let Err(err) = self.register_or_resolve(name, size, align) {
            tracing::warn!("Falha ao registrar mensagem embutida '{}': {}", name, err);
        }
    }

    pub fn register_or_resolve(
        &mut self,
        name: &str,
        size: usize,
        align: usize,
    ) -> Result<u32, String> {
        if let Some(existing) = self.by_name.get(name) {
            if existing.size != size || existing.align != align {
                return Err(format!(
                    "conflito de layout para mensagem '{}': existente ({}, {}), solicitado ({}, {})",
                    name, existing.size, existing.align, size, align
                ));
            }
            return Ok(existing.handle);
        }
        let handle = self.by_handle.len() as u32 + 1;
        let entry = RegisteredMessage {
            handle,
            name: name.to_owned(),
            size,
            align,
        };
        self.by_name.insert(name.to_owned(), entry.clone());
        self.by_handle.push(entry);
        Ok(handle)
    }

    pub fn handle_by_name(&self, name: &str) -> Option<u32> {
        self.by_name.get(name).map(|entry| entry.handle)
    }

    pub fn message_size(&self, handle: u32) -> Option<usize> {
        if handle == 0 {
            return None;
        }
        self.by_handle
            .get((handle - 1) as usize)
            .map(|entry| entry.size)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn current_len(&self) -> usize {
        self.current_frame_records.len()
    }

    pub fn is_current_empty(&self) -> bool {
        self.current_frame_records.is_empty()
    }

    pub fn iter_current_for_handle<'a>(&'a self, wanted_handle: u32) -> Vec<&'a [u8]> {
        let mut out = Vec::new();
        for index in 0..self.current_frame_records.len() {
            if let Some((handle, payload)) = self.current_frame_records.record(index)
                && handle == wanted_handle
            {
                out.push(payload);
            }
        }
        out
    }

    pub fn push_current(&mut self, handle: u32, payload: &[u8]) {
        self.current_frame_records.push(handle, payload);
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn push_next(&mut self, handle: u32, payload: &[u8]) {
        self.next_frame_records.push(handle, payload);
    }

    pub fn rotate_frame(&mut self) {
        self.current_frame_records.clear();
        std::mem::swap(
            &mut self.current_frame_records,
            &mut self.next_frame_records,
        );
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn pack_for_handles(&self, wanted_handles: &[(u32, u32)], out: &mut [u8]) -> usize {
        if wanted_handles.is_empty() || out.is_empty() {
            return 0;
        }
        let mut cursor = 0usize;
        let header_size = size_of::<EventRecordHeader>();
        for record_index in 0..self.current_frame_records.len() {
            let Some((handle, payload)) = self.current_frame_records.record(record_index) else {
                continue;
            };
            let Some(&(local_handle, _)) = wanted_handles
                .iter()
                .find(|&&(_, global_handle)| global_handle == handle)
            else {
                continue;
            };
            cursor = write_event_record(out, cursor, header_size, local_handle, payload);
        }
        cursor
    }

    pub fn pack_selected_records(
        &self,
        record_indices: &[u32],
        wanted_handles: &[(u32, u32)],
        out: &mut [u8],
    ) -> usize {
        if record_indices.is_empty() || wanted_handles.is_empty() || out.is_empty() {
            return 0;
        }
        let mut cursor = 0usize;
        let header_size = size_of::<EventRecordHeader>();
        for &record_index in record_indices {
            let Some((handle, payload)) = self.current_frame_records.record(record_index as usize)
            else {
                continue;
            };
            let Some(&(local_handle, _)) = wanted_handles
                .iter()
                .find(|&&(_, global_handle)| global_handle == handle)
            else {
                continue;
            };
            cursor = write_event_record(out, cursor, header_size, local_handle, payload);
        }
        cursor
    }
}

pub(crate) fn create_ecs_engine() -> Result<Engine, WasmEcsError> {
    let mut engine_config = Config::new();
    engine_config.consume_fuel(true);
    Engine::new(&engine_config).map_err(|error| WasmEcsError::EngineInit(error.to_string()))
}

fn write_event_record(
    out: &mut [u8],
    cursor: usize,
    header_size: usize,
    local_handle: u32,
    payload: &[u8],
) -> usize {
    let aligned_len = align_up(payload.len(), 8);
    let total = header_size + aligned_len;
    if cursor + total > out.len() {
        return cursor;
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
    cursor + total
}

#[derive(Default)]
struct U32FieldRouteIndex {
    field_offset: u16,
    dense: Vec<Vec<u32>>,
    sparse: HashMap<u32, Vec<u32>>,
}

impl U32FieldRouteIndex {
    fn insert(&mut self, value: u32, route_id: u32) {
        if value == INVALID_BLOCK_ID {
            return;
        }
        let target = if (value as usize) < DENSE_ROUTE_LIMIT {
            let index = value as usize;
            if self.dense.len() <= index {
                self.dense.resize_with(index + 1, Vec::new);
            }
            &mut self.dense[index]
        } else {
            self.sparse.entry(value).or_default()
        };
        if !target.contains(&route_id) {
            target.push(route_id);
            target.sort_unstable();
        }
    }

    fn lookup(&self, payload: &[u8]) -> &[u32] {
        let Some(value) = read_u32_le(payload, self.field_offset as usize) else {
            return &[];
        };
        if (value as usize) < self.dense.len() {
            return self.dense[value as usize].as_slice();
        }
        self.sparse.get(&value).map(Vec::as_slice).unwrap_or(&[])
    }
}

#[derive(Default)]
struct U64FieldRouteIndex {
    field_offset: u16,
    by_value: HashMap<u64, Vec<u32>>,
}

impl U64FieldRouteIndex {
    fn insert(&mut self, value: u64, route_id: u32) {
        let target = self.by_value.entry(value).or_default();
        if !target.contains(&route_id) {
            target.push(route_id);
            target.sort_unstable();
        }
    }

    fn lookup(&self, payload: &[u8]) -> &[u32] {
        let Some(value) = read_u64_le(payload, self.field_offset as usize) else {
            return &[];
        };
        self.by_value.get(&value).map(Vec::as_slice).unwrap_or(&[])
    }
}

struct EntityComponentRouteRule {
    field_offset: u16,
    component_id: ComponentId,
    route_id: u32,
}

#[derive(Default)]
struct MessageRouteTable {
    wildcards: Vec<u32>,
    u32_indexes: Vec<U32FieldRouteIndex>,
    u64_indexes: Vec<U64FieldRouteIndex>,
    entity_component_rules: Vec<EntityComponentRouteRule>,
}

impl MessageRouteTable {
    fn u32_index_mut(&mut self, field_offset: u16) -> &mut U32FieldRouteIndex {
        if let Some(pos) = self
            .u32_indexes
            .iter()
            .position(|index| index.field_offset == field_offset)
        {
            return &mut self.u32_indexes[pos];
        }
        let new_index = self.u32_indexes.len();
        self.u32_indexes.push(U32FieldRouteIndex {
            field_offset,
            dense: Vec::new(),
            sparse: HashMap::new(),
        });
        &mut self.u32_indexes[new_index]
    }

    fn u64_index_mut(&mut self, field_offset: u16) -> &mut U64FieldRouteIndex {
        if let Some(pos) = self
            .u64_indexes
            .iter()
            .position(|index| index.field_offset == field_offset)
        {
            return &mut self.u64_indexes[pos];
        }
        let new_index = self.u64_indexes.len();
        self.u64_indexes.push(U64FieldRouteIndex {
            field_offset,
            by_value: HashMap::new(),
        });
        &mut self.u64_indexes[new_index]
    }
}

struct RoutedSystemEntry {
    reactive_only: bool,
    inbox: Vec<u32>,
    last_pushed_record: u32,
}

#[derive(Resource, Default)]
pub struct EventRouter {
    entries: Vec<RoutedSystemEntry>,
    tables: HashMap<u32, MessageRouteTable>,
    last_routed_generation: u64,
    has_any_pending: bool,
    has_entity_rules: bool,
}

impl EventRouter {
    pub fn has_pending(&self, route_id: usize) -> bool {
        self.entries
            .get(route_id)
            .is_some_and(|entry| !entry.inbox.is_empty())
    }

    pub fn is_reactive_only(&self, route_id: usize) -> bool {
        self.entries
            .get(route_id)
            .is_some_and(|entry| entry.reactive_only)
    }

    pub fn inbox(&self, route_id: usize) -> &[u32] {
        self.entries
            .get(route_id)
            .map(|entry| entry.inbox.as_slice())
            .unwrap_or(&[])
    }

    pub fn has_entity_rules(&self) -> bool {
        self.has_entity_rules
    }

    pub fn has_routes_for_message(&self, global_handle: u32) -> bool {
        let Some(table) = self.tables.get(&global_handle) else {
            return false;
        };
        !table.wildcards.is_empty()
            || !table.u32_indexes.is_empty()
            || !table.u64_indexes.is_empty()
            || !table.entity_component_rules.is_empty()
    }

    pub fn route_count(&self) -> usize {
        self.entries.len()
    }

    pub fn collected_u32_interest(&self, global_handle: u32, field_offset: u16) -> (bool, Vec<u32>) {
        let Some(table) = self.tables.get(&global_handle) else {
            return (false, Vec::new());
        };
        let has_wildcard = !table.wildcards.is_empty();
        let mut ids = Vec::new();
        for index in &table.u32_indexes {
            if index.field_offset != field_offset {
                continue;
            }
            for (value, routes) in index.dense.iter().enumerate() {
                if !routes.is_empty() {
                    ids.push(value as u32);
                }
            }
            for (&value, routes) in &index.sparse {
                if !routes.is_empty() {
                    ids.push(value);
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        (has_wildcard, ids)
    }

    pub fn register_system_routes(
        &mut self,
        bus: &DynamicMessageBus,
        local_handles: Vec<(u32, u32)>,
        local_to_global_message: &HashMap<u32, u32>,
        local_to_global_component: &HashMap<u32, RegisteredComponent>,
        block_tags: &HashMap<u64, Vec<u32>>,
        mob_tags: &HashMap<u64, Vec<u32>>,
        structure_tags: &HashMap<u64, Vec<u32>>,
        flags: u32,
        explicit_rules: Option<&[EventRouteRule]>,
    ) -> usize {
        let route_id = self.entries.len();
        let reactive_only = explicit_rules.is_some() && (flags & EVENT_ROUTE_FLAG_REACTIVE_ONLY) != 0;
        self.entries.push(RoutedSystemEntry {
            reactive_only,
            inbox: Vec::new(),
            last_pushed_record: u32::MAX,
        });

        let route_id_u32 = route_id as u32;
        if let Some(rules) = explicit_rules {
            for rule in rules {
                let Some(&global_handle) = local_to_global_message.get(&rule.message_handle) else {
                    continue;
                };
                let msg_size = bus.message_size(global_handle).unwrap_or(0);
                let table = self.tables.entry(global_handle).or_default();
                match rule.match_kind {
                    EVENT_MATCH_ANY => {
                        if !table.wildcards.contains(&route_id_u32) {
                            table.wildcards.push(route_id_u32);
                            table.wildcards.sort_unstable();
                        }
                    }
                    EVENT_MATCH_FIELD_U32 => {
                        if (rule.field_offset as usize) + 4 <= msg_size {
                            table
                                .u32_index_mut(rule.field_offset)
                                .insert(rule.match_value as u32, route_id_u32);
                        }
                    }
                    EVENT_MATCH_BLOCK_TAG_AT_U32 => {
                        if (rule.field_offset as usize) + 4 <= msg_size
                            && let Some(block_ids) = block_tags.get(&rule.match_value)
                        {
                            let index = table.u32_index_mut(rule.field_offset);
                            for &block_id in block_ids {
                                index.insert(block_id, route_id_u32);
                            }
                        }
                    }
                    EVENT_MATCH_MOB_TAG_AT_U32 => {
                        if (rule.field_offset as usize) + 4 <= msg_size
                            && let Some(species_ids) = mob_tags.get(&rule.match_value)
                        {
                            let index = table.u32_index_mut(rule.field_offset);
                            for &species_id in species_ids {
                                index.insert(species_id, route_id_u32);
                            }
                        }
                    }
                    EVENT_MATCH_STRUCTURE_TAG_AT_U32 => {
                        if (rule.field_offset as usize) + 4 <= msg_size
                            && let Some(structure_ids) = structure_tags.get(&rule.match_value)
                        {
                            let index = table.u32_index_mut(rule.field_offset);
                            for &structure_id in structure_ids {
                                index.insert(structure_id, route_id_u32);
                            }
                        }
                    }
                    EVENT_MATCH_FIELD_U64 => {
                        if (rule.field_offset as usize) + 8 <= msg_size {
                            table
                                .u64_index_mut(rule.field_offset)
                                .insert(rule.match_value, route_id_u32);
                        }
                    }
                    EVENT_MATCH_ENTITY_HAS_COMPONENT_AT_U64 => {
                        if (rule.field_offset as usize) + 8 <= msg_size
                            && let Some(reg) =
                                local_to_global_component.get(&(rule.match_value as u32))
                        {
                            table.entity_component_rules.push(EntityComponentRouteRule {
                                field_offset: rule.field_offset,
                                component_id: reg.component_id,
                                route_id: route_id_u32,
                            });
                            self.has_entity_rules = true;
                        }
                    }
                    _ => {}
                }
            }
        } else {
            for &(_, global_handle) in &local_handles {
                let table = self.tables.entry(global_handle).or_default();
                if !table.wildcards.contains(&route_id_u32) {
                    table.wildcards.push(route_id_u32);
                    table.wildcards.sort_unstable();
                }
            }
        }

        self.last_routed_generation = 0;
        route_id
    }

    pub fn ensure_routed_from_bus(&mut self, bus: &DynamicMessageBus) {
        let bus_generation = bus.generation();
        if self.last_routed_generation == bus_generation {
            return;
        }
        let _zone = vox_tracy::zone_span("wasm_ecs_route_events");
        if self.has_any_pending {
            for entry in &mut self.entries {
                entry.inbox.clear();
                entry.last_pushed_record = u32::MAX;
            }
            self.has_any_pending = false;
        }
        self.last_routed_generation = bus_generation;
        if bus.is_current_empty() {
            return;
        }
        for record_index in 0..bus.current_len() {
            let Some((global_handle, payload)) = bus.current_frame_records.record(record_index)
            else {
                continue;
            };
            let Some(table) = self.tables.get(&global_handle) else {
                continue;
            };
            let record_idx_u32 = record_index as u32;
            for &route_id in &table.wildcards {
                push_inbox_entry(
                    &mut self.entries,
                    &mut self.has_any_pending,
                    route_id,
                    record_idx_u32,
                );
            }
            for index in &table.u32_indexes {
                for &route_id in index.lookup(payload) {
                    push_inbox_entry(
                        &mut self.entries,
                        &mut self.has_any_pending,
                        route_id,
                        record_idx_u32,
                    );
                }
            }
            for index in &table.u64_indexes {
                for &route_id in index.lookup(payload) {
                    push_inbox_entry(
                        &mut self.entries,
                        &mut self.has_any_pending,
                        route_id,
                        record_idx_u32,
                    );
                }
            }
        }
    }

    pub fn route_entity_rules(&mut self, bus: &DynamicMessageBus, world: &World) {
        if !self.has_entity_rules || bus.is_current_empty() {
            return;
        }
        self.ensure_routed_from_bus(bus);
        for record_index in 0..bus.current_len() {
            let Some((global_handle, payload)) = bus.current_frame_records.record(record_index)
            else {
                continue;
            };
            let Some(table) = self.tables.get(&global_handle) else {
                continue;
            };
            let record_idx_u32 = record_index as u32;
            for rule in &table.entity_component_rules {
                let Some(entity_bits) = read_u64_le(payload, rule.field_offset as usize) else {
                    continue;
                };
                if entity_bits == INVALID_ENTITY_BITS {
                    continue;
                }
                let Some(entity) = Entity::try_from_bits(entity_bits) else {
                    continue;
                };
                if let Ok(entity_ref) = world.get_entity(entity)
                    && entity_ref.contains_id(rule.component_id)
                {
                    push_inbox_entry(
                        &mut self.entries,
                        &mut self.has_any_pending,
                        rule.route_id,
                        record_idx_u32,
                    );
                }
            }
        }
    }
}

fn push_inbox_entry(
    entries: &mut [RoutedSystemEntry],
    has_any_pending: &mut bool,
    route_id: u32,
    record_index: u32,
) {
    let Some(entry) = entries.get_mut(route_id as usize) else {
        return;
    };
    if entry.last_pushed_record == record_index {
        return;
    }
    entry.last_pushed_record = record_index;
    entry.inbox.push(record_index);
    *has_any_pending = true;
}

pub fn route_wasm_events_system(world: &mut World) {
    let has_entity = world
        .get_resource::<EventRouter>()
        .is_some_and(EventRouter::has_entity_rules);
    if !has_entity {
        world.resource_scope(|world, mut router: bevy_ecs::prelude::Mut<EventRouter>| {
            if let Some(bus) = world.get_resource::<DynamicMessageBus>() {
                router.ensure_routed_from_bus(bus);
            }
        });
        return;
    }
    world.resource_scope(|world, mut router: bevy_ecs::prelude::Mut<EventRouter>| {
        if let Some(bus) = world.get_resource::<DynamicMessageBus>() {
            router.route_entity_rules(bus, world);
        }
    });
}

#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct WasmFrameContext {
    pub dt: f32,
    pub fixed_delta_seconds: f32,
    pub elapsed_seconds: f64,
    pub tick: u64,
    pub world_seed: u64,
}

#[derive(Resource, Clone)]
pub struct MirrorHandle(pub Arc<RwLock<MirrorManager>>);

#[derive(Resource, Clone)]
pub struct ProvenanceSnapshotHandle(
    pub Arc<RwLock<crate::block_provenance::BlockProvenanceSnapshot>>,
);

#[derive(Resource, Clone)]
pub(crate) struct StructureProtectionHandle(
    pub(crate) Arc<crate::voxel_engine::VoxelEngineShared>,
);

#[derive(Resource, Clone, Default)]
pub struct BlockNameLookup(pub Arc<HashMap<String, u32>>);

#[derive(Resource, Clone, Default)]
pub struct BlockTagLookup(pub Arc<HashMap<u64, Vec<u32>>>);

#[derive(Resource, Clone, Default)]
pub struct MobTagLookup(pub Arc<HashMap<u64, Vec<u32>>>);

#[derive(Resource, Clone, Default)]
pub struct StructureTagLookup(pub Arc<HashMap<u64, Vec<u32>>>);

#[derive(Resource, Clone, Default)]
pub struct StructureNameLookup(pub Arc<HashMap<String, u32>>);

#[derive(Clone, Debug)]
struct PendingComponentDecl {
    name: String,
    size: usize,
    align: usize,
}

#[derive(Clone, Debug)]
struct PendingMessageDecl {
    name: String,
    size: usize,
    align: usize,
}

#[derive(Clone, Debug)]
struct PendingColumnDecl {
    local_component_handle: u32,
    mode: u32,
}

#[derive(Clone, Debug)]
struct PendingSystemDecl {
    system_id: u32,
    stage_id: u32,
    tick_period: u32,
    tick_phase: u32,
    wants_entity: bool,
    columns: Vec<PendingColumnDecl>,
    msg_reads: Vec<u32>,
}

#[derive(Clone, Debug)]
struct ResolvedColumn {
    component_id: ComponentId,
    layout: Layout,
    mode: u32,
    is_zst: bool,
}

#[derive(Clone, Debug)]
struct PendingEventRouteDecl {
    flags: u32,
    rules: Vec<EventRouteRule>,
}

#[derive(Clone, Debug)]
struct PendingEditGuardDecl {
    guard_id: u32,
    event_kind: u32,
    rules: Vec<EventRouteRule>,
}

struct RegisteredEditGuard {
    mod_arc: Arc<Mutex<WasmModInstance>>,
    guard_id: u32,
    event_kind: u32,
    wildcard: bool,
    block_ids: HashSet<u32>,
}

struct WasmEcsHostState {
    module_label: Arc<str>,
    limits: StoreLimits,
    init_phase: bool,
    pending_components: Vec<PendingComponentDecl>,
    pending_messages: Vec<PendingMessageDecl>,
    pending_systems: Vec<PendingSystemDecl>,
    pending_event_routes: HashMap<u32, PendingEventRouteDecl>,
    pending_edit_guards: Vec<PendingEditGuardDecl>,
    pending_chunk_tickers: Vec<vox_mod_abi::ChunkTickerDesc>,
    local_to_global_component: HashMap<u32, RegisteredComponent>,
    local_to_global_message: HashMap<u32, u32>,
    flushed_cmd_bytes: Vec<u8>,
    queued_voxel_edits: Vec<([i32; 3], u32)>,
    queued_radial_impulses: Vec<crate::ecs::PendingRadialImpulse>,
    queued_detonations: Vec<crate::voxel_explosion::ExplosionRequest>,
    queued_structure_spawns: Vec<crate::ecs::PendingStructureSpawn>,
    queued_nav_requests: Vec<crate::ecs::PendingNavRequest>,
    queued_nav_reservations: Vec<crate::ecs::PendingNavReservation>,
    queued_nav_releases: Vec<u64>,
    queued_particle_spawns: Vec<ParticleSpawnRequest>,
    queued_audio_requests: Vec<AudioRequest>,
    mirror: Option<Arc<RwLock<MirrorManager>>>,
    fluid: Option<Arc<crate::voxel_fluid_worker::FluidBridge>>,
    block_names: Arc<HashMap<String, u32>>,
    block_tags: Arc<HashMap<u64, Vec<u32>>>,
    mob_tags: Arc<HashMap<u64, Vec<u32>>>,
    structure_tags: Arc<HashMap<u64, Vec<u32>>>,
    structure_names: Arc<HashMap<String, u32>>,
    particle_effects: ParticleEffectLookup,
    audio_catalog: AudioCatalogHandle,
    voxel_entity_snapshot: Option<*const VoxelEntityIndex>,
    structure_entity_snapshot: Option<*const StructureEntityIndex>,
    spatial_grid_snapshot: Option<*const crate::spatial_index::SpatialEntityGrid>,
    world_conditions_snapshot: Option<*const crate::world_conditions::WorldConditionCatalog>,
    provenance_snapshot: Option<Arc<crate::block_provenance::BlockProvenanceSnapshot>>,
    structure_protection: Option<Arc<crate::voxel_engine::VoxelEngineShared>>,
    world_day_fraction: f32,
    wind: crate::wind::WindSampler,
    init_error: Option<String>,
}

unsafe impl Send for WasmEcsHostState {}

pub struct WasmModInstance {
    pub mod_id: String,
    pub module_name: String,
    pub quarantined: bool,
    pub quarantine_reason: Option<String>,
    store: Store<WasmEcsHostState>,
    memory: Memory,
    run_system: TypedFunc<(u32, u32), u32>,
    eval_guard: Option<TypedFunc<(u32, u32, u32), u64>>,
    scratch_ptr: u32,
    scratch_cap: u32,
    cmd_ptr: u32,
    cmd_cap: u32,
    event_ptr: u32,
    event_cap: u32,
    frame_ptr: u32,
}

#[derive(Resource, Default)]
pub struct WasmEcsManager {
    pub config: WasmEcsConfig,
    mods: Vec<Arc<Mutex<WasmModInstance>>>,
    edit_guards: Vec<RegisteredEditGuard>,
}

impl WasmEcsManager {
    pub fn mod_count(&self) -> usize {
        self.mods.len()
    }

    pub fn eval_before_block_place(
        &self,
        event: vox_mod_abi::BeforeBlockPlaceEvent,
    ) -> vox_mod_abi::EditGuardVerdict {
        if self.edit_guards.is_empty()
            || event.cause == vox_mod_abi::EDIT_CAUSE_EXPLOSION
            || event.cause == vox_mod_abi::EDIT_CAUSE_STRUCTURE
        {
            return vox_mod_abi::EditGuardVerdict::allow();
        }
        self.eval_guard_event(
            vox_mod_abi::GUARD_EVENT_BEFORE_BLOCK_PLACE,
            event.placed_block_id,
            bytemuck::bytes_of(&event),
        )
    }

    pub fn eval_before_block_break(
        &self,
        event: vox_mod_abi::BeforeBlockBreakEvent,
    ) -> vox_mod_abi::EditGuardVerdict {
        if self.edit_guards.is_empty()
            || event.cause == vox_mod_abi::EDIT_CAUSE_EXPLOSION
            || event.cause == vox_mod_abi::EDIT_CAUSE_STRUCTURE
        {
            return vox_mod_abi::EditGuardVerdict::allow();
        }
        self.eval_guard_event(
            vox_mod_abi::GUARD_EVENT_BEFORE_BLOCK_BREAK,
            event.target_block_id,
            bytemuck::bytes_of(&event),
        )
    }

    fn eval_guard_event(
        &self,
        event_kind: u32,
        target_block_id: u32,
        payload: &[u8],
    ) -> vox_mod_abi::EditGuardVerdict {
        let mut final_verdict = vox_mod_abi::EditGuardVerdict::allow();
        for guard in &self.edit_guards {
            if guard.event_kind != event_kind {
                continue;
            }
            if !guard.wildcard && !guard.block_ids.contains(&target_block_id) {
                continue;
            }
            let mut instance = guard.mod_arc.lock();
            if instance.quarantined {
                continue;
            }
            let Some(eval_fn) = instance.eval_guard.clone() else {
                continue;
            };
            let ptr = instance.event_ptr as usize;
            let cap = instance.event_cap as usize;
            if payload.len() > cap {
                continue;
            }
            {
                let WasmModInstance { store, memory, .. } = &mut *instance;
                let mem = memory.data_mut(&mut *store);
                if ptr + payload.len() > mem.len() {
                    continue;
                }
                mem[ptr..ptr + payload.len()].copy_from_slice(payload);
            }
            if let Err(err) = instance.store.set_fuel(MAX_GUARD_FUEL_PER_CALL) {
                tracing::warn!("Falha ao configurar fuel WASM de guard: {}", err);
            }
            let event_ptr = instance.event_ptr;
            match eval_fn.call(&mut instance.store, (guard.guard_id, event_ptr, payload.len() as u32)) {
                Ok(packed) => {
                    let verdict = vox_mod_abi::EditGuardVerdict::unpack_u64(packed);
                    if verdict.action != vox_mod_abi::GUARD_ALLOW {
                        final_verdict = verdict;
                        if verdict.action == vox_mod_abi::GUARD_DENY
                            || verdict.action == vox_mod_abi::GUARD_PLACE_AND_BREAK
                        {
                            return final_verdict;
                        }
                    }
                }
                Err(error) => {
                    quarantine_mod(&mut instance, guard.guard_id, &error.to_string());
                }
            }
        }
        final_verdict
    }

    pub fn is_quarantined(&self, index: usize) -> bool {
        self.mods
            .get(index)
            .is_some_and(|instance| instance.lock().quarantined)
    }

    pub fn load_and_schedule_module(
        &mut self,
        world: &mut World,
        fixed_schedule: &mut Schedule,
        post_fixed_schedule: &mut Schedule,
        mod_id: &str,
        module_name: &str,
        wasm_bytes: &[u8],
    ) -> Result<usize, WasmEcsError> {
        let _zone = vox_tracy::zone_span("wasm_ecs_init");
        let label = format!("{}:{}", mod_id, module_name);

        let engine = create_ecs_engine()?;

        let (module, _) = crate::wasm_aot_cache::load_or_compile_module(
            &engine,
            std::path::Path::new(crate::wasm_aot_cache::DEFAULT_WASM_AOT_CACHE_DIR),
            &label,
            wasm_bytes,
        )
        .map_err(|message| WasmEcsError::Compile {
            module: label.clone(),
            message,
        })?;

        if !module
            .get_export("memory")
            .is_some_and(|ext| matches!(ext, ExternType::Memory(_)))
        {
            return Err(WasmEcsError::MissingMemory { module: label });
        }

        let mut linker = Linker::<WasmEcsHostState>::new(&engine);
        register_ecs_host_functions(&mut linker)
            .map_err(|error| WasmEcsError::EngineInit(error.to_string()))?;

        let mirror = world
            .get_resource::<MirrorHandle>()
            .map(|handle| Arc::clone(&handle.0));
        let block_names = world
            .get_resource::<BlockNameLookup>()
            .map(|lookup| Arc::clone(&lookup.0))
            .unwrap_or_default();
        let block_tags = world
            .get_resource::<BlockTagLookup>()
            .map(|lookup| Arc::clone(&lookup.0))
            .unwrap_or_default();
        let mob_tags = world
            .get_resource::<MobTagLookup>()
            .map(|lookup| Arc::clone(&lookup.0))
            .unwrap_or_default();
        let structure_tags = world
            .get_resource::<StructureTagLookup>()
            .map(|lookup| Arc::clone(&lookup.0))
            .unwrap_or_default();
        let structure_names = world
            .get_resource::<StructureNameLookup>()
            .map(|lookup| Arc::clone(&lookup.0))
            .unwrap_or_default();

        let limits = StoreLimitsBuilder::new()
            .memory_size(self.config.max_memory_bytes)
            .instances(1)
            .build();
        let host_state = WasmEcsHostState {
            module_label: Arc::from(label.as_str()),
            limits,
            init_phase: true,
            pending_components: Vec::new(),
            pending_messages: Vec::new(),
            pending_systems: Vec::new(),
            pending_event_routes: HashMap::new(),
            pending_edit_guards: Vec::new(),
            pending_chunk_tickers: Vec::new(),
            local_to_global_component: HashMap::new(),
            local_to_global_message: HashMap::new(),
            flushed_cmd_bytes: Vec::new(),
            queued_voxel_edits: Vec::new(),
            queued_radial_impulses: Vec::new(),
            queued_detonations: Vec::new(),
            queued_structure_spawns: Vec::new(),
            queued_nav_requests: Vec::new(),
            queued_nav_reservations: Vec::new(),
            queued_nav_releases: Vec::new(),
            queued_particle_spawns: Vec::new(),
            queued_audio_requests: Vec::new(),
            mirror,
            fluid: None,
            block_names,
            block_tags,
            mob_tags,
            structure_tags,
            structure_names,
            particle_effects: world
                .get_resource::<ParticleEffectLookup>()
                .cloned()
                .unwrap_or_default(),
            audio_catalog: world
                .get_resource::<AudioCatalogHandle>()
                .cloned()
                .unwrap_or_default(),
            voxel_entity_snapshot: None,
            structure_entity_snapshot: None,
            spatial_grid_snapshot: None,
            world_conditions_snapshot: None,
            provenance_snapshot: None,
            structure_protection: None,
            world_day_fraction: crate::world_clock::DEFAULT_START_DAY_FRACTION,
            wind: crate::wind::WindSampler::default(),
            init_error: None,
        };

        let mut store = Store::new(&engine, host_state);
        store.limiter(|state| &mut state.limits);
        store
            .set_fuel(self.config.fuel_per_tick)
            .map_err(|error| WasmEcsError::Instantiate {
                module: label.clone(),
                message: error.to_string(),
            })?;

        let instance =
            linker
                .instantiate(&mut store, &module)
                .map_err(|error| WasmEcsError::Instantiate {
                    module: label.clone(),
                    message: error.to_string(),
                })?;

        let memory = instance.get_memory(&mut store, "memory").ok_or_else(|| {
            WasmEcsError::MissingMemory {
                module: label.clone(),
            }
        })?;

        let abi_fn = instance
            .get_typed_func::<(), u32>(&mut store, "mod_abi_version")
            .map_err(|error| WasmEcsError::InvalidExport {
                module: label.clone(),
                export: "mod_abi_version",
                details: error.to_string(),
            })?;
        let found_abi = abi_fn
            .call(&mut store, ())
            .map_err(|error| WasmEcsError::InitFailed {
                module: label.clone(),
                message: error.to_string(),
            })?;
        if found_abi != ABI_VERSION {
            return Err(WasmEcsError::AbiMismatch {
                module: label,
                found: found_abi,
                expected: ABI_VERSION,
            });
        }

        let scratch_ptr = call_u32_export(&instance, &mut store, &label, "mod_scratch_ptr")?;
        let scratch_cap = call_u32_export(&instance, &mut store, &label, "mod_scratch_cap")?;
        let cmd_ptr = call_u32_export(&instance, &mut store, &label, "mod_cmd_ptr")?;
        let cmd_cap = call_u32_export(&instance, &mut store, &label, "mod_cmd_cap")?;
        let event_ptr = call_u32_export(&instance, &mut store, &label, "mod_event_ptr")?;
        let event_cap = call_u32_export(&instance, &mut store, &label, "mod_event_cap")?;
        let frame_ptr = call_u32_export(&instance, &mut store, &label, "mod_frame_ptr")?;

        let mem_len = memory.data_size(&store);
        validate_buffer_range(
            &label,
            "SCRATCH_BUF",
            scratch_ptr,
            scratch_cap,
            SCRATCH_ALIGNMENT,
            mem_len,
        )?;
        validate_buffer_range(&label, "CMD_BUF", cmd_ptr, cmd_cap, CMD_ALIGNMENT, mem_len)?;
        validate_buffer_range(
            &label,
            "EVENT_BUF",
            event_ptr,
            event_cap,
            CMD_ALIGNMENT,
            mem_len,
        )?;
        validate_buffer_range(
            &label,
            "FRAME_HEADER",
            frame_ptr,
            size_of::<FrameHeader>() as u32,
            align_of::<FrameHeader>(),
            mem_len,
        )?;

        let mod_init = instance
            .get_typed_func::<(), ()>(&mut store, "mod_init")
            .map_err(|error| WasmEcsError::InvalidExport {
                module: label.clone(),
                export: "mod_init",
                details: error.to_string(),
            })?;
        let run_system = instance
            .get_typed_func::<(u32, u32), u32>(&mut store, "mod_run_system")
            .map_err(|error| WasmEcsError::InvalidExport {
                module: label.clone(),
                export: "mod_run_system",
                details: error.to_string(),
            })?;
        let eval_guard = instance
            .get_typed_func::<(u32, u32, u32), u64>(&mut store, "mod_eval_guard")
            .ok();

        mod_init
            .call(&mut store, ())
            .map_err(|error| WasmEcsError::InitFailed {
                module: label.clone(),
                message: error.to_string(),
            })?;

        if let Some(err) = store.data_mut().init_error.take() {
            return Err(WasmEcsError::InitFailed {
                module: label,
                message: err,
            });
        }

        store.data_mut().init_phase = false;

        let (
            pending_components,
            pending_messages,
            pending_systems,
            pending_event_routes,
            pending_edit_guards,
            pending_chunk_tickers,
        ) = {
            let host = store.data_mut();
            (
                host.pending_components.clone(),
                host.pending_messages.clone(),
                std::mem::take(&mut host.pending_systems),
                std::mem::take(&mut host.pending_event_routes),
                std::mem::take(&mut host.pending_edit_guards),
                std::mem::take(&mut host.pending_chunk_tickers),
            )
        };
        let block_tags_snapshot = Arc::clone(&store.data().block_tags);
        let mob_tags_snapshot = Arc::clone(&store.data().mob_tags);
        let structure_tags_snapshot = Arc::clone(&store.data().structure_tags);

        if world.get_resource::<ComponentRegistry>().is_none() {
            let registry = ComponentRegistry::with_native_components(world);
            world.insert_resource(registry);
        }
        if world.get_resource::<ComponentReflectionCatalog>().is_none() {
            world.insert_resource(ComponentReflectionCatalog::with_native_schemas());
        }
        if world.get_resource::<DynamicMessageBus>().is_none() {
            world.insert_resource(DynamicMessageBus::default());
        }
        if world.get_resource::<EventRouter>().is_none() {
            world.insert_resource(EventRouter::default());
        }

        let mut local_to_global_component = HashMap::new();
        world.resource_scope(
            |world, mut registry: bevy_ecs::prelude::Mut<ComponentRegistry>| {
                for (index, decl) in pending_components.iter().enumerate() {
                    let local_handle = index as u32 + 1;
                    let registered = registry
                        .register_or_resolve(world, &decl.name, decl.size, decl.align)
                        .map_err(|message| WasmEcsError::InitFailed {
                            module: label.clone(),
                            message,
                        })?;
                    local_to_global_component.insert(local_handle, registered);
                }
                Ok::<(), WasmEcsError>(())
            },
        )?;

        let mut local_to_global_message = HashMap::new();
        {
            let mut bus = world.resource_mut::<DynamicMessageBus>();
            for (index, decl) in pending_messages.iter().enumerate() {
                let local_handle = index as u32 + 1;
                let global_handle = bus
                    .register_or_resolve(&decl.name, decl.size, decl.align)
                    .map_err(|message| WasmEcsError::InitFailed {
                        module: label.clone(),
                        message,
                    })?;
                local_to_global_message.insert(local_handle, global_handle);
            }
        }

        store.data_mut().local_to_global_component = local_to_global_component.clone();
        store.data_mut().local_to_global_message = local_to_global_message.clone();

        let mod_arc = Arc::new(Mutex::new(WasmModInstance {
            mod_id: mod_id.to_owned(),
            module_name: module_name.to_owned(),
            quarantined: false,
            quarantine_reason: None,
            store,
            memory,
            run_system,
            eval_guard,
            scratch_ptr,
            scratch_cap,
            cmd_ptr,
            cmd_cap,
            event_ptr,
            event_cap,
            frame_ptr,
        }));

        let mod_index = self.mods.len();
        self.mods.push(Arc::clone(&mod_arc));

        for guard_decl in pending_edit_guards {
            let mut block_ids = HashSet::new();
            let mut wildcard = guard_decl.rules.is_empty();
            for rule in &guard_decl.rules {
                match rule.match_kind {
                    EVENT_MATCH_ANY => wildcard = true,
                    EVENT_MATCH_FIELD_U32 => {
                        let id = rule.match_value as u32;
                        if id != INVALID_BLOCK_ID {
                            block_ids.insert(id);
                        }
                    }
                    EVENT_MATCH_BLOCK_TAG_AT_U32 => {
                        if let Some(list) = block_tags_snapshot.get(&rule.match_value) {
                            for &id in list {
                                block_ids.insert(id);
                            }
                        }
                    }
                    _ => {}
                }
            }
            self.edit_guards.push(RegisteredEditGuard {
                mod_arc: Arc::clone(&mod_arc),
                guard_id: guard_decl.guard_id,
                event_kind: guard_decl.event_kind,
                wildcard,
                block_ids,
            });
        }

        if !pending_chunk_tickers.is_empty()
            && let Some(mut ticker_registry) =
                world.get_resource_mut::<crate::chunk_ticker::ChunkTickerRegistry>()
        {
            for desc in pending_chunk_tickers {
                ticker_registry.register_ticker(desc);
            }
        }

        let system_count = pending_systems.len();
        let mut routed_count = 0usize;
        for sys_decl in pending_systems {
            if sys_decl.columns.len() > MAX_QUERY_COLUMNS {
                return Err(WasmEcsError::InitFailed {
                    module: label,
                    message: format!(
                        "sistema {} excede maximo de {} colunas",
                        sys_decl.system_id, MAX_QUERY_COLUMNS
                    ),
                });
            }
            let mut resolved_cols = Vec::with_capacity(sys_decl.columns.len());
            for col in &sys_decl.columns {
                let reg = local_to_global_component
                    .get(&col.local_component_handle)
                    .ok_or_else(|| WasmEcsError::InitFailed {
                        module: label.clone(),
                        message: format!(
                            "component_handle local invalido: {}",
                            col.local_component_handle
                        ),
                    })?;
                resolved_cols.push(ResolvedColumn {
                    component_id: reg.component_id,
                    layout: reg.layout,
                    mode: col.mode,
                    is_zst: reg.is_zst,
                });
            }
            validate_host_no_aliasing(&resolved_cols).map_err(|message| {
                WasmEcsError::InitFailed {
                    module: label.clone(),
                    message,
                }
            })?;

            let mut resolved_msg_reads = Vec::with_capacity(sys_decl.msg_reads.len());
            for local_msg in &sys_decl.msg_reads {
                if let Some(&global_msg) = local_to_global_message.get(local_msg) {
                    resolved_msg_reads.push((*local_msg, global_msg));
                }
            }

            let route_info = if !resolved_msg_reads.is_empty()
                || pending_event_routes.contains_key(&sys_decl.system_id)
            {
                routed_count += 1;
                let explicit = pending_event_routes.get(&sys_decl.system_id);
                let flags = explicit.map_or(0, |decl| decl.flags);
                let rules = explicit.map(|decl| decl.rules.as_slice());
                let route_id = world.resource_scope(
                    |world, mut router: bevy_ecs::prelude::Mut<EventRouter>| {
                        let bus = world.resource::<DynamicMessageBus>();
                        router.register_system_routes(
                            bus,
                            resolved_msg_reads.clone(),
                            &local_to_global_message,
                            &local_to_global_component,
                            &block_tags_snapshot,
                            &mob_tags_snapshot,
                            &structure_tags_snapshot,
                            flags,
                            rules,
                        )
                    },
                );
                let reactive_only =
                    world.resource::<EventRouter>().is_reactive_only(route_id);
                Some((route_id, reactive_only))
            } else {
                None
            };

            schedule_dynamic_system(
                world,
                fixed_schedule,
                post_fixed_schedule,
                Arc::clone(&mod_arc),
                sys_decl,
                resolved_cols,
                resolved_msg_reads,
                route_info,
                self.config.fuel_per_tick,
                self.config.batch_capacity,
            );
        }

        info!(
            "WASM ECS: modulo '{}' carregado ({} componentes, {} mensagens, {} sistemas, {} roteados)",
            label,
            pending_components.len(),
            pending_messages.len(),
            system_count,
            routed_count
        );

        Ok(mod_index)
    }
}

#[derive(Default)]
struct HostBatchScratch {
    entities: Vec<Entity>,
}

fn schedule_dynamic_system(
    world: &mut World,
    fixed_schedule: &mut Schedule,
    post_fixed_schedule: &mut Schedule,
    mod_arc: Arc<Mutex<WasmModInstance>>,
    sys_decl: PendingSystemDecl,
    resolved_cols: Vec<ResolvedColumn>,
    resolved_msg_reads: Vec<(u32, u32)>,
    route_info: Option<(usize, bool)>,
    fuel_per_tick: u64,
    batch_capacity: usize,
) {
    let has_query_cols = !resolved_cols.is_empty();
    let cols_for_builder = resolved_cols.clone();
    let system_id = sys_decl.system_id;
    let wants_entity = sys_decl.wants_entity;

    let boxed_system: Box<dyn bevy_ecs::system::System<In = (), Out = ()>> = if has_query_cols {
        type DynamicSystemParams = (
            bevy_ecs::prelude::Query<'static, 'static, FilteredEntityMut<'static, 'static>>,
            Commands<'static, 'static>,
            Res<'static, WasmFrameContext>,
            ResMut<'static, DynamicMessageBus>,
            ResMut<'static, EventRouter>,
            ResMut<'static, PendingWorldCommands>,
            Res<'static, ComponentRegistry>,
            Option<Res<'static, VoxelEntityIndex>>,
            Option<Res<'static, StructureEntityIndex>>,
            Option<Res<'static, crate::spatial_index::SpatialEntityGrid>>,
            Option<Res<'static, crate::world_conditions::WorldConditionCatalog>>,
            Option<Res<'static, ProvenanceSnapshotHandle>>,
            Option<Res<'static, StructureProtectionHandle>>,
            Option<Res<'static, crate::world_clock::WorldClock>>,
            Option<Res<'static, crate::wind::WindState>>,
            Local<'static, HostBatchScratch>,
        );
        let state: SystemState<DynamicSystemParams> = (
            QueryParamBuilder::new::<FilteredEntityMut, ()>(move |builder| {
                for col in &cols_for_builder {
                    match col.mode {
                        COLUMN_ACCESS_READ => {
                            builder.ref_id(col.component_id);
                        }
                        COLUMN_ACCESS_WRITE => {
                            builder.mut_id(col.component_id);
                        }
                        COLUMN_ACCESS_WITH => {
                            builder.with_id(col.component_id);
                        }
                        COLUMN_ACCESS_WITHOUT => {
                            builder.without_id(col.component_id);
                        }
                        _ => {}
                    }
                }
            }),
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
            ParamBuilder,
        )
            .build_state(world);
        let built = state.build_system(
            move |mut query: bevy_ecs::prelude::Query<FilteredEntityMut>,
                  mut commands: Commands,
                  frame_ctx: Res<WasmFrameContext>,
                  mut message_bus: ResMut<DynamicMessageBus>,
                  mut event_router: ResMut<EventRouter>,
                  mut pending_world: ResMut<PendingWorldCommands>,
                  registry: Res<ComponentRegistry>,
                  voxel_index: Option<Res<VoxelEntityIndex>>,
                  structure_index: Option<Res<StructureEntityIndex>>,
                  spatial_grid: Option<Res<crate::spatial_index::SpatialEntityGrid>>,
                  world_conditions: Option<Res<crate::world_conditions::WorldConditionCatalog>>,
                  provenance_handle: Option<Res<ProvenanceSnapshotHandle>>,
                  structure_protection: Option<Res<StructureProtectionHandle>>,
                  world_clock: Option<Res<crate::world_clock::WorldClock>>,
                  wind_state: Option<Res<crate::wind::WindState>>,
                  mut scratch: Local<HostBatchScratch>| {
                if let Some((route_id, reactive_only)) = route_info {
                    event_router.ensure_routed_from_bus(&message_bus);
                    if reactive_only && !event_router.has_pending(route_id) {
                        return;
                    }
                }
                let mut instance = mod_arc.lock();
                if instance.quarantined {
                    return;
                }
                write_frame_header(&mut instance, *frame_ctx);
                let event_bytes_len = if let Some((route_id, _)) = route_info {
                    pack_routed_events_into_guest(
                        &mut instance,
                        &message_bus,
                        event_router.inbox(route_id),
                        &resolved_msg_reads,
                    )
                } else {
                    pack_events_into_guest(&mut instance, &message_bus, &resolved_msg_reads)
                };

                scratch.entities.clear();
                for entity_mut in query.iter() {
                    scratch.entities.push(entity_mut.id());
                }

                let total_entities = scratch.entities.len();
                let mut start = 0usize;
                while start < total_entities || (total_entities == 0 && start == 0) {
                    let end = if total_entities == 0 {
                        0
                    } else {
                        (start + batch_capacity).min(total_entities)
                    };
                    let batch_entities = &scratch.entities[start..end];

                    let packed = {
                        let _pack_zone = vox_tracy::zone_span("wasm_ecs_pack_soa");
                        pack_soa_batch(
                            &mut instance,
                            &mut query,
                            batch_entities,
                            wants_entity,
                            &resolved_cols,
                            event_bytes_len,
                        )
                    };

                    if !packed {
                        break;
                    }

                    if let Some(ref idx) = voxel_index {
                        let ptr: *const VoxelEntityIndex = &**idx;
                        instance.store.data_mut().voxel_entity_snapshot = Some(ptr);
                    }
                    if let Some(ref sidx) = structure_index {
                        let ptr: *const StructureEntityIndex = &**sidx;
                        instance.store.data_mut().structure_entity_snapshot = Some(ptr);
                    }
                    if let Some(ref grid) = spatial_grid {
                        let ptr: *const crate::spatial_index::SpatialEntityGrid = &**grid;
                        instance.store.data_mut().spatial_grid_snapshot = Some(ptr);
                    }
                    if let Some(ref conditions) = world_conditions {
                        let ptr: *const crate::world_conditions::WorldConditionCatalog =
                            &**conditions;
                        instance.store.data_mut().world_conditions_snapshot = Some(ptr);
                    }
                    instance.store.data_mut().provenance_snapshot =
                        provenance_handle.as_ref().map(|h| Arc::new(h.0.read().clone()));
                    instance.store.data_mut().structure_protection =
                        structure_protection.as_ref().map(|h| Arc::clone(&h.0));
                    instance.store.data_mut().world_day_fraction = world_clock
                        .as_deref()
                        .copied()
                        .unwrap_or_default()
                        .day_fraction(frame_ctx.tick);
                    instance.store.data_mut().wind = wind_state
                        .as_deref()
                        .map(|wind| wind.sampler().clone())
                        .unwrap_or_default();

                    if let Err(err) = instance.store.set_fuel(fuel_per_tick) {
                        tracing::warn!("Falha ao configurar fuel WASM de sistema: {}", err);
                    }
                    let run_result = {
                        let _run_zone = vox_tracy::zone_span("wasm_ecs_run_system");
                        let scratch_ptr = instance.scratch_ptr;
                        let run_fn = instance.run_system.clone();
                        run_fn.call(&mut instance.store, (system_id, scratch_ptr))
                    };

                    instance.store.data_mut().voxel_entity_snapshot = None;
                    instance.store.data_mut().structure_entity_snapshot = None;
                    instance.store.data_mut().spatial_grid_snapshot = None;
                    instance.store.data_mut().world_conditions_snapshot = None;
                instance.store.data_mut().provenance_snapshot = None;
                instance.store.data_mut().structure_protection = None;

                    match run_result {
                        Ok(cmd_len) => {
                            {
                                let _wb_zone = vox_tracy::zone_span("wasm_ecs_writeback");
                                writeback_soa_batch(
                                    &mut instance,
                                    &mut query,
                                    batch_entities,
                                    &resolved_cols,
                                );
                            }
                            drain_guest_commands(
                                &mut instance,
                                cmd_len,
                                &mut commands,
                                &mut message_bus,
                                &mut pending_world,
                                &registry,
                            );
                        }
                        Err(error) => {
                            quarantine_mod(&mut instance, system_id, &error.to_string());
                            break;
                        }
                    }

                    if total_entities == 0 {
                        break;
                    }
                    start = end;
                }
            },
        );
        Box::new(built)
    } else {
        let built = IntoSystem::into_system(
            move |mut commands: Commands,
                  frame_ctx: Res<WasmFrameContext>,
                  mut message_bus: ResMut<DynamicMessageBus>,
                  mut event_router: ResMut<EventRouter>,
                  mut pending_world: ResMut<PendingWorldCommands>,
                  registry: Res<ComponentRegistry>,
                  voxel_index: Option<Res<VoxelEntityIndex>>,
                  structure_index: Option<Res<StructureEntityIndex>>,
                  spatial_grid: Option<Res<crate::spatial_index::SpatialEntityGrid>>,
                  world_conditions: Option<Res<crate::world_conditions::WorldConditionCatalog>>,
                  provenance_handle: Option<Res<ProvenanceSnapshotHandle>>,
                  structure_protection: Option<Res<StructureProtectionHandle>>,
                  world_clock: Option<Res<crate::world_clock::WorldClock>>,
                  wind_state: Option<Res<crate::wind::WindState>>| {
                if let Some((route_id, reactive_only)) = route_info {
                    event_router.ensure_routed_from_bus(&message_bus);
                    if reactive_only && !event_router.has_pending(route_id) {
                        return;
                    }
                }
                let mut instance = mod_arc.lock();
                if instance.quarantined {
                    return;
                }
                write_frame_header(&mut instance, *frame_ctx);
                let event_bytes_len = if let Some((route_id, _)) = route_info {
                    pack_routed_events_into_guest(
                        &mut instance,
                        &message_bus,
                        event_router.inbox(route_id),
                        &resolved_msg_reads,
                    )
                } else {
                    pack_events_into_guest(&mut instance, &message_bus, &resolved_msg_reads)
                };
                let header = BatchHeader {
                    entity_count: 0,
                    column_count: 0,
                    entities_offset: 0,
                    event_bytes_len: event_bytes_len as u32,
                    columns: [BatchColumnDesc::default(); MAX_QUERY_COLUMNS],
                };
                let scratch_ptr = instance.scratch_ptr as usize;
                let WasmModInstance { store, memory, .. } = &mut *instance;
                let mem = memory.data_mut(&mut *store);
                if scratch_ptr + size_of::<BatchHeader>() <= mem.len() {
                    mem[scratch_ptr..scratch_ptr + size_of::<BatchHeader>()]
                        .copy_from_slice(bytemuck::bytes_of(&header));
                }

                if let Some(ref idx) = voxel_index {
                    let ptr: *const VoxelEntityIndex = &**idx;
                    instance.store.data_mut().voxel_entity_snapshot = Some(ptr);
                }
                if let Some(ref sidx) = structure_index {
                    let ptr: *const StructureEntityIndex = &**sidx;
                    instance.store.data_mut().structure_entity_snapshot = Some(ptr);
                }
                if let Some(ref grid) = spatial_grid {
                    let ptr: *const crate::spatial_index::SpatialEntityGrid = &**grid;
                    instance.store.data_mut().spatial_grid_snapshot = Some(ptr);
                }
                if let Some(ref conditions) = world_conditions {
                    let ptr: *const crate::world_conditions::WorldConditionCatalog = &**conditions;
                    instance.store.data_mut().world_conditions_snapshot = Some(ptr);
                }
                instance.store.data_mut().provenance_snapshot =
                    provenance_handle.as_ref().map(|h| Arc::new(h.0.read().clone()));
                instance.store.data_mut().structure_protection =
                    structure_protection.as_ref().map(|h| Arc::clone(&h.0));
                instance.store.data_mut().world_day_fraction = world_clock
                    .as_deref()
                    .copied()
                    .unwrap_or_default()
                    .day_fraction(frame_ctx.tick);
                instance.store.data_mut().wind = wind_state
                    .as_deref()
                    .map(|wind| wind.sampler().clone())
                    .unwrap_or_default();

                if let Err(err) = instance.store.set_fuel(fuel_per_tick) {
                    tracing::warn!("Falha ao configurar fuel WASM de sistema: {}", err);
                }
                let run_result = {
                    let _run_zone = vox_tracy::zone_span("wasm_ecs_run_system");
                    let scratch_ptr_u32 = instance.scratch_ptr;
                    let run_fn = instance.run_system.clone();
                    run_fn.call(&mut instance.store, (system_id, scratch_ptr_u32))
                };
                instance.store.data_mut().voxel_entity_snapshot = None;
                instance.store.data_mut().structure_entity_snapshot = None;
                instance.store.data_mut().spatial_grid_snapshot = None;
                instance.store.data_mut().world_conditions_snapshot = None;
                instance.store.data_mut().provenance_snapshot = None;
                instance.store.data_mut().structure_protection = None;

                match run_result {
                    Ok(cmd_len) => {
                        drain_guest_commands(
                            &mut instance,
                            cmd_len,
                            &mut commands,
                            &mut message_bus,
                            &mut pending_world,
                            &registry,
                        );
                    }
                    Err(error) => {
                        quarantine_mod(&mut instance, system_id, &error.to_string());
                    }
                }
            },
        );
        Box::new(built)
    };

    match sys_decl.stage_id {
        STAGE_FIXED_EVERY_TICK => {
            fixed_schedule.add_systems(boxed_system.in_set(FixedTickSet::EveryTick));
        }
        STAGE_FIXED_FAST => {
            fixed_schedule.add_systems(boxed_system.in_set(FixedTickSet::Fast));
        }
        STAGE_FIXED_MEDIUM => {
            fixed_schedule.add_systems(boxed_system.in_set(FixedTickSet::Medium));
        }
        STAGE_FIXED_SLOW => {
            fixed_schedule.add_systems(boxed_system.in_set(FixedTickSet::Slow));
        }
        STAGE_FIXED_VERY_SLOW => {
            fixed_schedule.add_systems(boxed_system.in_set(FixedTickSet::VerySlow));
        }
        STAGE_FIXED_CUSTOM_INTERVAL => {
            let period = (sys_decl.tick_period as u64).max(1);
            let phase = sys_decl.tick_phase as u64;
            fixed_schedule.add_systems(boxed_system.run_if(on_tick_interval(period, phase)));
        }
        STAGE_POST_FIXED => {
            post_fixed_schedule.add_systems(boxed_system);
        }
        _ => {
            fixed_schedule.add_systems(boxed_system.in_set(FixedTickSet::EveryTick));
        }
    }
}

fn write_frame_header(instance: &mut WasmModInstance, ctx: WasmFrameContext) {
    let header = FrameHeader {
        dt: ctx.dt,
        fixed_delta_seconds: ctx.fixed_delta_seconds,
        elapsed_seconds: ctx.elapsed_seconds,
        tick: ctx.tick,
        world_seed: ctx.world_seed,
    };
    let ptr = instance.frame_ptr as usize;
    let WasmModInstance { store, memory, .. } = &mut *instance;
    let mem = memory.data_mut(&mut *store);
    if ptr + size_of::<FrameHeader>() <= mem.len() {
        mem[ptr..ptr + size_of::<FrameHeader>()].copy_from_slice(bytemuck::bytes_of(&header));
    }
}

fn pack_events_into_guest(
    instance: &mut WasmModInstance,
    bus: &DynamicMessageBus,
    wanted_handles: &[(u32, u32)],
) -> usize {
    if wanted_handles.is_empty() {
        return 0;
    }
    let ptr = instance.event_ptr as usize;
    let cap = instance.event_cap as usize;
    let WasmModInstance { store, memory, .. } = &mut *instance;
    let mem = memory.data_mut(&mut *store);
    if ptr + cap > mem.len() {
        return 0;
    }
    bus.pack_for_handles(wanted_handles, &mut mem[ptr..ptr + cap])
}

fn pack_routed_events_into_guest(
    instance: &mut WasmModInstance,
    bus: &DynamicMessageBus,
    record_indices: &[u32],
    wanted_handles: &[(u32, u32)],
) -> usize {
    if record_indices.is_empty() || wanted_handles.is_empty() {
        return 0;
    }
    let ptr = instance.event_ptr as usize;
    let cap = instance.event_cap as usize;
    let WasmModInstance { store, memory, .. } = &mut *instance;
    let mem = memory.data_mut(&mut *store);
    if ptr + cap > mem.len() {
        return 0;
    }
    bus.pack_selected_records(record_indices, wanted_handles, &mut mem[ptr..ptr + cap])
}

fn pack_soa_batch(
    instance: &mut WasmModInstance,
    query: &mut bevy_ecs::prelude::Query<FilteredEntityMut>,
    batch_entities: &[Entity],
    wants_entity: bool,
    cols: &[ResolvedColumn],
    event_bytes_len: usize,
) -> bool {
    let scratch_ptr = instance.scratch_ptr as usize;
    let scratch_cap = instance.scratch_cap as usize;
    let WasmModInstance { store, memory, .. } = &mut *instance;
    let mem = memory.data_mut(&mut *store);
    if scratch_ptr + scratch_cap > mem.len() || scratch_cap < size_of::<BatchHeader>() {
        return false;
    }
    let buf = &mut mem[scratch_ptr..scratch_ptr + scratch_cap];
    let mut cursor = align_up(size_of::<BatchHeader>(), SCRATCH_ALIGNMENT);

    let entities_offset = if wants_entity {
        let off = cursor;
        let bytes_needed = batch_entities.len() * size_of::<EntityId>();
        if off + bytes_needed > buf.len() {
            return false;
        }
        for (row, &entity) in batch_entities.iter().enumerate() {
            let id = EntityId(entity.to_bits());
            let pos = off + row * size_of::<EntityId>();
            buf[pos..pos + size_of::<EntityId>()].copy_from_slice(bytemuck::bytes_of(&id));
        }
        cursor = align_up(off + bytes_needed, SCRATCH_ALIGNMENT);
        off as u32
    } else {
        0
    };

    let mut header = BatchHeader {
        entity_count: batch_entities.len() as u32,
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
        let stride = col.layout.size();
        if col.is_zst || stride == 0 {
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
        let col_bytes = batch_entities.len() * stride;
        if col_offset + col_bytes > buf.len() {
            return false;
        }
        for (row, &entity) in batch_entities.iter().enumerate() {
            if let Ok(entity_mut) = query.get_mut(entity)
                && let Some(ptr) = entity_mut.get_by_id(col.component_id)
            {
                let src = unsafe { std::slice::from_raw_parts(ptr.as_ptr(), stride) };
                let dst_pos = col_offset + row * stride;
                buf[dst_pos..dst_pos + stride].copy_from_slice(src);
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

fn writeback_soa_batch(
    instance: &mut WasmModInstance,
    query: &mut bevy_ecs::prelude::Query<FilteredEntityMut>,
    batch_entities: &[Entity],
    cols: &[ResolvedColumn],
) {
    let scratch_ptr = instance.scratch_ptr as usize;
    let scratch_cap = instance.scratch_cap as usize;
    let WasmModInstance { store, memory, .. } = &*instance;
    let mem = memory.data(store);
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
        if col.mode != COLUMN_ACCESS_WRITE || col.is_zst || desc.stride == 0 {
            continue;
        }
        let stride = desc.stride as usize;
        let col_offset = desc.offset as usize;
        if col_offset + batch_entities.len() * stride > buf.len() {
            continue;
        }
        for (row, &entity) in batch_entities.iter().enumerate() {
            if let Ok(mut entity_mut) = query.get_mut(entity)
                && let Some(mut mut_untyped) = entity_mut.get_mut_by_id(col.component_id)
            {
                let src_pos = col_offset + row * stride;
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        buf[src_pos..src_pos + stride].as_ptr(),
                        mut_untyped.as_mut().as_ptr(),
                        stride,
                    );
                }
            }
        }
    }
}

fn drain_guest_commands(
    instance: &mut WasmModInstance,
    cmd_len: u32,
    commands: &mut Commands,
    message_bus: &mut DynamicMessageBus,
    pending_world: &mut PendingWorldCommands,
    registry: &ComponentRegistry,
) {
    let _zone = vox_tracy::zone_span("wasm_ecs_drain_cmds");

    let mut voxel_edits = std::mem::take(&mut instance.store.data_mut().queued_voxel_edits);
    if !voxel_edits.is_empty() {
        voxel_edits.truncate(MAX_VOXEL_MUTATIONS_PER_TICK);
        for (coord, block_id) in voxel_edits {
            pending_world.push_block_edit(coord, block_id, vox_mod_abi::EDIT_CAUSE_SCRIPT);
        }
    }
    let radial_impulses = std::mem::take(&mut instance.store.data_mut().queued_radial_impulses);
    if !radial_impulses.is_empty() {
        pending_world.radial_impulses.extend(radial_impulses);
    }
    let detonations = std::mem::take(&mut instance.store.data_mut().queued_detonations);
    if !detonations.is_empty() {
        pending_world.detonations.extend(detonations);
    }
    pending_world
        .particle_spawns
        .append(&mut instance.store.data_mut().queued_particle_spawns);
    pending_world
        .audio_requests
        .append(&mut instance.store.data_mut().queued_audio_requests);
    let structure_spawns = std::mem::take(&mut instance.store.data_mut().queued_structure_spawns);
    if !structure_spawns.is_empty() {
        pending_world.structure_spawns.extend(structure_spawns);
    }
    let nav_requests = std::mem::take(&mut instance.store.data_mut().queued_nav_requests);
    if !nav_requests.is_empty() {
        pending_world.nav_requests.extend(nav_requests);
    }
    let nav_reservations = std::mem::take(&mut instance.store.data_mut().queued_nav_reservations);
    if !nav_reservations.is_empty() {
        pending_world.nav_reservations.extend(nav_reservations);
    }
    let nav_releases = std::mem::take(&mut instance.store.data_mut().queued_nav_releases);
    if !nav_releases.is_empty() {
        pending_world.nav_releases.extend(nav_releases);
    }

    let mut flushed = std::mem::take(&mut instance.store.data_mut().flushed_cmd_bytes);
    let tail_len = (cmd_len as usize).min(instance.cmd_cap as usize);
    if flushed.is_empty() && tail_len == 0 {
        return;
    }

    let cmd_ptr = instance.cmd_ptr as usize;
    let WasmModInstance { store, memory, .. } = &*instance;
    let mem = memory.data(store);
    if tail_len > 0 && cmd_ptr + tail_len <= mem.len() {
        flushed.extend_from_slice(&mem[cmd_ptr..cmd_ptr + tail_len]);
    }
    if flushed.is_empty() {
        return;
    }

    let local_components = instance.store.data().local_to_global_component.clone();
    let local_messages = instance.store.data().local_to_global_message.clone();
    let mut parsed_ops: Vec<ParsedCommand> = Vec::new();
    let mut mob_spawns_requested = 0usize;
    let mut cursor = 0usize;
    let header_size = size_of::<CommandHeader>();

    while cursor + header_size <= flushed.len() && parsed_ops.len() < MAX_COMMANDS_PER_TICK {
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

        match header.opcode {
            CMD_OP_SPAWN => parsed_ops.push(ParsedCommand::Spawn {
                temp_id: header.target_entity,
            }),
            CMD_OP_SPAWN_MOB => {
                if payload.len() == size_of::<vox_mod_abi::AbiSpawnMobParams>() {
                    mob_spawns_requested += 1;
                    parsed_ops.push(ParsedCommand::SpawnMob {
                        temp_id: header.target_entity,
                        params: bytemuck::pod_read_unaligned(payload),
                        is_over_module_limit: mob_spawns_requested > MAX_MOB_SPAWNS_PER_RUN,
                    });
                }
            }
            CMD_OP_DESPAWN => parsed_ops.push(ParsedCommand::Despawn {
                target_kind: header.target_kind,
                target_id: header.target_entity,
            }),
            CMD_OP_INSERT => {
                if let Some(reg) = local_components.get(&header.component_or_message_handle)
                    && payload.len() == reg.layout.size()
                    && registry.by_id(reg.component_id).is_some()
                {
                    parsed_ops.push(ParsedCommand::Insert {
                        target_kind: header.target_kind,
                        target_id: header.target_entity,
                        component_id: reg.component_id,
                        layout: reg.layout,
                        bytes: payload.to_vec(),
                    });
                }
            }
            CMD_OP_REMOVE => {
                if let Some(reg) = local_components.get(&header.component_or_message_handle) {
                    parsed_ops.push(ParsedCommand::Remove {
                        target_kind: header.target_kind,
                        target_id: header.target_entity,
                        component_id: reg.component_id,
                    });
                }
            }
            CMD_OP_EMIT_MESSAGE => {
                if let Some(&global_msg) = local_messages.get(&header.component_or_message_handle) {
                    message_bus.push_next(global_msg, payload);
                }
            }
            CMD_OP_QUEUE_VOXEL_EDIT => {
                if payload.len() == size_of::<VoxelCoordBatchEntry>() {
                    let entry: VoxelCoordBatchEntry = bytemuck::pod_read_unaligned(payload);
                    if pending_world.block_edit_requests.len() < MAX_VOXEL_MUTATIONS_PER_TICK {
                        pending_world.push_block_edit(
                            [entry.x, entry.y, entry.z],
                            header.component_or_message_handle,
                            vox_mod_abi::EDIT_CAUSE_SCRIPT,
                        );
                    }
                }
            }
            _ => {}
        }
    }

    if parsed_ops.is_empty() {
        return;
    }

    commands.queue(move |world: &mut World| {
        let mut temp_entities: HashMap<u64, Entity> = HashMap::new();
        for op in parsed_ops {
            match op {
                ParsedCommand::Spawn { temp_id } => {
                    let entity = world.spawn_empty().id();
                    temp_entities.insert(temp_id, entity);
                }
                ParsedCommand::SpawnMob {
                    temp_id,
                    params,
                    is_over_module_limit,
                } => match spawn_requested_mob(world, &params, is_over_module_limit) {
                    Ok(entity) => {
                        temp_entities.insert(temp_id, entity);
                    }
                    Err(reason) => refuse_mob_spawn(world, &params, reason),
                },
                ParsedCommand::Despawn {
                    target_kind,
                    target_id,
                } => {
                    if let Some(entity) =
                        resolve_target_entity(world, &temp_entities, target_kind, target_id)
                    {
                        let _ = world.despawn(entity);
                    }
                }
                ParsedCommand::Insert {
                    target_kind,
                    target_id,
                    component_id,
                    layout,
                    bytes,
                } => {
                    if let Some(entity) =
                        resolve_target_entity(world, &temp_entities, target_kind, target_id)
                        && let Ok(mut entity_mut) = world.get_entity_mut(entity)
                    {
                        let aligned = AlignedRawBytes::new(layout, &bytes);
                        unsafe {
                            let owning = aligned.into_owning_ptr();
                            entity_mut.insert_by_id(component_id, owning);
                        }
                    }
                }
                ParsedCommand::Remove {
                    target_kind,
                    target_id,
                    component_id,
                } => {
                    if let Some(entity) =
                        resolve_target_entity(world, &temp_entities, target_kind, target_id)
                        && let Ok(mut entity_mut) = world.get_entity_mut(entity)
                    {
                        entity_mut.remove_by_id(component_id);
                    }
                }
            }
        }
    });
}

enum ParsedCommand {
    Spawn {
        temp_id: u64,
    },
    SpawnMob {
        temp_id: u64,
        params: vox_mod_abi::AbiSpawnMobParams,
        is_over_module_limit: bool,
    },
    Despawn {
        target_kind: u8,
        target_id: u64,
    },
    Insert {
        target_kind: u8,
        target_id: u64,
        component_id: ComponentId,
        layout: Layout,
        bytes: Vec<u8>,
    },
    Remove {
        target_kind: u8,
        target_id: u64,
        component_id: ComponentId,
    },
}

fn spawn_requested_mob(
    world: &mut World,
    params: &vox_mod_abi::AbiSpawnMobParams,
    is_over_module_limit: bool,
) -> Result<Entity, u32> {
    if is_over_module_limit {
        return Err(vox_mod_abi::MOB_SPAWN_REFUSED_MODULE_LIMIT);
    }
    let catalog = world.resource::<crate::mob::MobSpeciesCatalog>();
    let Some(species_id) = catalog.species_id_by_name_hash(params.species_name_hash) else {
        return Err(vox_mod_abi::MOB_SPAWN_REFUSED_UNKNOWN_SPECIES);
    };
    let Some(spec) = catalog.get(species_id) else {
        return Err(vox_mod_abi::MOB_SPAWN_REFUSED_UNKNOWN_SPECIES);
    };
    let feet_position = Vec3::from_array(params.position);
    let half_height = spec.half_extents.y;
    let fluid = world
        .get_resource::<crate::ecs::FluidHandle>()
        .map(|handle| handle.0.as_ref());
    if !feet_position.is_finite()
        || !spec.can_spawn_at(feet_position.floor().as_ivec3().to_array(), fluid)
    {
        return Err(vox_mod_abi::MOB_SPAWN_REFUSED_HABITAT);
    }
    let max_active = world.resource::<crate::mob::MobSpawnerState>().max_active;
    let active_mobs = world
        .query_filtered::<(), With<crate::mob::MobSpeciesId>>()
        .iter(world)
        .count();
    if active_mobs >= max_active {
        return Err(vox_mod_abi::MOB_SPAWN_REFUSED_WORLD_LIMIT);
    }
    crate::mob::spawn_mob(
        world,
        crate::mob::MobSpawnRequest {
            species_id,
            position: feet_position + Vec3::Y * half_height,
            yaw_radians: params.yaw_radians,
            vitals: crate::mob::MobVitals {
                ai_phase: (active_mobs % 6) as u16,
                ..Default::default()
            },
            age_seconds: (params.age_seconds >= 0.0).then_some(params.age_seconds),
            mother: None,
            cause: vox_mod_abi::MOB_SPAWN_CAUSE_SCRIPT,
        },
    )
    .ok_or(vox_mod_abi::MOB_SPAWN_REFUSED_UNKNOWN_SPECIES)
}

fn refuse_mob_spawn(world: &mut World, params: &vox_mod_abi::AbiSpawnMobParams, reason: u32) {
    tracing::warn!(
        "nascimento de mob recusado: espécie {:#018x}, posição {:?}, motivo {reason}",
        params.species_name_hash,
        params.position,
    );
    crate::mob_lifecycle::emit_mob_message(
        world,
        vox_mod_abi::MESSAGE_MOB_SPAWN_REFUSED,
        &vox_mod_abi::MobSpawnRefusedMessage {
            species_name_hash: params.species_name_hash,
            position: params.position,
            reason,
        },
    );
}

fn resolve_target_entity(
    world: &World,
    temp_entities: &HashMap<u64, Entity>,
    target_kind: u8,
    target_id: u64,
) -> Option<Entity> {
    if target_kind == ENTITY_TARGET_TEMP {
        return temp_entities.get(&target_id).copied();
    }
    let entity = Entity::try_from_bits(target_id)?;
    if world.entities().contains(entity) {
        Some(entity)
    } else {
        None
    }
}

pub(crate) struct AlignedRawBytes {
    ptr: NonNull<u8>,
    layout: Layout,
}

impl AlignedRawBytes {
    pub(crate) fn new(layout: Layout, bytes: &[u8]) -> Self {
        if layout.size() == 0 {
            return Self {
                ptr: NonNull::dangling(),
                layout,
            };
        }
        let raw = unsafe { alloc(layout) };
        let ptr = NonNull::new(raw).expect("falha de alocacao AlignedRawBytes");
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.as_ptr(), layout.size());
        }
        Self { ptr, layout }
    }

    pub(crate) unsafe fn into_owning_ptr<'a>(self) -> OwningPtr<'a> {
        let ptr = self.ptr;
        std::mem::forget(self);
        unsafe { OwningPtr::new(ptr) }
    }
}

impl Drop for AlignedRawBytes {
    fn drop(&mut self) {
        if self.layout.size() > 0 {
            unsafe {
                dealloc(self.ptr.as_ptr(), self.layout);
            }
        }
    }
}

fn quarantine_mod(instance: &mut WasmModInstance, system_id: u32, reason: &str) {
    instance.quarantined = true;
    instance.quarantine_reason = Some(reason.to_owned());
    error!(
        "WASM ECS: modulo '{}:{}' colocado em quarentena no system_id={}: {}",
        instance.mod_id, instance.module_name, system_id, reason
    );
}

fn call_u32_export(
    instance: &wasmtime::Instance,
    store: &mut Store<WasmEcsHostState>,
    label: &str,
    export_name: &'static str,
) -> Result<u32, WasmEcsError> {
    let func = instance
        .get_typed_func::<(), u32>(&mut *store, export_name)
        .map_err(|error| WasmEcsError::InvalidExport {
            module: label.to_owned(),
            export: export_name,
            details: error.to_string(),
        })?;
    func.call(&mut *store, ())
        .map_err(|error| WasmEcsError::InitFailed {
            module: label.to_owned(),
            message: error.to_string(),
        })
}

fn validate_buffer_range(
    label: &str,
    name: &'static str,
    ptr: u32,
    cap: u32,
    align: usize,
    mem_len: usize,
) -> Result<(), WasmEcsError> {
    if !(ptr as usize).is_multiple_of(align) {
        return Err(WasmEcsError::InvalidExport {
            module: label.to_owned(),
            export: name,
            details: format!("ponteiro 0x{:X} nao alinhado a {} bytes", ptr, align),
        });
    }
    let end = (ptr as usize).saturating_add(cap as usize);
    if end > mem_len {
        return Err(WasmEcsError::InvalidExport {
            module: label.to_owned(),
            export: name,
            details: format!(
                "intervalo {}..{} excede memoria linear ({})",
                ptr, end, mem_len
            ),
        });
    }
    Ok(())
}

fn validate_host_no_aliasing(cols: &[ResolvedColumn]) -> Result<(), String> {
    let mut writes = HashSet::new();
    let mut reads = HashSet::new();
    for col in cols {
        match col.mode {
            COLUMN_ACCESS_WRITE => {
                if !writes.insert(col.component_id) || reads.contains(&col.component_id) {
                    return Err(format!(
                        "conflito de aliasing na query para component_id {:?}",
                        col.component_id
                    ));
                }
            }
            COLUMN_ACCESS_READ => {
                if writes.contains(&col.component_id) {
                    return Err(format!(
                        "conflito de aliasing na query para component_id {:?}",
                        col.component_id
                    ));
                }
                reads.insert(col.component_id);
            }
            _ => {}
        }
    }
    Ok(())
}

fn register_ecs_host_functions(
    linker: &mut Linker<WasmEcsHostState>,
) -> Result<(), wasmtime::Error> {
    register_schema_host_functions(linker)?;
    register_asset_and_command_host_functions(linker)?;
    register_voxel_and_fluid_host_functions(linker)?;
    register_entity_and_block_host_functions(linker)?;
    register_spatial_voxel_host_functions(linker)?;
    register_spatial_entity_host_functions(linker)?;
    register_audio_host_functions(linker)?;
    register_nav_and_world_host_functions(linker)?;
    register_guard_and_sampler_host_functions(linker)?;
    Ok(())
}

fn register_schema_host_functions(
    linker: &mut Linker<WasmEcsHostState>,
) -> Result<(), wasmtime::Error> {
    linker.func_wrap(
        "engine",
        "register_component",
        |mut caller: Caller<'_, WasmEcsHostState>,
         name_ptr: u32,
         name_len: u32,
         size: u32,
         align: u32|
         -> u32 {
            let Some(name) = read_guest_utf8(&mut caller, name_ptr, name_len, MAX_WASM_KEY_BYTES)
            else {
                return 0;
            };
            let state = caller.data_mut();
            if let Some(idx) = state
                .pending_components
                .iter()
                .position(|decl| decl.name == name)
            {
                return idx as u32 + 1;
            }
            if !state.init_phase {
                warn!(
                    "[wasm-ecs:{}] register_component('{}') chamado fora de mod_init",
                    state.module_label, name
                );
                return 0;
            }
            state.pending_components.push(PendingComponentDecl {
                name,
                size: size as usize,
                align: align as usize,
            });
            state.pending_components.len() as u32
        },
    )?;

    linker.func_wrap(
        "engine",
        "register_message",
        |mut caller: Caller<'_, WasmEcsHostState>,
         name_ptr: u32,
         name_len: u32,
         size: u32,
         align: u32|
         -> u32 {
            let Some(name) = read_guest_utf8(&mut caller, name_ptr, name_len, MAX_WASM_KEY_BYTES)
            else {
                return 0;
            };
            let state = caller.data_mut();
            if let Some(idx) = state
                .pending_messages
                .iter()
                .position(|decl| decl.name == name)
            {
                return idx as u32 + 1;
            }
            if !state.init_phase {
                warn!(
                    "[wasm-ecs:{}] register_message('{}') chamado fora de mod_init",
                    state.module_label, name
                );
                return 0;
            }
            state.pending_messages.push(PendingMessageDecl {
                name,
                size: size as usize,
                align: align as usize,
            });
            state.pending_messages.len() as u32
        },
    )?;

    linker.func_wrap(
        "engine",
        "register_system",
        |mut caller: Caller<'_, WasmEcsHostState>,
         system_id: u32,
         stage_id: u32,
         tick_period: u32,
         tick_phase: u32,
         wants_entity: u32,
         cols_ptr: u32,
         cols_len: u32,
         msg_reads_ptr: u32,
         msg_reads_len: u32| {
            let mut columns = Vec::new();
            if cols_len > 0 && (cols_len as usize) <= MAX_QUERY_COLUMNS {
                if let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) {
                    let start = cols_ptr as usize;
                    let byte_len = (cols_len as usize) * size_of::<vox_mod_abi::ColumnAccess>();
                    if let Some(slice) = memory.data(&caller).get(start..start + byte_len) {
                        for chunk in slice.chunks_exact(size_of::<vox_mod_abi::ColumnAccess>()) {
                            let access: vox_mod_abi::ColumnAccess =
                                bytemuck::pod_read_unaligned(chunk);
                            columns.push(PendingColumnDecl {
                                local_component_handle: access.component_handle,
                                mode: access.mode,
                            });
                        }
                    }
                }
            }
            let mut msg_reads = Vec::new();
            if msg_reads_len > 0 && msg_reads_len <= 64 {
                if let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) {
                    let start = msg_reads_ptr as usize;
                    let byte_len = (msg_reads_len as usize) * size_of::<u32>();
                    if let Some(slice) = memory.data(&caller).get(start..start + byte_len) {
                        for chunk in slice.as_chunks::<4>().0 {
                            msg_reads.push(u32::from_le_bytes(*chunk));
                        }
                    }
                }
            }
            caller.data_mut().pending_systems.push(PendingSystemDecl {
                system_id,
                stage_id,
                tick_period,
                tick_phase,
                wants_entity: wants_entity != 0,
                columns,
                msg_reads,
            });
        },
    )?;

    linker.func_wrap(
        "engine",
        "register_event_routes",
        |mut caller: Caller<'_, WasmEcsHostState>,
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
                            let rule: EventRouteRule = bytemuck::pod_read_unaligned(chunk);
                            rules.push(rule);
                        }
                    }
                }
            }
            if !caller.data().init_phase {
                return;
            }
            caller
                .data_mut()
                .pending_event_routes
                .insert(system_id, PendingEventRouteDecl { flags, rules });
        },
    )?;
    Ok(())
}

fn register_asset_and_command_host_functions(
    linker: &mut Linker<WasmEcsHostState>,
) -> Result<(), wasmtime::Error> {
    linker.func_wrap(
        "engine",
        "resolve_block_id",
        |mut caller: Caller<'_, WasmEcsHostState>, name_ptr: u32, name_len: u32| -> u32 {
            let Some(name) = read_guest_utf8(&mut caller, name_ptr, name_len, MAX_WASM_KEY_BYTES)
            else {
                return INVALID_BLOCK_ID;
            };
            caller
                .data()
                .block_names
                .get(&name)
                .copied()
                .unwrap_or(INVALID_BLOCK_ID)
        },
    )?;

    linker.func_wrap(
        "engine",
        "resolve_structure_id",
        |mut caller: Caller<'_, WasmEcsHostState>, name_ptr: u32, name_len: u32| -> u32 {
            let Some(name) = read_guest_utf8(&mut caller, name_ptr, name_len, MAX_WASM_KEY_BYTES)
            else {
                return INVALID_STRUCTURE_ID;
            };
            caller
                .data()
                .structure_names
                .get(&name)
                .copied()
                .unwrap_or(INVALID_STRUCTURE_ID)
        },
    )?;

    linker.func_wrap(
        "engine",
        "flush_commands",
        |mut caller: Caller<'_, WasmEcsHostState>, cmd_len: u32| -> u32 {
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let len = cmd_len as usize;
            if len == 0 {
                return 1;
            }
            if caller.data().flushed_cmd_bytes.len() + len > MAX_COMMANDS_PER_TICK * 64 {
                return 0;
            }
            if let Some(cmd_ptr_fn) = caller
                .get_export("mod_cmd_ptr")
                .and_then(|e| e.into_func())
                .and_then(|f| f.typed::<(), u32>(&caller).ok())
            {
                if let Ok(cmd_ptr) = cmd_ptr_fn.call(&mut caller, ()) {
                    let start = cmd_ptr as usize;
                    let end = start.saturating_add(len);
                    let bytes = memory.data(&caller).get(start..end).map(|s| s.to_vec());
                    if let Some(b) = bytes {
                        caller.data_mut().flushed_cmd_bytes.extend_from_slice(&b);
                        return 1;
                    }
                }
            }
            0
        },
    )?;
    Ok(())
}

fn register_voxel_and_fluid_host_functions(
    linker: &mut Linker<WasmEcsHostState>,
) -> Result<(), wasmtime::Error> {
    linker.func_wrap(
        "engine",
        "voxel_get_block",
        |caller: Caller<'_, WasmEcsHostState>, x: i32, y: i32, z: i32| -> u32 {
            let Some(mirror) = caller.data().mirror.as_ref() else {
                return INVALID_BLOCK_ID;
            };
            mirror
                .read()
                .voxel_get([x, y, z])
                .map(|sample| u32::from(sample.block_id))
                .unwrap_or(INVALID_BLOCK_ID)
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_get_provenance",
        |caller: Caller<'_, WasmEcsHostState>, x: i32, y: i32, z: i32| -> u32 {
            let mut mask = 0u32;
            if caller
                .data()
                .provenance_snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.is_player_built([x, y, z]))
            {
                mask |= vox_mod_abi::VOXEL_PROVENANCE_PLAYER_BUILT;
            }
            if let Some(shared) = caller.data().structure_protection.as_ref()
                && let Some(protection) = shared.multiblock.lock().structure_at_voxel([x, y, z])
            {
                mask |= vox_mod_abi::VOXEL_PROVENANCE_STRUCTURE;
                if protection.is_weathering {
                    mask |= vox_mod_abi::VOXEL_PROVENANCE_STRUCTURE_WEATHERING;
                }
            }
            mask
        },
    )?;

    linker.func_wrap(
        "engine",
        "world_fluid_get",
        |mut caller: Caller<'_, WasmEcsHostState>,
         x: i32,
         y: i32,
         z: i32,
         out_ptr: u32|
         -> u32 {
            let Some(fluid) = caller.data().fluid.clone() else {
                return 0;
            };
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let sample = fluid.sample_at([x, y, z]);
            let fx = (sample.flow_xz[0] * 127.0).clamp(-127.0, 127.0) as i16;
            let fz = (sample.flow_xz[1] * 127.0).clamp(-127.0, 127.0) as i16;
            let abi = vox_mod_abi::AbiFluidSample {
                fluid_id: sample.fluid_id as u32,
                mass: sample.mass as u32,
                body_id: sample.body_id,
                flow_packed: ((fx as u16) as u32) | (((fz as u16) as u32) << 16),
            };
            let start = out_ptr as usize;
            let end = start.saturating_add(std::mem::size_of::<vox_mod_abi::AbiFluidSample>());
            let Some(dst) = memory.data_mut(&mut caller).get_mut(start..end) else {
                return 0;
            };
            dst.copy_from_slice(bytemuck::bytes_of(&abi));
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "world_wind_sample",
        |mut caller: Caller<'_, WasmEcsHostState>,
         x: f32,
         y: f32,
         z: f32,
         out_ptr: u32|
         -> u32 {
            let position = Vec3::new(x, y, z);
            if !position.is_finite() {
                return 0;
            }
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let wind = caller.data().wind.wind_at(position);
            let sample = vox_mod_abi::AbiWindSample {
                velocity: wind.velocity.to_array(),
                free_speed: wind.free_speed,
            };
            let bytes = bytemuck::bytes_of(&sample);
            let start = out_ptr as usize;
            let end = start.saturating_add(bytes.len());
            let Some(target) = memory.data_mut(&mut caller).get_mut(start..end) else {
                return 0;
            };
            target.copy_from_slice(bytes);
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "world_fluid_add_mass",
        |caller: Caller<'_, WasmEcsHostState>,
         x: i32,
         y: i32,
         z: i32,
         fluid_id: u32,
         delta_mass: i32|
         -> i32 {
            let Some(fluid) = caller.data().fluid.as_ref() else {
                return 0;
            };
            fluid.enqueue_add_mass([x, y, z], fluid_id as u8, delta_mass);
            delta_mass
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_get_blocks_batch",
        |mut caller: Caller<'_, WasmEcsHostState>,
         coords_ptr: u32,
         out_ids_ptr: u32,
         count: u32|
         -> u32 {
            let n = (count as usize).min(MAX_BATCH_VOXEL_READS);
            if n == 0 {
                return 0;
            }
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let Some(mirror) = caller.data().mirror.clone() else {
                return 0;
            };
            let coords_start = coords_ptr as usize;
            let coords_bytes = n * size_of::<VoxelCoordBatchEntry>();
            let coords_vec: Vec<VoxelCoordBatchEntry> = {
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
                let guard = mirror.read();
                coords_vec
                    .iter()
                    .map(|c| {
                        guard
                            .voxel_get([c.x, c.y, c.z])
                            .map(|sample| u32::from(sample.block_id))
                            .unwrap_or(INVALID_BLOCK_ID)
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
        |caller: Caller<'_, WasmEcsHostState>, x: i32, z: i32, y_from: i32| -> i32 {
            let Some(mirror) = caller.data().mirror.as_ref() else {
                return INVALID_SURFACE_Y;
            };
            mirror
                .read()
                .column_ground(x, z, y_from)
                .unwrap_or(INVALID_SURFACE_Y)
        },
    )?;
    Ok(())
}

fn register_entity_and_block_host_functions(
    linker: &mut Linker<WasmEcsHostState>,
) -> Result<(), wasmtime::Error> {
    linker.func_wrap(
        "engine",
        "voxel_get_entity",
        |caller: Caller<'_, WasmEcsHostState>, x: i32, y: i32, z: i32| -> u64 {
            let Some(ptr) = caller.data().voxel_entity_snapshot else {
                return INVALID_ENTITY_BITS;
            };
            let index = unsafe { &*ptr };
            index
                .get([x, y, z])
                .map(Entity::to_bits)
                .unwrap_or(INVALID_ENTITY_BITS)
        },
    )?;

    linker.func_wrap(
        "engine",
        "structure_get_entity",
        |caller: Caller<'_, WasmEcsHostState>,
         instance_index: u32,
         instance_generation: u32|
         -> u64 {
            let Some(ptr) = caller.data().structure_entity_snapshot else {
                return INVALID_ENTITY_BITS;
            };
            let index = unsafe { &*ptr };
            index
                .get(instance_index, instance_generation)
                .map(Entity::to_bits)
                .unwrap_or(INVALID_ENTITY_BITS)
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_queue_set_block",
        |mut caller: Caller<'_, WasmEcsHostState>, x: i32, y: i32, z: i32, block_id: u32| -> u32 {
            let edits = &mut caller.data_mut().queued_voxel_edits;
            if edits.len() >= MAX_VOXEL_MUTATIONS_PER_TICK {
                return 0;
            }
            edits.push(([x, y, z], block_id));
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_block_has_tag",
        |caller: Caller<'_, WasmEcsHostState>, block_id: u32, tag_hash: u64| -> u32 {
            let has_tag = caller
                .data()
                .block_tags
                .get(&tag_hash)
                .is_some_and(|list| list.binary_search(&block_id).is_ok());
            u32::from(has_tag)
        },
    )?;
    Ok(())
}

fn register_spatial_voxel_host_functions(
    linker: &mut Linker<WasmEcsHostState>,
) -> Result<(), wasmtime::Error> {
    linker.func_wrap(
        "engine",
        "voxel_find_nearest_with_tag",
        |mut caller: Caller<'_, WasmEcsHostState>,
         x: i32,
         y: i32,
         z: i32,
         radius_xz: i32,
         radius_y: i32,
         tag_hash: u64,
         clearance_height: i32,
         out_coord_ptr: u32|
         -> u32 {
            let rxz = radius_xz.clamp(0, 24);
            let ry = radius_y.clamp(0, 12);
            let clearance = clearance_height.clamp(0, 4);
            let Some(mirror) = caller.data().mirror.clone() else {
                return 0;
            };
            let Some(tag_blocks) = caller.data().block_tags.get(&tag_hash).cloned() else {
                return 0;
            };
            if tag_blocks.is_empty() {
                return 0;
            }
            let found = {
                let guard = mirror.read();
                let mut best: Option<(i32, [i32; 3])> = None;
                for dx in -rxz..=rxz {
                    for dz in -rxz..=rxz {
                        for dy in -ry..=ry {
                            let coord = [x + dx, y + dy, z + dz];
                            let Some(sample) = guard.voxel_get(coord) else {
                                continue;
                            };
                            if tag_blocks.binary_search(&u32::from(sample.block_id)).is_err() {
                                continue;
                            }
                            let mut clear = true;
                            for step in 1..=clearance {
                                let above = [coord[0], coord[1] + step, coord[2]];
                                if guard
                                    .voxel_get(above)
                                    .is_none_or(|sample| sample.solid)
                                {
                                    clear = false;
                                    break;
                                }
                            }
                            if !clear {
                                continue;
                            }
                            let dist_sq = dx * dx + dy * dy + dz * dz;
                            if best.is_none_or(|(best_sq, _)| dist_sq < best_sq) {
                                best = Some((dist_sq, coord));
                            }
                        }
                    }
                }
                best.map(|(_, coord)| coord)
            };
            let Some(coord) = found else {
                return 0;
            };
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let start = out_coord_ptr as usize;
            let mem = memory.data_mut(&mut caller);
            if start + 12 > mem.len() {
                return 0;
            }
            mem[start..start + 12].copy_from_slice(bytemuck::bytes_of(&coord));
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_count_with_tag_in_box",
        |caller: Caller<'_, WasmEcsHostState>,
         min_x: i32,
         min_y: i32,
         min_z: i32,
         max_x: i32,
         max_y: i32,
         max_z: i32,
         tag_hash: u64|
         -> u32 {
            let (lx, hx) = (min_x.min(max_x), min_x.max(max_x));
            let (ly, hy) = (min_y.min(max_y), min_y.max(max_y));
            let (lz, hz) = (min_z.min(max_z), min_z.max(max_z));
            let volume = (hx - lx + 1).max(0) as u64
                * (hy - ly + 1).max(0) as u64
                * (hz - lz + 1).max(0) as u64;
            if volume == 0 || volume > 4_096 {
                return 0;
            }
            let Some(mirror) = caller.data().mirror.as_ref() else {
                return 0;
            };
            let Some(tag_blocks) = caller.data().block_tags.get(&tag_hash) else {
                return 0;
            };
            let guard = mirror.read();
            let mut count = 0u32;
            for x in lx..=hx {
                for y in ly..=hy {
                    for z in lz..=hz {
                        if let Some(sample) = guard.voxel_get([x, y, z])
                            && tag_blocks.binary_search(&u32::from(sample.block_id)).is_ok()
                        {
                            count += 1;
                        }
                    }
                }
            }
            count
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_check_clearance",
        |caller: Caller<'_, WasmEcsHostState>,
         x: i32,
         y: i32,
         z: i32,
         size_x: i32,
         size_y: i32,
         size_z: i32,
         replaceable_tag_hash: u64|
         -> u32 {
            if size_x <= 0 || size_y <= 0 || size_z <= 0 {
                return 0;
            }
            let volume = size_x as u64 * size_y as u64 * size_z as u64;
            if volume > 4_096 {
                return 0;
            }
            let Some(mirror) = caller.data().mirror.as_ref() else {
                return 0;
            };
            let replaceable = if replaceable_tag_hash != 0 {
                caller.data().block_tags.get(&replaceable_tag_hash)
            } else {
                None
            };
            let guard = mirror.read();
            for dx in 0..size_x {
                for dy in 0..size_y {
                    for dz in 0..size_z {
                        let Some(sample) = guard.voxel_get([x + dx, y + dy, z + dz]) else {
                            return 0;
                        };
                        let block_id = u32::from(sample.block_id);
                        if block_id == 0 {
                            continue;
                        }
                        let is_replaceable = replaceable
                            .is_some_and(|list| list.binary_search(&block_id).is_ok());
                        if !is_replaceable {
                            return 0;
                        }
                    }
                }
            }
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_raycast",
        |mut caller: Caller<'_, WasmEcsHostState>,
         origin_ptr: u32,
         dir_ptr: u32,
         max_distance: f32,
         out_hit_ptr: u32|
         -> u32 {
            let clamped_dist = max_distance.clamp(0.0, 64.0);
            if clamped_dist <= 0.0 {
                return 0;
            }
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let Some(mirror) = caller.data().mirror.clone() else {
                return 0;
            };
            let (origin, dir) = {
                let data = memory.data(&caller);
                let Some(o_slice) = data.get(origin_ptr as usize..origin_ptr as usize + 12) else {
                    return 0;
                };
                let Some(d_slice) = data.get(dir_ptr as usize..dir_ptr as usize + 12) else {
                    return 0;
                };
                let origin: [f32; 3] = bytemuck::pod_read_unaligned(o_slice);
                let dir: [f32; 3] = bytemuck::pod_read_unaligned(d_slice);
                (origin, dir)
            };
            let hit = {
                let guard = mirror.read();
                raycast_mirror_dda(&guard, origin, dir, clamped_dist)
            };
            let Some(hit) = hit else {
                return 0;
            };
            let start = out_hit_ptr as usize;
            let bytes = bytemuck::bytes_of(&hit);
            let mem = memory.data_mut(&mut caller);
            if start + bytes.len() > mem.len() {
                return 0;
            }
            mem[start..start + bytes.len()].copy_from_slice(bytes);
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "voxel_bfs_connected",
        |mut caller: Caller<'_, WasmEcsHostState>,
         x: i32,
         y: i32,
         z: i32,
         max_nodes: u32,
         filter_kind: u32,
         filter_value: u64,
         out_coords_ptr: u32,
         out_capacity: u32|
         -> u32 {
            let cap = (max_nodes.min(out_capacity) as usize).min(256);
            if cap == 0 {
                return 0;
            }
            let Some(mirror) = caller.data().mirror.clone() else {
                return 0;
            };
            let tag_blocks = if filter_kind == vox_mod_abi::BFS_FILTER_BLOCK_TAG {
                caller.data().block_tags.get(&filter_value).cloned()
            } else {
                None
            };
            let visited = {
                let guard = mirror.read();
                let origin = [x, y, z];
                let Some(origin_sample) = guard.voxel_get(origin) else {
                    return 0;
                };
                let origin_block = u32::from(origin_sample.block_id);
                let matches = |block_id: u32| match filter_kind {
                    vox_mod_abi::BFS_FILTER_SAME_BLOCK => block_id != 0 && block_id == origin_block,
                    vox_mod_abi::BFS_FILTER_BLOCK_ID => block_id == filter_value as u32,
                    vox_mod_abi::BFS_FILTER_BLOCK_TAG => tag_blocks
                        .as_ref()
                        .is_some_and(|list| list.binary_search(&block_id).is_ok()),
                    _ => false,
                };
                if !matches(origin_block) {
                    Vec::new()
                } else {
                    let mut queue = std::collections::VecDeque::new();
                    let mut seen = HashSet::new();
                    let mut out = Vec::with_capacity(cap.min(64));
                    queue.push_back(origin);
                    seen.insert(origin);
                    while let Some(coord) = queue.pop_front() {
                        if out.len() >= cap {
                            break;
                        }
                        out.push(VoxelCoordBatchEntry {
                            x: coord[0],
                            y: coord[1],
                            z: coord[2],
                            padding: 0,
                        });
                        for offset in crate::voxel_types::NEIGHBOR_OFFSETS {
                            let next = [
                                coord[0] + offset[0],
                                coord[1] + offset[1],
                                coord[2] + offset[2],
                            ];
                            if seen.contains(&next) {
                                continue;
                            }
                            if let Some(sample) = guard.voxel_get(next)
                                && matches(u32::from(sample.block_id))
                            {
                                seen.insert(next);
                                queue.push_back(next);
                            }
                        }
                    }
                    out
                }
            };
            if visited.is_empty() {
                return 0;
            }
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let byte_len = visited.len() * size_of::<VoxelCoordBatchEntry>();
            let start = out_coords_ptr as usize;
            let mem = memory.data_mut(&mut caller);
            if start + byte_len > mem.len() {
                return 0;
            }
            for (index, entry) in visited.iter().enumerate() {
                let offset = start + index * size_of::<VoxelCoordBatchEntry>();
                mem[offset..offset + size_of::<VoxelCoordBatchEntry>()]
                    .copy_from_slice(bytemuck::bytes_of(entry));
            }
            visited.len() as u32
        },
    )?;
    Ok(())
}

fn register_spatial_entity_host_functions(
    linker: &mut Linker<WasmEcsHostState>,
) -> Result<(), wasmtime::Error> {
    linker.func_wrap(
        "engine",
        "spatial_query_entities_in_sphere",
        |mut caller: Caller<'_, WasmEcsHostState>,
         center_ptr: u32,
         radius: f32,
         filter_kind: u32,
         filter_value: u64,
         out_hits_ptr: u32,
         out_capacity: u32|
         -> u32 {
            let max_out = (out_capacity as usize).min(64);
            let clamped_radius = radius.clamp(0.0, 64.0);
            if max_out == 0 || clamped_radius <= 0.0 {
                return 0;
            }
            let Some(grid_ptr) = caller.data().spatial_grid_snapshot else {
                return 0;
            };
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let center: [f32; 3] = {
                let Some(slice) = memory
                    .data(&caller)
                    .get(center_ptr as usize..center_ptr as usize + 12)
                else {
                    return 0;
                };
                bytemuck::pod_read_unaligned(slice)
            };
            let hits = unsafe { &*grid_ptr }.query_sphere(
                glam::Vec3::from_array(center),
                clamped_radius,
                crate::spatial_index::SpatialEntityFilter {
                    kind: filter_kind,
                    value: filter_value,
                },
                max_out,
            );
            if hits.is_empty() {
                return 0;
            }
            let stride = size_of::<vox_mod_abi::SpatialEntityHit>();
            let start = out_hits_ptr as usize;
            let mem = memory.data_mut(&mut caller);
            if start + hits.len() * stride > mem.len() {
                return 0;
            }
            for (index, hit) in hits.iter().enumerate() {
                let offset = start + index * stride;
                mem[offset..offset + stride].copy_from_slice(bytemuck::bytes_of(hit));
            }
            hits.len() as u32
        },
    )?;

    linker.func_wrap(
        "engine",
        "spatial_find_nearest_entity",
        |mut caller: Caller<'_, WasmEcsHostState>,
         center_ptr: u32,
         radius: f32,
         filter_kind: u32,
         filter_value: u64,
         out_hit_ptr: u32|
         -> u32 {
            let clamped_radius = radius.clamp(0.0, 64.0);
            if clamped_radius <= 0.0 {
                return 0;
            }
            let Some(grid_ptr) = caller.data().spatial_grid_snapshot else {
                return 0;
            };
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let center: [f32; 3] = {
                let Some(slice) = memory
                    .data(&caller)
                    .get(center_ptr as usize..center_ptr as usize + 12)
                else {
                    return 0;
                };
                bytemuck::pod_read_unaligned(slice)
            };
            let Some(hit) = unsafe { &*grid_ptr }.find_nearest(
                glam::Vec3::from_array(center),
                clamped_radius,
                crate::spatial_index::SpatialEntityFilter {
                    kind: filter_kind,
                    value: filter_value,
                },
            ) else {
                return 0;
            };
            let bytes = bytemuck::bytes_of(&hit);
            let start = out_hit_ptr as usize;
            let mem = memory.data_mut(&mut caller);
            if start + bytes.len() > mem.len() {
                return 0;
            }
            mem[start..start + bytes.len()].copy_from_slice(bytes);
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "spatial_apply_radial_impulse",
        |mut caller: Caller<'_, WasmEcsHostState>,
         center_ptr: u32,
         radius: f32,
         impulse: f32,
         damage: f32|
         -> u32 {
            let clamped_radius = radius.clamp(0.0, 64.0);
            if clamped_radius <= 0.0 {
                return 0;
            }
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let center: [f32; 3] = {
                let Some(slice) = memory
                    .data(&caller)
                    .get(center_ptr as usize..center_ptr as usize + 12)
                else {
                    return 0;
                };
                bytemuck::pod_read_unaligned(slice)
            };
            let queue = &mut caller.data_mut().queued_radial_impulses;
            if queue.len() >= 64 {
                return 0;
            }
            queue.push(crate::ecs::PendingRadialImpulse {
                center,
                radius: clamped_radius,
                impulse,
                damage: damage.max(0.0),
                cause: vox_mod_abi::MOB_DEATH_CAUSE_SCRIPT,
            });
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "particles_emit",
        |mut caller: Caller<'_, WasmEcsHostState>,
         name_ptr: u32,
         name_len: u32,
         position_x: f32,
         position_y: f32,
         position_z: f32,
         velocity_x: f32,
         velocity_y: f32,
         velocity_z: f32,
         count: u32|
         -> u32 {
            let position = [position_x, position_y, position_z];
            let velocity = [velocity_x, velocity_y, velocity_z];
            if position.iter().chain(&velocity).any(|axis| !axis.is_finite()) {
                return 0;
            }
            let Some(name) = read_guest_utf8(&mut caller, name_ptr, name_len, MAX_WASM_KEY_BYTES)
            else {
                return 0;
            };
            let state = caller.data_mut();
            let Some(effect) = state.particle_effects.0.index_of(&name) else {
                return 0;
            };
            let accepted =
                ParticleSpawnRequest::accepted_count(&state.queued_particle_spawns, count);
            if accepted > 0 {
                state.queued_particle_spawns.push(ParticleSpawnRequest {
                    effect,
                    position,
                    velocity: velocity.map(|axis| {
                        axis.clamp(-PARTICLE_SPEED_LIMIT, PARTICLE_SPEED_LIMIT)
                    }),
                    count: accepted,
                });
            }
            accepted
        },
    )?;
    Ok(())
}

fn register_audio_host_functions(
    linker: &mut Linker<WasmEcsHostState>,
) -> Result<(), wasmtime::Error> {
    linker.func_wrap(
        "engine",
        "audio_play",
        |mut caller: Caller<'_, WasmEcsHostState>,
         name_ptr: u32,
         name_len: u32,
         position_x: f32,
         position_y: f32,
         position_z: f32,
         intensity: f32|
         -> u32 {
            let Some(name) = read_guest_utf8(&mut caller, name_ptr, name_len, MAX_WASM_KEY_BYTES)
            else {
                return 0;
            };
            let state = caller.data_mut();
            let Some(sound) = state.audio_catalog.0.sound_index(&name) else {
                return 0;
            };
            u32::from(queue_module_sound(
                &mut state.queued_audio_requests,
                AudioTrigger::Sound(sound),
                [position_x, position_y, position_z],
                intensity,
            ))
        },
    )?;
    linker.func_wrap(
        "engine",
        "audio_trigger_event",
        |mut caller: Caller<'_, WasmEcsHostState>,
         name_ptr: u32,
         name_len: u32,
         target: u32,
         position_x: f32,
         position_y: f32,
         position_z: f32,
         intensity: f32|
         -> u32 {
            let Some(name) = read_guest_utf8(&mut caller, name_ptr, name_len, MAX_WASM_KEY_BYTES)
            else {
                return 0;
            };
            let state = caller.data_mut();
            let Some(event) = state.audio_catalog.0.event_id(&name) else {
                return 0;
            };
            u32::from(queue_module_sound(
                &mut state.queued_audio_requests,
                AudioTrigger::Event { event, target },
                [position_x, position_y, position_z],
                intensity,
            ))
        },
    )?;
    linker.func_wrap(
        "engine",
        "audio_sound_id",
        |mut caller: Caller<'_, WasmEcsHostState>, name_ptr: u32, name_len: u32| -> u32 {
            read_guest_utf8(&mut caller, name_ptr, name_len, MAX_WASM_KEY_BYTES)
                .and_then(|name| caller.data().audio_catalog.0.sound_index(&name))
                .map_or(0, |sound| sound + 1)
        },
    )?;
    linker.func_wrap(
        "engine",
        "audio_zone_id",
        |mut caller: Caller<'_, WasmEcsHostState>, name_ptr: u32, name_len: u32| -> u32 {
            read_guest_utf8(&mut caller, name_ptr, name_len, MAX_WASM_KEY_BYTES)
                .and_then(|name| caller.data().audio_catalog.0.zone_index(&name))
                .map_or(0, |zone| zone + 1)
        },
    )?;
    Ok(())
}

fn register_nav_and_world_host_functions(
    linker: &mut Linker<WasmEcsHostState>,
) -> Result<(), wasmtime::Error> {
    linker.func_wrap(
        "engine",
        "nav_request_path",
        |mut caller: Caller<'_, WasmEcsHostState>,
         entity_bits: u64,
         goal_x: i32,
         goal_y: i32,
         goal_z: i32,
         max_step_up: i32,
         max_safe_drop: i32|
         -> u32 {
            let queue = &mut caller.data_mut().queued_nav_requests;
            if queue.len() >= 64 {
                return 0;
            }
            queue.push(crate::ecs::PendingNavRequest {
                entity_bits,
                goal: [goal_x, goal_y, goal_z],
                max_step_up: max_step_up.clamp(0, 4),
                max_safe_drop: max_safe_drop.clamp(0, 8),
            });
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "nav_compute_context_flee",
        |mut caller: Caller<'_, WasmEcsHostState>,
         origin_ptr: u32,
         threat_ptr: u32,
         max_safe_drop: i32,
         out_dir_ptr: u32|
         -> u32 {
            let Some(mirror) = caller.data().mirror.clone() else {
                return 0;
            };
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let (origin, threat): ([f32; 3], [f32; 3]) = {
                let data = memory.data(&caller);
                let (Some(o_slice), Some(t_slice)) = (
                    data.get(origin_ptr as usize..origin_ptr as usize + 12),
                    data.get(threat_ptr as usize..threat_ptr as usize + 12),
                ) else {
                    return 0;
                };
                (
                    bytemuck::pod_read_unaligned(o_slice),
                    bytemuck::pod_read_unaligned(t_slice),
                )
            };
            let dir = {
                let guard = mirror.read();
                crate::mob_nav::compute_context_flee_2d(
                    glam::Vec3::from_array(origin),
                    glam::Vec3::from_array(threat),
                    &guard,
                    max_safe_drop.clamp(0, 8),
                    &[],
                    0.55,
                )
            };
            let Some(out_slice) = memory
                .data_mut(&mut caller)
                .get_mut(out_dir_ptr as usize..out_dir_ptr as usize + 8)
            else {
                return 0;
            };
            out_slice.copy_from_slice(bytemuck::bytes_of(&dir));
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "nav_reserve_voxel",
        |mut caller: Caller<'_, WasmEcsHostState>,
         entity_bits: u64,
         x: i32,
         y: i32,
         z: i32,
         ttl_ticks: u64|
         -> u32 {
            let queue = &mut caller.data_mut().queued_nav_reservations;
            if queue.len() >= 128 {
                return 0;
            }
            queue.push(crate::ecs::PendingNavReservation {
                entity_bits,
                voxel: [x, y, z],
                ttl_ticks: ttl_ticks.clamp(1, 3600),
            });
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "nav_release_reservations",
        |mut caller: Caller<'_, WasmEcsHostState>, entity_bits: u64| {
            let queue = &mut caller.data_mut().queued_nav_releases;
            if queue.len() < 128 {
                queue.push(entity_bits);
            }
        },
    )?;

    linker.func_wrap(
        "engine",
        "world_spawn_structure",
        |mut caller: Caller<'_, WasmEcsHostState>,
         structure_id: u32,
         anchor_x: i32,
         anchor_y: i32,
         anchor_z: i32,
         rotation_yaw: u32,
         replaceable_tag_hash: u64|
         -> u32 {
            let queue = &mut caller.data_mut().queued_structure_spawns;
            if queue.len() >= 16 {
                return 0;
            }
            queue.push(crate::ecs::PendingStructureSpawn {
                structure_id,
                anchor: [anchor_x, anchor_y, anchor_z],
                rotation_yaw: rotation_yaw & 3,
                instance_seed: ((anchor_x as u32).wrapping_mul(73856093))
                    ^ ((anchor_y as u32).wrapping_mul(19349663))
                    ^ ((anchor_z as u32).wrapping_mul(83492791)),
                replaceable_tag_hash,
                require_clearance: true,
                cause: vox_mod_abi::EDIT_CAUSE_STRUCTURE,
            });
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "world_detonate",
        |mut caller: Caller<'_, WasmEcsHostState>, params_ptr: u32| -> u32 {
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let params: vox_mod_abi::AbiExplosiveParams = {
                let Some(slice) = memory
                    .data(&caller)
                    .get(params_ptr as usize..params_ptr as usize + size_of::<vox_mod_abi::AbiExplosiveParams>())
                else {
                    return 0;
                };
                bytemuck::pod_read_unaligned(slice)
            };
            let queue = &mut caller.data_mut().queued_detonations;
            if queue.len() >= 16 {
                return 0;
            }
            queue.push(crate::voxel_explosion::ExplosionRequest {
                center: params.center,
                power: params.power.clamp(0.0, 32.0),
                radius: params.radius.clamp(0.0, 24.0),
                knockback_impulse: params.knockback_impulse,
                entity_damage: params.entity_damage.max(0.0),
                delay_ticks: 0,
                break_blocks: true,
            });
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "world_time_of_day",
        |caller: Caller<'_, WasmEcsHostState>| -> f32 { caller.data().world_day_fraction },
    )?;

    linker.func_wrap(
        "engine",
        "world_eval_condition",
        |caller: Caller<'_, WasmEcsHostState>, x: i32, y: i32, z: i32, condition_id: u32| -> u32 {
            let Some(cond_ptr) = caller.data().world_conditions_snapshot else {
                return 0;
            };
            let Some(mirror) = caller.data().mirror.as_ref() else {
                return 0;
            };
            let catalog = unsafe { &*cond_ptr };
            let guard = mirror.read();
            u32::from(catalog.evaluate(condition_id, [x, y, z], &guard, &caller.data().block_tags))
        },
    )?;
    Ok(())
}

fn register_guard_and_sampler_host_functions(
    linker: &mut Linker<WasmEcsHostState>,
) -> Result<(), wasmtime::Error> {
    linker.func_wrap(
        "engine",
        "register_edit_guard",
        |mut caller: Caller<'_, WasmEcsHostState>,
         guard_id: u32,
         event_kind: u32,
         rules_ptr: u32,
         rules_len: u32| {
            let mut rules = Vec::new();
            if rules_len > 0 && (rules_len as usize) <= MAX_EVENT_ROUTE_RULES
                && let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory())
            {
                let start = rules_ptr as usize;
                let byte_len = (rules_len as usize) * size_of::<EventRouteRule>();
                if let Some(slice) = memory.data(&caller).get(start..start + byte_len) {
                    for chunk in slice.chunks_exact(size_of::<EventRouteRule>()) {
                        rules.push(bytemuck::pod_read_unaligned(chunk));
                    }
                }
            }
            if !caller.data().init_phase {
                return;
            }
            caller.data_mut().pending_edit_guards.push(PendingEditGuardDecl {
                guard_id,
                event_kind,
                rules,
            });
        },
    )?;

    linker.func_wrap(
        "engine",
        "register_chunk_ticker",
        |mut caller: Caller<'_, WasmEcsHostState>, desc_ptr: u32| {
            if !caller.data().init_phase {
                return;
            }
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return;
            };
            let start = desc_ptr as usize;
            let len = size_of::<vox_mod_abi::ChunkTickerDesc>();
            let Some(slice) = memory.data(&caller).get(start..start + len) else {
                return;
            };
            let desc: vox_mod_abi::ChunkTickerDesc = bytemuck::pod_read_unaligned(slice);
            caller.data_mut().pending_chunk_tickers.push(desc);
        },
    )?;

    linker.func_wrap(
        "engine",
        "sampler_pick_surface_in_chunk",
        |mut caller: Caller<'_, WasmEcsHostState>,
         chunk_x: i32,
         chunk_y: i32,
         chunk_z: i32,
         seed: u64,
         out_ptr: u32|
         -> u32 {
            let Some(mirror) = caller.data().mirror.clone() else {
                return 0;
            };
            let lx = (seed & 31) as u32;
            let lz = ((seed >> 5) & 31) as u32;
            let picked = {
                let guard = mirror.read();
                guard
                    .height_get([chunk_x, chunk_y, chunk_z], lx, lz)
                    .filter(|&y| y != crate::voxel_mirror::MIRROR_HEIGHT_EMPTY)
                    .and_then(|top_y| {
                        let coord = [
                            chunk_x * crate::voxel_types::CHUNK_SIZE + lx as i32,
                            chunk_y * crate::voxel_types::CHUNK_SIZE + top_y as i32,
                            chunk_z * crate::voxel_types::CHUNK_SIZE + lz as i32,
                        ];
                        guard
                            .voxel_get(coord)
                            .map(|sample| [coord[0], coord[1], coord[2], sample.block_id as i32])
                    })
            };
            let Some(result) = picked else {
                return 0;
            };
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let start = out_ptr as usize;
            let mem = memory.data_mut(&mut caller);
            if start + 16 > mem.len() {
                return 0;
            }
            mem[start..start + 16].copy_from_slice(bytemuck::bytes_of(&result));
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "sampler_pick_entity_in_chunk",
        |caller: Caller<'_, WasmEcsHostState>,
         chunk_x: i32,
         chunk_y: i32,
         chunk_z: i32,
         _filter_kind: u32,
         _filter_value: u64,
         seed: u64|
         -> u64 {
            let Some(grid_ptr) = caller.data().spatial_grid_snapshot else {
                return INVALID_ENTITY_BITS;
            };
            let entries = unsafe { &*grid_ptr }.entities_in_chunk([chunk_x, chunk_y, chunk_z]);
            if entries.is_empty() {
                return INVALID_ENTITY_BITS;
            }
            entries[(seed as usize) % entries.len()].entity.to_bits()
        },
    )?;

    linker.func_wrap(
        "engine",
        "sampler_pick_voxel_with_tag",
        |mut caller: Caller<'_, WasmEcsHostState>,
         chunk_x: i32,
         chunk_y: i32,
         chunk_z: i32,
         tag_hash: u64,
         max_tries: u32,
         seed: u64,
         out_coord_ptr: u32|
         -> u32 {
            let tries = max_tries.clamp(1, 64);
            let Some(mirror) = caller.data().mirror.clone() else {
                return 0;
            };
            let Some(tag_blocks) = caller.data().block_tags.get(&tag_hash).cloned() else {
                return 0;
            };
            let found = {
                let guard = mirror.read();
                let mut state = seed.max(1);
                let mut match_coord = None;
                for _ in 0..tries {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    let lx = (state & 31) as i32;
                    let ly = ((state >> 5) & 31) as i32;
                    let lz = ((state >> 10) & 31) as i32;
                    let coord = [
                        chunk_x * crate::voxel_types::CHUNK_SIZE + lx,
                        chunk_y * crate::voxel_types::CHUNK_SIZE + ly,
                        chunk_z * crate::voxel_types::CHUNK_SIZE + lz,
                    ];
                    if let Some(sample) = guard.voxel_get(coord)
                        && tag_blocks.binary_search(&u32::from(sample.block_id)).is_ok()
                    {
                        match_coord = Some(coord);
                        break;
                    }
                }
                match_coord
            };
            let Some(coord) = found else {
                return 0;
            };
            let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                return 0;
            };
            let start = out_coord_ptr as usize;
            let mem = memory.data_mut(&mut caller);
            if start + 12 > mem.len() {
                return 0;
            }
            mem[start..start + 12].copy_from_slice(bytemuck::bytes_of(&coord));
            1
        },
    )?;

    linker.func_wrap(
        "engine",
        "log_message",
        |mut caller: Caller<'_, WasmEcsHostState>, level: u32, msg_ptr: u32, msg_len: u32| {
            let Some(message) = read_guest_utf8(&mut caller, msg_ptr, msg_len, MAX_WASM_LOG_BYTES)
            else {
                return;
            };
            let label = caller.data().module_label.as_ref();
            match level {
                1 => warn!("[wasm-ecs:{}] {}", label, message),
                2 => error!("[wasm-ecs:{}] {}", label, message),
                _ => info!("[wasm-ecs:{}] {}", label, message),
            }
        },
    )?;

    Ok(())
}

pub(crate) fn raycast_mirror_dda(
    mirror: &MirrorManager,
    origin: [f32; 3],
    direction: [f32; 3],
    max_distance: f32,
) -> Option<vox_mod_abi::VoxelRaycastHit> {
    let dir_vec = glam::Vec3::from_array(direction);
    let dir_len = dir_vec.length();
    if dir_len <= 1e-6 {
        return None;
    }
    let dir = (dir_vec / dir_len).to_array();
    let mut voxel = [
        origin[0].floor() as i32,
        origin[1].floor() as i32,
        origin[2].floor() as i32,
    ];
    let step = [
        if dir[0] >= 0.0 { 1 } else { -1 },
        if dir[1] >= 0.0 { 1 } else { -1 },
        if dir[2] >= 0.0 { 1 } else { -1 },
    ];
    let t_delta = [
        if dir[0].abs() > 1e-6 {
            (1.0 / dir[0]).abs()
        } else {
            f32::INFINITY
        },
        if dir[1].abs() > 1e-6 {
            (1.0 / dir[1]).abs()
        } else {
            f32::INFINITY
        },
        if dir[2].abs() > 1e-6 {
            (1.0 / dir[2]).abs()
        } else {
            f32::INFINITY
        },
    ];
    let mut t_max = [
        if dir[0] > 1e-6 {
            ((voxel[0] + 1) as f32 - origin[0]) / dir[0]
        } else if dir[0] < -1e-6 {
            (origin[0] - voxel[0] as f32) / -dir[0]
        } else {
            f32::INFINITY
        },
        if dir[1] > 1e-6 {
            ((voxel[1] + 1) as f32 - origin[1]) / dir[1]
        } else if dir[1] < -1e-6 {
            (origin[1] - voxel[1] as f32) / -dir[1]
        } else {
            f32::INFINITY
        },
        if dir[2] > 1e-6 {
            ((voxel[2] + 1) as f32 - origin[2]) / dir[2]
        } else if dir[2] < -1e-6 {
            (origin[2] - voxel[2] as f32) / -dir[2]
        } else {
            f32::INFINITY
        },
    ];
    let mut normal = [0i32; 3];
    let mut distance = 0.0f32;
    while distance <= max_distance {
        if let Some(sample) = mirror.voxel_get(voxel)
            && sample.solid
        {
            return Some(vox_mod_abi::VoxelRaycastHit {
                hit: 1,
                voxel,
                normal,
                block_id: u32::from(sample.block_id),
            });
        }
        if t_max[0] < t_max[1] && t_max[0] < t_max[2] {
            distance = t_max[0];
            t_max[0] += t_delta[0];
            voxel[0] += step[0];
            normal = [-step[0], 0, 0];
        } else if t_max[1] < t_max[2] {
            distance = t_max[1];
            t_max[1] += t_delta[1];
            voxel[1] += step[1];
            normal = [0, -step[1], 0];
        } else {
            distance = t_max[2];
            t_max[2] += t_delta[2];
            voxel[2] += step[2];
            normal = [0, 0, -step[2]];
        }
    }
    None
}

fn read_guest_utf8(
    caller: &mut Caller<'_, WasmEcsHostState>,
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

const fn align_up(value: usize, align: usize) -> usize {
    (value + (align - 1)) & !(align - 1)
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let array: [u8; 4] = bytes.get(offset..end)?.try_into().ok()?;
    Some(u32::from_le_bytes(array))
}

fn read_i32_le(bytes: &[u8], offset: usize) -> Option<i32> {
    let end = offset.checked_add(4)?;
    let array: [u8; 4] = bytes.get(offset..end)?.try_into().ok()?;
    Some(i32::from_le_bytes(array))
}

fn read_u64_le(bytes: &[u8], offset: usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let array: [u8; 8] = bytes.get(offset..end)?.try_into().ok()?;
    Some(u64::from_le_bytes(array))
}

fn read_i64_le(bytes: &[u8], offset: usize) -> Option<i64> {
    let end = offset.checked_add(8)?;
    let array: [u8; 8] = bytes.get(offset..end)?.try_into().ok()?;
    Some(i64::from_le_bytes(array))
}

fn read_f32_le(bytes: &[u8], offset: usize) -> Option<f32> {
    let end = offset.checked_add(4)?;
    let array: [u8; 4] = bytes.get(offset..end)?.try_into().ok()?;
    Some(f32::from_le_bytes(array))
}

fn read_f64_le(bytes: &[u8], offset: usize) -> Option<f64> {
    let end = offset.checked_add(8)?;
    let array: [u8; 8] = bytes.get(offset..end)?.try_into().ok()?;
    Some(f64::from_le_bytes(array))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::tick_schedule::configure_fixed_tick_sets;

    fn make_test_world() -> (World, Schedule, Schedule) {
        let mut world = World::new();
        world.insert_resource(crate::tick_schedule::SimulationClock::default());
        world.insert_resource(WasmFrameContext::default());
        world.insert_resource(PendingWorldCommands::default());
        world.insert_resource(DynamicMessageBus::default());
        world.insert_resource(VoxelEntityIndex::default());
        world.insert_resource(crate::stateful_voxel::DormantVoxelStore::default());
        world.add_observer(crate::stateful_voxel::on_add_voxel_position);
        world.add_observer(crate::stateful_voxel::on_remove_voxel_position);
        let registry = ComponentRegistry::with_native_components(&mut world);
        world.insert_resource(registry);
        let mut fixed = Schedule::default();
        configure_fixed_tick_sets(&mut fixed);
        let post = Schedule::default();
        (world, fixed, post)
    }

    #[test]
    fn wasm_ecs_rejects_incompatible_abi_version() {
        let wat = r#"
            (module
              (memory (export "memory") 1)
              (func (export "mod_abi_version") (result i32) (i32.const 999))
              (func (export "mod_scratch_ptr") (result i32) (i32.const 0))
              (func (export "mod_scratch_cap") (result i32) (i32.const 4096))
              (func (export "mod_cmd_ptr") (result i32) (i32.const 4096))
              (func (export "mod_cmd_cap") (result i32) (i32.const 4096))
              (func (export "mod_event_ptr") (result i32) (i32.const 8192))
              (func (export "mod_event_cap") (result i32) (i32.const 4096))
              (func (export "mod_frame_ptr") (result i32) (i32.const 12288))
              (func (export "mod_init"))
              (func (export "mod_run_system") (param i32 i32) (result i32) (i32.const 0))
            )
        "#;
        let bytes = wat::parse_str(wat).unwrap();
        let (mut world, mut fixed, mut post) = make_test_world();
        let mut manager = WasmEcsManager::default();
        let result = manager.load_and_schedule_module(
            &mut world, &mut fixed, &mut post, "bad_mod", "abi_test", &bytes,
        );
        assert!(matches!(result, Err(WasmEcsError::AbiMismatch { .. })));
    }

    #[test]
    fn wasm_ecs_dynamic_component_soa_mutates_and_quarantines_on_fuel_exhaustion() {
        let wat = r#"
            (module
              (import "engine" "register_component" (func $reg_comp (param i32 i32 i32 i32) (result i32)))
              (import "engine" "register_system" (func $reg_sys (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
              (memory (export "memory") 1)
              (data (i32.const 16384) "test:counter")
              ;; ColumnAccess[0] = { handle=1, mode=1 (WRITE) } at 16400
              (data (i32.const 16400) "\01\00\00\00\01\00\00\00")
              (func (export "mod_abi_version") (result i32) (i32.const 1))
              (func (export "mod_scratch_ptr") (result i32) (i32.const 0))
              (func (export "mod_scratch_cap") (result i32) (i32.const 16384))
              (func (export "mod_cmd_ptr") (result i32) (i32.const 16448))
              (func (export "mod_cmd_cap") (result i32) (i32.const 4096))
              (func (export "mod_event_ptr") (result i32) (i32.const 20544))
              (func (export "mod_event_cap") (result i32) (i32.const 4096))
              (func (export "mod_frame_ptr") (result i32) (i32.const 24640))
              (func (export "mod_init")
                (drop (call $reg_comp (i32.const 16384) (i32.const 12) (i32.const 4) (i32.const 4)))
                (call $reg_sys (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 0) (i32.const 16400) (i32.const 1) (i32.const 0) (i32.const 0))
              )
              (func (export "mod_run_system") (param $sys i32) (param $batch i32) (result i32)
                (local $count i32)
                (local $col_off i32)
                (local $i i32)
                (local $addr i32)
                (local.set $count (i32.load (local.get $batch)))
                (local.set $col_off (i32.load (i32.add (local.get $batch) (i32.const 16))))
                (local.set $i (i32.const 0))
                (loop $loop
                  (if (i32.lt_s (local.get $i) (local.get $count))
                    (then
                      (local.set $addr (i32.add (i32.add (local.get $batch) (local.get $col_off)) (i32.mul (local.get $i) (i32.const 4))))
                      (i32.store (local.get $addr) (i32.add (i32.load (local.get $addr)) (i32.const 1)))
                      (local.set $i (i32.add (local.get $i) (i32.const 1)))
                      (br $loop)
                    )
                  )
                )
                (i32.const 0)
              )
            )
        "#;
        let bytes = wat::parse_str(wat).unwrap();
        let (mut world, mut fixed, mut post) = make_test_world();
        let mut manager = WasmEcsManager::default();
        let mod_idx = manager
            .load_and_schedule_module(&mut world, &mut fixed, &mut post, "test", "inc", &bytes)
            .unwrap();

        let comp_id = world
            .resource::<ComponentRegistry>()
            .by_name("test:counter")
            .unwrap()
            .component_id;
        let layout = Layout::from_size_align(4, 4).unwrap();

        let mut entities = Vec::with_capacity(1000);
        for _ in 0..1000 {
            let e = world.spawn_empty().id();
            let raw = AlignedRawBytes::new(layout, &10i32.to_le_bytes());
            unsafe {
                world
                    .entity_mut(e)
                    .insert_by_id(comp_id, raw.into_owning_ptr());
            }
            entities.push(e);
        }

        let start = Instant::now();
        fixed.run(&mut world);
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        assert!(elapsed_ms < 20.0, "tick demorou {:.3} ms", elapsed_ms);

        for e in entities {
            let ptr = world.get_by_id(e, comp_id).unwrap();
            let val = unsafe { *(ptr.as_ptr() as *const i32) };
            assert_eq!(val, 11);
        }
        assert!(!manager.is_quarantined(mod_idx));
    }

    #[test]
    fn wasm_ecs_quarantines_infinite_loop_without_affecting_other_mods() {
        let bad_wat = r#"
            (module
              (import "engine" "register_system" (func $reg_sys (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
              (memory (export "memory") 1)
              (func (export "mod_abi_version") (result i32) (i32.const 1))
              (func (export "mod_scratch_ptr") (result i32) (i32.const 0))
              (func (export "mod_scratch_cap") (result i32) (i32.const 4096))
              (func (export "mod_cmd_ptr") (result i32) (i32.const 4096))
              (func (export "mod_cmd_cap") (result i32) (i32.const 4096))
              (func (export "mod_event_ptr") (result i32) (i32.const 8192))
              (func (export "mod_event_cap") (result i32) (i32.const 4096))
              (func (export "mod_frame_ptr") (result i32) (i32.const 12288))
              (func (export "mod_init")
                (call $reg_sys (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0))
              )
              (func (export "mod_run_system") (param i32 i32) (result i32)
                (loop $inf (br $inf))
                (i32.const 0)
              )
            )
        "#;
        let good_wat = r#"
            (module
              (import "engine" "register_system" (func $reg_sys (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
              (import "engine" "voxel_queue_set_block" (func $q_set (param i32 i32 i32 i32) (result i32)))
              (memory (export "memory") 1)
              (func (export "mod_abi_version") (result i32) (i32.const 1))
              (func (export "mod_scratch_ptr") (result i32) (i32.const 0))
              (func (export "mod_scratch_cap") (result i32) (i32.const 4096))
              (func (export "mod_cmd_ptr") (result i32) (i32.const 4096))
              (func (export "mod_cmd_cap") (result i32) (i32.const 4096))
              (func (export "mod_event_ptr") (result i32) (i32.const 8192))
              (func (export "mod_event_cap") (result i32) (i32.const 4096))
              (func (export "mod_frame_ptr") (result i32) (i32.const 12288))
              (func (export "mod_init")
                (call $reg_sys (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0))
              )
              (func (export "mod_run_system") (param i32 i32) (result i32)
                (drop (call $q_set (i32.const 1) (i32.const 2) (i32.const 3) (i32.const 9)))
                (i32.const 0)
              )
            )
        "#;
        let bad_bytes = wat::parse_str(bad_wat).unwrap();
        let good_bytes = wat::parse_str(good_wat).unwrap();
        let (mut world, mut fixed, mut post) = make_test_world();
        let mut manager = WasmEcsManager::default();
        let bad_idx = manager
            .load_and_schedule_module(&mut world, &mut fixed, &mut post, "bad", "loop", &bad_bytes)
            .unwrap();
        let good_idx = manager
            .load_and_schedule_module(&mut world, &mut fixed, &mut post, "good", "ok", &good_bytes)
            .unwrap();

        fixed.run(&mut world);
        assert!(manager.is_quarantined(bad_idx));
        assert!(!manager.is_quarantined(good_idx));
        assert_eq!(
            world
                .resource::<PendingWorldCommands>()
                .block_edit_requests
                .as_slice(),
            &[([1, 2, 3], 9)]
        );
    }

    #[test]
    fn wasm_ecs_c_mod_compiles_with_clang_and_executes() {
        let temp_dir = std::env::temp_dir().join("vox_c_ecs_test");
        let _ = std::fs::create_dir_all(&temp_dir);
        let c_path = temp_dir.join("c_mod.c");
        let wasm_path = temp_dir.join("c_mod.wasm");
        let c_src = r#"
#include "vox_ecs_sdk.h"

static uint8_t SCRATCH[4096] __attribute__((aligned(16)));
static uint8_t CMD[4096] __attribute__((aligned(8)));
static uint8_t EVENT[4096] __attribute__((aligned(8)));
static VoxFrameHeader FRAME;

VOX_ECS_EXPORT(mod_abi_version) uint32_t mod_abi_version(void) { return VOX_ECS_ABI_VERSION; }
VOX_ECS_EXPORT(mod_scratch_ptr) uint32_t mod_scratch_ptr(void) { return (uint32_t)(uintptr_t)SCRATCH; }
VOX_ECS_EXPORT(mod_scratch_cap) uint32_t mod_scratch_cap(void) { return sizeof(SCRATCH); }
VOX_ECS_EXPORT(mod_cmd_ptr) uint32_t mod_cmd_ptr(void) { return (uint32_t)(uintptr_t)CMD; }
VOX_ECS_EXPORT(mod_cmd_cap) uint32_t mod_cmd_cap(void) { return sizeof(CMD); }
VOX_ECS_EXPORT(mod_event_ptr) uint32_t mod_event_ptr(void) { return (uint32_t)(uintptr_t)EVENT; }
VOX_ECS_EXPORT(mod_event_cap) uint32_t mod_event_cap(void) { return sizeof(EVENT); }
VOX_ECS_EXPORT(mod_frame_ptr) uint32_t mod_frame_ptr(void) { return (uint32_t)(uintptr_t)&FRAME; }

VOX_ECS_EXPORT(mod_init) void mod_init(void) {
    vox_register_system(0, VOX_STAGE_FIXED_EVERY_TICK, 1, 0, 0, 0, 0, 0, 0);
}

VOX_ECS_EXPORT(mod_run_system) uint32_t mod_run_system(uint32_t system_id, uint32_t batch_ptr) {
    (void)system_id;
    (void)batch_ptr;
    vox_voxel_queue_set_block(7, 8, 9, 4);
    return 0;
}
"#;
        std::fs::write(&c_path, c_src).unwrap();
        let sdk_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/c");
        let output = std::process::Command::new("clang")
            .arg("--target=wasm32-unknown-unknown")
            .arg("-nostdlib")
            .arg("-O2")
            .arg("-I")
            .arg(&sdk_dir)
            .arg("-Wl,--no-entry")
            .arg("-o")
            .arg(&wasm_path)
            .arg(&c_path)
            .output()
            .expect("clang disponivel");
        assert!(
            output.status.success(),
            "clang falhou: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let wasm_bytes = std::fs::read(&wasm_path).unwrap();
        let _ = std::fs::remove_dir_all(&temp_dir);

        let (mut world, mut fixed, mut post) = make_test_world();
        let mut manager = WasmEcsManager::default();
        manager
            .load_and_schedule_module(
                &mut world,
                &mut fixed,
                &mut post,
                "c_mod",
                "test",
                &wasm_bytes,
            )
            .unwrap();
        fixed.run(&mut world);
        assert_eq!(
            world
                .resource::<PendingWorldCommands>()
                .block_edit_requests
                .as_slice(),
            &[([7, 8, 9], 4)]
        );
    }

    #[test]
    fn core_torch_vmod_ecs_full_lifecycle_and_dehydration() {
        let wasm_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core/ecs/core.wasm");
        let wasm_bytes = std::fs::read(&wasm_path).expect("mods/core/ecs/core.wasm presente");

        let schemas = vox_vpack::wasm_reflect::parse_wasm_reflection(&wasm_bytes);
        let torch_schema = schemas
            .iter()
            .find(|schema| schema.name == "core:torch_fuel")
            .expect("custom section vox_reflect deve conter core:torch_fuel");
        assert_eq!(torch_schema.fields.len(), 6);

        let (mut world, mut fixed, mut post) = make_test_world();
        let mut block_map = HashMap::new();
        block_map.insert("core:ice".to_owned(), 5);
        block_map.insert("core:tocha".to_owned(), 15);
        block_map.insert("core:tocha_apagada".to_owned(), 19);
        world.insert_resource(BlockNameLookup(Arc::new(block_map)));

        let mut manager = WasmEcsManager::default();
        let mod_idx = manager
            .load_and_schedule_module(
                &mut world,
                &mut fixed,
                &mut post,
                "core",
                "torch",
                &wasm_bytes,
            )
            .expect("carregamento de core:torch");
        assert!(!manager.is_quarantined(mod_idx));

        let pos = [4, 10, -2];
        let light_prefab = vox_mod_abi::AbiDynamicVoxelLight {
            intensity_scale: 1.0,
            range_scale: 1.0,
            flicker_boost: 0.0,
            active: 1,
        };
        let torch_bytes = vox_vpack::wasm_reflect::serialize_component_json(
            torch_schema,
            &serde_json::json!({
                "remaining": 3600.0,
                "capacity": 3600.0,
                "burn_rate_per_tick": 1.0,
                "low_fuel_threshold": 0.25,
                "min_light_scale": 0.2,
                "depleted_block_id": 19
            }),
        )
        .expect("serializacao de core:torch_fuel");
        let prefabs = vec![
            vox_vpack::VpackEntityPrefab {
                target_kind: vox_vpack::ENTITY_PREFAB_TARGET_BLOCK,
                target_id: 15,
                component_name: COMPONENT_DYNAMIC_VOXEL_LIGHT.to_owned(),
                raw_bytes: bytemuck::bytes_of(&light_prefab).to_vec(),
            },
            vox_vpack::VpackEntityPrefab {
                target_kind: vox_vpack::ENTITY_PREFAB_TARGET_BLOCK,
                target_id: 15,
                component_name: "core:torch_fuel".to_owned(),
                raw_bytes: torch_bytes,
            },
        ];
        let entity = crate::stateful_voxel::spawn_block_prefab_entity(&mut world, pos, 15, &prefabs);
        assert_eq!(
            world.get::<DynamicVoxelLight>(entity).map(|l| l.active),
            Some(1)
        );

        let mut assets = crate::voxel_assets::VoxelAssets::default();
        assets.registry = vec![crate::voxel_types::BlockDefinition::default(); 20];
        assets.registry[15].emitter_def_index = 1;
        assets.emitter_definitions = vec![
            crate::voxel_types::LightEmitterDefinition::default(),
            crate::voxel_types::LightEmitterDefinition {
                color: [1.0, 0.72, 0.38],
                intensity: 3.0,
                local_offset: [0.5, 0.68, 0.5],
                range: 7.0,
                direction: [0.0, 1.0, 0.0],
                type_and_flags: 1 << 6,
                shape_params: [0.0, 0.0, 0.0, 0.08],
                anim_params: [0.15, 3.0, 0.0, 0.0],
            },
        ];

        let mut lights = Vec::new();
        crate::stateful_voxel::collect_active_voxel_lights(
            &mut world,
            [0.0, 0.0, 0.0],
            &assets,
            0.0,
            8,
            &mut lights,
        );
        assert_eq!(lights.len(), 1);

        for _ in 0..30 {
            let tick = {
                let mut clock = world.resource_mut::<crate::tick_schedule::SimulationClock>();
                clock.advance_tick();
                clock.tick
            };
            world.resource_mut::<WasmFrameContext>().tick = tick;
            fixed.run(&mut world);
        }

        let torch_comp_id = world
            .resource::<ComponentRegistry>()
            .by_name("core:torch_fuel")
            .unwrap()
            .component_id;
        let remaining_after_30 =
            unsafe { *(world.get_by_id(entity, torch_comp_id).unwrap().as_ptr() as *const f32) };
        assert!((remaining_after_30 - 3570.0).abs() < 1e-3);

        let chunk = crate::voxel_engine::chunk_coordinate_from_world([
            pos[0] as f32,
            pos[1] as f32,
            pos[2] as f32,
        ]);
        crate::stateful_voxel::dehydrate_chunk(&mut world, chunk);
        assert!(world.resource::<VoxelEntityIndex>().is_empty());

        for _ in 0..3000 {
            world
                .resource_mut::<crate::tick_schedule::SimulationClock>()
                .advance_tick();
        }
        crate::stateful_voxel::hydrate_chunk(&mut world, chunk);
        for _ in 0..30 {
            let tick = {
                let mut clock = world.resource_mut::<crate::tick_schedule::SimulationClock>();
                clock.advance_tick();
                clock.tick
            };
            world.resource_mut::<WasmFrameContext>().tick = tick;
            fixed.run(&mut world);
        }

        let restored_entity = world.resource::<VoxelEntityIndex>().get(pos).unwrap();
        let remaining_after_catchup = unsafe {
            *(world
                .get_by_id(restored_entity, torch_comp_id)
                .unwrap()
                .as_ptr() as *const f32)
        };
        assert!(remaining_after_catchup < 900.0);
        let restored_light = world.get::<DynamicVoxelLight>(restored_entity).unwrap();
        assert!(restored_light.intensity_scale < 1.0);
        assert!(restored_light.flicker_boost > 0.0);

        for _ in 0..600 {
            let tick = {
                let mut clock = world.resource_mut::<crate::tick_schedule::SimulationClock>();
                clock.advance_tick();
                clock.tick
            };
            world.resource_mut::<WasmFrameContext>().tick = tick;
            fixed.run(&mut world);
        }

        assert!(world.resource::<VoxelEntityIndex>().get(pos).is_none());
        assert!(
            world
                .resource::<PendingWorldCommands>()
                .block_edit_requests
                .contains(&(pos, 19))
        );

        crate::stateful_voxel::spawn_block_prefab_entity(&mut world, pos, 15, &prefabs);
        assert!(world.resource::<VoxelEntityIndex>().get(pos).is_some());

        crate::stateful_voxel::clear_voxel_entity_at(&mut world, pos);
        assert!(world.resource::<VoxelEntityIndex>().get(pos).is_none());
        crate::stateful_voxel::collect_active_voxel_lights(
            &mut world,
            [0.0, 0.0, 0.0],
            &assets,
            0.0,
            8,
            &mut lights,
        );
        assert!(lights.is_empty());
    }

    #[test]
    fn dynamic_message_bus_registers_structure_messages() {
        let bus = DynamicMessageBus::default();
        assert!(bus.handle_by_name(MESSAGE_STRUCTURE_SPAWNED).is_some());
        assert!(bus.handle_by_name(MESSAGE_STRUCTURE_UNLOADED).is_some());
        assert!(bus.handle_by_name(MESSAGE_STRUCTURE_VOXEL_BROKEN).is_some());
        assert!(
            bus.handle_by_name(MESSAGE_STRUCTURE_VOXEL_REPLACED)
                .is_some()
        );
    }

    #[test]
    fn core_cacto_ecs_breaks_only_cactus_blocks_above() {
        let wasm_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core/ecs/core.wasm");
        let wasm_bytes = std::fs::read(&wasm_path).expect("mods/core/ecs/core.wasm presente");

        let (mut world, mut fixed, mut post) = make_test_world();
        let mut block_map = HashMap::new();
        block_map.insert("core:cactus_bottom".to_owned(), 1);
        block_map.insert("core:cactus_top".to_owned(), 2);
        world.insert_resource(BlockNameLookup(Arc::new(block_map)));
        let mut structure_map = HashMap::new();
        structure_map.insert("core:cacto".to_owned(), 3);
        structure_map.insert("core:outra".to_owned(), 4);
        world.insert_resource(StructureNameLookup(Arc::new(structure_map)));

        let solid_table = vec![true; 8];
        let mut mirror = MirrorManager::new(2, 1);
        let page_index = mirror.acquire_page([0, 0, 0]).expect("pagina do mirror");
        mirror.fill_empty(page_index, &solid_table);
        for (y, block_id) in [(5, 1), (7, 1), (8, 2), (9, 5)] {
            mirror.journal_apply([0, 0, 0], [10, y, 10], block_id, &solid_table);
        }
        world.insert_resource(MirrorHandle(Arc::new(RwLock::new(mirror))));

        let mut manager = WasmEcsManager::default();
        manager
            .load_and_schedule_module(
                &mut world,
                &mut fixed,
                &mut post,
                "core",
                "cacto",
                &wasm_bytes,
            )
            .expect("core.wasm carrega");

        let broken_handle = world
            .resource::<DynamicMessageBus>()
            .handle_by_name(MESSAGE_STRUCTURE_VOXEL_BROKEN)
            .unwrap();
        let build_message = |structure_id: u32| vox_mod_abi::StructureVoxelEventMessage {
            structure_id,
            voxel_x: 10,
            voxel_y: 6,
            voxel_z: 10,
            old_block_id: 1,
            new_block_id: 0,
            ..Default::default()
        };

        world.resource_mut::<DynamicMessageBus>().push_current(
            broken_handle,
            bytemuck::bytes_of(&build_message(4)),
        );
        post.run(&mut world);
        world.resource_mut::<DynamicMessageBus>().rotate_frame();
        assert!(
            world
                .resource::<PendingWorldCommands>()
                .block_edit_requests
                .is_empty()
        );

        world.resource_mut::<DynamicMessageBus>().push_current(
            broken_handle,
            bytemuck::bytes_of(&build_message(3)),
        );
        post.run(&mut world);
        world.resource_mut::<DynamicMessageBus>().rotate_frame();
        let edits = world
            .resource::<PendingWorldCommands>()
            .block_edit_requests
            .clone();
        assert_eq!(edits.len(), 2);
        assert!(edits.contains(&([10, 7, 10], 0)));
        assert!(edits.contains(&([10, 8, 10], 0)));

        world
            .resource_mut::<PendingWorldCommands>()
            .block_edit_requests
            .clear();
        let block_broken_handle = world
            .resource::<DynamicMessageBus>()
            .handle_by_name(MESSAGE_BLOCK_BROKEN)
            .unwrap();
        let block_broken_msg = vox_mod_abi::BlockChangedMessage {
            x: 10,
            y: 6,
            z: 10,
            old_block_id: 1,
            new_block_id: 0,
            cause: vox_mod_abi::EDIT_CAUSE_PLAYER,
            flags: 0,
            reserved: 0,
        };
        world.resource_mut::<DynamicMessageBus>().push_current(
            block_broken_handle,
            bytemuck::bytes_of(&block_broken_msg),
        );
        post.run(&mut world);
        world.resource_mut::<DynamicMessageBus>().rotate_frame();
        let manual_edits = world
            .resource::<PendingWorldCommands>()
            .block_edit_requests
            .clone();
        assert_eq!(manual_edits.len(), 2);
        assert!(manual_edits.contains(&([10, 7, 10], 0)));
        assert!(manual_edits.contains(&([10, 8, 10], 0)));
    }

    #[test]
    fn event_router_filters_expands_tags_deduplicates_and_batches() {
        let mut bus = DynamicMessageBus::default();
        let block_broken_global = bus.handle_by_name(MESSAGE_BLOCK_BROKEN).unwrap();
        let mut local_to_global_msg = HashMap::new();
        local_to_global_msg.insert(1, block_broken_global);
        let local_handles = vec![(1, block_broken_global)];
        let local_to_global_comp = HashMap::new();

        let cactus_tag = vox_mod_abi::fnv1a_64_hash(b"cactus");
        let mut block_tags = HashMap::new();
        block_tags.insert(cactus_tag, vec![10, 11]);

        let mut router = EventRouter::default();
        let rules = [
            EventRouteRule {
                message_handle: 1,
                match_kind: EVENT_MATCH_FIELD_U32,
                field_offset: 12,
                match_value: 10,
            },
            EventRouteRule {
                message_handle: 1,
                match_kind: EVENT_MATCH_BLOCK_TAG_AT_U32,
                field_offset: 12,
                match_value: cactus_tag,
            },
        ];
        let route_id = router.register_system_routes(
            &bus,
            local_handles.clone(),
            &local_to_global_msg,
            &local_to_global_comp,
            &block_tags,
            &HashMap::new(),
            &HashMap::new(),
            EVENT_ROUTE_FLAG_REACTIVE_ONLY,
            Some(&rules),
        );
        let unresolved_rules = [EventRouteRule {
            message_handle: 1,
            match_kind: EVENT_MATCH_FIELD_U32,
            field_offset: 12,
            match_value: INVALID_BLOCK_ID as u64,
        }];
        let unresolved_route_id = router.register_system_routes(
            &bus,
            local_handles.clone(),
            &local_to_global_msg,
            &local_to_global_comp,
            &block_tags,
            &HashMap::new(),
            &HashMap::new(),
            EVENT_ROUTE_FLAG_REACTIVE_ONLY,
            Some(&unresolved_rules),
        );

        router.ensure_routed_from_bus(&bus);
        assert!(!router.has_pending(route_id));
        assert!(!router.has_pending(unresolved_route_id));

        let dirt_broken = vox_mod_abi::BlockChangedMessage {
            old_block_id: 2,
            ..Default::default()
        };
        bus.push_current(block_broken_global, bytemuck::bytes_of(&dirt_broken));
        router.ensure_routed_from_bus(&bus);
        assert!(!router.has_pending(route_id));
        assert!(!router.has_pending(unresolved_route_id));

        let cactus_bottom = vox_mod_abi::BlockChangedMessage {
            x: 1,
            old_block_id: 10,
            ..Default::default()
        };
        let cactus_top = vox_mod_abi::BlockChangedMessage {
            x: 2,
            old_block_id: 11,
            ..Default::default()
        };
        bus.push_current(block_broken_global, bytemuck::bytes_of(&cactus_bottom));
        bus.push_current(block_broken_global, bytemuck::bytes_of(&cactus_top));
        router.ensure_routed_from_bus(&bus);
        assert_eq!(router.inbox(route_id), &[1, 2]);
        assert!(!router.has_pending(unresolved_route_id));

        let mut packed = vec![0u8; 256];
        let written = bus.pack_selected_records(router.inbox(route_id), &local_handles, &mut packed);
        assert_eq!(written, 2 * (size_of::<EventRecordHeader>() + 24));
    }

    #[test]
    fn event_router_entity_has_component_matches_only_entities_with_component() {
        let mut world = World::new();
        let registry = ComponentRegistry::with_native_components(&mut world);
        let target_entity = world.spawn(Transform::default()).id();
        let other_entity = world.spawn_empty().id();
        let transform_reg = registry.by_name(COMPONENT_TRANSFORM).unwrap().clone();

        let mut bus = DynamicMessageBus::default();
        let custom_msg = bus.register_or_resolve("test:entity_hit", 8, 8).unwrap();
        let mut local_to_global_msg = HashMap::new();
        local_to_global_msg.insert(1, custom_msg);
        let mut local_to_global_comp = HashMap::new();
        local_to_global_comp.insert(7, transform_reg);

        let mut router = EventRouter::default();
        let rules = [EventRouteRule {
            message_handle: 1,
            match_kind: EVENT_MATCH_ENTITY_HAS_COMPONENT_AT_U64,
            field_offset: 0,
            match_value: 7,
        }];
        let route_id = router.register_system_routes(
            &bus,
            vec![(1, custom_msg)],
            &local_to_global_msg,
            &local_to_global_comp,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            EVENT_ROUTE_FLAG_REACTIVE_ONLY,
            Some(&rules),
        );

        bus.push_current(custom_msg, &other_entity.to_bits().to_le_bytes());
        bus.push_current(custom_msg, &target_entity.to_bits().to_le_bytes());
        router.route_entity_rules(&bus, &world);
        assert_eq!(router.inbox(route_id), &[1]);
    }

    #[test]
    fn event_router_expands_mob_and_structure_tags() {
        let mut bus = DynamicMessageBus::default();
        let mob_msg = bus.register_or_resolve("test:mob_event", 8, 4).unwrap();
        let struct_msg = bus.register_or_resolve("test:struct_event", 8, 4).unwrap();
        let mut local_to_global_msg = HashMap::new();
        local_to_global_msg.insert(1, mob_msg);
        local_to_global_msg.insert(2, struct_msg);

        let predator_hash = vox_mod_abi::fnv1a_64_hash(b"predator");
        let tree_hash = vox_mod_abi::fnv1a_64_hash(b"tree");
        let mut mob_tags = HashMap::new();
        mob_tags.insert(predator_hash, vec![3]);
        let mut structure_tags = HashMap::new();
        structure_tags.insert(tree_hash, vec![5]);

        let mut router = EventRouter::default();
        let mob_route = router.register_system_routes(
            &bus,
            vec![(1, mob_msg)],
            &local_to_global_msg,
            &HashMap::new(),
            &HashMap::new(),
            &mob_tags,
            &structure_tags,
            EVENT_ROUTE_FLAG_REACTIVE_ONLY,
            Some(&[EventRouteRule {
                message_handle: 1,
                match_kind: EVENT_MATCH_MOB_TAG_AT_U32,
                field_offset: 0,
                match_value: predator_hash,
            }]),
        );
        let struct_route = router.register_system_routes(
            &bus,
            vec![(2, struct_msg)],
            &local_to_global_msg,
            &HashMap::new(),
            &HashMap::new(),
            &mob_tags,
            &structure_tags,
            EVENT_ROUTE_FLAG_REACTIVE_ONLY,
            Some(&[EventRouteRule {
                message_handle: 2,
                match_kind: EVENT_MATCH_STRUCTURE_TAG_AT_U32,
                field_offset: 0,
                match_value: tree_hash,
            }]),
        );

        assert!(router.has_routes_for_message(mob_msg));
        assert!(router.has_routes_for_message(struct_msg));

        bus.push_current(mob_msg, &2u32.to_le_bytes());
        bus.push_current(mob_msg, &3u32.to_le_bytes());
        bus.push_current(struct_msg, &5u32.to_le_bytes());
        router.ensure_routed_from_bus(&bus);

        assert_eq!(router.inbox(mob_route), &[1]);
        assert_eq!(router.inbox(struct_route), &[2]);
    }

    #[test]
    fn wasm_ecs_voxel_and_spatial_host_primitives_work() {
        let soil_hash = vox_mod_abi::fnv1a_64_hash(b"soil") as i64;
        let wat = format!(
            r#"
            (module
              (import "engine" "register_system" (func $reg_sys (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
              (import "engine" "voxel_block_has_tag" (func $has_tag (param i32 i64) (result i32)))
              (import "engine" "voxel_count_with_tag_in_box" (func $count_tag (param i32 i32 i32 i32 i32 i32 i64) (result i32)))
              (import "engine" "voxel_check_clearance" (func $clearance (param i32 i32 i32 i32 i32 i32 i64) (result i32)))
              (import "engine" "voxel_raycast" (func $raycast (param i32 i32 f32 i32) (result i32)))
              (import "engine" "voxel_bfs_connected" (func $bfs (param i32 i32 i32 i32 i32 i64 i32 i32) (result i32)))
              (import "engine" "spatial_query_entities_in_sphere" (func $query_sphere (param i32 f32 i32 i64 i32 i32) (result i32)))
              (memory (export "memory") 1)
              (func (export "mod_abi_version") (result i32) (i32.const 1))
              (func (export "mod_scratch_ptr") (result i32) (i32.const 0))
              (func (export "mod_scratch_cap") (result i32) (i32.const 4096))
              (func (export "mod_cmd_ptr") (result i32) (i32.const 4096))
              (func (export "mod_cmd_cap") (result i32) (i32.const 4096))
              (func (export "mod_event_ptr") (result i32) (i32.const 8192))
              (func (export "mod_event_cap") (result i32) (i32.const 4096))
              (func (export "mod_frame_ptr") (result i32) (i32.const 12288))
              (func (export "mod_init")
                (call $reg_sys (i32.const 0) (i32.const 6) (i32.const 1) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0))
              )
              (func (export "mod_run_system") (param i32 i32) (result i32)
                ;; origin (2.5, 2.5, 0.5) at 16384
                (f32.store (i32.const 16384) (f32.const 2.5))
                (f32.store (i32.const 16388) (f32.const 2.5))
                (f32.store (i32.const 16392) (f32.const 0.5))
                ;; dir (0.0, 0.0, 1.0) at 16400
                (f32.store (i32.const 16400) (f32.const 0.0))
                (f32.store (i32.const 16404) (f32.const 0.0))
                (f32.store (i32.const 16408) (f32.const 1.0))

                (i32.store (i32.const 16640) (call $has_tag (i32.const 2) (i64.const {soil_hash})))
                (i32.store (i32.const 16644) (call $count_tag (i32.const 1) (i32.const 2) (i32.const 2) (i32.const 4) (i32.const 2) (i32.const 2) (i64.const {soil_hash})))
                (i32.store (i32.const 16648) (call $clearance (i32.const 2) (i32.const 3) (i32.const 2) (i32.const 2) (i32.const 2) (i32.const 2) (i64.const 0)))
                (i32.store (i32.const 16652) (call $raycast (i32.const 16384) (i32.const 16400) (f32.const 10.0) (i32.const 16416)))
                (i32.store (i32.const 16656) (call $bfs (i32.const 2) (i32.const 2) (i32.const 2) (i32.const 16) (i32.const 0) (i64.const 0) (i32.const 16704) (i32.const 16)))
                (i32.store (i32.const 16660) (call $query_sphere (i32.const 16384) (f32.const 8.0) (i32.const 0) (i64.const 0) (i32.const 17000) (i32.const 8)))
                (i32.const 0)
              )
            )
            "#
        );
        let bytes = wat::parse_str(&wat).unwrap();

        let (mut world, mut fixed, mut post) = make_test_world();
        let mirror = Arc::new(RwLock::new(MirrorManager::new(4, 2)));
        let solid_table = [false, true, true];
        {
            let mut guard = mirror.write();
            let idx = guard.acquire_page([0, 0, 0]).unwrap();
            guard.fill_empty(idx, &solid_table);
            guard.journal_apply([0, 0, 0], [2, 2, 2], 2, &solid_table);
            guard.journal_apply([0, 0, 0], [3, 2, 2], 2, &solid_table);
        }
        let mut block_tags = HashMap::new();
        block_tags.insert(vox_mod_abi::fnv1a_64_hash(b"soil"), vec![2]);
        world.insert_resource(MirrorHandle(mirror));
        world.insert_resource(BlockTagLookup(Arc::new(block_tags)));

        let mut grid = crate::spatial_index::SpatialEntityGrid::default();
        let mob = world.spawn_empty().id();
        grid.insert(crate::spatial_index::SpatialEntityEntry {
            entity: mob,
            position: glam::Vec3::new(3.0, 2.5, 2.0),
            species_id: Some(1),
            is_player: false,
        });
        world.insert_resource(grid);

        let mut manager = WasmEcsManager::default();
        manager
            .load_and_schedule_module(&mut world, &mut fixed, &mut post, "test", "primitives", &bytes)
            .unwrap();
        post.run(&mut world);

        let mod_arc = Arc::clone(&manager.mods[0]);
        let instance = mod_arc.lock();
        let mem = instance.memory.data(&instance.store);
        let read_u32 = |offset: usize| u32::from_le_bytes(mem[offset..offset + 4].try_into().unwrap());

        assert_eq!(read_u32(16640), 1);
        assert_eq!(read_u32(16644), 2);
        assert_eq!(read_u32(16648), 1);
        assert_eq!(read_u32(16652), 1);
        assert_eq!(read_u32(16656), 2);
        assert_eq!(read_u32(16660), 1);
        let hit: vox_mod_abi::VoxelRaycastHit =
            bytemuck::pod_read_unaligned(&mem[16416..16448]);
        assert_eq!(hit.voxel, [2, 2, 2]);
        assert_eq!(hit.normal, [0, 0, -1]);
        assert_eq!(hit.block_id, 2);
    }

    #[test]
    fn wasm_ecs_edit_guards_and_chunk_ticker_registration_work() {
        let wat = r#"
            (module
              (import "engine" "register_edit_guard" (func $reg_guard (param i32 i32 i32 i32)))
              (import "engine" "register_chunk_ticker" (func $reg_ticker (param i32)))
              (memory (export "memory") 1)
              ;; EventRouteRule for block_id 10 at offset 16384
              (data (i32.const 16384) "\01\00\00\00\01\00\00\00\0a\00\00\00\00\00\00\00")
              ;; EventRouteRule for block_id 11 at offset 16400
              (data (i32.const 16400) "\01\00\00\00\01\00\00\00\0b\00\00\00\00\00\00\00")
              ;; EventRouteRule for block_id 12 at offset 16416
              (data (i32.const 16416) "\01\00\00\00\01\00\00\00\0c\00\00\00\00\00\00\00")
              (func (export "mod_abi_version") (result i32) (i32.const 1))
              (func (export "mod_scratch_ptr") (result i32) (i32.const 0))
              (func (export "mod_scratch_cap") (result i32) (i32.const 4096))
              (func (export "mod_cmd_ptr") (result i32) (i32.const 4096))
              (func (export "mod_cmd_cap") (result i32) (i32.const 4096))
              (func (export "mod_event_ptr") (result i32) (i32.const 8192))
              (func (export "mod_event_cap") (result i32) (i32.const 4096))
              (func (export "mod_frame_ptr") (result i32) (i32.const 12288))
              (func (export "mod_init")
                (call $reg_guard (i32.const 0) (i32.const 1) (i32.const 16384) (i32.const 1))
                (call $reg_guard (i32.const 1) (i32.const 1) (i32.const 16400) (i32.const 1))
                (call $reg_guard (i32.const 2) (i32.const 1) (i32.const 16416) (i32.const 1))
                (i64.store (i32.const 16512) (i64.const 777))
                (i32.store8 (i32.const 16528) (i32.const 1))
                (i32.store16 (i32.const 16532) (i32.const 5))
                (i32.store16 (i32.const 16534) (i32.const 2))
                (i32.store (i32.const 16536) (i32.const 15))
                (call $reg_ticker (i32.const 16512))
              )
              (func (export "mod_run_system") (param i32 i32) (result i32) (i32.const 0))
              (func (export "mod_eval_guard") (param i32 i32 i32) (result i64)
                (if (i32.eq (local.get 0) (i32.const 0))
                  (then (return (i64.const 1))))
                (if (i32.eq (local.get 0) (i32.const 1))
                  (then (return (i64.or (i64.const 2) (i64.shl (i64.const 99) (i64.const 32))))))
                (if (i32.eq (local.get 0) (i32.const 2))
                  (then (return (i64.const 3))))
                (i64.const 0)
              )
            )
        "#;
        let bytes = wat::parse_str(wat).unwrap();
        let (mut world, mut fixed, mut post) = make_test_world();
        world.insert_resource(crate::chunk_ticker::ChunkTickerRegistry::default());

        let mut manager = WasmEcsManager::default();
        manager
            .load_and_schedule_module(&mut world, &mut fixed, &mut post, "test", "guards", &bytes)
            .unwrap();

        let place_base = vox_mod_abi::BeforeBlockPlaceEvent {
            cause: vox_mod_abi::EDIT_CAUSE_PLAYER,
            ..Default::default()
        };
        assert_eq!(
            manager.eval_before_block_place(vox_mod_abi::BeforeBlockPlaceEvent {
                placed_block_id: 10,
                ..place_base
            }),
            vox_mod_abi::EditGuardVerdict::deny()
        );
        assert_eq!(
            manager.eval_before_block_place(vox_mod_abi::BeforeBlockPlaceEvent {
                placed_block_id: 11,
                ..place_base
            }),
            vox_mod_abi::EditGuardVerdict::replace(99)
        );
        assert_eq!(
            manager.eval_before_block_place(vox_mod_abi::BeforeBlockPlaceEvent {
                placed_block_id: 12,
                ..place_base
            }),
            vox_mod_abi::EditGuardVerdict::place_and_break()
        );
        assert_eq!(
            manager.eval_before_block_place(vox_mod_abi::BeforeBlockPlaceEvent {
                placed_block_id: 10,
                cause: vox_mod_abi::EDIT_CAUSE_EXPLOSION,
                ..place_base
            }),
            vox_mod_abi::EditGuardVerdict::allow()
        );

        let tickers = world
            .resource::<crate::chunk_ticker::ChunkTickerRegistry>()
            .tickers();
        assert!(tickers.iter().any(|desc| desc.ticker_id_hash == 777));
    }

    #[test]
    fn time_of_day_wasm_import_and_phase_changed_message() {
        let wat = r#"
            (module
              (import "engine" "world_time_of_day" (func $tod (result f32)))
              (import "engine" "register_message" (func $reg_msg (param i32 i32 i32 i32) (result i32)))
              (import "engine" "register_system" (func $reg_sys (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
              (memory (export "memory") 1)
              (data (i32.const 16384) "vox:day_phase_changed")
              (func (export "mod_abi_version") (result i32) (i32.const 1))
              (func (export "mod_scratch_ptr") (result i32) (i32.const 0))
              (func (export "mod_scratch_cap") (result i32) (i32.const 4096))
              (func (export "mod_cmd_ptr") (result i32) (i32.const 4096))
              (func (export "mod_cmd_cap") (result i32) (i32.const 4096))
              (func (export "mod_event_ptr") (result i32) (i32.const 8192))
              (func (export "mod_event_cap") (result i32) (i32.const 4096))
              (func (export "mod_frame_ptr") (result i32) (i32.const 12288))
              (func (export "mod_init")
                (local $msg_id i32)
                (local.set $msg_id (call $reg_msg (i32.const 16384) (i32.const 21) (i32.const 16) (i32.const 8)))
                (i32.store (i32.const 16416) (local.get $msg_id))
                (call $reg_sys (i32.const 0) (i32.const 6) (i32.const 1) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 16416) (i32.const 1))
              )
              (func (export "mod_run_system") (param i32 i32) (result i32)
                (f32.store (i32.const 16448) (call $tod))
                (i32.store (i32.const 16452) (i32.load (i32.const 12)))
                (i32.const 0)
              )
            )
        "#;
        let bytes = wat::parse_str(wat).unwrap();
        let (mut world, mut fixed, mut post) = make_test_world();
        world.insert_resource(crate::world_clock::WorldClock::from_settings(
            20,
            Some(0.75),
            None,
            false,
        ));
        let payload = vox_mod_abi::DayPhaseChangedMessage {
            day_index: 1,
            day_fraction: 0.75,
            previous_phase: vox_mod_abi::DAY_PHASE_DAY,
            current_phase: vox_mod_abi::DAY_PHASE_DUSK,
            reserved: 0,
        };
        {
            let mut bus = world.resource_mut::<DynamicMessageBus>();
            let handle = bus
                .handle_by_name(vox_mod_abi::MESSAGE_DAY_PHASE_CHANGED)
                .unwrap();
            bus.push_current(handle, bytemuck::bytes_of(&payload));
        }

        let mut manager = WasmEcsManager::default();
        manager
            .load_and_schedule_module(&mut world, &mut fixed, &mut post, "test", "clock", &bytes)
            .unwrap();
        post.run(&mut world);

        let mod_arc = Arc::clone(&manager.mods[0]);
        let instance = mod_arc.lock();
        let mem = instance.memory.data(&instance.store);
        let tod = f32::from_le_bytes(mem[16448..16452].try_into().unwrap());
        let event_bytes_len = u32::from_le_bytes(mem[16452..16456].try_into().unwrap());
        assert!((tod - 0.75).abs() < 1e-6, "got tod={tod}");
        assert!(event_bytes_len >= 24, "expected routed event bytes, got {event_bytes_len}");
    }

    #[test]
    fn wasm_wind_sample_reads_an_active_wind_source() {
        let wat = r#"
            (module
              (import "engine" "register_system" (func $reg_sys (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
              (import "engine" "world_wind_sample"
                (func $wind (param f32 f32 f32 i32) (result i32)))
              (memory (export "memory") 1)
              (func (export "mod_abi_version") (result i32) (i32.const 1))
              (func (export "mod_scratch_ptr") (result i32) (i32.const 0))
              (func (export "mod_scratch_cap") (result i32) (i32.const 4096))
              (func (export "mod_cmd_ptr") (result i32) (i32.const 4096))
              (func (export "mod_cmd_cap") (result i32) (i32.const 4096))
              (func (export "mod_event_ptr") (result i32) (i32.const 8192))
              (func (export "mod_event_cap") (result i32) (i32.const 4096))
              (func (export "mod_frame_ptr") (result i32) (i32.const 12288))
              (func (export "mod_init")
                (call $reg_sys (i32.const 0) (i32.const 6) (i32.const 1) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0))
              )
              (func (export "mod_run_system") (param i32 i32) (result i32)
                (i32.store (i32.const 16400) (call $wind (f32.const 5.5) (f32.const 4.5) (f32.const 4.5) (i32.const 16384)))
                (i32.store (i32.const 16404) (call $wind (f32.const nan) (f32.const 4.5) (f32.const 4.5) (i32.const 16384)))
                (i32.const 0)
              )
            )
        "#;
        let bytes = wat::parse_str(wat).unwrap();
        let (mut world, mut fixed, mut post) = make_test_world();
        world.insert_resource(crate::wind::tests::storm_source(20.0));

        let mut manager = WasmEcsManager::default();
        manager
            .load_and_schedule_module(&mut world, &mut fixed, &mut post, "test", "wind", &bytes)
            .unwrap();
        post.run(&mut world);

        let mod_arc = Arc::clone(&manager.mods[0]);
        let instance = mod_arc.lock();
        let mem = instance.memory.data(&instance.store);
        let velocity_x = f32::from_le_bytes(mem[16384..16388].try_into().unwrap());
        let valid = u32::from_le_bytes(mem[16400..16404].try_into().unwrap());
        let invalid = u32::from_le_bytes(mem[16404..16408].try_into().unwrap());
        assert!(velocity_x > 10.0);
        assert_eq!([valid, invalid], [1, 0]);
    }

    #[test]
    fn wasm_voxel_get_provenance_reports_player_built_and_natural() {
        let wat = r#"
            (module
              (import "engine" "register_system" (func $reg_sys (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
              (import "engine" "voxel_get_provenance"
                (func $prov (param i32 i32 i32) (result i32)))
              (memory (export "memory") 1)
              (func (export "mod_abi_version") (result i32) (i32.const 1))
              (func (export "mod_scratch_ptr") (result i32) (i32.const 0))
              (func (export "mod_scratch_cap") (result i32) (i32.const 4096))
              (func (export "mod_cmd_ptr") (result i32) (i32.const 4096))
              (func (export "mod_cmd_cap") (result i32) (i32.const 4096))
              (func (export "mod_event_ptr") (result i32) (i32.const 8192))
              (func (export "mod_event_cap") (result i32) (i32.const 4096))
              (func (export "mod_frame_ptr") (result i32) (i32.const 12288))
              (func (export "mod_init")
                (call $reg_sys (i32.const 0) (i32.const 6) (i32.const 1) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0))
              )
              (func (export "mod_run_system") (param i32 i32) (result i32)
                (i32.store (i32.const 16384) (call $prov (i32.const 4) (i32.const 10) (i32.const 4)))
                (i32.store (i32.const 16388) (call $prov (i32.const 9) (i32.const 10) (i32.const 9)))
                (i32.const 0)
              )
            )
        "#;
        let bytes = wat::parse_str(wat).unwrap();
        let (mut world, mut fixed, mut post) = make_test_world();
        let mut store = crate::block_provenance::BlockProvenanceStore::default();
        let (chunk, index) = crate::voxel_edit::voxel_chunk_and_index([4, 10, 4]);
        store.mark_player_block(chunk, index as u16);
        world.insert_resource(ProvenanceSnapshotHandle(Arc::new(RwLock::new(
            store.published_snapshot(),
        ))));

        let mut manager = WasmEcsManager::default();
        manager
            .load_and_schedule_module(&mut world, &mut fixed, &mut post, "test", "prov", &bytes)
            .unwrap();
        post.run(&mut world);

        let mod_arc = Arc::clone(&manager.mods[0]);
        let instance = mod_arc.lock();
        let mem = instance.memory.data(&instance.store);
        let player_mask = u32::from_le_bytes(mem[16384..16388].try_into().unwrap());
        let natural_mask = u32::from_le_bytes(mem[16388..16392].try_into().unwrap());
        assert_eq!(player_mask, vox_mod_abi::VOXEL_PROVENANCE_PLAYER_BUILT);
        assert_eq!(natural_mask, 0);
    }

    #[test]
    fn wasm_audio_plays_known_sounds_within_the_module_limit() {
        let wat = r#"
            (module
              (import "engine" "register_system" (func $reg_sys (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
              (import "engine" "audio_play" (func $play (param i32 i32 f32 f32 f32 f32) (result i32)))
              (import "engine" "audio_trigger_event"
                (func $trigger (param i32 i32 i32 f32 f32 f32 f32) (result i32)))
              (import "engine" "audio_sound_id" (func $sound_id (param i32 i32) (result i32)))
              (import "engine" "audio_zone_id" (func $zone_id (param i32 i32) (result i32)))
              (memory (export "memory") 1)
              (data (i32.const 20480) "t:toque")
              (data (i32.const 20496) "block.break")
              (func (export "mod_abi_version") (result i32) (i32.const 1))
              (func (export "mod_scratch_ptr") (result i32) (i32.const 0))
              (func (export "mod_scratch_cap") (result i32) (i32.const 4096))
              (func (export "mod_cmd_ptr") (result i32) (i32.const 4096))
              (func (export "mod_cmd_cap") (result i32) (i32.const 4096))
              (func (export "mod_event_ptr") (result i32) (i32.const 8192))
              (func (export "mod_event_cap") (result i32) (i32.const 4096))
              (func (export "mod_frame_ptr") (result i32) (i32.const 12288))
              (func (export "mod_init")
                (call $reg_sys (i32.const 0) (i32.const 6) (i32.const 1) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0))
              )
              (func (export "mod_run_system") (param i32 i32) (result i32)
                (local $index i32)
                (i32.store (i32.const 16384) (call $sound_id (i32.const 20480) (i32.const 7)))
                (i32.store (i32.const 16388) (call $sound_id (i32.const 20480) (i32.const 3)))
                (i32.store (i32.const 16392) (call $zone_id (i32.const 20480) (i32.const 7)))
                (i32.store (i32.const 16396)
                  (call $trigger (i32.const 20496) (i32.const 11) (i32.const 3)
                    (f32.const 100) (f32.const 0) (f32.const 0) (f32.const 1)))
                (loop $again
                  (i32.store (i32.const 16400)
                    (i32.add (i32.load (i32.const 16400))
                      (call $play (i32.const 20480) (i32.const 7)
                        (f32.const 1) (f32.const 2) (f32.const 3) (f32.const 0.5))))
                  (local.set $index (i32.add (local.get $index) (i32.const 1)))
                  (br_if $again (i32.lt_u (local.get $index) (i32.const 40))))
                (i32.const 0)
              )
            )
        "#;
        let bytes = wat::parse_str(wat).unwrap();
        let (mut world, mut fixed, mut post) = make_test_world();
        let source = |name: &str, json: &str| (name.to_owned(), json.to_owned());
        let catalog = vox_vpack::audio::AudioCatalog::compile(
            &vox_vpack::audio::AudioSources {
                events: &[source(
                    "t:toque",
                    r#"{"event":"block.break","layers":[{"patch":"t:toc"}]}"#,
                )],
                materials: &[],
                patches: &[source("t:toc", r#"{"kind":"noise","lowpass_hz":500}"#)],
                zones: &[],
                asset_names: &[],
                structure_properties: &[],
            },
            &vox_vpack::audio::AudioNames {
                blocks: &[],
                block_tags: &[],
                mobs: &[],
                fluids: &[],
                biomes: &[],
                structures: &[],
            },
        )
        .unwrap();
        world.insert_resource(AudioCatalogHandle(Arc::new(catalog)));

        let mut manager = WasmEcsManager::default();
        manager
            .load_and_schedule_module(&mut world, &mut fixed, &mut post, "test", "audio", &bytes)
            .unwrap();
        post.run(&mut world);

        let mod_arc = Arc::clone(&manager.mods[0]);
        let instance = mod_arc.lock();
        let mem = instance.memory.data(&instance.store);
        let results: Vec<u32> = mem[16384..16404]
            .chunks_exact(4)
            .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))
            .collect();
        assert_eq!(results, [1, 0, 0, 1, 8]);
        let requests = &world.resource::<PendingWorldCommands>().audio_requests;
        assert_eq!(requests.len(), 9);
        assert_eq!(requests[1].trigger, AudioTrigger::Sound(0));
    }

    #[test]
    fn read_le_helpers_truncated_return_none() {
        assert_eq!(read_u32_le(&[1, 2, 3], 0), None);
        assert_eq!(read_i32_le(&[1, 2], 0), None);
        assert_eq!(read_f32_le(&[1, 2, 3], 0), None);
        assert_eq!(read_u64_le(&[1, 2, 3, 4, 5, 6, 7], 0), None);
        assert_eq!(read_i64_le(&[0; 4], 0), None);
        assert_eq!(read_f64_le(&[0; 7], 0), None);
        assert_eq!(read_u32_le(&[1, 0, 0, 0], usize::MAX), None);
    }
}
