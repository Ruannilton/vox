use vox_mod_sdk::{Commands, voxel};

pub(crate) const CACTUS_BOTTOM_BLOCK_NAME: &str = "core:cactus_bottom";
pub(crate) const CACTUS_TOP_BLOCK_NAME: &str = "core:cactus_top";
pub(crate) const AIR_BLOCK_ID: u32 = 0;
pub(crate) const MAX_CACTUS_COLUMN_HEIGHT: i32 = 64;

pub(crate) fn break_cactus_column_above(
    x: i32,
    y: i32,
    z: i32,
    cactus_bottom_block_id: u32,
    cactus_top_block_id: u32,
    commands: &mut Commands,
) {
    for offset in 1..=MAX_CACTUS_COLUMN_HEIGHT {
        let current_y = y + offset;
        let Some(block_id) = voxel::get_block(x, current_y, z) else {
            break;
        };
        if block_id == AIR_BLOCK_ID
            || (block_id != cactus_bottom_block_id && block_id != cactus_top_block_id)
        {
            break;
        }
        commands.queue_set_block([x, current_y, z], AIR_BLOCK_ID);
    }
}
