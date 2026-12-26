use std::collections::{HashMap, HashSet};
use std::f32::consts::TAU;

use bevy_ecs::prelude::{
    Add, Component, Entity, On, Query, Remove, ResMut, Resource, World,
};
use vox_vpack::VpackEntityPrefab;

use crate::tick_schedule::SimulationClock;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::{StructureInstanceRef, chunk_coordinate_from_world};
use crate::voxel_mirror::MirrorPageState;
use crate::voxel_types::{
    BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY, CHUNK_SIZE, ChunkCoordinate, LightInstance,
};
use crate::wasm_ecs_runtime::MirrorHandle;

const DYNAMIC_VOXEL_STABLE_ID_BASE: u32 = 2;
const DYNAMIC_VOXEL_STABLE_ID_SPAN: u32 = 2046;
const LIGHT_FLAG_FLICKER: u32 = 1 << 6;

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoxelPosition(pub [i32; 3]);

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoxelChunk(pub ChunkCoordinate);

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoxelBlockId(pub u32);

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastSimulatedTick(pub u64);

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct DynamicVoxelLight {
    pub intensity_scale: f32,
    pub range_scale: f32,
    pub flicker_boost: f32,
    pub active: u32,
}

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct StructureInstance {
    pub structure_id: u32,
    pub instance_index: u32,
    pub instance_generation: u32,
    pub rotation_yaw: u32,
    pub anchor: [i32; 3],
}

const _: () = assert!(
    std::mem::size_of::<StructureInstance>()
        == std::mem::size_of::<vox_mod_abi::AbiStructureInstance>()
);
const _: () = assert!(
    std::mem::align_of::<StructureInstance>()
        == std::mem::align_of::<vox_mod_abi::AbiStructureInstance>()
);

const _: () = assert!(
    std::mem::size_of::<VoxelPosition>() == std::mem::size_of::<vox_mod_abi::AbiVoxelPosition>()
);
const _: () = assert!(
    std::mem::size_of::<VoxelBlockId>() == std::mem::size_of::<vox_mod_abi::AbiVoxelBlockId>()
);
const _: () = assert!(
    std::mem::size_of::<LastSimulatedTick>()
        == std::mem::size_of::<vox_mod_abi::AbiLastSimulatedTick>()
);
const _: () = assert!(
    std::mem::align_of::<LastSimulatedTick>()
        == std::mem::align_of::<vox_mod_abi::AbiLastSimulatedTick>()
);
const _: () = assert!(
    std::mem::size_of::<DynamicVoxelLight>()
        == std::mem::size_of::<vox_mod_abi::AbiDynamicVoxelLight>()
);
const _: () = assert!(
    std::mem::align_of::<DynamicVoxelLight>()
        == std::mem::align_of::<vox_mod_abi::AbiDynamicVoxelLight>()
);

#[derive(Clone, Debug, PartialEq)]
pub struct DormantDynamicComponent {
    pub component_name: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DormantVoxelRecord {
    pub world_voxel: [i32; 3],
    pub block_id: u32,
    pub last_simulated_tick: u64,
    pub dynamic_light: Option<DynamicVoxelLight>,
    pub dynamic_components: Vec<DormantDynamicComponent>,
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

#[derive(Clone, Debug, PartialEq)]
pub struct DormantStructureRecord {
    pub last_simulated_tick: u64,
    pub dynamic_components: Vec<DormantDynamicComponent>,
}

#[derive(Resource, Default, Debug)]
pub struct StructureEntityIndex {
    by_instance: HashMap<(u32, u32), Entity>,
}

impl StructureEntityIndex {
    pub fn get(&self, instance_index: u32, instance_generation: u32) -> Option<Entity> {
        self.by_instance
            .get(&(instance_index, instance_generation))
            .copied()
    }

    pub fn insert(&mut self, instance_index: u32, instance_generation: u32, entity: Entity) {
        self.by_instance
            .insert((instance_index, instance_generation), entity);
    }

    pub fn remove(&mut self, instance_index: u32, instance_generation: u32) -> Option<Entity> {
        self.by_instance
            .remove(&(instance_index, instance_generation))
    }

    pub fn len(&self) -> usize {
        self.by_instance.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_instance.is_empty()
    }
}

#[derive(Resource, Default, Debug)]
pub struct DormantStructureStore {
    records: HashMap<(u32, [i32; 3]), DormantStructureRecord>,
}

#[derive(Resource, Default, Debug)]
pub struct ScannedPrefabChunks {
    chunks: HashSet<ChunkCoordinate>,
}

#[derive(Resource, Clone, Default, Debug)]
pub struct EntityPrefabsCatalog {
    by_block: HashMap<u32, Vec<VpackEntityPrefab>>,
    by_mob: HashMap<u16, Vec<VpackEntityPrefab>>,
    by_structure: HashMap<u32, Vec<VpackEntityPrefab>>,
}

impl EntityPrefabsCatalog {
    pub fn from_assets(assets: &VoxelAssets) -> Self {
        let by_mob = assets
            .mob_prefabs_by_id
            .iter()
            .map(|(&id, prefabs)| (id as u16, prefabs.clone()))
            .collect();
        Self {
            by_block: assets.block_prefabs_by_id.clone(),
            by_mob,
            by_structure: assets.structure_prefabs_by_id.clone(),
        }
    }

    pub fn block_prefabs(&self, block_id: u32) -> &[VpackEntityPrefab] {
        self.by_block
            .get(&block_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn mob_prefabs(&self, species_id: u16) -> &[VpackEntityPrefab] {
        self.by_mob
            .get(&species_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn structure_prefabs(&self, structure_id: u32) -> &[VpackEntityPrefab] {
        self.by_structure
            .get(&structure_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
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

pub fn clear_voxel_entity_at(world: &mut World, world_voxel: [i32; 3]) {
    if let Some(existing_entity) = world.resource::<VoxelEntityIndex>().get(world_voxel) {
        let _ = world.despawn(existing_entity);
    }
    world
        .resource_mut::<DormantVoxelStore>()
        .remove_voxel(world_voxel);
}

pub fn spawn_block_prefab_entity(
    world: &mut World,
    world_voxel: [i32; 3],
    block_id: u32,
    prefabs: &[VpackEntityPrefab],
) -> Entity {
    let _zone = vox_tracy::zone_span("ecs_prefab_spawn");
    clear_voxel_entity_at(world, world_voxel);
    let chunk = chunk_coordinate_from_world([
        world_voxel[0] as f32,
        world_voxel[1] as f32,
        world_voxel[2] as f32,
    ]);
    let current_tick = world
        .get_resource::<SimulationClock>()
        .map_or(0, |clock| clock.tick);
    let entity = world
        .spawn((
            VoxelPosition(world_voxel),
            VoxelChunk(chunk),
            VoxelBlockId(block_id),
            LastSimulatedTick(current_tick),
        ))
        .id();
    crate::wasm_ecs_runtime::apply_prefab_components(world, entity, prefabs);
    entity
}

pub fn scan_chunk_block_prefabs(
    world: &mut World,
    chunk: ChunkCoordinate,
    assets: &VoxelAssets,
) -> Vec<Entity> {
    if !assets.has_any_block_prefabs() {
        return Vec::new();
    }
    if world.contains_resource::<ScannedPrefabChunks>()
        && world
            .resource::<ScannedPrefabChunks>()
            .chunks
            .contains(&chunk)
    {
        return Vec::new();
    }
    let _zone = vox_tracy::zone_span("ecs_chunk_prefab_scan");
    if world.contains_resource::<ScannedPrefabChunks>() {
        world
            .resource_mut::<ScannedPrefabChunks>()
            .chunks
            .insert(chunk);
    }
    let mut found_voxels: Vec<([i32; 3], u32)> = Vec::new();
    if let Some(mirror_handle) = world.get_resource::<MirrorHandle>() {
        let mirror = mirror_handle.0.read();
        if let Some(&page_index) = mirror.pages.get(&chunk) {
            let page = &mirror.pool[page_index];
            if page.state == MirrorPageState::Materialized {
                let size = CHUNK_SIZE as usize;
                let base_x = chunk[0] * (CHUNK_SIZE as i32);
                let base_y = chunk[1] * (CHUNK_SIZE as i32);
                let base_z = chunk[2] * (CHUNK_SIZE as i32);
                for x in 0..size {
                    for z in 0..size {
                        let xz_offset = (x << 10) | (z << 5);
                        for y in 0..size {
                            let block_id = page.ids[xz_offset | y] as u32;
                            if block_id == 0 {
                                continue;
                            }
                            if let Some(def) = assets.registry.get(block_id as usize)
                                && (def.flags & BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY) != 0
                            {
                                found_voxels.push((
                                    [base_x + x as i32, base_y + y as i32, base_z + z as i32],
                                    block_id,
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
    let mut spawned = Vec::new();
    for (world_voxel, block_id) in found_voxels {
        if world.resource::<VoxelEntityIndex>().get(world_voxel).is_none() {
            spawned.push(spawn_block_prefab_entity(
                world,
                world_voxel,
                block_id,
                assets.block_prefabs(block_id),
            ));
        }
    }
    spawned
}

pub fn spawn_or_hydrate_structure_entity(
    world: &mut World,
    instance: StructureInstanceRef,
    prefabs: &[VpackEntityPrefab],
) -> Option<Entity> {
    let _zone = vox_tracy::zone_span("ecs_structure_entity_sync");
    let dormant = world
        .get_resource_mut::<DormantStructureStore>()
        .and_then(|mut store| {
            store
                .records
                .remove(&(instance.structure_id, instance.anchor))
        });
    if prefabs.is_empty() && dormant.is_none() {
        return None;
    }
    let current_tick = dormant
        .as_ref()
        .map(|record| record.last_simulated_tick)
        .unwrap_or_else(|| {
            world
                .get_resource::<SimulationClock>()
                .map_or(0, |clock| clock.tick)
        });
    let entity = world
        .spawn((
            StructureInstance {
                structure_id: instance.structure_id,
                instance_index: instance.instance_index,
                instance_generation: instance.instance_generation,
                rotation_yaw: instance.rotation_yaw,
                anchor: instance.anchor,
            },
            LastSimulatedTick(current_tick),
        ))
        .id();
    if !prefabs.is_empty() {
        crate::wasm_ecs_runtime::apply_prefab_components(world, entity, prefabs);
    }
    if let Some(record) = dormant
        && !record.dynamic_components.is_empty()
    {
        let resolved: Vec<_> = world
            .get_resource::<crate::wasm_ecs_runtime::ComponentRegistry>()
            .map(|registry| {
                record
                    .dynamic_components
                    .iter()
                    .filter_map(|dyn_comp| {
                        registry
                            .get_by_name(&dyn_comp.component_name)
                            .and_then(|reg| {
                                if dyn_comp.bytes.len() == reg.layout.size() {
                                    Some((reg.component_id, reg.layout, dyn_comp.bytes.clone()))
                                } else {
                                    None
                                }
                            })
                    })
                    .collect()
            })
            .unwrap_or_default();
        if let Ok(mut entity_mut) = world.get_entity_mut(entity) {
            for (comp_id, layout, bytes) in resolved {
                let aligned = crate::wasm_ecs_runtime::AlignedRawBytes::new(layout, &bytes);
                unsafe {
                    entity_mut.insert_by_id(comp_id, aligned.into_owning_ptr());
                }
            }
        }
    }
    if let Some(mut index) = world.get_resource_mut::<StructureEntityIndex>() {
        index.insert(instance.instance_index, instance.instance_generation, entity);
    }
    Some(entity)
}

pub fn dehydrate_structure_entity(world: &mut World, instance: StructureInstanceRef) {
    let _zone = vox_tracy::zone_span("ecs_structure_entity_sync");
    let Some(entity) = world
        .get_resource_mut::<StructureEntityIndex>()
        .and_then(|mut index| index.remove(instance.instance_index, instance.instance_generation))
    else {
        return;
    };
    let mut last_simulated_tick = 0u64;
    let mut dynamic_components = Vec::new();
    if let Ok(entity_ref) = world.get_entity(entity) {
        last_simulated_tick = entity_ref
            .get::<LastSimulatedTick>()
            .map_or(0, |value| value.0);
        if let Some(registry) = world.get_resource::<crate::wasm_ecs_runtime::ComponentRegistry>() {
            for &component_id in entity_ref.archetype().components() {
                if let Some(reg) = registry.get_by_id(component_id)
                    && !reg.is_native
                    && let Ok(ptr) = entity_ref.get_by_id(component_id)
                {
                    let bytes = if reg.is_zst || reg.layout.size() == 0 {
                        Vec::new()
                    } else {
                        unsafe { std::slice::from_raw_parts(ptr.as_ptr(), reg.layout.size()) }
                            .to_vec()
                    };
                    dynamic_components.push(DormantDynamicComponent {
                        component_name: reg.name.clone(),
                        bytes,
                    });
                }
            }
        }
    }
    let _ = world.despawn(entity);
    if let Some(mut store) = world.get_resource_mut::<DormantStructureStore>() {
        store.records.insert(
            (instance.structure_id, instance.anchor),
            DormantStructureRecord {
                last_simulated_tick,
                dynamic_components,
            },
        );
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
        let block_id = entity_ref
            .get::<VoxelBlockId>()
            .map_or(0, |value| value.0);
        let last_simulated_tick = entity_ref
            .get::<LastSimulatedTick>()
            .map_or(0, |value| value.0);
        let dynamic_light = entity_ref.get::<DynamicVoxelLight>().copied();

        let mut dynamic_components = Vec::new();
        if let Some(registry) = world.get_resource::<crate::wasm_ecs_runtime::ComponentRegistry>() {
            let archetype = entity_ref.archetype();
            for &component_id in archetype.components() {
                if let Some(reg) = registry.get_by_id(component_id)
                    && (!reg.is_native
                        || matches!(
                            reg.name.as_str(),
                            vox_mod_abi::COMPONENT_FUEL_BURNER
                                | vox_mod_abi::COMPONENT_LIGHT_ANIMATOR
                                | vox_mod_abi::COMPONENT_EXPLOSIVE_FUSE
                        ))
                    && let Ok(ptr) = entity_ref.get_by_id(component_id)
                {
                    let bytes = if reg.is_zst || reg.layout.size() == 0 {
                        Vec::new()
                    } else {
                        unsafe { std::slice::from_raw_parts(ptr.as_ptr(), reg.layout.size()) }
                            .to_vec()
                    };
                    dynamic_components.push(DormantDynamicComponent {
                        component_name: reg.name.clone(),
                        bytes,
                    });
                }
            }
        }

        if dynamic_light.is_none() && dynamic_components.is_empty() {
            continue;
        }

        records.push(DormantVoxelRecord {
            world_voxel,
            block_id,
            last_simulated_tick,
            dynamic_light,
            dynamic_components,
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

    for record in records {
        if let Some(existing_entity) = world.resource::<VoxelEntityIndex>().get(record.world_voxel)
        {
            let _ = world.despawn(existing_entity);
        }

        let mut entity_mut = world.spawn((
            VoxelPosition(record.world_voxel),
            VoxelChunk(chunk),
            VoxelBlockId(record.block_id),
            LastSimulatedTick(record.last_simulated_tick),
        ));
        if let Some(light) = record.dynamic_light {
            entity_mut.insert(light);
        }
        let spawned_entity = entity_mut.id();
        if !record.dynamic_components.is_empty() {
            let resolved: Vec<_> = world
                .get_resource::<crate::wasm_ecs_runtime::ComponentRegistry>()
                .map(|registry| {
                    record
                        .dynamic_components
                        .iter()
                        .filter_map(|dyn_comp| {
                            registry.get_by_name(&dyn_comp.component_name).and_then(|reg| {
                                if dyn_comp.bytes.len() == reg.layout.size() {
                                    Some((reg.component_id, reg.layout, dyn_comp.bytes.clone()))
                                } else {
                                    None
                                }
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            if let Ok(mut spawned_mut) = world.get_entity_mut(spawned_entity) {
                for (comp_id, layout, bytes) in resolved {
                    let aligned = crate::wasm_ecs_runtime::AlignedRawBytes::new(layout, &bytes);
                    unsafe {
                        spawned_mut.insert_by_id(comp_id, aligned.into_owning_ptr());
                    }
                }
            }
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

    let mut candidates: Vec<(f32, [i32; 3], u32, DynamicVoxelLight)> = Vec::new();
    let mut query = world.query::<(&VoxelPosition, &VoxelBlockId, &DynamicVoxelLight)>();
    for (&VoxelPosition(world_voxel), &VoxelBlockId(block_id), &light) in query.iter(world) {
        if light.active == 0 || light.intensity_scale <= 0.0 {
            continue;
        }
        let dx = (world_voxel[0] as f32 + 0.5) - camera_position[0];
        let dy = (world_voxel[1] as f32 + 0.5) - camera_position[1];
        let dz = (world_voxel[2] as f32 + 0.5) - camera_position[2];
        let distance_squared = dx * dx + dy * dy + dz * dz;
        candidates.push((distance_squared, world_voxel, block_id, light));
    }

    if candidates.len() > max_lights {
        candidates.sort_by(|left, right| left.0.total_cmp(&right.0));
        candidates.truncate(max_lights);
    }

    for (_, world_voxel, block_id, light) in candidates {
        let emitter_def_index = assets
            .registry
            .get(block_id as usize)
            .map_or(0, |definition| definition.emitter_def_index);
        if emitter_def_index == 0 {
            continue;
        }
        let Some(&emitter_def) = assets
            .emitter_definitions
            .get(emitter_def_index as usize)
        else {
            continue;
        };

        let voxel_hash = hash_world_voxel(world_voxel);
        let flicker_scale = compute_dynamic_light_flicker(
            emitter_def.type_and_flags,
            emitter_def.anim_params,
            light.flicker_boost,
            current_time_seconds,
            voxel_hash,
        );
        let final_intensity =
            emitter_def.intensity * light.intensity_scale.max(0.0) * flicker_scale;
        let final_range = emitter_def.range * light.range_scale.max(0.0);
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

fn compute_dynamic_light_flicker(
    type_and_flags: u32,
    anim_params: [f32; 4],
    flicker_boost: f32,
    current_time_seconds: f32,
    voxel_hash: u32,
) -> f32 {
    let base_amplitude = if (type_and_flags & LIGHT_FLAG_FLICKER) != 0 {
        anim_params[0].clamp(0.0, 0.5)
    } else {
        0.0
    };
    let base_hz = anim_params[1].max(1.0);
    let amplitude = (base_amplitude + flicker_boost.max(0.0)).clamp(0.0, 0.55);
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
    use super::*;
    use crate::voxel_types::{BlockDefinition, LightEmitterDefinition};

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
        assets
    }

    fn make_test_world() -> World {
        let mut world = World::new();
        world.insert_resource(VoxelEntityIndex::default());
        world.insert_resource(DormantVoxelStore::default());
        world.add_observer(on_add_voxel_position);
        world.add_observer(on_remove_voxel_position);
        world
    }

    #[test]
    fn clear_voxel_entity_removes_from_index_and_dormant_store() {
        let mut world = make_test_world();
        let pos = [4, 10, -2];
        let chunk = chunk_coordinate_from_world([pos[0] as f32, pos[1] as f32, pos[2] as f32]);
        world.spawn((
            VoxelPosition(pos),
            VoxelChunk(chunk),
            VoxelBlockId(1),
            LastSimulatedTick(5),
            DynamicVoxelLight {
                intensity_scale: 1.0,
                range_scale: 1.0,
                flicker_boost: 0.0,
                active: 1,
            },
        ));
        assert_eq!(world.resource::<VoxelEntityIndex>().len(), 1);

        clear_voxel_entity_at(&mut world, pos);
        assert!(world.resource::<VoxelEntityIndex>().is_empty());
        assert_eq!(
            world.resource::<DormantVoxelStore>().chunk_record_count(chunk),
            0
        );
    }

    #[test]
    fn chunk_dehydrate_and_hydrate_preserves_last_tick_dynamic_light_and_mod_components() {
        let mut world = make_test_world();
        let mut registry =
            crate::wasm_ecs_runtime::ComponentRegistry::with_native_components(&mut world);
        let dyn_comp = registry
            .register_or_resolve(&mut world, "test_mod:moisture", 4, 4)
            .unwrap();
        world.insert_resource(registry);

        let pos = [5, 12, 7];
        let chunk = chunk_coordinate_from_world([pos[0] as f32, pos[1] as f32, pos[2] as f32]);
        let light = DynamicVoxelLight {
            intensity_scale: 0.65,
            range_scale: 0.88,
            flicker_boost: 0.1,
            active: 1,
        };
        let entity = world
            .spawn((
                VoxelPosition(pos),
                VoxelChunk(chunk),
                VoxelBlockId(1),
                LastSimulatedTick(42),
                light,
            ))
            .id();
        let aligned = crate::wasm_ecs_runtime::AlignedRawBytes::new(
            dyn_comp.layout,
            &77u32.to_le_bytes(),
        );
        unsafe {
            world
                .entity_mut(entity)
                .insert_by_id(dyn_comp.component_id, aligned.into_owning_ptr());
        }

        dehydrate_chunk(&mut world, chunk);
        assert!(world.resource::<VoxelEntityIndex>().is_empty());
        assert_eq!(
            world.resource::<DormantVoxelStore>().chunk_record_count(chunk),
            1
        );

        hydrate_chunk(&mut world, chunk);
        let restored = world.resource::<VoxelEntityIndex>().get(pos).unwrap();
        assert_eq!(world.get::<LastSimulatedTick>(restored).unwrap().0, 42);
        assert_eq!(world.get::<DynamicVoxelLight>(restored).copied(), Some(light));
        let ptr = world.get_by_id(restored, dyn_comp.component_id).unwrap();
        let val = unsafe { *(ptr.as_ptr() as *const u32) };
        assert_eq!(val, 77);
    }

    #[test]
    fn dynamic_lights_modulate_intensity_and_respect_max_lights_limit() {
        let assets = make_test_assets();
        let mut world = make_test_world();
        world.spawn((
            VoxelPosition([1, 0, 0]),
            VoxelBlockId(1),
            DynamicVoxelLight {
                intensity_scale: 0.5,
                range_scale: 0.8,
                flicker_boost: 0.05,
                active: 1,
            },
        ));
        world.spawn((
            VoxelPosition([20, 0, 0]),
            VoxelBlockId(1),
            DynamicVoxelLight {
                intensity_scale: 1.0,
                range_scale: 1.0,
                flicker_boost: 0.0,
                active: 1,
            },
        ));

        let mut lights = Vec::new();
        collect_active_voxel_lights(&mut world, [0.0, 0.0, 0.0], &assets, 0.0, 1, &mut lights);
        assert_eq!(lights.len(), 1);
        assert_eq!(lights[0].emitter_voxel, [1, 0, 0]);
        let stable_id = lights[0].packed_meta >> 12;
        assert!((DYNAMIC_VOXEL_STABLE_ID_BASE..2048).contains(&stable_id));
        assert!(lights[0].color_intensity[0] < 3.0);
        assert!((lights[0].range - 5.6).abs() < 1e-4);
    }
}
