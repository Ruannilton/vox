use vox_mod_sdk::{
    export_mod, log, voxel, App, BlockBrokenMessage, Commands, MessageReader, Stage,
    StructureVoxelBrokenMessage, INVALID_BLOCK_ID, INVALID_STRUCTURE_ID,
};

const CACTO_STRUCTURE_NAME: &str = "core:cacto";
const CACTUS_BOTTOM_BLOCK_NAME: &str = "core:cactus_bottom";
const CACTUS_TOP_BLOCK_NAME: &str = "core:cactus_top";
const AIR_BLOCK_ID: u32 = 0;
const MAX_CACTUS_COLUMN_HEIGHT: i32 = 64;

fn init(app: &mut App) {
    app.register_message::<StructureVoxelBrokenMessage>();
    app.register_message::<BlockBrokenMessage>();

    let cacto_structure_id =
        voxel::resolve_structure(CACTO_STRUCTURE_NAME).unwrap_or(INVALID_STRUCTURE_ID);
    let cactus_bottom_block_id =
        voxel::resolve_block(CACTUS_BOTTOM_BLOCK_NAME).unwrap_or(INVALID_BLOCK_ID);
    let cactus_top_block_id =
        voxel::resolve_block(CACTUS_TOP_BLOCK_NAME).unwrap_or(INVALID_BLOCK_ID);

    app.add_message_system::<(), (), StructureVoxelBrokenMessage, _>(
        Stage::PostFixed,
        move |_query, commands, broken_messages, _writer, _time| {
            break_cactus_structure_above(
                cacto_structure_id,
                cactus_bottom_block_id,
                cactus_top_block_id,
                commands,
                broken_messages,
            );
        },
    );
    app.add_message_system::<(), (), BlockBrokenMessage, _>(
        Stage::PostFixed,
        move |_query, commands, broken_messages, _writer, _time| {
            break_cactus_block_above(
                cactus_bottom_block_id,
                cactus_top_block_id,
                commands,
                broken_messages,
            );
        },
    );
    log::info("core:cacto modulo ECS carregado");
}

fn break_cactus_structure_above(
    cacto_structure_id: u32,
    cactus_bottom_block_id: u32,
    cactus_top_block_id: u32,
    mut commands: Commands,
    broken_messages: MessageReader<StructureVoxelBrokenMessage>,
) {
    if cacto_structure_id == INVALID_STRUCTURE_ID {
        return;
    }
    for message in broken_messages.iter() {
        let event = message.0;
        if event.structure_id != cacto_structure_id {
            continue;
        }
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

fn break_cactus_block_above(
    cactus_bottom_block_id: u32,
    cactus_top_block_id: u32,
    mut commands: Commands,
    broken_messages: MessageReader<BlockBrokenMessage>,
) {
    for message in broken_messages.iter() {
        let event = message.0;
        if event.old_block_id != cactus_bottom_block_id && event.old_block_id != cactus_top_block_id
        {
            continue;
        }
        break_cactus_column_above(
            event.x,
            event.y,
            event.z,
            cactus_bottom_block_id,
            cactus_top_block_id,
            &mut commands,
        );
    }
}

fn break_cactus_column_above(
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

export_mod!(init);
