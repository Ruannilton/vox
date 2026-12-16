use vox_mod_sdk::{
    export_mod, log, voxel, App, BlockPlacedMessage, Commands, Component, DynamicVoxelLight,
    EntityId, LastSimulatedTick, MessageReader, Pod, Query, Res, Stage, Time, VoxelBlockId,
    VoxelPosition, WorldInfo, Zeroable, INVALID_BLOCK_ID,
};

const TORCH_BLOCK_NAME: &str = "core:tocha";
const ICE_BLOCK_NAME: &str = "core:ice";
const DEPLETED_TORCH_BLOCK_NAME: &str = "core:tocha_apagada";
const TORCH_FUEL_CAPACITY: f32 = 3600.0;
const TORCH_BURN_RATE_PER_TICK: f32 = 1.0;
const TORCH_LOW_FUEL_THRESHOLD: f32 = 0.25;
const TORCH_MIN_LIGHT_SCALE: f32 = 0.2;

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

fn init(app: &mut App) {
    app.register_component::<VoxelPosition>();
    app.register_component::<VoxelBlockId>();
    app.register_component::<LastSimulatedTick>();
    app.register_component::<DynamicVoxelLight>();
    app.register_component::<TorchFuel>();
    app.register_message::<BlockPlacedMessage>();

    let torch_block_id = voxel::resolve_block(TORCH_BLOCK_NAME).unwrap_or(INVALID_BLOCK_ID);
    let ice_block_id = voxel::resolve_block(ICE_BLOCK_NAME).unwrap_or(INVALID_BLOCK_ID);
    let depleted_block_id =
        voxel::resolve_block(DEPLETED_TORCH_BLOCK_NAME).unwrap_or(INVALID_BLOCK_ID);

    app.add_message_system::<(), (), BlockPlacedMessage, _>(
        Stage::PostFixed,
        move |_query, commands, placed_messages, _writer, time| {
            spawn_placed_torches(
                torch_block_id,
                ice_block_id,
                depleted_block_id,
                commands,
                placed_messages,
                time,
            );
        },
    );
    app.add_system(Stage::FixedSlow, torch_fuel_tick_system);
    log::info("core:torch modulo ECS carregado");
}

fn spawn_placed_torches(
    torch_block_id: u32,
    ice_block_id: u32,
    depleted_block_id: u32,
    mut commands: Commands,
    placed_messages: MessageReader<BlockPlacedMessage>,
    time: Res<Time>,
) {
    if torch_block_id == INVALID_BLOCK_ID {
        return;
    }
    let current_tick = time.tick();
    for message in placed_messages.iter() {
        if message.0.new_block_id != torch_block_id {
            continue;
        }
        let mut entity_torch = commands.spawn();
        entity_torch
            .insert(VoxelPosition {
                coord: [message.0.x, message.0.y, message.0.z],
            })
            .insert(VoxelBlockId {
                block_id: torch_block_id,
            })
            .insert(LastSimulatedTick { tick: current_tick })
            .insert(DynamicVoxelLight {
                intensity_scale: 1.0,
                range_scale: 1.0,
                flicker_boost: 0.0,
                active: 1,
            })
            .insert(TorchFuel {
                remaining: TORCH_FUEL_CAPACITY,
                capacity: TORCH_FUEL_CAPACITY,
                burn_rate_per_tick: TORCH_BURN_RATE_PER_TICK,
                low_fuel_threshold: TORCH_LOW_FUEL_THRESHOLD,
                min_light_scale: TORCH_MIN_LIGHT_SCALE,
                depleted_block_id,
            });

        if ice_block_id != INVALID_BLOCK_ID {
            commands.queue_set_block([message.0.x, message.0.y + 1, message.0.z], ice_block_id);
        }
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
    _world: Res<WorldInfo>,
) {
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

export_mod!(init);
