use crate::shared::nature::{MobPositions, SeededRandom, block_at, mob_position, plant, plants_nearby, voxel_of};
use vox_mod_sdk::{Commands, MessageReader, MessageWriter, RandomMobTickMessage, Res, Time, voxel};

const DROP_CHANCE: f32 = 0.05;
const SEED_SEARCH_RADIUS: i32 = 9;
const SAPLINGS_PER_AREA: u32 = 2;
const PLANTS_PER_AREA: u32 = 10;
const CARRIED_TAGS: [(&str, u32); 3] = [("sapling", SAPLINGS_PER_AREA), ("shrub", PLANTS_PER_AREA), ("flower", PLANTS_PER_AREA)];

pub(crate) fn seed_carriers_system(
    mobs: MobPositions,
    mut commands: Commands,
    reader: MessageReader<RandomMobTickMessage>,
    _writer: MessageWriter<RandomMobTickMessage>,
    _time: Res<Time>,
) {
    for tick in reader.iter() {
        let mut random = SeededRandom::new(tick.rng_seed);
        if !random.chance(DROP_CHANCE) {
            continue;
        }
        let Some(position) = mob_position(&mobs, tick.entity_bits) else {
            continue;
        };
        let feet = voxel_of(position);
        let (tag, limit) = CARRIED_TAGS[random.between(0, CARRIED_TAGS.len() as i32 - 1) as usize];
        if plants_nearby(feet, 4, tag) >= limit {
            continue;
        }
        let carried = voxel::find_nearest_with_tag(feet, SEED_SEARCH_RADIUS, 5, tag, 0).and_then(block_at);
        if let Some(block) = carried {
            plant(&mut commands, feet, block);
        }
    }
}
