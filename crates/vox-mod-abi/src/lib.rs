#![no_std]

use core::mem::{align_of, size_of};

use bytemuck::{Pod, Zeroable};

pub const ABI_VERSION: u32 = 1;
pub const MAX_QUERY_COLUMNS: usize = 16;
pub const MAX_EVENT_ROUTE_RULES: usize = 64;
pub const SCRATCH_ALIGNMENT: usize = 16;
pub const CMD_ALIGNMENT: usize = 8;

pub const EVENT_MATCH_ANY: u16 = 0;
pub const EVENT_MATCH_FIELD_U32: u16 = 1;
pub const EVENT_MATCH_FIELD_U64: u16 = 2;
pub const EVENT_MATCH_BLOCK_TAG_AT_U32: u16 = 3;
pub const EVENT_MATCH_ENTITY_HAS_COMPONENT_AT_U64: u16 = 4;
pub const EVENT_MATCH_MOB_TAG_AT_U32: u16 = 5;
pub const EVENT_MATCH_STRUCTURE_TAG_AT_U32: u16 = 6;

pub const EDIT_CAUSE_UNKNOWN: u8 = 0;
pub const EDIT_CAUSE_PLAYER: u8 = 1;
pub const EDIT_CAUSE_MOB: u8 = 2;
pub const EDIT_CAUSE_EXPLOSION: u8 = 3;
pub const EDIT_CAUSE_GROWTH: u8 = 4;
pub const EDIT_CAUSE_SPREAD: u8 = 5;
pub const EDIT_CAUSE_SUPPORT_COLLAPSE: u8 = 6;
pub const EDIT_CAUSE_STRUCTURE: u8 = 7;
pub const EDIT_CAUSE_SCRIPT: u8 = 8;
pub const EDIT_CAUSE_TICKER: u8 = 9;

pub const VOXEL_PROVENANCE_NATURAL: u32 = 0;
// bit 0 = PLAYER_BUILT | bit 1 = STRUCTURE | bit 2 = STRUCTURE_WEATHERING
pub const VOXEL_PROVENANCE_PLAYER_BUILT: u32 = 1 << 0;
pub const VOXEL_PROVENANCE_STRUCTURE: u32 = 1 << 1;
pub const VOXEL_PROVENANCE_STRUCTURE_WEATHERING: u32 = 1 << 2;

pub const GUARD_EVENT_BEFORE_BLOCK_PLACE: u32 = 1;
pub const GUARD_EVENT_BEFORE_BLOCK_BREAK: u32 = 2;

pub const GUARD_ALLOW: u32 = 0;
pub const GUARD_DENY: u32 = 1;
pub const GUARD_REPLACE: u32 = 2;
pub const GUARD_PLACE_AND_BREAK: u32 = 3;

pub const SPATIAL_FILTER_ANY: u32 = 0;
pub const SPATIAL_FILTER_PLAYER: u32 = 1;
pub const SPATIAL_FILTER_MOB_SPECIES: u32 = 2;
pub const SPATIAL_FILTER_MOB_TAG: u32 = 3;

pub const BFS_FILTER_SAME_BLOCK: u32 = 0;
pub const BFS_FILTER_BLOCK_ID: u32 = 1;
pub const BFS_FILTER_BLOCK_TAG: u32 = 2;

pub const TICKER_DOMAIN_VOXEL_3D: u8 = 0;
pub const TICKER_DOMAIN_SURFACE: u8 = 1;
pub const TICKER_DOMAIN_MOB: u8 = 2;
pub const TICKER_DOMAIN_STRUCTURE: u8 = 3;
pub const TICKER_DOMAIN_CHUNK: u8 = 4;

pub const TICKER_DIST_UNIFORM: u8 = 0;
pub const TICKER_DIST_DISTANCE_FALLOFF: u8 = 1;
pub const TICKER_DIST_ROUND_ROBIN: u8 = 2;

pub const TICKER_SCALE_PER_CHUNK: u8 = 0;
pub const TICKER_SCALE_PER_ENTITY: u8 = 1;

pub const TICKER_CATCHUP_REALTIME_ONLY: u8 = 0;
pub const TICKER_CATCHUP_ANALYTICAL: u8 = 1;
pub const TICKER_CATCHUP_BURST: u8 = 2;

// bit 0 = is_surface | bit 1 = is_catchup
pub const RANDOM_TICK_FLAG_IS_SURFACE: u32 = 1 << 0;
pub const RANDOM_TICK_FLAG_IS_CATCHUP: u32 = 1 << 1;

/// Bit 0: executar sistema apenas quando houver eventos roteados compatíveis no frame.
pub const EVENT_ROUTE_FLAG_REACTIVE_ONLY: u32 = 1 << 0;

pub const VOX_REFLECT_SECTION_NAME: &str = "vox_reflect";
pub const VOX_REFLECT_MAGIC: [u8; 4] = *b"VXRF";
pub const VOX_REFLECT_VERSION: u32 = 1;

pub const INVALID_BLOCK_ID: u32 = u32::MAX;
pub const INVALID_STRUCTURE_ID: u32 = u32::MAX;
pub const INVALID_ENTITY_BITS: u64 = 0;
pub const INVALID_SURFACE_Y: i32 = i32::MIN;

pub const COMPONENT_TRANSFORM: &str = "vox:transform";
pub const COMPONENT_VELOCITY: &str = "vox:velocity";
pub const COMPONENT_VOXEL_POSITION: &str = "vox:voxel_position";
pub const COMPONENT_VOXEL_BLOCK_ID: &str = "vox:voxel_block_id";
pub const COMPONENT_LAST_SIMULATED_TICK: &str = "vox:last_simulated_tick";
pub const COMPONENT_DYNAMIC_VOXEL_LIGHT: &str = "vox:dynamic_voxel_light";
pub const COMPONENT_PLAYER_TAG: &str = "vox:player_tag";
pub const COMPONENT_MOB_SPECIES_ID: &str = "vox:mob_species_id";
pub const COMPONENT_MOB_VITALS: &str = "vox:mob_vitals";
pub const COMPONENT_MOB_BRAIN_STATE: &str = "vox:mob_brain_state";
pub const COMPONENT_MOB_ANIMATION_INTENT: &str = "vox:mob_animation_intent";
pub const COMPONENT_MOB_LOCOMOTION: &str = "vox:mob_locomotion";
pub const COMPONENT_MOB_MOVEMENT_CONFIG: &str = "vox:mob_movement_config";
pub const COMPONENT_MOB_HERBIVORE_AI: &str = "vox:mob_herbivore_ai";
pub const COMPONENT_MOB_PERCEPTION: &str = "vox:mob_perception";
pub const COMPONENT_MOB_DIET: &str = "vox:mob_diet";
pub const COMPONENT_MOB_FEAR: &str = "vox:mob_fear";
pub const COMPONENT_MOB_GROUND_LOCOMOTION: &str = "vox:mob_ground_locomotion";
pub const COMPONENT_MOB_AERIAL_LOCOMOTION: &str = "vox:mob_aerial_locomotion";
pub const COMPONENT_MOB_BRAIN_OVERRIDE: &str = "vox:mob_brain_override";
pub const COMPONENT_MOB_LIFECYCLE: &str = "vox:mob_lifecycle";
pub const COMPONENT_MOB_PREDATION: &str = "vox:mob_predation";
pub const COMPONENT_MOB_HERD: &str = "vox:mob_herd";
pub const COMPONENT_MOB_NEEDS: &str = "vox:mob_needs";
pub const COMPONENT_MOB_HOME: &str = "vox:mob_home";
pub const COMPONENT_MOB_AQUATIC_LOCOMOTION: &str = "vox:mob_aquatic_locomotion";
pub const COMPONENT_EXPLOSIVE_FUSE: &str = "vox:explosive_fuse";
pub const COMPONENT_FUEL_BURNER: &str = "vox:fuel_burner";
pub const COMPONENT_LIGHT_ANIMATOR: &str = "vox:light_animator";
pub const COMPONENT_WIND_SOURCE: &str = "vox:wind_source";
pub const COMPONENT_AUDIO_TRIGGER_BOX: &str = "vox:audio_trigger_box";
pub const COMPONENT_WIND_RESISTANCE: &str = "vox:wind_resistance";
pub const COMPONENT_STRUCTURE_INSTANCE: &str = "vox:structure_instance";
pub const COMPONENT_SUBVOXEL_RECIPE: &str = "vox:subvoxel_recipe";

// bit 0 = desligada | bit 1 = atravessa blocos
pub const WIND_SOURCE_FLAG_DISABLED: u32 = 1 << 0;
pub const WIND_SOURCE_FLAG_IGNORES_BLOCKS: u32 = 1 << 1;

pub const MOB_LOCOMOTION_MODE_GROUND: u8 = 0;
pub const MOB_LOCOMOTION_MODE_AERIAL: u8 = 1;
pub const MOB_LOCOMOTION_MODE_AQUATIC: u8 = 2;
pub const MOB_LOCOMOTION_MODE_AMPHIBIOUS: u8 = 3;

pub const MOB_ACTION_IDLE: u8 = 0;
pub const MOB_ACTION_WANDER: u8 = 1;
pub const MOB_ACTION_GRAZE: u8 = 2;
pub const MOB_ACTION_FLEE: u8 = 3;
pub const MOB_ACTION_GOTO: u8 = 4;
pub const MOB_ACTION_CHASE: u8 = 5;
pub const MOB_ACTION_ATTACK: u8 = 6;
pub const MOB_ACTION_FOLLOW: u8 = 7;
pub const MOB_ACTION_SLEEP: u8 = 8;
pub const MOB_ACTION_DRINK: u8 = 9;
pub const MOB_ACTION_SHELTER: u8 = 10;

pub const MOB_SPAWN_CAUSE_NATURAL: u32 = 0;
pub const MOB_SPAWN_CAUSE_SCRIPT: u32 = 1;
pub const MOB_SPAWN_CAUSE_LITTER: u32 = 2;
pub const MOB_SPAWN_CAUSE_TICKER: u32 = 3;
pub const MOB_SPAWN_CAUSE_PLAYER: u32 = 4;

pub const MOB_SPAWN_REFUSED_UNKNOWN_SPECIES: u32 = 1;
pub const MOB_SPAWN_REFUSED_HABITAT: u32 = 2;
pub const MOB_SPAWN_REFUSED_WORLD_LIMIT: u32 = 3;
pub const MOB_SPAWN_REFUSED_MODULE_LIMIT: u32 = 4;

pub const MOB_DEATH_CAUSE_UNKNOWN: u32 = 0;
pub const MOB_DEATH_CAUSE_SCRIPT: u32 = 1;
pub const MOB_DEATH_CAUSE_EXPLOSION: u32 = 2;
pub const MOB_DEATH_CAUSE_HAZARD: u32 = 3;
pub const MOB_DEATH_CAUSE_PREDATION: u32 = 4;
pub const MOB_DEATH_CAUSE_AGE: u32 = 5;
pub const MOB_DEATH_CAUSE_STRANDED: u32 = 6;

// bit 0 = adult | bit 1 = dying
pub const LIFECYCLE_FLAG_ADULT: u32 = 1 << 0;
pub const LIFECYCLE_FLAG_DYING: u32 = 1 << 1;

// bit 0 = thirst | bit 1 = sleep | bit 2 = company
pub const NEEDS_FLAG_THIRST: u32 = 1 << 0;
pub const NEEDS_FLAG_SLEEP: u32 = 1 << 1;
pub const NEEDS_FLAG_COMPANY: u32 = 1 << 2;

// bit 0 = is_set | bit 1 = set_on_spawn | bit 2 = return_to_sleep
pub const HOME_FLAG_IS_SET: u32 = 1 << 0;
pub const HOME_FLAG_SET_ON_SPAWN: u32 = 1 << 1;
pub const HOME_FLAG_RETURN_TO_SLEEP: u32 = 1 << 2;

// bit 0 = in_water | bit 1 = stranded | bit 2 = amphibious
pub const AQUATIC_FLAG_IN_WATER: u32 = 1 << 0;
pub const AQUATIC_FLAG_STRANDED: u32 = 1 << 1;
pub const AQUATIC_FLAG_AMPHIBIOUS: u32 = 1 << 2;

pub const THREAT_KIND_NONE: u8 = 0;
pub const THREAT_KIND_PLAYER: u8 = 1;
pub const THREAT_KIND_MOB: u8 = 2;
pub const THREAT_KIND_BLOCK: u8 = 3;

// bit 0 = player | bit 1 = mobs | bit 2 = blocks
pub const FEAR_FLAG_PLAYER: u32 = 1 << 0;
pub const FEAR_FLAG_MOBS: u32 = 1 << 1;
pub const FEAR_FLAG_BLOCKS: u32 = 1 << 2;

// bit 0 = is_perched | bit 1 = hover_idle | bit 2 = allow_perch
pub const AERIAL_FLAG_IS_PERCHED: u32 = 1 << 0;
pub const AERIAL_FLAG_HOVER_IDLE: u32 = 1 << 1;
pub const AERIAL_FLAG_ALLOW_PERCH: u32 = 1 << 2;

// bit 0 = armed | bit 1 = break_blocks
pub const EXPLOSIVE_FUSE_FLAG_ARMED: u32 = 1 << 0;
pub const EXPLOSIVE_FUSE_FLAG_BREAK_BLOCKS: u32 = 1 << 1;

// bit 0 = active | bit 1 = despawn_on_empty | bit 2 = dim_light
pub const FUEL_BURNER_FLAG_ACTIVE: u32 = 1 << 0;
pub const FUEL_BURNER_FLAG_DESPAWN_ON_EMPTY: u32 = 1 << 1;
pub const FUEL_BURNER_FLAG_DIM_LIGHT: u32 = 1 << 2;

pub const LIGHT_ANIM_STEADY: u8 = 0;
pub const LIGHT_ANIM_FLICKER: u8 = 1;
pub const LIGHT_ANIM_PULSE: u8 = 2;
pub const LIGHT_ANIM_STROBE: u8 = 3;
pub const LIGHT_ANIM_DAY_NIGHT: u8 = 4;

pub const MESSAGE_BLOCK_PLACED: &str = "vox:block_placed";
pub const MESSAGE_BLOCK_BROKEN: &str = "vox:block_broken";
pub const MESSAGE_VOXEL_EDIT_REFUSED: &str = "vox:voxel_edit_refused";
pub const MESSAGE_NEIGHBOR_CHANGED: &str = "vox:neighbor_changed";
pub const MESSAGE_CHUNK_LOADED: &str = "vox:chunk_loaded";
pub const MESSAGE_CHUNK_UNLOADED: &str = "vox:chunk_unloaded";
pub const MESSAGE_STRUCTURE_SPAWNED: &str = "vox:structure_spawned";
pub const MESSAGE_STRUCTURE_UNLOADED: &str = "vox:structure_unloaded";
pub const MESSAGE_STRUCTURE_VOXEL_BROKEN: &str = "vox:structure_voxel_broken";
pub const MESSAGE_STRUCTURE_VOXEL_REPLACED: &str = "vox:structure_voxel_replaced";
pub const MESSAGE_RANDOM_VOXEL_TICK: &str = "vox:random_voxel_tick";
pub const MESSAGE_RANDOM_SURFACE_TICK: &str = "vox:random_surface_tick";
pub const MESSAGE_RANDOM_MOB_TICK: &str = "vox:random_mob_tick";
pub const MESSAGE_RANDOM_STRUCTURE_TICK: &str = "vox:random_structure_tick";
pub const MESSAGE_RANDOM_CHUNK_TICK: &str = "vox:random_chunk_tick";
pub const MESSAGE_MOB_SPAWNED: &str = "vox:mob_spawned";
pub const MESSAGE_MOB_SPAWN_REFUSED: &str = "vox:mob_spawn_refused";
pub const MESSAGE_MOB_GREW_UP: &str = "vox:mob_grew_up";
pub const MESSAGE_MOB_DIED: &str = "vox:mob_died";
pub const MESSAGE_MOB_ATTACKED: &str = "vox:mob_attacked";
pub const MESSAGE_MOB_ALERTED: &str = "vox:mob_alerted";
pub const MESSAGE_AUDIO_ZONE_ENTERED: &str = "vox:audio_zone_entered";
pub const MESSAGE_AUDIO_ZONE_EXITED: &str = "vox:audio_zone_exited";
pub const MESSAGE_WIND_CHANGED: &str = "vox:wind_changed";
pub const MESSAGE_DAY_PHASE_CHANGED: &str = "vox:day_phase_changed";
pub const MESSAGE_UI_ACTION: &str = "vox:ui_action";

pub const DAY_PHASE_NIGHT: u8 = 0;
pub const DAY_PHASE_DAWN: u8 = 1;
pub const DAY_PHASE_DAY: u8 = 2;
pub const DAY_PHASE_DUSK: u8 = 3;

pub const COLUMN_ACCESS_READ: u32 = 0;
pub const COLUMN_ACCESS_WRITE: u32 = 1;
pub const COLUMN_ACCESS_WITH: u32 = 2;
pub const COLUMN_ACCESS_WITHOUT: u32 = 3;

pub const STAGE_FIXED_EVERY_TICK: u32 = 0;
pub const STAGE_FIXED_FAST: u32 = 1;
pub const STAGE_FIXED_MEDIUM: u32 = 2;
pub const STAGE_FIXED_SLOW: u32 = 3;
pub const STAGE_FIXED_VERY_SLOW: u32 = 4;
pub const STAGE_FIXED_CUSTOM_INTERVAL: u32 = 5;
pub const STAGE_POST_FIXED: u32 = 6;

pub const CMD_OP_SPAWN: u8 = 1;
pub const CMD_OP_DESPAWN: u8 = 2;
pub const CMD_OP_INSERT: u8 = 3;
pub const CMD_OP_REMOVE: u8 = 4;
pub const CMD_OP_EMIT_MESSAGE: u8 = 5;
pub const CMD_OP_QUEUE_VOXEL_EDIT: u8 = 6;
pub const CMD_OP_SPAWN_MOB: u8 = 7;

pub const ENTITY_TARGET_REAL: u8 = 0;
pub const ENTITY_TARGET_TEMP: u8 = 1;

pub const REFLECT_KIND_U8: u8 = 1;
pub const REFLECT_KIND_I8: u8 = 2;
pub const REFLECT_KIND_U16: u8 = 3;
pub const REFLECT_KIND_I16: u8 = 4;
pub const REFLECT_KIND_U32: u8 = 5;
pub const REFLECT_KIND_I32: u8 = 6;
pub const REFLECT_KIND_U64: u8 = 7;
pub const REFLECT_KIND_I64: u8 = 8;
pub const REFLECT_KIND_F32: u8 = 9;
pub const REFLECT_KIND_F64: u8 = 10;
pub const REFLECT_KIND_BOOL: u8 = 11;
pub const REFLECT_KIND_VEC2_F32: u8 = 12;
pub const REFLECT_KIND_VEC3_F32: u8 = 13;
pub const REFLECT_KIND_VEC4_F32: u8 = 14;
pub const REFLECT_KIND_VEC3_I32: u8 = 15;

#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct VoxBool(pub u8);

impl VoxBool {
    pub const FALSE: Self = Self(0);
    pub const TRUE: Self = Self(1);

    pub const fn from_bool(value: bool) -> Self {
        Self(if value { 1 } else { 0 })
    }

    pub const fn is_true(self) -> bool {
        self.0 != 0
    }
}

impl From<bool> for VoxBool {
    fn from(value: bool) -> Self {
        Self::from_bool(value)
    }
}

impl From<VoxBool> for bool {
    fn from(value: VoxBool) -> Self {
        value.is_true()
    }
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct EntityId(pub u64);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ColumnAccess {
    pub component_handle: u32,
    pub mode: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct FrameHeader {
    pub dt: f32,
    pub fixed_delta_seconds: f32,
    pub elapsed_seconds: f64,
    pub tick: u64,
    pub world_seed: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct BatchColumnDesc {
    pub offset: u32,
    pub stride: u32,
    pub access_mode: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct BatchHeader {
    pub entity_count: u32,
    pub column_count: u32,
    pub entities_offset: u32,
    pub event_bytes_len: u32,
    pub columns: [BatchColumnDesc; MAX_QUERY_COLUMNS],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct CommandHeader {
    pub opcode: u8,
    pub target_kind: u8,
    pub reserved: u16,
    pub component_or_message_handle: u32,
    pub target_entity: u64,
    pub payload_len: u32,
    pub padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct EventRecordHeader {
    pub message_handle: u32,
    pub payload_len: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct EventRouteRule {
    pub message_handle: u32,
    pub match_kind: u16,
    pub field_offset: u16,
    pub match_value: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct VoxelCoordBatchEntry {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub padding: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct DayPhaseChangedMessage {
    pub day_index: u64,
    pub day_fraction: f32,
    pub previous_phase: u8,
    pub current_phase: u8,
    pub reserved: u16,
}

const _: () = assert!(size_of::<DayPhaseChangedMessage>() == 16);
const _: () = assert!(align_of::<DayPhaseChangedMessage>() == 8);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct UiActionMessage {
    pub action_hash: u64,
    pub screen_hash: u64,
    pub target_entity: u64,
    pub int_param: i64,
    pub float_param: f32,
    pub flags: u32,
}

const _: () = assert!(size_of::<UiActionMessage>() == 40);
const _: () = assert!(align_of::<UiActionMessage>() == 8);

pub const fn ui_hash_name(name: &str) -> u64 {
    let bytes = name.as_bytes();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut index = 0usize;
    while index < bytes.len() {
        hash ^= bytes[index] as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        index += 1;
    }
    hash
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct WindChangedMessage {
    pub velocity_x: f32,
    pub velocity_z: f32,
    pub speed: f32,
    pub sector: u32,
}

const _: () = assert!(size_of::<WindChangedMessage>() == 16);
const _: () = assert!(align_of::<WindChangedMessage>() == 4);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AudioZoneMessage {
    pub trigger_entity_bits: u64,
    pub position: [f32; 3],
    pub zone_id: u32,
    pub priority: i32,
    pub reserved: u32,
}

const _: () = assert!(size_of::<AudioZoneMessage>() == 32);
const _: () = assert!(align_of::<AudioZoneMessage>() == 8);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct BlockChangedMessage {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub old_block_id: u32,
    pub new_block_id: u32,
    pub cause: u8,
    pub flags: u8,
    pub reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct VoxelEditRefusedMessage {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub attempted_block_id: u32,
    pub cause: u8,
    pub reserved: [u8; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct NeighborChangedMessage {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block_id: u32,
    pub source_dx: i8,
    pub source_dy: i8,
    pub source_dz: i8,
    pub cause: u8,
    pub source_old_block_id: u32,
    pub source_new_block_id: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct BeforeBlockPlaceEvent {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub existing_block_id: u32,
    pub placed_block_id: u32,
    pub face_dx: i8,
    pub face_dy: i8,
    pub face_dz: i8,
    pub cause: u8,
    pub actor_entity_bits: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct BeforeBlockBreakEvent {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub target_block_id: u32,
    pub cause: u8,
    pub flags: u8,
    pub reserved: u16,
    pub padding: u32,
    pub actor_entity_bits: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct EditGuardVerdict {
    pub action: u32,
    pub replacement_block_id: u32,
}

impl EditGuardVerdict {
    pub const fn allow() -> Self {
        Self {
            action: GUARD_ALLOW,
            replacement_block_id: 0,
        }
    }

    pub const fn deny() -> Self {
        Self {
            action: GUARD_DENY,
            replacement_block_id: 0,
        }
    }

    pub const fn replace(replacement_block_id: u32) -> Self {
        Self {
            action: GUARD_REPLACE,
            replacement_block_id,
        }
    }

    pub const fn place_and_break() -> Self {
        Self {
            action: GUARD_PLACE_AND_BREAK,
            replacement_block_id: 0,
        }
    }

    pub const fn pack_u64(self) -> u64 {
        (self.action as u64) | ((self.replacement_block_id as u64) << 32)
    }

    pub const fn unpack_u64(packed: u64) -> Self {
        Self {
            action: (packed & 0xFFFF_FFFF) as u32,
            replacement_block_id: (packed >> 32) as u32,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SpatialEntityHit {
    pub entity_bits: u64,
    pub position: [f32; 3],
    pub distance_sq: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct VoxelRaycastHit {
    pub hit: u32,
    pub voxel: [i32; 3],
    pub normal: [i32; 3],
    pub block_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ChunkTickerDesc {
    pub ticker_id_hash: u64,
    pub filter_hash: u64,
    pub domain: u8,
    pub distribution: u8,
    pub scaling_mode: u8,
    pub catchup_policy: u8,
    pub radius_chunks: u16,
    pub samples_per_chunk: u16,
    pub period_ticks: u32,
    pub mean_interval_seconds: f32,
    pub raw_probability: f32,
    pub max_events_per_tick: u32,
    pub filter_kind: u16,
    pub reserved: u16,
    pub padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct RandomVoxelTickMessage {
    pub ticker_id_hash: u64,
    pub rng_seed: u64,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block_id: u32,
    pub elapsed_ticks: u32,
    // bit 0 = is_surface | bit 1 = is_catchup
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct RandomSurfaceTickMessage {
    pub ticker_id_hash: u64,
    pub rng_seed: u64,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block_id: u32,
    pub elapsed_ticks: u32,
    // bit 0 = is_surface | bit 1 = is_catchup
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct RandomMobTickMessage {
    pub ticker_id_hash: u64,
    pub rng_seed: u64,
    pub entity_bits: u64,
    pub chunk_x: i32,
    pub chunk_y: i32,
    pub chunk_z: i32,
    pub species_id: u32,
    pub mobs_in_chunk: u32,
    pub elapsed_ticks: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct RandomStructureTickMessage {
    pub ticker_id_hash: u64,
    pub rng_seed: u64,
    pub structure_id: u32,
    pub instance_index: u32,
    pub instance_generation: u32,
    pub rotation_yaw: u32,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub anchor_z: i32,
    pub elapsed_ticks: u32,
    pub entity_bits: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct RandomChunkTickMessage {
    pub ticker_id_hash: u64,
    pub rng_seed: u64,
    pub chunk_x: i32,
    pub chunk_y: i32,
    pub chunk_z: i32,
    pub distance_chunks_sq: u32,
    pub elapsed_ticks: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct ChunkLifecycleMessage {
    pub chunk_x: i32,
    pub chunk_y: i32,
    pub chunk_z: i32,
    pub reserved: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct StructureLifecycleMessage {
    pub structure_id: u32,
    pub instance_index: u32,
    pub instance_generation: u32,
    pub rotation_yaw: u32,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub anchor_z: i32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct StructureVoxelEventMessage {
    pub structure_id: u32,
    pub instance_index: u32,
    pub instance_generation: u32,
    pub rotation_yaw: u32,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub anchor_z: i32,
    pub voxel_x: i32,
    pub voxel_y: i32,
    pub voxel_z: i32,
    pub old_block_id: u32,
    pub new_block_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiTransform {
    pub position: [f32; 3],
    pub rotation: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiVelocity {
    pub linear: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct AbiVoxelPosition {
    pub coord: [i32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct AbiVoxelBlockId {
    pub block_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct AbiLastSimulatedTick {
    pub tick: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiDynamicVoxelLight {
    pub intensity_scale: f32,
    pub range_scale: f32,
    pub flicker_boost: f32,
    pub active: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct AbiSubvoxelRecipe {
    pub generator_hash: u64,
    pub seed: u32,
    pub stage: u16,
    pub flags: u16,
    pub params: [u32; 4],
}

const _: () = assert!(size_of::<AbiSubvoxelRecipe>() == 32);
const _: () = assert!(align_of::<AbiSubvoxelRecipe>() == 8);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AbiPlayerTag;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct AbiMobSpeciesId {
    pub species_id: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobVitals {
    pub health: f32,
    pub hunger: f32,
    pub fear: f32,
    pub energy: f32,
    pub ai_phase: u16,
    pub reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobBrainState {
    pub active_action: u8,
    pub sub_stage: u8,
    pub reserved: u16,
    pub action_timer: f32,
    pub hysteresis_bonus: f32,
    pub target_voxel: [i32; 3],
    pub has_target_voxel: u32,
    pub pad_target: u32,
    pub target_entity_bits: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobAnimationIntent {
    pub action_id: u8,
    pub sub_stage: u8,
    pub grounded: u8,
    pub frozen: u8,
    pub speed_ratio: f32,
    pub look_target: [f32; 3],
    pub has_look_target: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobLocomotion {
    pub desired_velocity_xz: [f32; 2],
    pub velocity: [f32; 3],
    pub yaw_radians: f32,
    pub max_step_up: f32,
    pub min_step_width: f32,
    pub snap_to_ground: f32,
    pub half_extents: [f32; 3],
    pub grounded: u8,
    pub frozen: u8,
    pub jump_requested: u8,
    pub locomotion_mode: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobMovementConfig {
    pub walk_speed: f32,
    pub flee_speed: f32,
    pub half_extents: [f32; 3],
    pub max_step_up: u8,
    pub max_safe_drop: u8,
    pub reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobHerbivoreAi {
    pub edible_tag_hash: u64,
    pub perception_radius: i32,
    pub flee_trigger_distance: f32,
    pub flee_safe_distance: f32,
    pub hysteresis_bonus: f32,
    pub hunger_decay_per_second: f32,
    pub graze_duration_seconds: f32,
    pub graze_satiety_gain: f32,
    pub grazed_replacement_block_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobPerception {
    pub vision_radius: f32,
    pub hearing_radius: f32,
    pub block_scan_radius: i32,
    pub fov_cos: f32,
    pub require_los: u8,
    pub reserved: [u8; 3],
    pub nearest_threat_pos: [f32; 3],
    pub nearest_threat_dist: f32,
    pub threat_kind: u8,
    pub reserved2: [u8; 3],
    pub nearest_threat_entity_bits: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobDiet {
    pub edible_block_tag_hashes: [u64; 4],
    pub edible_block_tag_count: u32,
    pub search_radius: i32,
    pub hunger_decay_per_second: f32,
    pub graze_duration_seconds: f32,
    pub satiety_gain: f32,
    pub grazed_replacement_block_id: u32,
    pub hysteresis_bonus: f32,
    pub reserved: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobFear {
    pub fear_mob_tag_hashes: [u64; 4],
    pub fear_block_tag_hashes: [u64; 4],
    pub fear_mob_tag_count: u32,
    pub fear_block_tag_count: u32,
    pub trigger_distance: f32,
    pub safe_distance: f32,
    // bit 0 = player | bit 1 = mobs | bit 2 = blocks
    pub fear_flags: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobGroundLocomotion {
    pub avoid_block_tag_hashes: [u64; 4],
    pub avoid_block_tag_count: u32,
    pub walk_speed: f32,
    pub flee_speed: f32,
    pub half_extents: [f32; 3],
    pub max_step_up: u8,
    pub max_safe_drop: u8,
    pub reserved: [u8; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobAerialLocomotion {
    pub perch_block_tag_hashes: [u64; 2],
    pub perch_block_tag_count: u32,
    pub cruise_speed: f32,
    pub flee_speed: f32,
    pub min_agl: f32,
    pub max_agl: f32,
    pub vertical_speed: f32,
    pub obstacle_avoid_radius: f32,
    pub perch_chance: f32,
    pub perch_timer: f32,
    // bit 0 = is_perched | bit 1 = hover_idle | bit 2 = allow_perch
    pub aerial_flags: u32,
    pub target_altitude: f32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobBrainOverride {
    pub override_action: u8,
    pub override_priority: u8,
    pub active: u8,
    pub reserved: u8,
    pub ttl_ticks: u32,
    pub target_pos: [f32; 3],
    pub has_target_pos: u32,
    pub target_entity_bits: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobLifecycle {
    pub mother_entity_bits: u64,
    pub damage_author_bits: u64,
    pub last_update_tick: u64,
    pub age_seconds: f32,
    pub adult_age_seconds: f32,
    pub max_age_seconds: f32,
    pub baby_scale: f32,
    pub scale: f32,
    pub litter_cooldown_seconds: f32,
    pub death_timer_seconds: f32,
    // bit 0 = adult | bit 1 = dying
    pub lifecycle_flags: u32,
    pub damage_cause: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobPredation {
    pub prey_mob_tag_hashes: [u64; 4],
    pub prey_mob_tag_count: u32,
    pub hunt_speed: f32,
    pub attack_reach: f32,
    pub attack_damage: f32,
    pub attack_interval_seconds: f32,
    pub satiety_gain: f32,
    pub give_up_seconds: f32,
    pub attack_cooldown_seconds: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobHerd {
    pub companion_mob_tag_hash: u64,
    pub herd_radius: f32,
    pub cohesion: f32,
    pub alert_radius: f32,
    pub alert_max_hops: u32,
    pub alert_timer_seconds: f32,
    pub alert_hops: u32,
    pub alert_position: [f32; 3],
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobNeeds {
    pub thirst: f32,
    pub sleepiness: f32,
    pub loneliness: f32,
    pub thirst_per_second: f32,
    pub sleepiness_per_second: f32,
    pub loneliness_per_second: f32,
    pub drink_seconds: f32,
    pub water_search_radius: f32,
    pub sleep_start_day_fraction: f32,
    pub sleep_end_day_fraction: f32,
    // bit 0 = thirst | bit 1 = sleep | bit 2 = company
    pub needs_flags: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobHome {
    pub home_position: [f32; 3],
    pub home_radius: f32,
    // bit 0 = is_set | bit 1 = set_on_spawn | bit 2 = return_to_sleep
    pub home_flags: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiMobAquaticLocomotion {
    pub swim_speed: f32,
    pub flee_speed: f32,
    pub vertical_speed: f32,
    pub min_depth: f32,
    pub max_depth: f32,
    pub buoyancy: f32,
    pub obstacle_avoid_radius: f32,
    pub max_out_of_water_seconds: f32,
    pub out_of_water_seconds: f32,
    pub target_depth: f32,
    // bit 0 = in_water | bit 1 = stranded | bit 2 = amphibious
    pub aquatic_flags: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct MobSpawnedMessage {
    pub entity_bits: u64,
    pub mother_entity_bits: u64,
    pub position: [f32; 3],
    pub species_id: u32,
    pub cause: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct MobSpawnRefusedMessage {
    pub species_name_hash: u64,
    pub position: [f32; 3],
    pub reason: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct MobGrewUpMessage {
    pub entity_bits: u64,
    pub position: [f32; 3],
    pub species_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct MobDiedMessage {
    pub entity_bits: u64,
    pub author_entity_bits: u64,
    pub position: [f32; 3],
    pub species_id: u32,
    pub cause: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct MobAttackedMessage {
    pub attacker_entity_bits: u64,
    pub target_entity_bits: u64,
    pub position: [f32; 3],
    pub damage: f32,
    pub attacker_species_id: u32,
    pub target_species_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct MobAlertedMessage {
    pub entity_bits: u64,
    pub source_entity_bits: u64,
    pub threat_position: [f32; 3],
    pub species_id: u32,
    pub hop: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiSpawnMobParams {
    pub species_name_hash: u64,
    pub position: [f32; 3],
    pub yaw_radians: f32,
    pub age_seconds: f32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiExplosiveFuse {
    pub remaining_ticks: u32,
    pub power: f32,
    pub radius: f32,
    pub knockback_impulse: f32,
    pub entity_damage: f32,
    pub fire_chance: f32,
    pub chain_delay_ticks: u32,
    // bit 0 = armed | bit 1 = break_blocks
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiExplosiveParams {
    pub center: [i32; 3],
    pub power: f32,
    pub radius: f32,
    pub knockback_impulse: f32,
    pub entity_damage: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiFuelBurner {
    pub remaining_seconds: f32,
    pub max_seconds: f32,
    pub low_fuel_threshold: f32,
    pub depleted_block_id: u32,
    pub burn_rate: f32,
    // bit 0 = active | bit 1 = despawn_on_empty | bit 2 = dim_light
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiLightAnimator {
    pub profile: u8,
    pub reserved: [u8; 3],
    pub base_intensity: f32,
    pub base_range: f32,
    pub amplitude: f32,
    pub frequency_hz: f32,
    pub phase_offset: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiWindSource {
    pub direction: [f32; 3],
    pub range: f32,
    pub radius: f32,
    pub strength: f32,
    // bit 0 = desligada | bit 1 = atravessa blocos
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiAudioTriggerBox {
    pub minimum: [f32; 3],
    pub maximum: [f32; 3],
    pub fade_blocks: f32,
    pub zone_id: u32,
    pub enter_sound_id: u32,
    pub exit_sound_id: u32,
    pub priority: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiWindResistance {
    pub resistance: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct AbiStructureInstance {
    pub structure_id: u32,
    pub instance_index: u32,
    pub instance_generation: u32,
    pub rotation_yaw: u32,
    pub anchor: [i32; 3],
}

const _: () = assert!(size_of::<VoxBool>() == 1);
const _: () = assert!(align_of::<VoxBool>() == 1);
const _: () = assert!(size_of::<EntityId>() == 8);
const _: () = assert!(size_of::<ColumnAccess>() == 8);
const _: () = assert!(size_of::<FrameHeader>() == 32);
const _: () = assert!(size_of::<BatchColumnDesc>() == 16);
const _: () = assert!(size_of::<BatchHeader>() == 272);
const _: () = assert!(size_of::<CommandHeader>() == 24);
const _: () = assert!(align_of::<CommandHeader>() == 8);
const _: () = assert!(size_of::<EventRecordHeader>() == 8);
const _: () = assert!(size_of::<EventRouteRule>() == 16);
const _: () = assert!(align_of::<EventRouteRule>() == 8);
const _: () = assert!(size_of::<VoxelCoordBatchEntry>() == 16);
const _: () = assert!(size_of::<BlockChangedMessage>() == 24);
const _: () = assert!(align_of::<BlockChangedMessage>() == 4);
const _: () = assert!(size_of::<NeighborChangedMessage>() == 32);
const _: () = assert!(align_of::<NeighborChangedMessage>() == 4);
const _: () = assert!(size_of::<BeforeBlockPlaceEvent>() == 32);
const _: () = assert!(align_of::<BeforeBlockPlaceEvent>() == 8);
const _: () = assert!(size_of::<BeforeBlockBreakEvent>() == 32);
const _: () = assert!(align_of::<BeforeBlockBreakEvent>() == 8);
const _: () = assert!(size_of::<EditGuardVerdict>() == 8);
const _: () = assert!(align_of::<EditGuardVerdict>() == 4);
const _: () = assert!(size_of::<SpatialEntityHit>() == 24);
const _: () = assert!(align_of::<SpatialEntityHit>() == 8);
const _: () = assert!(size_of::<VoxelRaycastHit>() == 32);
const _: () = assert!(align_of::<VoxelRaycastHit>() == 4);
const _: () = assert!(size_of::<ChunkTickerDesc>() == 48);
const _: () = assert!(align_of::<ChunkTickerDesc>() == 8);
const _: () = assert!(size_of::<RandomVoxelTickMessage>() == 40);
const _: () = assert!(align_of::<RandomVoxelTickMessage>() == 8);
const _: () = assert!(size_of::<RandomSurfaceTickMessage>() == 40);
const _: () = assert!(align_of::<RandomSurfaceTickMessage>() == 8);
const _: () = assert!(size_of::<RandomMobTickMessage>() == 48);
const _: () = assert!(align_of::<RandomMobTickMessage>() == 8);
const _: () = assert!(size_of::<RandomStructureTickMessage>() == 56);
const _: () = assert!(align_of::<RandomStructureTickMessage>() == 8);
const _: () = assert!(size_of::<RandomChunkTickMessage>() == 40);
const _: () = assert!(align_of::<RandomChunkTickMessage>() == 8);
const _: () = assert!(size_of::<ChunkLifecycleMessage>() == 16);
const _: () = assert!(size_of::<StructureLifecycleMessage>() == 32);
const _: () = assert!(align_of::<StructureLifecycleMessage>() == 4);
const _: () = assert!(size_of::<StructureVoxelEventMessage>() == 48);
const _: () = assert!(align_of::<StructureVoxelEventMessage>() == 4);
const _: () = assert!(size_of::<AbiTransform>() == 24);
const _: () = assert!(size_of::<AbiVelocity>() == 12);
const _: () = assert!(size_of::<AbiVoxelPosition>() == 12);
const _: () = assert!(size_of::<AbiVoxelBlockId>() == 4);
const _: () = assert!(size_of::<AbiLastSimulatedTick>() == 8);
const _: () = assert!(size_of::<AbiDynamicVoxelLight>() == 16);
const _: () = assert!(align_of::<AbiDynamicVoxelLight>() == 4);
const _: () = assert!(size_of::<AbiPlayerTag>() == 0);
const _: () = assert!(size_of::<AbiMobSpeciesId>() == 2);
const _: () = assert!(align_of::<AbiMobSpeciesId>() == 2);
const _: () = assert!(size_of::<AbiMobVitals>() == 20);
const _: () = assert!(align_of::<AbiMobVitals>() == 4);
const _: () = assert!(size_of::<AbiMobBrainState>() == 40);
const _: () = assert!(align_of::<AbiMobBrainState>() == 8);
const _: () = assert!(size_of::<AbiMobAnimationIntent>() == 24);
const _: () = assert!(align_of::<AbiMobAnimationIntent>() == 4);
const _: () = assert!(size_of::<AbiMobLocomotion>() == 52);
const _: () = assert!(align_of::<AbiMobLocomotion>() == 4);
const _: () = assert!(size_of::<AbiMobMovementConfig>() == 24);
const _: () = assert!(align_of::<AbiMobMovementConfig>() == 4);
const _: () = assert!(size_of::<AbiMobHerbivoreAi>() == 40);
const _: () = assert!(align_of::<AbiMobHerbivoreAi>() == 8);
const _: () = assert!(size_of::<AbiMobPerception>() == 48);
const _: () = assert!(align_of::<AbiMobPerception>() == 8);
const _: () = assert!(size_of::<AbiMobDiet>() == 72);
const _: () = assert!(align_of::<AbiMobDiet>() == 8);
const _: () = assert!(size_of::<AbiMobFear>() == 88);
const _: () = assert!(align_of::<AbiMobFear>() == 8);
const _: () = assert!(size_of::<AbiMobGroundLocomotion>() == 64);
const _: () = assert!(align_of::<AbiMobGroundLocomotion>() == 8);
const _: () = assert!(size_of::<AbiMobAerialLocomotion>() == 64);
const _: () = assert!(align_of::<AbiMobAerialLocomotion>() == 8);
const _: () = assert!(size_of::<AbiMobBrainOverride>() == 32);
const _: () = assert!(align_of::<AbiMobBrainOverride>() == 8);
const _: () = assert!(size_of::<AbiMobLifecycle>() == 64);
const _: () = assert!(align_of::<AbiMobLifecycle>() == 8);
const _: () = assert!(size_of::<AbiMobPredation>() == 64);
const _: () = assert!(align_of::<AbiMobPredation>() == 8);
const _: () = assert!(size_of::<AbiMobHerd>() == 48);
const _: () = assert!(align_of::<AbiMobHerd>() == 8);
const _: () = assert!(size_of::<AbiMobNeeds>() == 48);
const _: () = assert!(align_of::<AbiMobNeeds>() == 4);
const _: () = assert!(size_of::<AbiMobHome>() == 24);
const _: () = assert!(align_of::<AbiMobHome>() == 4);
const _: () = assert!(size_of::<AbiMobAquaticLocomotion>() == 48);
const _: () = assert!(align_of::<AbiMobAquaticLocomotion>() == 4);
const _: () = assert!(size_of::<MobSpawnedMessage>() == 40);
const _: () = assert!(align_of::<MobSpawnedMessage>() == 8);
const _: () = assert!(size_of::<MobSpawnRefusedMessage>() == 24);
const _: () = assert!(align_of::<MobSpawnRefusedMessage>() == 8);
const _: () = assert!(size_of::<MobGrewUpMessage>() == 24);
const _: () = assert!(align_of::<MobGrewUpMessage>() == 8);
const _: () = assert!(size_of::<MobDiedMessage>() == 40);
const _: () = assert!(align_of::<MobDiedMessage>() == 8);
const _: () = assert!(size_of::<MobAttackedMessage>() == 40);
const _: () = assert!(align_of::<MobAttackedMessage>() == 8);
const _: () = assert!(size_of::<MobAlertedMessage>() == 40);
const _: () = assert!(align_of::<MobAlertedMessage>() == 8);
const _: () = assert!(size_of::<AbiSpawnMobParams>() == 32);
const _: () = assert!(align_of::<AbiSpawnMobParams>() == 8);
const _: () = assert!(size_of::<AbiExplosiveFuse>() == 32);
const _: () = assert!(align_of::<AbiExplosiveFuse>() == 4);
const _: () = assert!(size_of::<AbiExplosiveParams>() == 28);
const _: () = assert!(align_of::<AbiExplosiveParams>() == 4);
const _: () = assert!(size_of::<AbiFuelBurner>() == 24);
const _: () = assert!(align_of::<AbiFuelBurner>() == 4);
const _: () = assert!(size_of::<AbiLightAnimator>() == 24);
const _: () = assert!(align_of::<AbiLightAnimator>() == 4);
const _: () = assert!(size_of::<AbiAudioTriggerBox>() == 44);
const _: () = assert!(align_of::<AbiAudioTriggerBox>() == 4);
const _: () = assert!(size_of::<AbiWindSource>() == 28);
const _: () = assert!(align_of::<AbiWindSource>() == 4);
const _: () = assert!(size_of::<AbiWindResistance>() == 4);
const _: () = assert!(size_of::<AbiStructureInstance>() == 28);
const _: () = assert!(align_of::<AbiStructureInstance>() == 4);

pub const fn fnv1a_64_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut index = 0usize;
    while index < bytes.len() {
        hash ^= bytes[index] as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3u64);
        index += 1;
    }
    hash
}

#[cfg(test)]
mod tests {
    use core::mem::{align_of, offset_of, size_of};

    use super::*;

    #[test]
    fn abi_layouts_and_offsets_match_contract() {
        assert_eq!(size_of::<FrameHeader>(), 32);
        assert_eq!(align_of::<FrameHeader>(), 8);
        assert_eq!(offset_of!(FrameHeader, elapsed_seconds), 8);
        assert_eq!(offset_of!(FrameHeader, tick), 16);
        assert_eq!(offset_of!(FrameHeader, world_seed), 24);

        assert_eq!(size_of::<CommandHeader>(), 24);
        assert_eq!(offset_of!(CommandHeader, target_entity), 8);
        assert_eq!(offset_of!(CommandHeader, payload_len), 16);

        assert_eq!(size_of::<StructureLifecycleMessage>(), 32);
        assert_eq!(size_of::<StructureVoxelEventMessage>(), 48);
        assert_eq!(offset_of!(StructureVoxelEventMessage, voxel_x), 28);
        assert_eq!(offset_of!(StructureVoxelEventMessage, old_block_id), 40);

        assert_eq!(size_of::<BatchHeader>(), 272);
        assert_eq!(offset_of!(BatchHeader, columns), 16);

        assert_eq!(offset_of!(AbiMobBrainState, target_voxel), 12);
        assert_eq!(offset_of!(AbiMobBrainState, has_target_voxel), 24);
        assert_eq!(offset_of!(AbiMobBrainState, pad_target), 28);
        assert_eq!(offset_of!(AbiMobBrainState, target_entity_bits), 32);
        assert_eq!(offset_of!(AbiMobLocomotion, velocity), 8);
        assert_eq!(offset_of!(AbiMobLocomotion, half_extents), 36);
        assert_eq!(offset_of!(AbiMobLocomotion, grounded), 48);
        assert_eq!(offset_of!(AbiMobLocomotion, locomotion_mode), 51);
        assert_eq!(offset_of!(AbiMobMovementConfig, half_extents), 8);
        assert_eq!(offset_of!(AbiMobPerception, nearest_threat_entity_bits), 40);
        assert_eq!(offset_of!(AbiMobDiet, edible_block_tag_count), 32);
        assert_eq!(offset_of!(AbiMobFear, fear_mob_tag_count), 64);
        assert_eq!(offset_of!(AbiMobFear, fear_flags), 80);
        assert_eq!(offset_of!(AbiMobGroundLocomotion, avoid_block_tag_count), 32);
        assert_eq!(offset_of!(AbiMobGroundLocomotion, half_extents), 44);
        assert_eq!(offset_of!(AbiMobAerialLocomotion, perch_block_tag_count), 16);
        assert_eq!(offset_of!(AbiMobAerialLocomotion, aerial_flags), 52);
        assert_eq!(offset_of!(AbiMobBrainOverride, target_entity_bits), 24);
        assert_eq!(offset_of!(AbiExplosiveFuse, flags), 28);
        assert_eq!(offset_of!(AbiFuelBurner, flags), 20);
        assert_eq!(offset_of!(AbiLightAnimator, phase_offset), 20);
        assert_eq!(offset_of!(AbiMobMovementConfig, max_step_up), 20);
        assert_eq!(offset_of!(AbiMobHerbivoreAi, perception_radius), 8);
        assert_eq!(offset_of!(AbiMobHerbivoreAi, grazed_replacement_block_id), 36);
        assert_eq!(offset_of!(AbiStructureInstance, anchor), 16);

        assert_eq!(size_of::<EventRouteRule>(), 16);
        assert_eq!(align_of::<EventRouteRule>(), 8);
        assert_eq!(offset_of!(EventRouteRule, match_kind), 4);
        assert_eq!(offset_of!(EventRouteRule, field_offset), 6);
        assert_eq!(offset_of!(EventRouteRule, match_value), 8);

        assert_eq!(fnv1a_64_hash(b""), 0xcbf2_9ce4_8422_2325u64);
        assert_eq!(fnv1a_64_hash(b"cactus"), fnv1a_64_hash("cactus".as_bytes()));
        assert_ne!(fnv1a_64_hash(b"cactus"), fnv1a_64_hash(b"edible_grass"));

        assert_eq!(offset_of!(BlockChangedMessage, cause), 20);
        assert_eq!(offset_of!(BlockChangedMessage, flags), 21);
        assert_eq!(offset_of!(BlockChangedMessage, reserved), 22);
        assert_eq!(offset_of!(NeighborChangedMessage, block_id), 12);
        assert_eq!(offset_of!(NeighborChangedMessage, cause), 19);
        assert_eq!(offset_of!(NeighborChangedMessage, source_old_block_id), 20);
        assert_eq!(offset_of!(BeforeBlockPlaceEvent, actor_entity_bits), 24);
        assert_eq!(offset_of!(BeforeBlockBreakEvent, actor_entity_bits), 24);
        assert_eq!(offset_of!(SpatialEntityHit, position), 8);
        assert_eq!(offset_of!(SpatialEntityHit, distance_sq), 20);
        assert_eq!(offset_of!(VoxelRaycastHit, normal), 16);
        assert_eq!(offset_of!(VoxelRaycastHit, block_id), 28);

        let verdict = EditGuardVerdict::replace(42);
        assert_eq!(EditGuardVerdict::unpack_u64(verdict.pack_u64()), verdict);
        assert_eq!(
            EditGuardVerdict::unpack_u64(EditGuardVerdict::place_and_break().pack_u64()).action,
            GUARD_PLACE_AND_BREAK
        );
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct AbiFluidSample {
    pub fluid_id: u32,
    pub mass: u32,
    pub body_id: u32,
    pub flow_packed: u32,
}

const _: () = assert!(core::mem::size_of::<AbiFluidSample>() == 16);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct AbiWindSample {
    pub velocity: [f32; 3],
    pub free_speed: f32,
}

const _: () = assert!(size_of::<AbiWindSample>() == 16);
