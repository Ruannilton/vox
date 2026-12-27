use crate::shared::common::AIR_BLOCK_ID;
use vox_mod_sdk::{Commands, EntityId, MOB_ACTION_GOTO, MobBrainOverride, MobSpeciesId, Query, SPATIAL_FILTER_PLAYER, Transform, VoxelCoordBatchEntry, With, is_protected_from_nature, spatial, voxel};

const OVERRIDE_PRIORITY: u8 = 5;
const SEED_MULTIPLIER: u64 = 0x9E37_79B9_7F4A_7C15;

pub(crate) type MobPositions<'a> = Query<'a, (EntityId, &'static Transform), With<MobSpeciesId>>;

pub(crate) struct SeededRandom(u64);

impl SeededRandom {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed ^ SEED_MULTIPLIER)
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(SEED_MULTIPLIER);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    pub(crate) fn chance(&mut self, probability: f32) -> bool {
        ((self.next() >> 40) as f32 / (1u64 << 24) as f32) < probability
    }

    pub(crate) fn between(&mut self, lowest: i32, highest: i32) -> i32 {
        lowest + (self.next() % (highest - lowest + 1) as u64) as i32
    }
}

pub(crate) fn mob_position(mobs: &MobPositions, entity_bits: u64) -> Option<[f32; 3]> {
    mobs.iter().find(|(entity, _)| entity.0 == entity_bits).map(|(_, transform)| transform.position)
}

pub(crate) fn voxel_of(position: [f32; 3]) -> [i32; 3] {
    position.map(|axis| axis.floor() as i32)
}

pub(crate) fn center_of(coordinate: [i32; 3]) -> [f32; 3] {
    coordinate.map(|axis| axis as f32 + 0.5)
}

pub(crate) fn distance_squared(first: [f32; 3], second: [f32; 3]) -> f32 {
    first.iter().zip(second).map(|(left, right)| (left - right) * (left - right)).sum()
}

pub(crate) fn block_at(coordinate: [i32; 3]) -> Option<u32> {
    voxel::get_block(coordinate[0], coordinate[1], coordinate[2])
}

pub(crate) fn block_id(name: &str) -> Option<u32> {
    voxel::resolve_block(name)
}

pub(crate) fn has_tag_at(coordinate: [i32; 3], tag: &str) -> bool {
    block_at(coordinate).is_some_and(|block| voxel::block_has_tag(block, tag))
}

pub(crate) fn below(coordinate: [i32; 3]) -> [i32; 3] {
    [coordinate[0], coordinate[1] - 1, coordinate[2]]
}

pub(crate) fn above(coordinate: [i32; 3]) -> [i32; 3] {
    [coordinate[0], coordinate[1] + 1, coordinate[2]]
}

pub(crate) fn is_free_soil(coordinate: [i32; 3]) -> bool {
    block_at(coordinate) == Some(AIR_BLOCK_ID) && has_tag_at(below(coordinate), "soil")
}

pub(crate) fn plant(commands: &mut Commands, coordinate: [i32; 3], block: u32) -> bool {
    let allowed = is_free_soil(coordinate) && !is_protected_from_nature(coordinate[0], coordinate[1], coordinate[2]);
    if allowed {
        commands.queue_set_block(coordinate, block);
    }
    allowed
}

pub(crate) fn plants_nearby(center: [i32; 3], radius: i32, tag: &str) -> u32 {
    voxel::count_with_tag_in_box(
        [center[0] - radius, center[1] - 2, center[2] - radius],
        [center[0] + radius, center[1] + 2, center[2] + radius],
        tag,
    )
}

pub(crate) fn random_ground_near(random: &mut SeededRandom, center: [i32; 3], radius: i32) -> Option<[i32; 3]> {
    let x = center[0] + random.between(-radius, radius);
    let z = center[2] + random.between(-radius, radius);
    let surface = voxel::get_surface_y(x, z, center[1] + 4)?;
    ((surface - center[1]).abs() <= 5).then_some([x, surface + 1, z])
}

pub(crate) fn send_mob_to(commands: &mut Commands, entity_bits: u64, target: [f32; 3], duration_ticks: u32) {
    commands.entity(EntityId(entity_bits)).insert(MobBrainOverride {
        override_action: MOB_ACTION_GOTO,
        override_priority: OVERRIDE_PRIORITY,
        active: 1,
        ttl_ticks: duration_ticks,
        target_pos: target,
        has_target_pos: 1,
        ..Default::default()
    });
}

pub(crate) fn nearest_player(center: [f32; 3], radius: f32) -> Option<[f32; 3]> {
    spatial::find_nearest_entity(center, radius, SPATIAL_FILTER_PLAYER, 0).map(|hit| hit.position)
}

pub(crate) fn connected_blocks<const CAPACITY: usize>(origin: [i32; 3], tag: &str) -> Vec<[i32; 3]> {
    let mut found = vec![VoxelCoordBatchEntry::default(); CAPACITY];
    let count = voxel::bfs_connected(origin, CAPACITY as u32, vox_mod_sdk::BFS_FILTER_BLOCK_TAG, vox_mod_sdk::fnv1a_64_hash(tag.as_bytes()), &mut found);
    found[..count.min(CAPACITY)].iter().map(|entry| [entry.x, entry.y, entry.z]).collect()
}
