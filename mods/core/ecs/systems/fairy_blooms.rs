use crate::shared::nature::{MobPositions, SeededRandom, block_at, block_id, center_of, mob_position, plant, plants_nearby, random_ground_near, voxel_of};
use vox_mod_sdk::{Commands, MessageReader, MessageWriter, RandomMobTickMessage, Res, Time, particles, voxel};

const BLOOM_CHANCE: f32 = 0.25;
const FLOWERS_PER_GLADE: u32 = 14;
const DEFAULT_FLOWER: &str = "core:flor_da_lua";

pub(crate) fn fairy_blooms_system(
    mobs: MobPositions,
    mut commands: Commands,
    reader: MessageReader<RandomMobTickMessage>,
    _writer: MessageWriter<RandomMobTickMessage>,
    _time: Res<Time>,
) {
    for tick in reader.iter() {
        let mut random = SeededRandom::new(tick.rng_seed);
        if !random.chance(BLOOM_CHANCE) {
            continue;
        }
        let Some(center) = mob_position(&mobs, tick.entity_bits).map(voxel_of) else {
            continue;
        };
        if plants_nearby(center, 5, "flower") >= FLOWERS_PER_GLADE {
            continue;
        }
        let neighbor = voxel::find_nearest_with_tag(center, 10, 6, "flower", 0).and_then(block_at);
        let Some(flower) = neighbor.or_else(|| block_id(DEFAULT_FLOWER)) else {
            continue;
        };
        if let Some(ground) = random_ground_near(&mut random, center, 4)
            && plant(&mut commands, ground, flower)
        {
            particles::emit("brilho_de_fada", center_of(ground), [0.0, 0.1, 0.0], 12);
        }
    }
}
