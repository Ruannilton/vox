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
pub const COMPONENT_STRUCTURE_INSTANCE: &str = "vox:structure_instance";

pub const MESSAGE_BLOCK_PLACED: &str = "vox:block_placed";
pub const MESSAGE_BLOCK_BROKEN: &str = "vox:block_broken";
pub const MESSAGE_CHUNK_LOADED: &str = "vox:chunk_loaded";
pub const MESSAGE_CHUNK_UNLOADED: &str = "vox:chunk_unloaded";
pub const MESSAGE_STRUCTURE_SPAWNED: &str = "vox:structure_spawned";
pub const MESSAGE_STRUCTURE_UNLOADED: &str = "vox:structure_unloaded";
pub const MESSAGE_STRUCTURE_VOXEL_BROKEN: &str = "vox:structure_voxel_broken";
pub const MESSAGE_STRUCTURE_VOXEL_REPLACED: &str = "vox:structure_voxel_replaced";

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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct BlockChangedMessage {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub old_block_id: u32,
    pub new_block_id: u32,
    pub reserved: u32,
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
    pub reserved: u8,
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
        assert_eq!(offset_of!(AbiMobMovementConfig, half_extents), 8);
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
    }
}
