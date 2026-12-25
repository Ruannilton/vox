use vox_mod_sdk::{App, BlockBrokenMessage, Commands, Component, DynamicVoxelLight, EntityId, INVALID_BLOCK_ID, LastSimulatedTick, MessageReader, MessageWriter, Pod, Query, Res, Stage, StructureVoxelBrokenMessage, Time, VoxelPosition, WorldInfo, Zeroable, export_mod, log, voxel};

const CACTUS_BOTTOM_BLOCK_NAME: &str = "core:cactus_bottom";
const CACTUS_TOP_BLOCK_NAME: &str = "core:cactus_top";
const AIR_BLOCK_ID: u32 = 0;
const MAX_CACTUS_COLUMN_HEIGHT: i32 = 64;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Component)]
#[component(name = "core:torch_fuel")]
pub struct TorchFuel {
    pub remaining: f32,
    pub capacity: f32,
    pub burn_rate_per_tick: f32,
    pub low_fuel_threshold: f32,
    pub min_light_scale: f32,
    pub depleted_block_id: u32,
}

impl Default for TorchFuel {
    fn default() -> Self {
        Self {
            remaining: 3600.0f32,
            capacity: 3600.0f32,
            burn_rate_per_tick: 1.0f32,
            low_fuel_threshold: 0.25f32,
            min_light_scale: 0.2f32,
            depleted_block_id: 0u32,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Component)]
#[component(name = "core:bat_flight_ai")]
pub struct FlightAi {
    pub target_altitude: f32,
    pub heading_yaw: f32,
    pub retarget_timer: f32,
    pub cruise_speed: f32,
    pub min_height: f32,
    pub max_height: f32,
    pub flap_phase: f32,
    pub mode: i32,
}

impl Default for FlightAi {
    fn default() -> Self {
        Self {
            target_altitude: 148.0f32,
            heading_yaw: 0.0f32,
            retarget_timer: 0.0f32,
            cruise_speed: 3.6f32,
            min_height: 3.0f32,
            max_height: 10.0f32,
            flap_phase: 0.0f32,
            mode: 1i32,
        }
    }
}

fn cacto_block_break_system(
    mut query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<BlockBrokenMessage>,
    mut writer: MessageWriter<BlockBrokenMessage>,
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
            event.x,
            event.y,
            event.z,
            cactus_bottom_block_id,
            cactus_top_block_id,
            &mut commands,
        );
    }
}

fn cacto_structure_break_system(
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

fn print_torch_value(
    query: Query<'_, &'static TorchFuel>,
    mut commands: Commands,
    time: Res<Time>,
    world: Res<WorldInfo>,
) {
    let _ = (&mut commands, &time, &world);
    for torch_fuel in query.iter() {
        log::info(&format!(
            "core: torch_fuel remaining={:.1}/{:.1}",
            torch_fuel.remaining, torch_fuel.capacity
        ));
    }
}

fn torch_fuel_tick_system(
    mut query: Query<
        '_,
        (
            EntityId,
            &'static VoxelPosition,
            &'static mut TorchFuel,
            &'static mut LastSimulatedTick,
            &'static mut DynamicVoxelLight,
        ),
    >,
    mut commands: Commands,
    time: Res<Time>,
    world: Res<WorldInfo>,
) {
    let _ = &world;
    let current_tick = time.tick();
    for (entity, position, fuel, last_tick, light) in query.iter_mut() {
        let elapsed_ticks = current_tick.saturating_sub(last_tick.tick);
        if elapsed_ticks == 0 {
            continue;
        }
        fuel.remaining =
            (fuel.remaining - fuel.burn_rate_per_tick * (elapsed_ticks as f32)).max(0.0);
        last_tick.tick = current_tick;

        if fuel.remaining <= 0.0 {
            light.intensity_scale = 0.0;
            light.range_scale = 0.0;
            light.flicker_boost = 0.0;
            light.active = 0;
            if fuel.depleted_block_id != INVALID_BLOCK_ID {
                commands.queue_set_block(position.coord, fuel.depleted_block_id);
            }
            commands.despawn(entity);
            continue;
        }

        let fuel_ratio = (fuel.remaining / fuel.capacity.max(1e-5)).clamp(0.0, 1.0);
        let light_scale =
            compute_fuel_light_scale(fuel_ratio, fuel.low_fuel_threshold, fuel.min_light_scale);
        let flicker_boost =
            if fuel.low_fuel_threshold > 1e-5 && fuel_ratio < fuel.low_fuel_threshold {
                let deficit = 1.0 - (fuel_ratio / fuel.low_fuel_threshold).clamp(0.0, 1.0);
                0.15 * deficit
            } else {
                0.0
            };
        light.intensity_scale = light_scale;
        light.range_scale = 0.65 + 0.35 * light_scale;
        light.flicker_boost = flicker_boost;
        light.active = 1;
    }
}

fn cana_event_system(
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

fn break_cana_column_above(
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

fn init(app: &mut App) {
    app.register_component::<FlightAi>();
    app.register_component::<DynamicVoxelLight>();
    app.register_component::<LastSimulatedTick>();
    app.register_component::<TorchFuel>();
    app.register_component::<VoxelPosition>();
    app.register_message::<BlockBrokenMessage>();
    app.register_message::<StructureVoxelBrokenMessage>();
    app.on_event::<BlockBrokenMessage>().for_blocks(&["core:cactus_bottom", "core:cactus_top"]).run(cacto_block_break_system);
    app.on_event::<StructureVoxelBrokenMessage>().for_structure("core:cacto").run(cacto_structure_break_system);
    app.add_system(Stage::FixedVerySlow, print_torch_value);
    app.add_system(Stage::FixedSlow, torch_fuel_tick_system);
    app.on_event::<BlockBrokenMessage>().for_block("core:cana").run(cana_event_system);
    log::info("core: modulo ECS inicializado");
}

fn compute_fuel_light_scale(fuel_ratio: f32, low_fuel_threshold: f32, min_light_scale: f32) -> f32 {
    let ratio = fuel_ratio.clamp(0.0, 1.0);
    let min_scale = min_light_scale.clamp(0.0, 1.0);
    if low_fuel_threshold <= 1e-5 || ratio >= low_fuel_threshold {
        return 1.0;
    }
    let normalized = (ratio / low_fuel_threshold).clamp(0.0, 1.0);
    let smooth = normalized * normalized * (3.0 - 2.0 * normalized);
    min_scale + (1.0 - min_scale) * smooth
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

