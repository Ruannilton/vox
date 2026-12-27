use crate::shared::common::AIR_BLOCK_ID;
use crate::shared::nature::{SeededRandom, above, block_at, block_id, has_tag_at};
use vox_mod_sdk::{Commands, MessageReader, MessageWriter, Query, RandomSurfaceTickMessage, Res, Time, is_protected_from_nature, voxel};

const REGROWTH_CHANCE: f32 = 0.35;
const GRASS_CHANCE: f32 = 0.02;
const GRASS_PER_PATCH: u32 = 12;
const RUIN_CHANCE: f32 = 0.06;
const RUIN_PLANTS: [&str; 3] = ["core:musgo_rasteiro", "core:hera", "core:musgo_rasteiro"];
const NEIGHBORS: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];

pub(crate) fn soil_succession_system(
    _query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<RandomSurfaceTickMessage>,
    _writer: MessageWriter<RandomSurfaceTickMessage>,
    _time: Res<Time>,
) {
    let (Some(dirt), Some(meadow), Some(short_grass)) = (block_id("core:terra"), block_id("core:grama"), block_id("core:short_grass")) else {
        return;
    };
    for tick in reader.iter() {
        let ground = [tick.x, tick.y, tick.z];
        let top = above(ground);
        if block_at(top) != Some(AIR_BLOCK_ID) || is_protected_from_nature(tick.x, tick.y, tick.z) {
            continue;
        }
        let mut random = SeededRandom::new(tick.rng_seed);
        if tick.block_id == dirt {
            if random.chance(REGROWTH_CHANCE) && touches(ground, meadow) {
                commands.queue_set_block(ground, meadow);
            }
        } else if tick.block_id == meadow {
            if random.chance(GRASS_CHANCE) && grass_around(top) < GRASS_PER_PATCH {
                commands.queue_set_block(top, short_grass);
            }
        } else if has_tag_at(ground, "ruin_stone") && random.chance(RUIN_CHANCE) {
            let chosen = RUIN_PLANTS[random.between(0, RUIN_PLANTS.len() as i32 - 1) as usize];
            if let Some(cover) = block_id(chosen) {
                commands.queue_set_block(top, cover);
            }
        }
    }
}

fn touches(ground: [i32; 3], block: u32) -> bool {
    NEIGHBORS.iter().any(|offset| (-1..=1).any(|height| block_at([ground[0] + offset[0], ground[1] + height, ground[2] + offset[1]]) == Some(block)))
}

fn grass_around(center: [i32; 3]) -> u32 {
    voxel::count_with_tag_in_box([center[0] - 2, center[1] - 1, center[2] - 2], [center[0] + 2, center[1] + 1, center[2] + 2], "edible_grass")
}
