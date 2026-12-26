use crate::components::torch_fuel::TorchFuel;
use vox_mod_sdk::{Commands, DynamicVoxelLight, EntityId, INVALID_BLOCK_ID, LastSimulatedTick, Query, Res, Time, VoxelPosition, WorldInfo};

pub(crate) fn torch_fuel_tick_system(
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

pub(crate) fn compute_fuel_light_scale(fuel_ratio: f32, low_fuel_threshold: f32, min_light_scale: f32) -> f32 {
    let ratio = fuel_ratio.clamp(0.0, 1.0);
    let min_scale = min_light_scale.clamp(0.0, 1.0);
    if low_fuel_threshold <= 1e-5 || ratio >= low_fuel_threshold {
        return 1.0;
    }
    let normalized = (ratio / low_fuel_threshold).clamp(0.0, 1.0);
    let smooth = normalized * normalized * (3.0 - 2.0 * normalized);
    min_scale + (1.0 - min_scale) * smooth
}
