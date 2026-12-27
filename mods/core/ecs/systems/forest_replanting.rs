use crate::shared::nature::{MobPositions, SeededRandom, block_at, block_id, center_of, mob_position, plant, random_ground_near, voxel_of};
use vox_mod_sdk::{Commands, MessageReader, MessageWriter, RandomMobTickMessage, Res, Time, particles, voxel};

const PLANTING_CHANCE: f32 = 0.4;
const CLEARING_RADIUS: i32 = 7;
const LOGS_IN_A_FOREST: u32 = 12;
const SAPLING_SEARCH_RADIUS: i32 = 16;
const DEFAULT_SAPLING: &str = "core:muda_carvalho";

pub(crate) fn forest_replanting_system(
    mobs: MobPositions,
    mut commands: Commands,
    reader: MessageReader<RandomMobTickMessage>,
    _writer: MessageWriter<RandomMobTickMessage>,
    _time: Res<Time>,
) {
    for tick in reader.iter() {
        let mut random = SeededRandom::new(tick.rng_seed);
        if !random.chance(PLANTING_CHANCE) {
            continue;
        }
        let Some(center) = mob_position(&mobs, tick.entity_bits).map(voxel_of) else {
            continue;
        };
        if count_in_clearing(center, "log") >= LOGS_IN_A_FOREST || count_in_clearing(center, "sapling") > 0 {
            continue;
        }
        let known = voxel::find_nearest_with_tag(center, SAPLING_SEARCH_RADIUS, 6, "sapling", 0).and_then(block_at);
        let Some(sapling) = known.or_else(|| block_id(DEFAULT_SAPLING)) else {
            continue;
        };
        if let Some(ground) = random_ground_near(&mut random, center, 4)
            && plant(&mut commands, ground, sapling)
        {
            particles::emit("brilho_de_fada", center_of(ground), [0.0, 0.15, 0.0], 16);
        }
    }
}

fn count_in_clearing(center: [i32; 3], tag: &str) -> u32 {
    voxel::count_with_tag_in_box(
        [center[0] - CLEARING_RADIUS, center[1] - 3, center[2] - CLEARING_RADIUS],
        [center[0] + CLEARING_RADIUS, center[1] + 8, center[2] + CLEARING_RADIUS],
        tag,
    )
}
