use std::collections::HashMap;
use std::f32::consts::TAU;

use bevy_ecs::prelude::{
    Add, Commands, Component, Entity, On, Query, Remove, Res, ResMut, Resource, With, World,
};

use crate::ecs::PendingWorldCommands;
use crate::tick_schedule::SimulationClock;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::chunk_coordinate_from_world;
use crate::voxel_types::{
    BLOCK_BEHAVIOR_DEPLETED_KEEP_SAME, BLOCK_BEHAVIOR_FLAG_FUEL_CONSUMER,
    BLOCK_BEHAVIOR_FLAG_MODULATE_LIGHT, ChunkCoordinate, LightInstance,
};

const DYNAMIC_VOXEL_STABLE_ID_BASE: u32 = 2;
const DYNAMIC_VOXEL_STABLE_ID_SPAN: u32 = 2046;
const LIGHT_FLAG_FLICKER: u32 = 1 << 6;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoxelPosition(pub [i32; 3]);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoxelChunk(pub ChunkCoordinate);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoxelBlockId(pub u32);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastSimulatedTick(pub u64);

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct FuelConsumer {
    pub remaining: f32,
    pub capacity: f32,
    pub burn_rate_per_tick: f32,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DepleteToBlock(pub u32);

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct DynamicLightModulator {
    pub emitter_def_index: u32,
    pub low_fuel_threshold: f32,
    pub min_light_scale: f32,
}

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Burning;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DormantVoxelRecord {
    pub world_voxel: [i32; 3],
    pub block_id: u32,
    pub last_simulated_tick: u64,
    pub fuel_remaining: f32,
    pub fuel_capacity: f32,
    pub fuel_burn_rate_per_tick: f32,
    pub depleted_block_id: u32,
    pub emitter_def_index: u32,
    pub low_fuel_threshold: f32,
    pub min_light_scale: f32,
    pub burning: bool,
}

#[derive(Resource, Default, Debug)]
pub struct VoxelEntityIndex {
    by_voxel: HashMap<[i32; 3], Entity>,
    by_chunk: HashMap<ChunkCoordinate, Vec<Entity>>,
}

impl VoxelEntityIndex {
    pub fn get(&self, world_voxel: [i32; 3]) -> Option<Entity> {
        self.by_voxel.get(&world_voxel).copied()
    }

    pub fn entities_in_chunk(&self, chunk: ChunkCoordinate) -> &[Entity] {
        self.by_chunk
            .get(&chunk)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn len(&self) -> usize {
        self.by_voxel.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_voxel.is_empty()
    }
}

#[derive(Resource, Default, Debug)]
pub struct DormantVoxelStore {
    chunks: HashMap<ChunkCoordinate, Vec<DormantVoxelRecord>>,
}

impl DormantVoxelStore {
    pub fn remove_voxel(&mut self, world_voxel: [i32; 3]) {
        let chunk = chunk_coordinate_from_world([
            world_voxel[0] as f32,
            world_voxel[1] as f32,
            world_voxel[2] as f32,
        ]);
        if let Some(records) = self.chunks.get_mut(&chunk) {
            records.retain(|record| record.world_voxel != world_voxel);
            if records.is_empty() {
                self.chunks.remove(&chunk);
            }
        }
    }

    pub fn chunk_record_count(&self, chunk: ChunkCoordinate) -> usize {
        self.chunks.get(&chunk).map_or(0, Vec::len)
    }
}

pub(crate) fn on_add_voxel_position(
    trigger: On<Add<VoxelPosition>>,
    positions: Query<&VoxelPosition>,
    mut index: ResMut<VoxelEntityIndex>,
) {
    let entity = trigger.entity;
    let Ok(&VoxelPosition(world_voxel)) = positions.get(entity) else {
        return;
    };
    let chunk = chunk_coordinate_from_world([
        world_voxel[0] as f32,
        world_voxel[1] as f32,
        world_voxel[2] as f32,
    ]);
    index.by_voxel.insert(world_voxel, entity);
    let chunk_list = index.by_chunk.entry(chunk).or_default();
    if !chunk_list.contains(&entity) {
        chunk_list.push(entity);
    }
}

pub(crate) fn on_remove_voxel_position(
    trigger: On<Remove<VoxelPosition>>,
    positions: Query<&VoxelPosition>,
    mut index: ResMut<VoxelEntityIndex>,
) {
    let entity = trigger.entity;
    let Ok(&VoxelPosition(world_voxel)) = positions.get(entity) else {
        return;
    };
    if index.by_voxel.get(&world_voxel) == Some(&entity) {
        index.by_voxel.remove(&world_voxel);
    }
    let chunk = chunk_coordinate_from_world([
        world_voxel[0] as f32,
        world_voxel[1] as f32,
        world_voxel[2] as f32,
    ]);
    if let Some(chunk_list) = index.by_chunk.get_mut(&chunk) {
        chunk_list.retain(|&candidate| candidate != entity);
        if chunk_list.is_empty() {
            index.by_chunk.remove(&chunk);
        }
    }
}

pub fn spawn_or_replace_stateful_voxel(
    world: &mut World,
    world_voxel: [i32; 3],
    block_id: u32,
    assets: &VoxelAssets,
) {
    if let Some(existing_entity) = world.resource::<VoxelEntityIndex>().get(world_voxel) {
        let _ = world.despawn(existing_entity);
    }
    world
        .resource_mut::<DormantVoxelStore>()
        .remove_voxel(world_voxel);

    let Some(behavior) = assets.block_behavior(block_id) else {
        return;
    };
    if (behavior.flags & BLOCK_BEHAVIOR_FLAG_FUEL_CONSUMER) == 0
        || behavior.fuel_capacity <= 0.0
        || behavior.fuel_burn_rate_per_tick <= 0.0
    {
        return;
    }

    let current_tick = world.resource::<SimulationClock>().tick;
    let chunk = chunk_coordinate_from_world([
        world_voxel[0] as f32,
        world_voxel[1] as f32,
        world_voxel[2] as f32,
    ]);
    let emitter_def_index = assets
        .registry
        .get(block_id as usize)
        .map_or(0, |definition| definition.emitter_def_index);

    let mut entity_mut = world.spawn((
        VoxelPosition(world_voxel),
        VoxelChunk(chunk),
        VoxelBlockId(block_id),
        LastSimulatedTick(current_tick),
        FuelConsumer {
            remaining: behavior.fuel_capacity,
            capacity: behavior.fuel_capacity,
            burn_rate_per_tick: behavior.fuel_burn_rate_per_tick,
        },
        DepleteToBlock(behavior.depleted_block_id),
        Burning,
    ));

    if (behavior.flags & BLOCK_BEHAVIOR_FLAG_MODULATE_LIGHT) != 0 && emitter_def_index != 0 {
        entity_mut.insert(DynamicLightModulator {
            emitter_def_index,
            low_fuel_threshold: behavior.low_fuel_threshold,
            min_light_scale: behavior.min_light_scale,
        });
    }
}

pub fn dehydrate_chunk(world: &mut World, chunk: ChunkCoordinate) {
    let entities: Vec<Entity> = world
        .resource::<VoxelEntityIndex>()
        .entities_in_chunk(chunk)
        .to_vec();
    if entities.is_empty() {
        return;
    }

    let mut records = Vec::with_capacity(entities.len());
    for entity in &entities {
        let Ok(entity_ref) = world.get_entity(*entity) else {
            continue;
        };
        let Some(&VoxelPosition(world_voxel)) = entity_ref.get::<VoxelPosition>() else {
            continue;
        };
        let Some(&VoxelBlockId(block_id)) = entity_ref.get::<VoxelBlockId>() else {
            continue;
        };
        let Some(&LastSimulatedTick(last_simulated_tick)) = entity_ref.get::<LastSimulatedTick>()
        else {
            continue;
        };
        let Some(&fuel) = entity_ref.get::<FuelConsumer>() else {
            continue;
        };
        let depleted_block_id = entity_ref
            .get::<DepleteToBlock>()
            .map_or(BLOCK_BEHAVIOR_DEPLETED_KEEP_SAME, |deplete| deplete.0);
        let modulator = entity_ref.get::<DynamicLightModulator>().copied();
        let burning = entity_ref.contains::<Burning>();

        records.push(DormantVoxelRecord {
            world_voxel,
            block_id,
            last_simulated_tick,
            fuel_remaining: fuel.remaining,
            fuel_capacity: fuel.capacity,
            fuel_burn_rate_per_tick: fuel.burn_rate_per_tick,
            depleted_block_id,
            emitter_def_index: modulator.map_or(0, |value| value.emitter_def_index),
            low_fuel_threshold: modulator.map_or(0.25, |value| value.low_fuel_threshold),
            min_light_scale: modulator.map_or(0.2, |value| value.min_light_scale),
            burning,
        });
    }

    for entity in entities {
        let _ = world.despawn(entity);
    }

    if !records.is_empty() {
        world
            .resource_mut::<DormantVoxelStore>()
            .chunks
            .insert(chunk, records);
    }
}

pub fn hydrate_chunk(world: &mut World, chunk: ChunkCoordinate) {
    let Some(records) = world
        .resource_mut::<DormantVoxelStore>()
        .chunks
        .remove(&chunk)
    else {
        return;
    };

    let current_tick = world.resource::<SimulationClock>().tick;
    let mut depleted_edits = Vec::new();

    for record in records {
        if let Some(existing_entity) = world.resource::<VoxelEntityIndex>().get(record.world_voxel)
        {
            let _ = world.despawn(existing_entity);
        }

        let elapsed_ticks = current_tick.saturating_sub(record.last_simulated_tick);
        let remaining = if record.burning {
            (record.fuel_remaining - record.fuel_burn_rate_per_tick * (elapsed_ticks as f32))
                .max(0.0)
        } else {
            record.fuel_remaining.max(0.0)
        };

        if record.burning && remaining <= 0.0 {
            if record.depleted_block_id != BLOCK_BEHAVIOR_DEPLETED_KEEP_SAME {
                depleted_edits.push((record.world_voxel, record.depleted_block_id));
            }
            continue;
        }

        let mut entity_mut = world.spawn((
            VoxelPosition(record.world_voxel),
            VoxelChunk(chunk),
            VoxelBlockId(record.block_id),
            LastSimulatedTick(current_tick),
            FuelConsumer {
                remaining,
                capacity: record.fuel_capacity,
                burn_rate_per_tick: record.fuel_burn_rate_per_tick,
            },
            DepleteToBlock(record.depleted_block_id),
        ));
        if record.burning {
            entity_mut.insert(Burning);
        }
        if record.emitter_def_index != 0 {
            entity_mut.insert(DynamicLightModulator {
                emitter_def_index: record.emitter_def_index,
                low_fuel_threshold: record.low_fuel_threshold,
                min_light_scale: record.min_light_scale,
            });
        }
    }

    if !depleted_edits.is_empty() {
        world
            .resource_mut::<PendingWorldCommands>()
            .block_edit_requests
            .extend(depleted_edits);
    }
}

pub(crate) fn fuel_consumption_system(
    clock: Res<SimulationClock>,
    mut pending_commands: ResMut<PendingWorldCommands>,
    mut commands: Commands,
    mut query: Query<
        (
            Entity,
            &VoxelPosition,
            &mut FuelConsumer,
            &mut LastSimulatedTick,
            Option<&DepleteToBlock>,
        ),
        With<Burning>,
    >,
) {
    let _zone = vox_tracy::zone_span("ecs_fuel_tick");
    let current_tick = clock.tick;
    for (entity, position, mut fuel, mut last_tick, deplete_to_block) in &mut query {
        let elapsed_ticks = current_tick.saturating_sub(last_tick.0);
        if elapsed_ticks == 0 {
            continue;
        }
        fuel.remaining =
            (fuel.remaining - fuel.burn_rate_per_tick * (elapsed_ticks as f32)).max(0.0);
        last_tick.0 = current_tick;

        if fuel.remaining <= 0.0 {
            if let Some(deplete) = deplete_to_block
                && deplete.0 != BLOCK_BEHAVIOR_DEPLETED_KEEP_SAME
            {
                pending_commands
                    .block_edit_requests
                    .push((position.0, deplete.0));
            }
            commands.entity(entity).remove::<Burning>();
        }
    }
}

pub fn collect_active_voxel_lights(
    world: &mut World,
    camera_position: [f32; 3],
    assets: &VoxelAssets,
    current_time_seconds: f32,
    max_lights: usize,
    out_lights: &mut Vec<LightInstance>,
) {
    let _zone = vox_tracy::zone_span("ecs_dynamic_lights");
    out_lights.clear();
    if max_lights == 0 {
        return;
    }

    let mut candidates: Vec<(f32, [i32; 3], FuelConsumer, DynamicLightModulator)> = Vec::new();
    let mut query =
        world.query_filtered::<(&VoxelPosition, &FuelConsumer, &DynamicLightModulator), With<Burning>>();
    for (&VoxelPosition(world_voxel), &fuel, &modulator) in query.iter(world) {
        let dx = (world_voxel[0] as f32 + 0.5) - camera_position[0];
        let dy = (world_voxel[1] as f32 + 0.5) - camera_position[1];
        let dz = (world_voxel[2] as f32 + 0.5) - camera_position[2];
        let distance_squared = dx * dx + dy * dy + dz * dz;
        candidates.push((distance_squared, world_voxel, fuel, modulator));
    }

    if candidates.len() > max_lights {
        candidates.sort_by(|left, right| left.0.total_cmp(&right.0));
        candidates.truncate(max_lights);
    }

    for (_, world_voxel, fuel, modulator) in candidates {
        let Some(&emitter_def) = assets
            .emitter_definitions
            .get(modulator.emitter_def_index as usize)
        else {
            continue;
        };

        let fuel_ratio = (fuel.remaining / fuel.capacity.max(1e-5)).clamp(0.0, 1.0);
        let fuel_scale = compute_fuel_light_scale(
            fuel_ratio,
            modulator.low_fuel_threshold,
            modulator.min_light_scale,
        );
        let voxel_hash = hash_world_voxel(world_voxel);
        let flicker_scale = compute_fuel_flicker(
            emitter_def.type_and_flags,
            emitter_def.anim_params,
            fuel_ratio,
            modulator.low_fuel_threshold,
            current_time_seconds,
            voxel_hash,
        );
        let final_intensity = emitter_def.intensity * fuel_scale * flicker_scale;
        let final_range = emitter_def.range * (0.65 + 0.35 * fuel_scale);
        let stable_id = DYNAMIC_VOXEL_STABLE_ID_BASE + (voxel_hash % DYNAMIC_VOXEL_STABLE_ID_SPAN);
        // bits 0..3 = light_type | bits 4..11 = flags | bits 12..31 = stable_id
        let packed_meta = (emitter_def.type_and_flags & 0x0FFF) | (stable_id << 12);

        out_lights.push(LightInstance {
            position: [
                world_voxel[0] as f32 + emitter_def.local_offset[0],
                world_voxel[1] as f32 + emitter_def.local_offset[1],
                world_voxel[2] as f32 + emitter_def.local_offset[2],
            ],
            range: final_range,
            color_intensity: [
                emitter_def.color[0] * final_intensity,
                emitter_def.color[1] * final_intensity,
                emitter_def.color[2] * final_intensity,
            ],
            packed_meta,
            param_vec: emitter_def.direction,
            param_scalar: emitter_def.shape_params[3],
            emitter_voxel: world_voxel,
            packed_extra: 0,
        });
    }
}

pub fn compute_fuel_light_scale(
    fuel_ratio: f32,
    low_fuel_threshold: f32,
    min_light_scale: f32,
) -> f32 {
    let ratio = fuel_ratio.clamp(0.0, 1.0);
    let min_scale = min_light_scale.clamp(0.0, 1.0);
    if low_fuel_threshold <= 1e-5 || ratio >= low_fuel_threshold {
        return 1.0;
    }
    let normalized = (ratio / low_fuel_threshold).clamp(0.0, 1.0);
    let smooth = normalized * normalized * (3.0 - 2.0 * normalized);
    min_scale + (1.0 - min_scale) * smooth
}

fn compute_fuel_flicker(
    type_and_flags: u32,
    anim_params: [f32; 4],
    fuel_ratio: f32,
    low_fuel_threshold: f32,
    current_time_seconds: f32,
    voxel_hash: u32,
) -> f32 {
    let base_amplitude = if (type_and_flags & LIGHT_FLAG_FLICKER) != 0 {
        anim_params[0].clamp(0.0, 0.5)
    } else {
        0.0
    };
    let base_hz = anim_params[1].max(1.0);
    let low_boost = if low_fuel_threshold > 1e-5 && fuel_ratio < low_fuel_threshold {
        let deficit = 1.0 - (fuel_ratio / low_fuel_threshold).clamp(0.0, 1.0);
        0.15 * deficit
    } else {
        0.0
    };
    let amplitude = (base_amplitude + low_boost).clamp(0.0, 0.55);
    if amplitude <= 1e-5 {
        return 1.0;
    }
    let phase = ((voxel_hash & 0xFFFF) as f32) * (TAU / 65536.0);
    let wave = (current_time_seconds * base_hz * TAU + phase).sin() * 0.65
        + (current_time_seconds * base_hz * 2.31 * TAU + phase * 1.7).sin() * 0.35;
    (1.0 + wave * amplitude).max(0.1)
}

fn hash_world_voxel(world_voxel: [i32; 3]) -> u32 {
    let mut state = (world_voxel[0] as u32).wrapping_mul(0x9E37_79B1);
    state ^= (world_voxel[1] as u32).wrapping_mul(0x85EB_CA77);
    state ^= (world_voxel[2] as u32).wrapping_mul(0xC2B2_AE3D);
    state ^= state >> 15;
    state = state.wrapping_mul(0x2C1B_3C6D);
    state ^= state >> 12;
    state = state.wrapping_mul(0x297A_2D39);
    state ^ (state >> 15)
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::{IntoScheduleConfigs, Schedule};

    use super::*;
    use crate::tick_schedule::{FixedTickSet, configure_fixed_tick_sets};
    use crate::voxel_types::{BlockBehaviorDefinition, BlockDefinition, LightEmitterDefinition};

    fn make_test_assets() -> VoxelAssets {
        let mut assets = VoxelAssets::default();
        assets.registry = vec![
            BlockDefinition::default(),
            BlockDefinition {
                emitter_def_index: 1,
                ..Default::default()
            },
            BlockDefinition::default(),
        ];
        assets.emitter_definitions = vec![
            LightEmitterDefinition::default(),
            LightEmitterDefinition {
                color: [1.0, 0.72, 0.38],
                intensity: 3.0,
                local_offset: [0.5, 0.68, 0.5],
                range: 7.0,
                direction: [0.0, 1.0, 0.0],
                type_and_flags: LIGHT_FLAG_FLICKER,
                shape_params: [0.0, 0.0, 0.0, 0.08],
                anim_params: [0.15, 3.0, 0.0, 0.0],
            },
        ];
        assets.block_behaviors = vec![
            BlockBehaviorDefinition::default(),
            BlockBehaviorDefinition {
                flags: BLOCK_BEHAVIOR_FLAG_FUEL_CONSUMER | BLOCK_BEHAVIOR_FLAG_MODULATE_LIGHT,
                fuel_capacity: 90.0,
                fuel_burn_rate_per_tick: 1.0,
                depleted_block_id: 2,
                tick_period: 30,
                min_light_scale: 0.2,
                low_fuel_threshold: 0.25,
                reserved: 0,
            },
            BlockBehaviorDefinition::default(),
        ];
        assets
    }

    fn make_test_world() -> (World, Schedule) {
        let mut world = World::new();
        world.insert_resource(SimulationClock::default());
        world.insert_resource(PendingWorldCommands::default());
        world.insert_resource(VoxelEntityIndex::default());
        world.insert_resource(DormantVoxelStore::default());
        world.add_observer(on_add_voxel_position);
        world.add_observer(on_remove_voxel_position);

        let mut schedule = Schedule::default();
        configure_fixed_tick_sets(&mut schedule);
        schedule.add_systems(fuel_consumption_system.in_set(FixedTickSet::Slow));
        (world, schedule)
    }

    #[test]
    fn torch_consumes_fuel_every_30_ticks_and_swaps_block_on_depletion() {
        let assets = make_test_assets();
        let (mut world, mut schedule) = make_test_world();
        let pos = [4, 10, -2];

        spawn_or_replace_stateful_voxel(&mut world, pos, 1, &assets);
        assert_eq!(world.resource::<VoxelEntityIndex>().len(), 1);

        for _ in 0..29 {
            world.resource_mut::<SimulationClock>().advance_tick();
            schedule.run(&mut world);
        }
        let entity = world.resource::<VoxelEntityIndex>().get(pos).unwrap();
        assert_eq!(world.get::<FuelConsumer>(entity).unwrap().remaining, 90.0);

        world.resource_mut::<SimulationClock>().advance_tick();
        schedule.run(&mut world);
        assert_eq!(world.get::<FuelConsumer>(entity).unwrap().remaining, 60.0);

        for _ in 0..60 {
            world.resource_mut::<SimulationClock>().advance_tick();
            schedule.run(&mut world);
        }
        assert_eq!(world.get::<FuelConsumer>(entity).unwrap().remaining, 0.0);
        assert!(world.get::<Burning>(entity).is_none());
        let edits = &world
            .resource::<PendingWorldCommands>()
            .block_edit_requests;
        assert_eq!(edits.as_slice(), &[(pos, 2)]);

        spawn_or_replace_stateful_voxel(&mut world, pos, 0, &assets);
        assert!(world.resource::<VoxelEntityIndex>().is_empty());
    }

    #[test]
    fn chunk_dehydrate_and_hydrate_applies_analytical_catch_up() {
        let assets = make_test_assets();
        let (mut world, _schedule) = make_test_world();
        let pos = [33, 5, 1];
        let chunk = chunk_coordinate_from_world([pos[0] as f32, pos[1] as f32, pos[2] as f32]);

        spawn_or_replace_stateful_voxel(&mut world, pos, 1, &assets);
        dehydrate_chunk(&mut world, chunk);
        assert!(world.resource::<VoxelEntityIndex>().is_empty());
        assert_eq!(
            world.resource::<DormantVoxelStore>().chunk_record_count(chunk),
            1
        );

        world.resource_mut::<SimulationClock>().tick = 45;
        hydrate_chunk(&mut world, chunk);
        let entity = world.resource::<VoxelEntityIndex>().get(pos).unwrap();
        assert_eq!(world.get::<FuelConsumer>(entity).unwrap().remaining, 45.0);

        dehydrate_chunk(&mut world, chunk);
        world.resource_mut::<SimulationClock>().tick = 120;
        hydrate_chunk(&mut world, chunk);
        assert!(world.resource::<VoxelEntityIndex>().is_empty());
        assert_eq!(
            world
                .resource::<PendingWorldCommands>()
                .block_edit_requests
                .as_slice(),
            &[(pos, 2)]
        );
    }

    #[test]
    fn dynamic_lights_modulate_intensity_and_respect_max_lights_limit() {
        let assets = make_test_assets();
        let (mut world, _schedule) = make_test_world();
        spawn_or_replace_stateful_voxel(&mut world, [1, 0, 0], 1, &assets);
        spawn_or_replace_stateful_voxel(&mut world, [20, 0, 0], 1, &assets);

        let near_entity = world.resource::<VoxelEntityIndex>().get([1, 0, 0]).unwrap();
        world.get_mut::<FuelConsumer>(near_entity).unwrap().remaining = 9.0;

        let mut lights = Vec::new();
        collect_active_voxel_lights(&mut world, [0.0, 0.0, 0.0], &assets, 0.0, 1, &mut lights);
        assert_eq!(lights.len(), 1);
        assert_eq!(lights[0].emitter_voxel, [1, 0, 0]);
        let stable_id = lights[0].packed_meta >> 12;
        assert!((DYNAMIC_VOXEL_STABLE_ID_BASE..2048).contains(&stable_id));
        assert!(lights[0].color_intensity[0] < 3.0);
        assert!((compute_fuel_light_scale(0.5, 0.25, 0.2) - 1.0).abs() < 1e-5);
        assert!((compute_fuel_light_scale(0.0, 0.25, 0.2) - 0.2).abs() < 1e-5);
    }
}
