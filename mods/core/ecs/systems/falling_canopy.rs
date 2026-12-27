use crate::shared::common::AIR_BLOCK_ID;
use crate::shared::nature::{SeededRandom, below, block_at, block_id, center_of, connected_blocks};
use vox_mod_sdk::{BlockBrokenMessage, Commands, MessageReader, MessageWriter, Query, Res, Time, is_player_built, is_protected_from_nature, particles, voxel};

const MAXIMUM_LOGS: usize = 384;
const MAXIMUM_LEAVES: usize = 640;
const MAXIMUM_FALLEN_LENGTH: i32 = 9;
const CANOPY_REACH: i32 = 9;
const DIRECTIONS: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];

pub(crate) fn falling_canopy_system(
    _query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<BlockBrokenMessage>,
    _writer: MessageWriter<BlockBrokenMessage>,
    _time: Res<Time>,
) {
    for message in reader.iter() {
        let cut = message.0;
        for offset_x in -1..=1 {
            for offset_z in -1..=1 {
                let start = [cut.x + offset_x, cut.y + 1, cut.z + offset_z];
                let logs = connected_blocks::<MAXIMUM_LOGS>(start, "log");
                if logs.is_empty() || logs.len() == MAXIMUM_LOGS || logs.iter().any(|&log| is_held(log)) {
                    continue;
                }
                fell(&mut commands, [cut.x, cut.y, cut.z], logs);
                return;
            }
        }
    }
}

fn is_held(log: [i32; 3]) -> bool {
    if is_player_built(log[0], log[1], log[2]) {
        return true;
    }
    block_at(below(log)).is_none_or(|support| support != AIR_BLOCK_ID && !["log", "leaves", "vine"].iter().any(|tag| voxel::block_has_tag(support, tag)))
}

fn fell(commands: &mut Commands, stump: [i32; 3], logs: Vec<[i32; 3]>) {
    let (Some(fallen_log), Some(dead_leaves)) = (block_id("core:tronco_musgoso"), block_id("core:copa_seca")) else {
        return;
    };
    let crown = logs.iter().copied().max_by_key(|log| log[1]).unwrap_or(stump);
    let leaves = connected_blocks::<MAXIMUM_LEAVES>([crown[0], crown[1] + 1, crown[2]], "leaves");
    let length = (crown[1] - stump[1]).clamp(1, MAXIMUM_FALLEN_LENGTH);
    for log in logs {
        commands.queue_set_block(log, AIR_BLOCK_ID);
    }
    for leaf in leaves.into_iter().filter(|leaf| (leaf[0] - crown[0]).abs() <= CANOPY_REACH && (leaf[2] - crown[2]).abs() <= CANOPY_REACH) {
        commands.queue_set_block(leaf, dead_leaves);
    }
    let seed = (stump[0] as u64) << 32 ^ (stump[2] as u64) ^ (stump[1] as u64) << 16;
    let direction = DIRECTIONS[SeededRandom::new(seed).between(0, 3) as usize];
    for step in 2..2 + length {
        let (x, z) = (stump[0] + direction[0] * step, stump[2] + direction[1] * step);
        let Some(ground) = voxel::get_surface_y(x, z, stump[1] + 3) else {
            break;
        };
        let resting = [x, ground + 1, z];
        if (ground - stump[1]).abs() > 4 || block_at(resting) != Some(AIR_BLOCK_ID) || is_protected_from_nature(x, ground, z) {
            break;
        }
        commands.queue_set_block(resting, fallen_log);
    }
    particles::emit("folhas", center_of(crown), [0.0, -0.2, 0.0], 40);
}
