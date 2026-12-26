use crate::shared::common::{CACTUS_BOTTOM_BLOCK_NAME, CACTUS_TOP_BLOCK_NAME, break_cactus_column_above};
use vox_mod_sdk::{Commands, INVALID_BLOCK_ID, MessageReader, MessageWriter, Query, Res, StructureVoxelBrokenMessage, Time, voxel};

pub(crate) fn cacto_structure_break_system(
    mut query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<StructureVoxelBrokenMessage>,
    mut writer: MessageWriter<StructureVoxelBrokenMessage>,
    time: Res<Time>,
) {
    let _ = (&mut query, &mut writer, &time);
    let cactus_bottom_block_id =
        voxel::resolve_block(CACTUS_BOTTOM_BLOCK_NAME).unwrap_or(INVALID_BLOCK_ID);
    let cactus_top_block_id =
        voxel::resolve_block(CACTUS_TOP_BLOCK_NAME).unwrap_or(INVALID_BLOCK_ID);
    for message in reader.iter() {
        let event = message.0;
        break_cactus_column_above(
            event.voxel_x,
            event.voxel_y,
            event.voxel_z,
            cactus_bottom_block_id,
            cactus_top_block_id,
            &mut commands,
        );
    }
}
