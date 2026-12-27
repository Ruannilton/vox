use std::collections::{BTreeMap, HashMap, HashSet};

use bevy_ecs::prelude::{
    Commands, Component, Entity, Query, Res, ResMut, Resource, With, World,
};
use glam::Vec3;
use vox_save::region_of_chunk;

use crate::ecs::{FixedTimeAccumulator, FluidHandle, PreviousTransform, Transform, Velocity};
use crate::physics::JUMP_HEIGHT_VOXELS;
use crate::physics_world::{
    CharacterControllerConfig, PHYSICS_GRAVITY_Y, PHYSICS_TERMINAL_VELOCITY_Y, PhysicsWorld,
    VoxelColliderCache,
};
use crate::stateful_voxel::{capture_dynamic_components, insert_dynamic_components};
use crate::tick_schedule::SimulationClock;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::chunk_coordinate_from_world;
use crate::voxel_fluid_worker::FluidBridge;
use crate::voxel_mirror::MirrorPageState;
use crate::voxel_types::{ChunkCoordinate, MAX_MOB_PROXY_INSTANCES, MobProxyInstance};
use crate::wasm_ecs_runtime::MirrorHandle;
use crate::world_regions::RegionCoordinate;

pub const MOB_ACTION_IDLE: u8 = 0;
pub const MOB_ACTION_WANDER: u8 = 1;
pub const MOB_ACTION_GRAZE: u8 = 2;
pub const MOB_ACTION_FLEE: u8 = 3;

pub const MOB_STAGE_SEEKING: u8 = 0;
pub const MOB_STAGE_MOVING: u8 = 1;
pub const MOB_STAGE_EXECUTING: u8 = 2;

pub const MOB_SPECIES_HERBIVORE_ID: u16 = 0;
pub const MOB_DEFAULT_MAX_ACTIVE: usize = 8;

pub const MOB_COLOR_IDLE: u32 = 0xFF88_AA77;
pub const MOB_COLOR_WANDER: u32 = 0xFF44_BB66;
pub const MOB_COLOR_GRAZE: u32 = 0xFF33_CCEE;
pub const MOB_COLOR_FLEE: u32 = 0xFF33_44EE;
pub const MOB_COLOR_FROZEN: u32 = 0xFF88_8888;
pub const MOB_HEADING_COLOR: u32 = 0xFF22_22FF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobHabitat {
    Land,
    Water,
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MobSpeciesId(pub u16);

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobLocomotion {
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

impl Default for MobLocomotion {
    fn default() -> Self {
        Self {
            desired_velocity_xz: [0.0, 0.0],
            velocity: [0.0, 0.0, 0.0],
            yaw_radians: 0.0,
            max_step_up: 1.05,
            min_step_width: 0.25,
            snap_to_ground: 0.5,
            half_extents: [0.45, 0.55, 0.45],
            grounded: 0,
            frozen: 0,
            jump_requested: 0,
            locomotion_mode: vox_mod_abi::MOB_LOCOMOTION_MODE_GROUND,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobMovementConfig {
    pub walk_speed: f32,
    pub flee_speed: f32,
    pub half_extents: [f32; 3],
    pub max_step_up: u8,
    pub max_safe_drop: u8,
    pub reserved: u16,
}

impl Default for MobMovementConfig {
    fn default() -> Self {
        Self {
            walk_speed: 2.8,
            flee_speed: 5.2,
            half_extents: [0.45, 0.55, 0.45],
            max_step_up: 1,
            max_safe_drop: 3,
            reserved: 0,
        }
    }
}

impl MobMovementConfig {
    pub fn from_spec(spec: &MobSpeciesSpec) -> Self {
        Self {
            walk_speed: spec.walk_speed,
            flee_speed: spec.flee_speed,
            half_extents: spec.half_extents.to_array(),
            max_step_up: spec.max_step_up,
            max_safe_drop: spec.max_safe_drop,
            reserved: 0,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobHerbivoreAi {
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

impl Default for MobHerbivoreAi {
    fn default() -> Self {
        Self {
            edible_tag_hash: crate::voxel_assets::fnv1a_64_tag("edible_grass"),
            perception_radius: 12,
            flee_trigger_distance: 6.5,
            flee_safe_distance: 11.0,
            hysteresis_bonus: 0.28,
            hunger_decay_per_second: 0.03,
            graze_duration_seconds: 2.0,
            graze_satiety_gain: 0.55,
            grazed_replacement_block_id: 0,
        }
    }
}

impl MobHerbivoreAi {
    pub fn from_spec(spec: &MobSpeciesSpec) -> Self {
        Self {
            edible_tag_hash: 0,
            perception_radius: spec.perception_radius,
            flee_trigger_distance: spec.flee_trigger_distance,
            flee_safe_distance: spec.flee_safe_distance,
            hysteresis_bonus: spec.hysteresis_bonus,
            hunger_decay_per_second: spec.hunger_decay_per_second,
            graze_duration_seconds: spec.graze_duration_seconds,
            graze_satiety_gain: spec.graze_satiety_gain,
            grazed_replacement_block_id: spec.grazed_replacement_block_id,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobVitals {
    pub health: f32,
    pub hunger: f32,
    pub fear: f32,
    pub energy: f32,
    pub ai_phase: u16,
    pub reserved: u16,
}

impl Default for MobVitals {
    fn default() -> Self {
        Self {
            health: 1.0,
            hunger: 0.35,
            fear: 0.0,
            energy: 1.0,
            ai_phase: 0,
            reserved: 0,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug)]
pub struct MobBrainState {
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

impl Default for MobBrainState {
    fn default() -> Self {
        Self {
            active_action: MOB_ACTION_IDLE,
            sub_stage: MOB_STAGE_SEEKING,
            reserved: 0,
            action_timer: 0.0,
            hysteresis_bonus: 0.25,
            target_voxel: [0; 3],
            has_target_voxel: 0,
            pad_target: 0,
            target_entity_bits: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathStatus {
    #[default]
    Idle,
    Pending,
    Ready,
    Unreachable,
}

#[derive(Component, Clone, Debug, Default)]
pub struct MobNavigation {
    pub waypoints: Vec<[i32; 3]>,
    pub current_waypoint: usize,
    pub path_status: PathStatus,
    pub pending_goal: Option<[i32; 3]>,
    pub replan_cooldown_ticks: u32,
    pub edge_blocked_ticks: u32,
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobPerception {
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

impl Default for MobPerception {
    fn default() -> Self {
        Self {
            vision_radius: 12.0,
            hearing_radius: 6.0,
            block_scan_radius: 6,
            fov_cos: -1.0,
            require_los: 0,
            reserved: [0; 3],
            nearest_threat_pos: [0.0; 3],
            nearest_threat_dist: f32::MAX,
            threat_kind: vox_mod_abi::THREAT_KIND_NONE,
            reserved2: [0; 3],
            nearest_threat_entity_bits: 0,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobDiet {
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

impl Default for MobDiet {
    fn default() -> Self {
        Self {
            edible_block_tag_hashes: [0; 4],
            edible_block_tag_count: 0,
            search_radius: 12,
            hunger_decay_per_second: 0.03,
            graze_duration_seconds: 2.0,
            satiety_gain: 0.55,
            grazed_replacement_block_id: 0,
            hysteresis_bonus: 0.28,
            reserved: [0; 3],
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobFear {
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

impl Default for MobFear {
    fn default() -> Self {
        Self {
            fear_mob_tag_hashes: [0; 4],
            fear_block_tag_hashes: [0; 4],
            fear_mob_tag_count: 0,
            fear_block_tag_count: 0,
            trigger_distance: 6.5,
            safe_distance: 11.0,
            fear_flags: vox_mod_abi::FEAR_FLAG_PLAYER,
            reserved: 0,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobGroundLocomotion {
    pub avoid_block_tag_hashes: [u64; 4],
    pub avoid_block_tag_count: u32,
    pub walk_speed: f32,
    pub flee_speed: f32,
    pub half_extents: [f32; 3],
    pub max_step_up: u8,
    pub max_safe_drop: u8,
    pub reserved: [u8; 6],
}

impl Default for MobGroundLocomotion {
    fn default() -> Self {
        Self {
            avoid_block_tag_hashes: [0; 4],
            avoid_block_tag_count: 0,
            walk_speed: 2.8,
            flee_speed: 5.2,
            half_extents: [0.45, 0.55, 0.45],
            max_step_up: 1,
            max_safe_drop: 3,
            reserved: [0; 6],
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobAerialLocomotion {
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

impl Default for MobAerialLocomotion {
    fn default() -> Self {
        Self {
            perch_block_tag_hashes: [0; 2],
            perch_block_tag_count: 0,
            cruise_speed: 3.5,
            flee_speed: 6.0,
            min_agl: 3.0,
            max_agl: 8.0,
            vertical_speed: 2.5,
            obstacle_avoid_radius: 2.5,
            perch_chance: 0.15,
            perch_timer: 0.0,
            aerial_flags: vox_mod_abi::AERIAL_FLAG_HOVER_IDLE,
            target_altitude: 5.0,
            reserved: 0,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct MobBrainOverride {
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
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct MobAnimationIntent {
    pub action_id: u8,
    pub sub_stage: u8,
    pub grounded: u8,
    pub frozen: u8,
    pub speed_ratio: f32,
    pub look_target: [f32; 3],
    pub has_look_target: u32,
}

const _: () = assert!(
    std::mem::size_of::<MobSpeciesId>() == std::mem::size_of::<vox_mod_abi::AbiMobSpeciesId>()
);
const _: () = assert!(
    std::mem::align_of::<MobSpeciesId>() == std::mem::align_of::<vox_mod_abi::AbiMobSpeciesId>()
);
const _: () = assert!(
    std::mem::size_of::<MobVitals>() == std::mem::size_of::<vox_mod_abi::AbiMobVitals>()
);
const _: () = assert!(
    std::mem::align_of::<MobVitals>() == std::mem::align_of::<vox_mod_abi::AbiMobVitals>()
);
const _: () = assert!(
    std::mem::size_of::<MobBrainState>() == std::mem::size_of::<vox_mod_abi::AbiMobBrainState>()
);
const _: () = assert!(
    std::mem::align_of::<MobBrainState>() == std::mem::align_of::<vox_mod_abi::AbiMobBrainState>()
);
const _: () = assert!(
    std::mem::size_of::<MobAnimationIntent>()
        == std::mem::size_of::<vox_mod_abi::AbiMobAnimationIntent>()
);
const _: () = assert!(
    std::mem::align_of::<MobAnimationIntent>()
        == std::mem::align_of::<vox_mod_abi::AbiMobAnimationIntent>()
);
const _: () = assert!(
    std::mem::size_of::<MobLocomotion>() == std::mem::size_of::<vox_mod_abi::AbiMobLocomotion>()
);
const _: () = assert!(
    std::mem::align_of::<MobLocomotion>() == std::mem::align_of::<vox_mod_abi::AbiMobLocomotion>()
);
const _: () = assert!(
    std::mem::size_of::<MobMovementConfig>()
        == std::mem::size_of::<vox_mod_abi::AbiMobMovementConfig>()
);
const _: () = assert!(
    std::mem::align_of::<MobMovementConfig>()
        == std::mem::align_of::<vox_mod_abi::AbiMobMovementConfig>()
);
const _: () = assert!(
    std::mem::size_of::<MobHerbivoreAi>() == std::mem::size_of::<vox_mod_abi::AbiMobHerbivoreAi>()
);
const _: () = assert!(
    std::mem::align_of::<MobHerbivoreAi>()
        == std::mem::align_of::<vox_mod_abi::AbiMobHerbivoreAi>()
);
const _: () = assert!(
    std::mem::size_of::<MobPerception>() == std::mem::size_of::<vox_mod_abi::AbiMobPerception>()
);
const _: () = assert!(
    std::mem::align_of::<MobPerception>() == std::mem::align_of::<vox_mod_abi::AbiMobPerception>()
);
const _: () = assert!(
    std::mem::size_of::<MobDiet>() == std::mem::size_of::<vox_mod_abi::AbiMobDiet>()
);
const _: () = assert!(
    std::mem::align_of::<MobDiet>() == std::mem::align_of::<vox_mod_abi::AbiMobDiet>()
);
const _: () = assert!(
    std::mem::size_of::<MobFear>() == std::mem::size_of::<vox_mod_abi::AbiMobFear>()
);
const _: () = assert!(
    std::mem::align_of::<MobFear>() == std::mem::align_of::<vox_mod_abi::AbiMobFear>()
);
const _: () = assert!(
    std::mem::size_of::<MobGroundLocomotion>()
        == std::mem::size_of::<vox_mod_abi::AbiMobGroundLocomotion>()
);
const _: () = assert!(
    std::mem::align_of::<MobGroundLocomotion>()
        == std::mem::align_of::<vox_mod_abi::AbiMobGroundLocomotion>()
);
const _: () = assert!(
    std::mem::size_of::<MobAerialLocomotion>()
        == std::mem::size_of::<vox_mod_abi::AbiMobAerialLocomotion>()
);
const _: () = assert!(
    std::mem::align_of::<MobAerialLocomotion>()
        == std::mem::align_of::<vox_mod_abi::AbiMobAerialLocomotion>()
);
const _: () = assert!(
    std::mem::size_of::<MobBrainOverride>()
        == std::mem::size_of::<vox_mod_abi::AbiMobBrainOverride>()
);
const _: () = assert!(
    std::mem::align_of::<MobBrainOverride>()
        == std::mem::align_of::<vox_mod_abi::AbiMobBrainOverride>()
);

#[derive(Clone, Debug)]
pub struct MobSpeciesSpec {
    pub id: u16,
    pub habitat: MobHabitat,
    pub name: String,
    pub rig_name: String,
    pub half_extents: Vec3,
    pub walk_speed: f32,
    pub flee_speed: f32,
    pub max_step_up: u8,
    pub max_safe_drop: u8,
    pub perception_radius: i32,
    pub flee_trigger_distance: f32,
    pub flee_safe_distance: f32,
    pub edible_block_ids: Vec<u16>,
    pub grazed_replacement_block_id: u32,
    pub base_color_rgba: u32,
    pub hysteresis_bonus: f32,
    pub hunger_decay_per_second: f32,
    pub graze_duration_seconds: f32,
    pub graze_satiety_gain: f32,
    pub anim_idle: String,
    pub anim_walk: String,
    pub anim_graze: String,
    pub anim_flee: String,
}

#[derive(Resource, Clone, Debug)]
pub struct MobSpeciesCatalog {
    species: Vec<MobSpeciesSpec>,
    tag_blocks_by_hash: HashMap<u64, Vec<u16>>,
}

impl Default for MobSpeciesCatalog {
    fn default() -> Self {
        Self {
            species: vec![MobSpeciesSpec {
                id: MOB_SPECIES_HERBIVORE_ID,
                habitat: MobHabitat::Land,
                name: "core:herbivore_pilot".to_owned(),
                rig_name: "core:herbivore_pilot".to_owned(),
                half_extents: Vec3::new(0.45, 0.55, 0.45),
                walk_speed: 2.8,
                flee_speed: 5.2,
                max_step_up: 1,
                max_safe_drop: 3,
                perception_radius: 12,
                flee_trigger_distance: 6.5,
                flee_safe_distance: 11.0,
                edible_block_ids: Vec::new(),
                grazed_replacement_block_id: 0,
                base_color_rgba: MOB_COLOR_IDLE,
                hysteresis_bonus: 0.28,
                hunger_decay_per_second: 0.03,
                graze_duration_seconds: 2.0,
                graze_satiety_gain: 0.55,
                anim_idle: "idle".to_owned(),
                anim_walk: "walk".to_owned(),
                anim_graze: "graze".to_owned(),
                anim_flee: "flee".to_owned(),
            }],
            tag_blocks_by_hash: HashMap::new(),
        }
    }
}

impl MobSpeciesSpec {
    pub(crate) fn can_spawn_at(&self, feet_voxel: [i32; 3], fluid: Option<&FluidBridge>) -> bool {
        let Some(fluid) = fluid else {
            return self.habitat == MobHabitat::Land;
        };
        let body_height = (self.half_extents.y * 2.0).ceil().max(1.0) as i32;
        fluid.is_water_known(feet_voxel)
            && (0..body_height).all(|offset| {
                let voxel = [feet_voxel[0], feet_voxel[1] + offset, feet_voxel[2]];
                self.habitat.accepts_water(fluid.sample_at(voxel).mass > 0)
            })
    }
}

impl MobHabitat {
    fn accepts_water(self, has_water: bool) -> bool {
        match self {
            Self::Land => !has_water,
            Self::Water => has_water,
        }
    }
}

impl MobSpeciesCatalog {
    pub fn blocks_with_tag_hash(&self, tag_hash: u64) -> &[u16] {
        self.tag_blocks_by_hash
            .get(&tag_hash)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn from_assets(assets: &VoxelAssets) -> Self {
        let mut catalog = Self::default();
        for entry in &assets.block_tags {
            let tag_hash = crate::voxel_assets::fnv1a_64_tag(&entry.tag_name);
            catalog
                .tag_blocks_by_hash
                .entry(tag_hash)
                .or_insert_with(|| assets.blocks_with_tag_hash(tag_hash));
        }
        let tagged_grass = assets.blocks_with_tag("edible_grass");
        let mut grass_id = None;
        let mut dirt_id = None;
        for (index, name) in assets.block_names.iter().enumerate() {
            if name == "core:grama" {
                grass_id = Some(index as u16);
            } else if name == "core:terra" {
                dirt_id = Some(index as u32);
            }
        }
        if !assets.mob_species.is_empty() {
            let mut parsed_species = Vec::with_capacity(assets.mob_species.len());
            for (index, entry) in assets.mob_species.iter().enumerate() {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&entry.json_source) {
                    let mod_ns = entry
                        .species_name
                        .split(':')
                        .next()
                        .unwrap_or("core");
                    let raw_rig = value
                        .get("rig")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or(&entry.species_name);
                    let rig_name = if raw_rig.contains(':') {
                        raw_rig.to_owned()
                    } else {
                        format!("{mod_ns}:{raw_rig}")
                    };
                    let half_extents = value
                        .get("half_extents")
                        .and_then(serde_json::Value::as_array)
                        .filter(|arr| arr.len() >= 3)
                        .map(|arr| {
                            Vec3::new(
                                arr[0].as_f64().unwrap_or(0.45) as f32,
                                arr[1].as_f64().unwrap_or(0.55) as f32,
                                arr[2].as_f64().unwrap_or(0.45) as f32,
                            )
                        })
                        .unwrap_or_else(|| Vec3::new(0.45, 0.55, 0.45));
                    let mut edible_block_ids = Vec::new();
                    if let Some(tags) = value.get("edible_tags").and_then(serde_json::Value::as_array) {
                        for tag_val in tags {
                            if let Some(tag) = tag_val.as_str() {
                                edible_block_ids.extend(assets.blocks_with_tag(tag));
                            }
                        }
                    }
                    if let Some(blocks) = value.get("edible_blocks").and_then(serde_json::Value::as_array) {
                        for blk_val in blocks {
                            if let Some(blk_name) = blk_val.as_str() {
                                for (blk_id, name) in assets.block_names.iter().enumerate().skip(1) {
                                    if name == blk_name {
                                        edible_block_ids.push(blk_id as u16);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    edible_block_ids.sort_unstable();
                    edible_block_ids.dedup();
                    if edible_block_ids.is_empty() {
                        if !tagged_grass.is_empty() {
                            edible_block_ids = tagged_grass.clone();
                        } else if let Some(grass) = grass_id {
                            edible_block_ids.push(grass);
                        }
                    }
                    let grazed_replacement_block_id = value
                        .get("grazed_replacement_block")
                        .and_then(serde_json::Value::as_str)
                        .and_then(|target| {
                            assets
                                .block_names
                                .iter()
                                .position(|name| name == target)
                                .map(|idx| idx as u32)
                        })
                        .or(dirt_id)
                        .unwrap_or(0);
                    let base_color_rgba = value
                        .get("base_color")
                        .or_else(|| value.get("base_color_hex"))
                        .and_then(serde_json::Value::as_str)
                        .and_then(parse_species_hex_rgba)
                        .unwrap_or(MOB_COLOR_IDLE);
                    let anim_map = value.get("animation_map").and_then(serde_json::Value::as_object);
                    let anim_idle = anim_map
                        .and_then(|m| m.get("idle"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("idle")
                        .to_owned();
                    let anim_walk = anim_map
                        .and_then(|m| m.get("walk").or_else(|| m.get("wander")))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("walk")
                        .to_owned();
                    let anim_graze = anim_map
                        .and_then(|m| m.get("graze"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("graze")
                        .to_owned();
                    let anim_flee = anim_map
                        .and_then(|m| m.get("flee"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("flee")
                        .to_owned();
                    parsed_species.push(MobSpeciesSpec {
                        habitat: MobHabitat::Land,
                        id: index as u16,
                        name: entry.species_name.clone(),
                        rig_name,
                        half_extents,
                        walk_speed: value.get("walk_speed").and_then(serde_json::Value::as_f64).unwrap_or(2.8) as f32,
                        flee_speed: value.get("flee_speed").and_then(serde_json::Value::as_f64).unwrap_or(5.2) as f32,
                        max_step_up: value.get("max_step_up").and_then(serde_json::Value::as_u64).unwrap_or(1) as u8,
                        max_safe_drop: value.get("max_safe_drop").and_then(serde_json::Value::as_u64).unwrap_or(3) as u8,
                        perception_radius: value.get("perception_radius").and_then(serde_json::Value::as_i64).unwrap_or(12) as i32,
                        flee_trigger_distance: value.get("flee_trigger_distance").and_then(serde_json::Value::as_f64).unwrap_or(6.5) as f32,
                        flee_safe_distance: value.get("flee_safe_distance").and_then(serde_json::Value::as_f64).unwrap_or(11.0) as f32,
                        edible_block_ids,
                        grazed_replacement_block_id,
                        base_color_rgba,
                        hysteresis_bonus: value.get("hysteresis_bonus").and_then(serde_json::Value::as_f64).unwrap_or(0.28) as f32,
                        hunger_decay_per_second: value.get("hunger_decay_per_second").and_then(serde_json::Value::as_f64).unwrap_or(0.03) as f32,
                        graze_duration_seconds: value.get("graze_duration_seconds").and_then(serde_json::Value::as_f64).unwrap_or(2.0) as f32,
                        graze_satiety_gain: value.get("graze_satiety_gain").and_then(serde_json::Value::as_f64).unwrap_or(0.55) as f32,
                        anim_idle,
                        anim_walk,
                        anim_graze,
                        anim_flee,
                    });
                }
            }
            if !parsed_species.is_empty() {
                catalog.species = parsed_species;
                return catalog;
            }
        }
        if let Some(herbivore) = catalog.species.first_mut() {
            if !tagged_grass.is_empty() {
                herbivore.edible_block_ids = tagged_grass;
            } else if let Some(grass) = grass_id {
                herbivore.edible_block_ids = vec![grass];
            }
            if let Some(dirt) = dirt_id {
                herbivore.grazed_replacement_block_id = dirt;
            }
        }
        catalog
    }

    pub fn get(&self, species_id: u16) -> Option<&MobSpeciesSpec> {
        self.species.get(species_id as usize)
    }

    pub fn species(&self) -> &[MobSpeciesSpec] {
        &self.species
    }

    pub fn set_edible_blocks(&mut self, species_id: u16, edible: Vec<u16>, replacement: u32) {
        if let Some(spec) = self.species.get_mut(species_id as usize) {
            spec.edible_block_ids = edible;
            spec.grazed_replacement_block_id = replacement;
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ReservationEntry {
    owner: Entity,
    expires_at_tick: u64,
}

#[derive(Resource, Default, Debug)]
pub struct VoxelReservationTable {
    entries: HashMap<[i32; 3], ReservationEntry>,
}

impl VoxelReservationTable {
    pub fn try_reserve(
        &mut self,
        voxel: [i32; 3],
        owner: Entity,
        current_tick: u64,
        ttl_ticks: u64,
    ) -> bool {
        if let Some(existing) = self.entries.get(&voxel)
            && existing.owner != owner
            && existing.expires_at_tick > current_tick
        {
            return false;
        }
        self.entries.insert(
            voxel,
            ReservationEntry {
                owner,
                expires_at_tick: current_tick.saturating_add(ttl_ticks.max(1)),
            },
        );
        true
    }

    pub fn release_owner(&mut self, owner: Entity) {
        self.entries.retain(|_, entry| entry.owner != owner);
    }

    pub fn prune_expired(&mut self, current_tick: u64) {
        self.entries
            .retain(|_, entry| entry.expires_at_tick > current_tick);
    }

    pub fn owner_of(&self, voxel: [i32; 3], current_tick: u64) -> Option<Entity> {
        let entry = self.entries.get(&voxel)?;
        (entry.expires_at_tick > current_tick).then_some(entry.owner)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DormantMobRecord {
    pub species_id: u16,
    pub position: Vec3,
    pub yaw_radians: f32,
    pub vitals: MobVitals,
    pub dynamic_components: Vec<crate::stateful_voxel::DormantDynamicComponent>,
}

#[derive(Resource, Default, Debug)]
pub struct DormantEntityStore {
    chunks: HashMap<ChunkCoordinate, Vec<DormantMobRecord>>,
    awaiting_ground: HashSet<ChunkCoordinate>,
}

impl DormantEntityStore {
    pub fn chunk_record_count(&self, chunk: ChunkCoordinate) -> usize {
        self.chunks.get(&chunk).map_or(0, Vec::len)
    }

    pub(crate) fn restore(&mut self, record: DormantMobRecord) {
        let chunk = chunk_coordinate_from_world(record.position.to_array());
        self.awaiting_ground.insert(chunk);
        self.chunks.entry(chunk).or_default().push(record);
    }
}

#[derive(Default, Debug)]
pub(crate) struct MobChunkIndex {
    entities_by_chunk: HashMap<ChunkCoordinate, Vec<Entity>>,
}

impl MobChunkIndex {
    pub(crate) fn build(world: &mut World) -> Self {
        let _zone = vox_tracy::zone_span("mob_chunk_index_build");
        let mut index = Self::default();
        let mut query =
            world.query::<(Entity, &MobSpeciesId, &Transform, &MobLocomotion, &MobVitals)>();
        for (entity, _, transform, _, _) in query.iter(world) {
            index.insert(entity, transform.position);
        }
        index
    }

    pub(crate) fn track(&mut self, world: &World, entity: Entity) {
        if world.get::<MobSpeciesId>(entity).is_some()
            && world.get::<MobLocomotion>(entity).is_some()
            && world.get::<MobVitals>(entity).is_some()
            && let Some(transform) = world.get::<Transform>(entity)
        {
            self.insert(entity, transform.position);
        }
    }

    pub(crate) fn hydrate_chunk(&mut self, world: &mut World, chunk: ChunkCoordinate) {
        let mut entities = hydrate_mobs_in_chunk(world, chunk);
        let chunk_above = [chunk[0], chunk[1] + 1, chunk[2]];
        let restored_above = world
            .get_resource_mut::<DormantEntityStore>()
            .is_some_and(|mut store| {
                store.awaiting_ground.remove(&chunk);
                store.awaiting_ground.remove(&chunk_above)
            });
        if restored_above {
            entities.extend(hydrate_mobs_in_chunk(world, chunk_above));
        }
        for entity in entities {
            self.track(world, entity);
        }
    }

    pub(crate) fn dehydrate_chunk(&mut self, world: &mut World, chunk: ChunkCoordinate) {
        let Some(entities) = self.entities_by_chunk.remove(&chunk) else {
            return;
        };
        let mut records = Vec::with_capacity(entities.len());
        for entity in entities {
            let Some(record) = dormant_record(world, entity) else {
                continue;
            };
            if let Some(mut reservations) = world.get_resource_mut::<VoxelReservationTable>() {
                reservations.release_owner(entity);
            }
            let _ = world.despawn(entity);
            records.push(record);
        }
        if records.is_empty() {
            return;
        }
        world
            .resource_mut::<DormantEntityStore>()
            .chunks
            .entry(chunk)
            .or_default()
            .extend(records);
    }

    fn insert(&mut self, entity: Entity, position: Vec3) {
        let entities = self
            .entities_by_chunk
            .entry(chunk_coordinate_from_world(position.to_array()))
            .or_default();
        if !entities.contains(&entity) {
            entities.push(entity);
        }
    }
}

#[derive(Resource, Default, Debug)]
pub struct MobRenderProxyBuffer {
    pub instances: Vec<MobProxyInstance>,
}

#[derive(Resource, Default, Debug)]
pub struct MobSpawnerState {
    pub enabled: bool,
    pub max_active: usize,
    pub next_phase: u16,
    pub seeded_once: bool,
}

pub(crate) fn spawn_mob_with_commands(
    commands: &mut Commands,
    spec: &MobSpeciesSpec,
    position: Vec3,
    yaw_radians: f32,
    vitals: MobVitals,
) {
    let species_id = spec.id;
    let entity_cmd = commands.spawn((
        MobSpeciesId(spec.id),
        Transform {
            position,
            rotation: Vec3::new(0.0, yaw_radians, 0.0),
        },
        PreviousTransform {
            position,
            rotation: Vec3::new(0.0, yaw_radians, 0.0),
        },
        Velocity::default(),
        MobLocomotion {
            yaw_radians,
            max_step_up: spec.max_step_up as f32 + 0.05,
            min_step_width: 0.25,
            snap_to_ground: 0.5,
            half_extents: spec.half_extents.to_array(),
            ..Default::default()
        },
        vitals,
        MobBrainState {
            hysteresis_bonus: spec.hysteresis_bonus,
            ..Default::default()
        },
        MobNavigation::default(),
        MobAnimationIntent::default(),
        crate::mob_anim::MobAnimationState::default(),
    ));
    let spawned_entity = entity_cmd.id();
    let fallback_spec = spec.clone();
    commands.queue(move |world: &mut World| {
        let prefabs = world
            .get_resource::<crate::stateful_voxel::EntityPrefabsCatalog>()
            .map(|catalog| catalog.mob_prefabs(species_id).to_vec())
            .unwrap_or_default();
        if !prefabs.is_empty() {
            crate::wasm_ecs_runtime::apply_prefab_components(world, spawned_entity, &prefabs);
        } else if let Ok(mut entity_mut) = world.get_entity_mut(spawned_entity) {
            entity_mut.insert((
                MobMovementConfig::from_spec(&fallback_spec),
                MobHerbivoreAi::from_spec(&fallback_spec),
            ));
        }
        sync_mob_locomotion_from_movement_config(world, spawned_entity);
    });
}

pub fn spawn_mob_entity(
    world: &mut World,
    species_id: u16,
    position: Vec3,
    yaw_radians: f32,
    vitals: MobVitals,
) -> Option<Entity> {
    let spec = world
        .get_resource::<MobSpeciesCatalog>()?
        .get(species_id)?
        .clone();
    let entity = world
        .spawn((
            MobSpeciesId(species_id),
            Transform {
                position,
                rotation: Vec3::new(0.0, yaw_radians, 0.0),
            },
            PreviousTransform {
                position,
                rotation: Vec3::new(0.0, yaw_radians, 0.0),
            },
            Velocity::default(),
            MobLocomotion {
                desired_velocity_xz: [0.0, 0.0],
                velocity: [0.0, 0.0, 0.0],
                yaw_radians,
                grounded: 0,
                frozen: 0,
                jump_requested: 0,
                locomotion_mode: vox_mod_abi::MOB_LOCOMOTION_MODE_GROUND,
                max_step_up: spec.max_step_up as f32 + 0.05,
                min_step_width: 0.25,
                snap_to_ground: 0.5,
                half_extents: spec.half_extents.to_array(),
            },
            vitals,
            MobBrainState {
                hysteresis_bonus: spec.hysteresis_bonus,
                ..Default::default()
            },
            MobNavigation::default(),
            MobAnimationIntent::default(),
            crate::mob_anim::MobAnimationState::default(),
        ))
        .id();
    let prefabs = world
        .get_resource::<crate::stateful_voxel::EntityPrefabsCatalog>()
        .map(|catalog| catalog.mob_prefabs(species_id).to_vec())
        .unwrap_or_default();
    if !prefabs.is_empty() {
        crate::wasm_ecs_runtime::apply_prefab_components(world, entity, &prefabs);
    } else if let Ok(mut entity_mut) = world.get_entity_mut(entity) {
        entity_mut.insert((
            MobMovementConfig::from_spec(&spec),
            MobHerbivoreAi::from_spec(&spec),
        ));
    }
    sync_mob_locomotion_from_movement_config(world, entity);
    Some(entity)
}

fn sync_mob_locomotion_from_movement_config(world: &mut World, entity: Entity) {
    let config = world.get::<MobMovementConfig>(entity).copied();
    let ground = world.get::<MobGroundLocomotion>(entity).copied();
    let has_aerial = world.get::<MobAerialLocomotion>(entity).is_some();
    let herbivore = world.get::<MobHerbivoreAi>(entity).copied();
    let has_perception = world.get::<MobPerception>(entity).is_some();
    let has_diet = world.get::<MobDiet>(entity).is_some();
    let has_fear = world.get::<MobFear>(entity).is_some();

    if let Some(mut locomotion) = world.get_mut::<MobLocomotion>(entity) {
        if has_aerial {
            locomotion.locomotion_mode = vox_mod_abi::MOB_LOCOMOTION_MODE_AERIAL;
        }
        if let Some(ground_cfg) = ground {
            locomotion.half_extents = ground_cfg.half_extents;
            locomotion.max_step_up = ground_cfg.max_step_up as f32 + 0.05;
        } else if let Some(config) = config {
            locomotion.half_extents = config.half_extents;
            locomotion.max_step_up = config.max_step_up as f32 + 0.05;
        }
    }

    if let Ok(mut entity_mut) = world.get_entity_mut(entity) {
        if let Some(config) = config
            && ground.is_none()
            && !has_aerial
        {
            entity_mut.insert(MobGroundLocomotion {
                walk_speed: config.walk_speed,
                flee_speed: config.flee_speed,
                half_extents: config.half_extents,
                max_step_up: config.max_step_up,
                max_safe_drop: config.max_safe_drop,
                ..Default::default()
            });
        }
        if let Some(ai) = herbivore {
            if !has_perception {
                entity_mut.insert(MobPerception {
                    vision_radius: ai.perception_radius.max(1) as f32,
                    hearing_radius: (ai.perception_radius.max(1) as f32) * 0.5,
                    block_scan_radius: ai.perception_radius.clamp(1, 8),
                    ..Default::default()
                });
            }
            if !has_diet {
                let mut hashes = [0u64; 4];
                let count = if ai.edible_tag_hash != 0 {
                    hashes[0] = ai.edible_tag_hash;
                    1
                } else {
                    0
                };
                entity_mut.insert(MobDiet {
                    edible_block_tag_hashes: hashes,
                    edible_block_tag_count: count,
                    search_radius: ai.perception_radius,
                    hunger_decay_per_second: ai.hunger_decay_per_second,
                    graze_duration_seconds: ai.graze_duration_seconds,
                    satiety_gain: ai.graze_satiety_gain,
                    grazed_replacement_block_id: ai.grazed_replacement_block_id,
                    hysteresis_bonus: ai.hysteresis_bonus,
                    reserved: [0; 3],
                });
            }
            if !has_fear {
                entity_mut.insert(MobFear {
                    trigger_distance: ai.flee_trigger_distance,
                    safe_distance: ai.flee_safe_distance,
                    fear_flags: vox_mod_abi::FEAR_FLAG_PLAYER,
                    ..Default::default()
                });
            }
        }
    }
}

pub(crate) fn hydrate_mobs_in_chunk(world: &mut World, chunk: ChunkCoordinate) -> Vec<Entity> {
    let Some(records) = world
        .resource_mut::<DormantEntityStore>()
        .chunks
        .remove(&chunk)
    else {
        return Vec::new();
    };
    let mut hydrated = Vec::with_capacity(records.len());
    for record in records {
        let Some(entity) = spawn_mob_entity(
            world,
            record.species_id,
            record.position,
            record.yaw_radians,
            record.vitals,
        ) else {
            continue;
        };
        hydrated.push(entity);
        insert_dynamic_components(world, entity, &record.dynamic_components);
    }
    hydrated
}

pub(crate) fn extract_mob_records(
    world: &mut World,
    region: RegionCoordinate,
) -> Vec<DormantMobRecord> {
    let mut index = MobChunkIndex::build(world);
    let active_chunks: Vec<ChunkCoordinate> = index
        .entities_by_chunk
        .keys()
        .copied()
        .filter(|&chunk| region_of_chunk(chunk) == region)
        .collect();
    for chunk in active_chunks {
        index.dehydrate_chunk(world, chunk);
    }
    let mut store = world.resource_mut::<DormantEntityStore>();
    store
        .awaiting_ground
        .retain(|&chunk| region_of_chunk(chunk) != region);
    let chunks: BTreeMap<ChunkCoordinate, Vec<DormantMobRecord>> = store
        .chunks
        .extract_if(|&chunk, _| region_of_chunk(chunk) == region)
        .collect();
    chunks.into_values().flatten().collect()
}

pub(crate) fn active_mob_regions(world: &mut World) -> HashSet<RegionCoordinate> {
    MobChunkIndex::build(world)
        .entities_by_chunk
        .keys()
        .map(|&chunk| region_of_chunk(chunk))
        .collect()
}

pub(crate) fn capture_mob_records(world: &mut World) -> Vec<DormantMobRecord> {
    let mut records: Vec<DormantMobRecord> = world
        .get_resource::<DormantEntityStore>()
        .into_iter()
        .flat_map(|store| store.chunks.values().flatten())
        .cloned()
        .collect();
    let entities: Vec<Entity> = world
        .query_filtered::<Entity, With<MobSpeciesId>>()
        .iter(world)
        .collect();
    records.extend(
        entities
            .into_iter()
            .filter_map(|entity| dormant_record(world, entity)),
    );
    records
}

pub(crate) fn mob_locomotion_system(
    fixed_time: Res<FixedTimeAccumulator>,
    physics_world: Res<PhysicsWorld>,
    collider_cache: Res<VoxelColliderCache>,
    mirror_handle: Option<Res<MirrorHandle>>,
    mut query: Query<(
        &mut Transform,
        &mut PreviousTransform,
        &mut Velocity,
        &mut MobLocomotion,
    )>,
) {
    let _zone = vox_tracy::zone_span("mob_locomotion");
    let dt = fixed_time.fixed_delta_seconds;
    let Some(mirror_handle) = mirror_handle else {
        return;
    };
    let mirror = mirror_handle.0.read();

    for (mut transform, mut previous, mut velocity_comp, mut locomotion) in &mut query {
        previous.position = transform.position;
        previous.rotation = transform.rotation;

        let half_extents = Vec3::from_array(locomotion.half_extents);
        let desired_x = locomotion.desired_velocity_xz[0];
        let desired_z = locomotion.desired_velocity_xz[1];
        let margin = Vec3::splat(0.25);
        let body_min = transform.position - half_extents;
        let body_max = transform.position + half_extents;
        let check_min = body_min
            + Vec3::new(
                (desired_x * dt).min(0.0),
                (locomotion.velocity[1] * dt).min(-0.5),
                (desired_z * dt).min(0.0),
            )
            - margin;
        let check_max = body_max
            + Vec3::new(
                (desired_x * dt).max(0.0),
                (locomotion.velocity[1] * dt).max(0.5),
                (desired_z * dt).max(0.0),
            )
            + margin;

        let (ready, _) = collider_cache.is_aabb_ready(&mirror, check_min, check_max);
        if !ready {
            locomotion.frozen = 1;
            locomotion.velocity = [0.0, 0.0, 0.0];
            velocity_comp.linear = Vec3::ZERO;
            continue;
        }
        locomotion.frozen = 0;

        let mut jumping_this_step = false;
        let is_aerial = locomotion.locomotion_mode == vox_mod_abi::MOB_LOCOMOTION_MODE_AERIAL;
        let config = if is_aerial {
            locomotion.jump_requested = 0;
            CharacterControllerConfig {
                max_step_up: 0.0,
                min_step_width: 0.0,
                snap_to_ground: 0.0,
            }
        } else {
            if locomotion.jump_requested != 0 {
                locomotion.jump_requested = 0;
                if locomotion.grounded != 0 {
                    locomotion.velocity[1] =
                        (2.0 * (-PHYSICS_GRAVITY_Y) * JUMP_HEIGHT_VOXELS).sqrt();
                    locomotion.grounded = 0;
                    jumping_this_step = true;
                }
            }
            locomotion.velocity[0] = desired_x;
            locomotion.velocity[2] = desired_z;
            locomotion.velocity[1] = (locomotion.velocity[1] + PHYSICS_GRAVITY_Y * dt)
                .max(PHYSICS_TERMINAL_VELOCITY_Y);
            CharacterControllerConfig {
                max_step_up: locomotion.max_step_up,
                min_step_width: locomotion.min_step_width,
                snap_to_ground: locomotion.snap_to_ground,
            }
        };

        let velocity_vec = Vec3::from_array(locomotion.velocity);
        let move_result = physics_world.move_character_cuboid_with_config(
            dt,
            transform.position,
            half_extents,
            velocity_vec * dt,
            jumping_this_step,
            None,
            config,
        );
        transform.position += move_result.translation;
        transform.rotation.y = locomotion.yaw_radians;
        locomotion.grounded = u8::from(move_result.grounded);
        if !is_aerial && move_result.grounded && locomotion.velocity[1] < 0.0 {
            locomotion.velocity[1] = 0.0;
        }
        velocity_comp.linear = Vec3::from_array(locomotion.velocity);
    }
}

pub(crate) fn extract_mob_render_proxies_system(
    fixed_time: Res<FixedTimeAccumulator>,
    catalog: Res<MobSpeciesCatalog>,
    mob_render: Res<crate::mob_render::MobRenderFrameData>,
    mut out_buffer: ResMut<MobRenderProxyBuffer>,
    query: Query<(
        &MobSpeciesId,
        &Transform,
        &PreviousTransform,
        &MobLocomotion,
        &MobBrainState,
    )>,
) {
    let _zone = vox_tracy::zone_span("mob_proxy_extract");
    let alpha = fixed_time.render_alpha;
    out_buffer.instances.clear();
    for (species_id, transform, previous, locomotion, brain) in &query {
        if out_buffer.instances.len() >= MAX_MOB_PROXY_INSTANCES {
            break;
        }
        if let Some(species) = catalog.get(species_id.0)
            && mob_render.atlas.archetype_id(&species.rig_name).is_some()
        {
            continue;
        }
        let interpolated = previous.position.lerp(transform.position, alpha);
        let body_color = if locomotion.frozen != 0 {
            MOB_COLOR_FROZEN
        } else {
            match brain.active_action {
                MOB_ACTION_WANDER => MOB_COLOR_WANDER,
                MOB_ACTION_GRAZE => MOB_COLOR_GRAZE,
                MOB_ACTION_FLEE => MOB_COLOR_FLEE,
                _ => MOB_COLOR_IDLE,
            }
        };
        out_buffer.instances.push(MobProxyInstance {
            center_world: interpolated.to_array(),
            yaw_radians: locomotion.yaw_radians,
            half_extents: locomotion.half_extents,
            body_color_rgba: body_color,
            heading_color_rgba: MOB_HEADING_COLOR,
            flags: u32::from(locomotion.frozen),
            reserved: [0; 6],
        });
    }
}

pub(crate) fn mob_pilot_spawner_system(
    mut commands: Commands,
    clock: Res<SimulationClock>,
    catalog: Res<MobSpeciesCatalog>,
    collider_cache: Res<VoxelColliderCache>,
    mirror_handle: Option<Res<MirrorHandle>>,
    fluid_handle: Option<Res<FluidHandle>>,
    mut spawner: ResMut<MobSpawnerState>,
    player_query: Query<&Transform, With<crate::ecs::PlayerTag>>,
    mob_query: Query<Entity, With<MobSpeciesId>>,
) {
    if !spawner.enabled || spawner.seeded_once {
        return;
    }
    let Some(mirror_handle) = mirror_handle else {
        return;
    };
    let Some(player_transform) = player_query.iter().next() else {
        return;
    };
    let existing = mob_query.iter().count();
    if existing >= spawner.max_active {
        spawner.seeded_once = true;
        return;
    }
    let Some(spec) = catalog.get(MOB_SPECIES_HERBIVORE_ID) else {
        return;
    };

    let mirror = mirror_handle.0.read();
    let base_x = player_transform.position.x.floor() as i32;
    let base_y = player_transform.position.y.floor() as i32;
    let base_z = player_transform.position.z.floor() as i32;
    let offsets = [
        (4, 3),
        (-4, 3),
        (4, -4),
        (-5, -3),
        (7, 1),
        (-7, 1),
        (1, 7),
        (1, -7),
    ];

    let mut spawned = 0usize;
    for &(dx, dz) in &offsets {
        if existing + spawned >= spawner.max_active {
            break;
        }
        let world_x = base_x + dx;
        let world_z = base_z + dz;
        let Some(ground_y) = mirror.column_ground(world_x, world_z, base_y + 12) else {
            continue;
        };
        let chunk = chunk_coordinate_from_world([
            world_x as f32,
            (ground_y + 1) as f32,
            world_z as f32,
        ]);
        let materialized = mirror
            .pages
            .get(&chunk)
            .map(|&idx| &mirror.pool[idx])
            .is_some_and(|page| page.state == MirrorPageState::Materialized);
        if !materialized || !collider_cache.contains_chunk(chunk) {
            continue;
        }
        let feet_voxel = [world_x, ground_y + 1, world_z];
        let fluid = fluid_handle.as_deref().map(|handle| handle.0.as_ref());
        if !spec.can_spawn_at(feet_voxel, fluid) {
            continue;
        }
        let spawn_pos = Vec3::new(
            world_x as f32 + 0.5,
            ground_y as f32 + 1.0 + spec.half_extents.y,
            world_z as f32 + 0.5,
        );
        let phase = spawner.next_phase % 6;
        spawner.next_phase = spawner.next_phase.wrapping_add(1);
        let vitals = MobVitals {
            hunger: 0.3 + ((phase as f32) * 0.08),
            ai_phase: phase,
            ..Default::default()
        };
        let yaw = ((clock.tick as f32) * 0.3 + phase as f32).sin();
        spawn_mob_with_commands(&mut commands, spec, spawn_pos, yaw, vitals);
        spawned += 1;
    }
    if spawned > 0 {
        spawner.seeded_once = true;
    }
}

fn parse_species_hex_rgba(input: &str) -> Option<u32> {
    let raw = input.trim().trim_start_matches('#');
    if raw.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&raw[0..2], 16).ok()?;
    let g = u8::from_str_radix(&raw[2..4], 16).ok()?;
    let b = u8::from_str_radix(&raw[4..6], 16).ok()?;
    Some((r as u32) | ((g as u32) << 8) | ((b as u32) << 16) | 0xFF00_0000)
}

fn dormant_record(world: &World, entity: Entity) -> Option<DormantMobRecord> {
    let entity_ref = world.get_entity(entity).ok()?;
    let &MobSpeciesId(species_id) = entity_ref.get::<MobSpeciesId>()?;
    let transform = entity_ref.get::<Transform>()?;
    let locomotion = entity_ref.get::<MobLocomotion>()?;
    let vitals = *entity_ref.get::<MobVitals>()?;
    let dynamic_components = capture_dynamic_components(world, entity_ref, &[]);
    Some(DormantMobRecord {
        species_id,
        position: transform.position,
        yaw_radians: locomotion.yaw_radians,
        vitals,
        dynamic_components,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bevy_ecs::prelude::Schedule;
    use parking_lot::RwLock;

    use super::*;
    use crate::voxel_mirror::{MirrorChunkPage, MirrorManager};

    fn set_solid(page: &mut MirrorChunkPage, x: usize, y: usize, z: usize) {
        page.solid[z | (x << 5)] |= 1u32 << y;
        page.ids[y | (z << 5) | (x << 10)] = 1;
    }

    #[test]
    fn mob_locomotion_freezes_in_unknown_chunk_and_steps_on_ready_floor() {
        let mut world = World::new();
        world.insert_resource(FixedTimeAccumulator::default());
        world.insert_resource(MobSpeciesCatalog::default());
        world.insert_resource(PhysicsWorld::new());
        world.insert_resource(VoxelColliderCache::default());

        let mut mirror = MirrorManager::new(4, 2);
        world.insert_resource(MirrorHandle(Arc::new(RwLock::new(mirror))));

        let mob = spawn_mob_entity(
            &mut world,
            MOB_SPECIES_HERBIVORE_ID,
            Vec3::new(4.5, 3.0, 4.5),
            0.0,
            MobVitals::default(),
        )
        .unwrap();

        let mut schedule = Schedule::default();
        schedule.add_systems(mob_locomotion_system);
        schedule.run(&mut world);

        assert_ne!(world.get::<MobLocomotion>(mob).unwrap().frozen, 0);
        let archetype_before = world.entity(mob).archetype().id();

        mirror = MirrorManager::new(4, 2);
        let page_idx = mirror.acquire_page([0, 0, 0]).unwrap();
        {
            let page = &mut mirror.pool[page_idx];
            page.state = MirrorPageState::Materialized;
            page.edit_seq = 1;
            for x in 0..16 {
                for z in 0..16 {
                    set_solid(page, x, 0, z);
                }
            }
        }
        world.resource_scope(|world, mut cache: bevy_ecs::prelude::Mut<VoxelColliderCache>| {
            let mut physics = world.resource_mut::<PhysicsWorld>();
            cache.sync_from_mirror(&mut physics, &mirror, [0, 0, 0], 4);
            let _ = physics.step(0.0);
        });
        world.insert_resource(MirrorHandle(Arc::new(RwLock::new(mirror))));

        let start_y = world.get::<Transform>(mob).unwrap().position.y;
        schedule.run(&mut world);
        assert_eq!(world.get::<MobLocomotion>(mob).unwrap().frozen, 0);
        assert!(world.get::<Transform>(mob).unwrap().position.y < start_y);
        assert_eq!(world.entity(mob).archetype().id(), archetype_before);
    }

    #[test]
    fn mob_reservation_table_enforces_ttl_and_exclusivity() {
        let mut world = World::new();
        let entity_a = world.spawn_empty().id();
        let entity_b = world.spawn_empty().id();
        let mut table = VoxelReservationTable::default();
        let target = [2, 1, 2];

        assert!(table.try_reserve(target, entity_a, 10, 5));
        assert!(!table.try_reserve(target, entity_b, 12, 5));
        assert_eq!(table.owner_of(target, 14), Some(entity_a));
        assert_eq!(table.owner_of(target, 15), None);
        assert!(table.try_reserve(target, entity_b, 15, 5));
        table.release_owner(entity_b);
        assert!(table.is_empty());
    }

    #[test]
    fn mob_dormancy_dehydrates_releases_reservations_and_hydrates() {
        let mut world = World::new();
        world.insert_resource(MobSpeciesCatalog::default());
        world.insert_resource(VoxelReservationTable::default());
        world.insert_resource(DormantEntityStore::default());

        let mob = spawn_mob_entity(
            &mut world,
            MOB_SPECIES_HERBIVORE_ID,
            Vec3::new(5.5, 4.0, 6.5),
            1.2,
            MobVitals {
                hunger: 0.72,
                ai_phase: 3,
                ..Default::default()
            },
        )
        .unwrap();
        world
            .resource_mut::<VoxelReservationTable>()
            .try_reserve([5, 3, 6], mob, 1, 30);

        MobChunkIndex::build(&mut world).dehydrate_chunk(&mut world, [0, 0, 0]);
        assert!(world.get_entity(mob).is_err());
        assert!(world.resource::<VoxelReservationTable>().is_empty());
        assert_eq!(
            world
                .resource::<DormantEntityStore>()
                .chunk_record_count([0, 0, 0]),
            1
        );

        hydrate_mobs_in_chunk(&mut world, [0, 0, 0]);
        let mut query = world.query::<(&MobSpeciesId, &Transform, &MobVitals)>();
        let restored: Vec<_> = query.iter(&world).collect();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].0.0, MOB_SPECIES_HERBIVORE_ID);
        assert!((restored[0].2.hunger - 0.72).abs() < 1e-5);
        assert_eq!(restored[0].2.ai_phase, 3);
    }

    fn dormancy_world() -> World {
        let mut world = World::new();
        world.insert_resource(MobSpeciesCatalog::default());
        world.insert_resource(VoxelReservationTable::default());
        world.insert_resource(DormantEntityStore::default());
        world
    }

    fn spawn_herbivore_at(world: &mut World, position: Vec3) -> Entity {
        spawn_mob_entity(
            world,
            MOB_SPECIES_HERBIVORE_ID,
            position,
            0.0,
            MobVitals::default(),
        )
        .unwrap()
    }

    fn dormant_count(world: &World, chunk: ChunkCoordinate) -> usize {
        world
            .resource::<DormantEntityStore>()
            .chunk_record_count(chunk)
    }

    fn active_mob_count(world: &mut World) -> usize {
        world.query::<&MobSpeciesId>().iter(world).count()
    }

    #[test]
    fn mob_batch_unload_stores_each_chunk_and_keeps_mobs_outside_the_batch() {
        let mut world = dormancy_world();
        let first = spawn_herbivore_at(&mut world, Vec3::new(1.5, 4.0, 1.5));
        let second = spawn_herbivore_at(&mut world, Vec3::new(2.5, 4.0, 2.5));
        let third = spawn_herbivore_at(&mut world, Vec3::new(40.5, 4.0, 1.5));
        let outside = spawn_herbivore_at(&mut world, Vec3::new(-40.5, 4.0, 1.5));

        let mut index = MobChunkIndex::build(&mut world);
        index.dehydrate_chunk(&mut world, [0, 0, 0]);
        index.dehydrate_chunk(&mut world, [5, 0, 0]);
        index.dehydrate_chunk(&mut world, [1, 0, 0]);

        for mob in [first, second, third] {
            assert!(world.get_entity(mob).is_err());
        }
        assert!(world.get_entity(outside).is_ok());
        assert_eq!(dormant_count(&world, [0, 0, 0]), 2);
        assert_eq!(dormant_count(&world, [1, 0, 0]), 1);
        assert_eq!(dormant_count(&world, [5, 0, 0]), 0);
        assert_eq!(dormant_count(&world, [-2, 0, 0]), 0);
    }

    #[test]
    fn mob_batch_load_then_unload_stores_the_hydrated_mobs_again() {
        let mut world = dormancy_world();
        spawn_herbivore_at(&mut world, Vec3::new(1.5, 4.0, 1.5));
        MobChunkIndex::build(&mut world).dehydrate_chunk(&mut world, [0, 0, 0]);

        let mut index = MobChunkIndex::build(&mut world);
        index.hydrate_chunk(&mut world, [0, 0, 0]);
        assert_eq!(active_mob_count(&mut world), 1);
        index.dehydrate_chunk(&mut world, [0, 0, 0]);

        assert_eq!(active_mob_count(&mut world), 0);
        assert_eq!(dormant_count(&world, [0, 0, 0]), 1);
    }

    #[test]
    fn mob_batch_unload_then_reload_restores_the_mobs() {
        let mut world = dormancy_world();
        spawn_herbivore_at(&mut world, Vec3::new(1.5, 4.0, 1.5));

        let mut index = MobChunkIndex::build(&mut world);
        index.dehydrate_chunk(&mut world, [0, 0, 0]);
        index.hydrate_chunk(&mut world, [0, 0, 0]);

        assert_eq!(active_mob_count(&mut world), 1);
        assert_eq!(dormant_count(&world, [0, 0, 0]), 0);
        index.dehydrate_chunk(&mut world, [0, 0, 0]);
        assert_eq!(active_mob_count(&mut world), 0);
        assert_eq!(dormant_count(&world, [0, 0, 0]), 1);
    }

    #[test]
    fn mob_batch_index_tracks_late_spawns_and_ignores_despawned_mobs() {
        let mut world = dormancy_world();
        let despawned = spawn_herbivore_at(&mut world, Vec3::new(1.5, 4.0, 1.5));
        let mut index = MobChunkIndex::build(&mut world);

        world.despawn(despawned);
        let late = spawn_herbivore_at(&mut world, Vec3::new(2.5, 4.0, 2.5));
        index.track(&world, late);
        index.track(&world, late);
        let not_a_mob = world.spawn_empty().id();
        index.track(&world, not_a_mob);
        index.dehydrate_chunk(&mut world, [0, 0, 0]);

        assert!(world.get_entity(late).is_err());
        assert!(world.get_entity(not_a_mob).is_ok());
        assert_eq!(dormant_count(&world, [0, 0, 0]), 1);
    }

    fn run_pilot_spawner_over_flat_floor(water_surface_y: Option<u16>) -> usize {
        let mut world = World::new();
        world.insert_resource(SimulationClock::default());
        world.insert_resource(MobSpeciesCatalog::default());
        world.insert_resource(MobSpawnerState {
            enabled: true,
            max_active: MOB_DEFAULT_MAX_ACTIVE,
            ..Default::default()
        });
        let mut mirror = MirrorManager::new(8, 2);
        let mut collider_cache = VoxelColliderCache::default();
        let page_index = mirror.acquire_page([0, 0, 0]).unwrap();
        let page = &mut mirror.pool[page_index];
        for x in 0..32 {
            for z in 0..32 {
                set_solid(page, x, 0, z);
            }
        }
        page.state = MirrorPageState::Materialized;
        collider_cache.insert_empty_chunk([0, 0, 0]);
        world.insert_resource(collider_cache);
        world.insert_resource(MirrorHandle(Arc::new(RwLock::new(mirror))));
        let fluid = Arc::new(FluidBridge::new());
        match water_surface_y {
            Some(surface_y) => fluid.publish_uniform_water(surface_y),
            None => fluid.mark_water_streamed(),
        }
        world.insert_resource(FluidHandle(fluid));
        world.spawn((
            crate::ecs::PlayerTag,
            Transform {
                position: Vec3::new(16.5, 3.0, 16.5),
                rotation: Vec3::ZERO,
            },
        ));
        let mut schedule = Schedule::default();
        schedule.add_systems(mob_pilot_spawner_system);
        schedule.run(&mut world);
        world.query::<&MobSpeciesId>().iter(&world).count()
    }

    #[test]
    fn pilot_spawner_places_land_mobs_on_dry_ground() {
        assert_eq!(run_pilot_spawner_over_flat_floor(Some(0)), MOB_DEFAULT_MAX_ACTIVE);
    }

    #[test]
    fn pilot_spawner_skips_submerged_ground() {
        assert_eq!(run_pilot_spawner_over_flat_floor(Some(2)), 0);
        assert_eq!(run_pilot_spawner_over_flat_floor(Some(10)), 0);
    }

    #[test]
    fn pilot_spawner_waits_until_water_is_known() {
        assert_eq!(run_pilot_spawner_over_flat_floor(None), 0);
    }

    #[test]
    fn water_habitat_only_accepts_submerged_voxels() {
        let fluid = FluidBridge::new();
        fluid.publish_uniform_water(10);
        let mut spec = MobSpeciesCatalog::default()
            .get(MOB_SPECIES_HERBIVORE_ID)
            .unwrap()
            .clone();
        spec.habitat = MobHabitat::Water;
        assert!(spec.can_spawn_at([4, 1, 4], Some(&fluid)));
        assert!(!spec.can_spawn_at([4, 20, 4], Some(&fluid)));
    }
}
