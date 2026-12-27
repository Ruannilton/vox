use crate::shared::nature::{SeededRandom, block_id, connected_blocks};
use vox_mod_sdk::{Commands, MessageReader, MessageWriter, Query, RandomStructureTickMessage, Res, Time};

const DEATH_CHANCE_PER_TICK: f32 = 0.00026;
const MAXIMUM_LOGS: usize = 384;
const MAXIMUM_LEAVES: usize = 640;
const CANOPY_REACH: i32 = 9;
const NEIGHBORS: [[i32; 3]; 5] = [[0, 1, 0], [1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]];

pub(crate) fn old_tree_death_system(
    _query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<RandomStructureTickMessage>,
    _writer: MessageWriter<RandomStructureTickMessage>,
    _time: Res<Time>,
) {
    for tick in reader.iter() {
        if !SeededRandom::new(tick.rng_seed).chance(DEATH_CHANCE_PER_TICK) {
            continue;
        }
        let (Some(dead_log), Some(dead_leaves)) = (block_id("core:tronco_seco"), block_id("core:copa_seca")) else {
            return;
        };
        let logs = connected_blocks::<MAXIMUM_LOGS>([tick.anchor_x, tick.anchor_y, tick.anchor_z], "log");
        let Some(&crown) = logs.iter().max_by_key(|log| log[1]) else {
            continue;
        };
        let leaves = NEIGHBORS
            .iter()
            .map(|offset| [crown[0] + offset[0], crown[1] + offset[1], crown[2] + offset[2]])
            .map(|start| connected_blocks::<MAXIMUM_LEAVES>(start, "leaves"))
            .find(|found| !found.is_empty())
            .unwrap_or_default();
        for log in logs {
            commands.queue_set_block(log, dead_log);
        }
        for leaf in leaves.into_iter().filter(|leaf| (leaf[0] - crown[0]).abs() <= CANOPY_REACH && (leaf[2] - crown[2]).abs() <= CANOPY_REACH) {
            commands.queue_set_block(leaf, dead_leaves);
        }
    }
}
