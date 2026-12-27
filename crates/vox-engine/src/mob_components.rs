use bevy_ecs::prelude::Component;

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobLifecycle {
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

impl Default for MobLifecycle {
    fn default() -> Self {
        Self {
            mother_entity_bits: 0,
            damage_author_bits: 0,
            last_update_tick: 0,
            age_seconds: 0.0,
            adult_age_seconds: 0.0,
            max_age_seconds: 0.0,
            baby_scale: 1.0,
            scale: 1.0,
            litter_cooldown_seconds: 0.0,
            death_timer_seconds: 0.0,
            lifecycle_flags: vox_mod_abi::LIFECYCLE_FLAG_ADULT,
            damage_cause: vox_mod_abi::MOB_DEATH_CAUSE_UNKNOWN,
            reserved: 0,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobPredation {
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

impl Default for MobPredation {
    fn default() -> Self {
        Self {
            prey_mob_tag_hashes: [0; 4],
            prey_mob_tag_count: 0,
            hunt_speed: 4.6,
            attack_reach: 1.6,
            attack_damage: 0.35,
            attack_interval_seconds: 1.0,
            satiety_gain: 0.6,
            give_up_seconds: 3.0,
            attack_cooldown_seconds: 0.0,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobHerd {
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

impl Default for MobHerd {
    fn default() -> Self {
        Self {
            companion_mob_tag_hash: 0,
            herd_radius: 14.0,
            cohesion: 0.6,
            alert_radius: 10.0,
            alert_max_hops: 2,
            alert_timer_seconds: 0.0,
            alert_hops: 0,
            alert_position: [0.0; 3],
            reserved: 0,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobNeeds {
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

impl Default for MobNeeds {
    fn default() -> Self {
        Self {
            thirst: 0.0,
            sleepiness: 0.0,
            loneliness: 0.0,
            thirst_per_second: 0.004,
            sleepiness_per_second: 0.002,
            loneliness_per_second: 0.01,
            drink_seconds: 3.0,
            water_search_radius: 14.0,
            sleep_start_day_fraction: 0.8,
            sleep_end_day_fraction: 0.25,
            needs_flags: vox_mod_abi::NEEDS_FLAG_THIRST | vox_mod_abi::NEEDS_FLAG_SLEEP,
            reserved: 0,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobHome {
    pub home_position: [f32; 3],
    pub home_radius: f32,
    // bit 0 = is_set | bit 1 = set_on_spawn | bit 2 = return_to_sleep
    pub home_flags: u32,
    pub reserved: u32,
}

impl Default for MobHome {
    fn default() -> Self {
        Self {
            home_position: [0.0; 3],
            home_radius: 4.0,
            home_flags: vox_mod_abi::HOME_FLAG_SET_ON_SPAWN | vox_mod_abi::HOME_FLAG_RETURN_TO_SLEEP,
            reserved: 0,
        }
    }
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct MobAquaticLocomotion {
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

impl Default for MobAquaticLocomotion {
    fn default() -> Self {
        Self {
            swim_speed: 2.6,
            flee_speed: 5.0,
            vertical_speed: 1.8,
            min_depth: 0.5,
            max_depth: 12.0,
            buoyancy: 1.0,
            obstacle_avoid_radius: 1.6,
            max_out_of_water_seconds: 12.0,
            out_of_water_seconds: 0.0,
            target_depth: 0.0,
            aquatic_flags: 0,
            reserved: 0,
        }
    }
}

const _: () = assert!(std::mem::size_of::<MobLifecycle>() == std::mem::size_of::<vox_mod_abi::AbiMobLifecycle>());
const _: () = assert!(std::mem::align_of::<MobLifecycle>() == std::mem::align_of::<vox_mod_abi::AbiMobLifecycle>());
const _: () = assert!(std::mem::size_of::<MobPredation>() == std::mem::size_of::<vox_mod_abi::AbiMobPredation>());
const _: () = assert!(std::mem::align_of::<MobPredation>() == std::mem::align_of::<vox_mod_abi::AbiMobPredation>());
const _: () = assert!(std::mem::size_of::<MobHerd>() == std::mem::size_of::<vox_mod_abi::AbiMobHerd>());
const _: () = assert!(std::mem::align_of::<MobHerd>() == std::mem::align_of::<vox_mod_abi::AbiMobHerd>());
const _: () = assert!(std::mem::size_of::<MobNeeds>() == std::mem::size_of::<vox_mod_abi::AbiMobNeeds>());
const _: () = assert!(std::mem::align_of::<MobNeeds>() == std::mem::align_of::<vox_mod_abi::AbiMobNeeds>());
const _: () = assert!(std::mem::size_of::<MobHome>() == std::mem::size_of::<vox_mod_abi::AbiMobHome>());
const _: () = assert!(std::mem::align_of::<MobHome>() == std::mem::align_of::<vox_mod_abi::AbiMobHome>());
const _: () = assert!(std::mem::size_of::<MobAquaticLocomotion>() == std::mem::size_of::<vox_mod_abi::AbiMobAquaticLocomotion>());
const _: () = assert!(std::mem::align_of::<MobAquaticLocomotion>() == std::mem::align_of::<vox_mod_abi::AbiMobAquaticLocomotion>());
