use crate::shared::nature::{MobPositions, SeededRandom, block_at, center_of, distance_squared, mob_position, plant, plants_nearby, random_ground_near, send_mob_to, voxel_of};
use vox_mod_sdk::{Commands, MessageReader, MessageWriter, RandomMobTickMessage, Res, Time, particles, voxel};

const NECTAR_SEARCH_RADIUS: i32 = 7;
const LANDING_DISTANCE_SQUARED: f32 = 5.0;
const SEEDING_CHANCE: f32 = 0.3;
const FLOWERS_PER_PATCH: u32 = 9;
const VISIT_TICKS: u32 = 120;

pub(crate) fn pollination_system(
    mobs: MobPositions,
    mut commands: Commands,
    reader: MessageReader<RandomMobTickMessage>,
    _writer: MessageWriter<RandomMobTickMessage>,
    _time: Res<Time>,
) {
    for tick in reader.iter() {
        let Some(position) = mob_position(&mobs, tick.entity_bits) else {
            continue;
        };
        let Some(flower) = voxel::find_nearest_with_tag(voxel_of(position), NECTAR_SEARCH_RADIUS, 4, "nectar", 0) else {
            continue;
        };
        let landing = center_of([flower[0], flower[1] + 1, flower[2]]);
        if distance_squared(position, landing) > LANDING_DISTANCE_SQUARED {
            send_mob_to(&mut commands, tick.entity_bits, landing, VISIT_TICKS);
            continue;
        }
        particles::emit("polen", center_of(flower), [0.0, 0.05, 0.0], 3);
        spread_flower(&mut commands, &mut SeededRandom::new(tick.rng_seed), flower);
    }
}

fn spread_flower(commands: &mut Commands, random: &mut SeededRandom, flower: [i32; 3]) {
    let Some(block) = block_at(flower).filter(|&block| voxel::block_has_tag(block, "flower")) else {
        return;
    };
    if !random.chance(SEEDING_CHANCE) || plants_nearby(flower, 3, "flower") >= FLOWERS_PER_PATCH {
        return;
    }
    if let Some(ground) = random_ground_near(random, flower, 3) {
        plant(commands, ground, block);
    }
}
