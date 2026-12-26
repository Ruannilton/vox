use crate::shared::common::{AIR_BLOCK_ID, MAX_CACTUS_COLUMN_HEIGHT};
use vox_mod_sdk::{BlockBrokenMessage, Commands, INVALID_BLOCK_ID, MessageReader, MessageWriter, Query, Res, Time, voxel};

pub(crate) fn cana_event_system(
    mut query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<BlockBrokenMessage>,
    mut writer: MessageWriter<BlockBrokenMessage>,
    time: Res<Time>,
) {
    let _ = (&mut query, &mut writer, &time);
    let cana_block_id =
        voxel::resolve_block("core:cana").unwrap_or(INVALID_BLOCK_ID);
    for message in reader.iter() {
        let event = message.0;
        break_cana_column_above(
            event.x,
            event.y,
            event.z,
            cana_block_id,
            &mut commands,
        );
    }
}

pub(crate) fn break_cana_column_above(
    x: i32,
    y: i32,
    z: i32,
    cana_block_id: u32,
    commands: &mut Commands,
) {
    for offset in 1..=MAX_CACTUS_COLUMN_HEIGHT {
        let current_y = y + offset;
        let Some(block_id) = voxel::get_block(x, current_y, z) else {
            break;
        };
        if block_id == AIR_BLOCK_ID
            || (block_id != cana_block_id)
        {
            break;
        }
        commands.queue_set_block([x, current_y, z], AIR_BLOCK_ID);
    }
}
