use crate::shared::common::AIR_BLOCK_ID;
use crate::shared::nature::{MobPositions, SeededRandom, above, block_at, block_id, center_of, distance_squared, mob_position, send_mob_to, voxel_of};
use vox_mod_sdk::{Commands, MessageReader, MessageWriter, RandomMobTickMessage, Res, Time, particles, voxel, world_time_of_day_now};

const GARDEN_SEARCH_RADIUS: i32 = 12;
const WORK_DISTANCE_SQUARED: f32 = 9.0;
const WALK_TICKS: u32 = 220;
const WORK_START: f32 = 0.26;
const WORK_END: f32 = 0.74;
const RIPE_STAGE: u32 = 4;
const CROPS: [&str; 6] = ["trigo", "cenoura", "abobora", "repolho", "morango", "ervas"];

pub(crate) fn gnome_gardeners_system(
    mobs: MobPositions,
    mut commands: Commands,
    reader: MessageReader<RandomMobTickMessage>,
    _writer: MessageWriter<RandomMobTickMessage>,
    _time: Res<Time>,
) {
    for tick in reader.iter() {
        if !(WORK_START..WORK_END).contains(&world_time_of_day_now()) {
            continue;
        }
        let Some(position) = mob_position(&mobs, tick.entity_bits) else {
            continue;
        };
        let feet = voxel_of(position);
        let mut random = SeededRandom::new(tick.rng_seed);
        if let Some(crop) = voxel::find_nearest_with_tag(feet, GARDEN_SEARCH_RADIUS, 4, "crop", 0) {
            let near = distance_squared(position, center_of(crop)) <= WORK_DISTANCE_SQUARED;
            if !near {
                send_mob_to(&mut commands, tick.entity_bits, center_of(crop), WALK_TICKS);
                continue;
            }
        }
        tend_garden(&mut commands, &mut random, feet);
    }
}

fn tend_garden(commands: &mut Commands, random: &mut SeededRandom, feet: [i32; 3]) {
    let Some(garden_bed) = block_id("core:canteiro") else {
        return;
    };
    for offset_x in -2..=2 {
        for offset_z in -2..=2 {
            let soil = [feet[0] + offset_x, feet[1] - 1, feet[2] + offset_z];
            if block_at(soil) != Some(garden_bed) {
                continue;
            }
            let Some(planted) = block_at(above(soil)) else {
                continue;
            };
            let ripe = CROPS.iter().find(|crop| block_id(&format!("core:{crop}_{RIPE_STAGE}")) == Some(planted));
            let sown = match ripe {
                Some(crop) => Some(*crop),
                None if planted == AIR_BLOCK_ID => Some(CROPS[random.between(0, CROPS.len() as i32 - 1) as usize]),
                None => None,
            };
            if let Some(seedling) = sown.and_then(|crop| block_id(&format!("core:{crop}_1"))) {
                commands.queue_set_block(above(soil), seedling);
                particles::emit("folhas", center_of(above(soil)), [0.0, 0.1, 0.0], 4);
                return;
            }
        }
    }
}
