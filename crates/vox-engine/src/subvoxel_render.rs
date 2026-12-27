use std::collections::HashMap;
use std::mem::{align_of, size_of};

use bevy_ecs::prelude::{
    Add, Component, Entity, On, Query, Remove, Res, ResMut, Resource,
};
use bytemuck::{Pod, Zeroable};
use vox_mod_abi::fnv1a_64_hash;

use crate::stateful_voxel::{VoxelBlockId, VoxelPosition};
use crate::subvoxel_grid::SubvoxelSlotGpu;
use crate::subvoxel_pool::{SubvoxelCacheKey, SubvoxelShapeId, SubvoxelShapePool};
use crate::voxel_engine::chunk_coordinate_from_world;
use crate::voxel_types::{ChunkCoordinate, SubvoxelRenderInstance};

pub type NativeSubvoxelGeneratorFn = fn(&SubvoxelRecipe, &mut SubvoxelSlotGpu);

#[repr(C)]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct SubvoxelRecipe {
    pub generator_hash: u64,
    pub seed: u32,
    pub stage: u16,
    pub flags: u16,
    pub params: [u32; 4],
}

const _: () = assert!(size_of::<SubvoxelRecipe>() == 32);
const _: () = assert!(align_of::<SubvoxelRecipe>() == 8);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubvoxelInstanceState {
    pub shape_id: SubvoxelShapeId,
    pub rotation_yaw: u8,
    pub dirty: bool,
}

impl Default for SubvoxelInstanceState {
    fn default() -> Self {
        Self {
            shape_id: SubvoxelShapeId::INVALID,
            rotation_yaw: 0,
            dirty: true,
        }
    }
}

#[derive(Resource, Default)]
pub struct SubvoxelGeneratorRegistry {
    generators: HashMap<u64, NativeSubvoxelGeneratorFn>,
}

impl SubvoxelGeneratorRegistry {
    pub fn register(&mut self, name: &str, generator: NativeSubvoxelGeneratorFn) -> u64 {
        let hash = fnv1a_64_hash(name.as_bytes());
        self.generators.insert(hash, generator);
        hash
    }

    pub fn generate(&self, recipe: &SubvoxelRecipe) -> Option<Box<SubvoxelSlotGpu>> {
        let generator = self.generators.get(&recipe.generator_hash)?;
        let mut grid = SubvoxelSlotGpu::new_boxed();
        generator(recipe, &mut grid);
        grid.rebuild_header();
        Some(grid)
    }
}

#[derive(Resource, Default, Debug)]
pub struct SubvoxelWorldIndex {
    by_voxel: HashMap<[i32; 3], Entity>,
    by_chunk: HashMap<ChunkCoordinate, Vec<Entity>>,
}

impl SubvoxelWorldIndex {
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

    pub fn insert(&mut self, world_voxel: [i32; 3], entity: Entity) {
        if let Some(previous) = self.by_voxel.insert(world_voxel, entity)
            && previous != entity
        {
            let chunk = voxel_chunk(world_voxel);
            if let Some(list) = self.by_chunk.get_mut(&chunk) {
                list.retain(|&candidate| candidate != previous);
            }
        }
        let chunk = voxel_chunk(world_voxel);
        let list = self.by_chunk.entry(chunk).or_default();
        if !list.contains(&entity) {
            list.push(entity);
        }
    }

    pub fn remove(&mut self, world_voxel: [i32; 3], entity: Entity) {
        if self.by_voxel.get(&world_voxel) == Some(&entity) {
            self.by_voxel.remove(&world_voxel);
        }
        let chunk = voxel_chunk(world_voxel);
        if let Some(list) = self.by_chunk.get_mut(&chunk) {
            list.retain(|&candidate| candidate != entity);
            if list.is_empty() {
                self.by_chunk.remove(&chunk);
            }
        }
    }
}

#[derive(Resource, Default)]
pub struct SubvoxelRenderBuffer {
    pub instances: Vec<SubvoxelRenderInstance>,
    pub last_submitted_timeline: u64,
}

pub(crate) fn on_add_subvoxel_instance_state(
    trigger: On<Add<SubvoxelInstanceState>>,
    positions: Query<&VoxelPosition>,
    mut index: ResMut<SubvoxelWorldIndex>,
) {
    let entity = trigger.entity;
    if let Ok(&VoxelPosition(world_voxel)) = positions.get(entity) {
        index.insert(world_voxel, entity);
    }
}

pub(crate) fn on_remove_subvoxel_instance_state(
    trigger: On<Remove<SubvoxelInstanceState>>,
    positions: Query<&VoxelPosition>,
    states: Query<&SubvoxelInstanceState>,
    mut index: ResMut<SubvoxelWorldIndex>,
    mut pool: ResMut<SubvoxelShapePool>,
    render_buffer: Res<SubvoxelRenderBuffer>,
) {
    let entity = trigger.entity;
    if let Ok(&VoxelPosition(world_voxel)) = positions.get(entity) {
        index.remove(world_voxel, entity);
    }
    if let Ok(state) = states.get(entity)
        && state.shape_id.is_valid()
    {
        pool.release(state.shape_id, render_buffer.last_submitted_timeline);
    }
}

pub(crate) fn sync_subvoxel_render_instances_system(
    mut pool: ResMut<SubvoxelShapePool>,
    registry: Res<SubvoxelGeneratorRegistry>,
    mut render_buffer: ResMut<SubvoxelRenderBuffer>,
    mut query: Query<(
        &VoxelPosition,
        &VoxelBlockId,
        Option<&SubvoxelRecipe>,
        &mut SubvoxelInstanceState,
    )>,
) {
    let _zone = vox_tracy::zone_span("subvoxel_pool_sync");
    let next_timeline = render_buffer.last_submitted_timeline.saturating_add(1);
    render_buffer.instances.clear();

    for (&VoxelPosition(world_voxel), &VoxelBlockId(block_id), recipe_opt, mut state) in &mut query
    {
        if (state.dirty || !state.shape_id.is_valid())
            && let Some(recipe) = recipe_opt
        {
            let cache_key = recipe_cache_key(recipe);
            let new_shape = pool.acquire_cached(cache_key).or_else(|| {
                let grid = registry.generate(recipe)?;
                pool.insert_or_acquire(Some(cache_key), grid, next_timeline)
            });
            if let Some(shape_id) = new_shape {
                let previous = state.shape_id;
                state.shape_id = shape_id;
                state.dirty = false;
                if previous.is_valid() && previous != shape_id {
                    pool.release(previous, render_buffer.last_submitted_timeline);
                }
            }
        }

        if state.shape_id.is_valid()
            && let Some(header) = pool.get_header(state.shape_id)
            && header.occupied_count > 0
        {
            pool.touch_used(state.shape_id, next_timeline);
            render_buffer.instances.push(SubvoxelRenderInstance {
                world_voxel,
                block_id,
                shape_slot: state.shape_id.slot,
                packed_bounds_and_flags: header.packed_bounds_and_flags,
                rotation_and_meta: (state.rotation_yaw & 3) as u32,
                reserved: 0,
            });
        }
    }
}

fn voxel_chunk(world_voxel: [i32; 3]) -> ChunkCoordinate {
    chunk_coordinate_from_world([
        world_voxel[0] as f32,
        world_voxel[1] as f32,
        world_voxel[2] as f32,
    ])
}

fn recipe_cache_key(recipe: &SubvoxelRecipe) -> SubvoxelCacheKey {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for value in [
        recipe.stage as u32,
        recipe.flags as u32,
        recipe.params[0],
        recipe.params[1],
        recipe.params[2],
        recipe.params[3],
    ] {
        for byte in value.to_le_bytes() {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    SubvoxelCacheKey {
        generator_hash: recipe.generator_hash,
        seed_bucket: recipe.seed,
        params_hash: hash,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subvoxel_grid::{SUBVOXEL_ALPHA_OPAQUE, pack_rgb565_srgb};
    use bevy_ecs::prelude::{Schedule, World};

    fn test_generator(recipe: &SubvoxelRecipe, grid: &mut SubvoxelSlotGpu) {
        let color = pack_rgb565_srgb(80, 200, (recipe.seed & 0xFF) as u8);
        grid.set_voxel(8, 0, 8, color, SUBVOXEL_ALPHA_OPAQUE);
        grid.set_voxel(8, 1, 8, color, SUBVOXEL_ALPHA_OPAQUE);
    }

    #[test]
    fn test_recipe_dedup_and_despawn_release() {
        let mut world = World::new();
        world.insert_resource(SubvoxelShapePool::new(16));
        let mut registry = SubvoxelGeneratorRegistry::default();
        let gen_hash = registry.register("test:plant", test_generator);
        world.insert_resource(registry);
        world.insert_resource(SubvoxelWorldIndex::default());
        world.insert_resource(SubvoxelRenderBuffer::default());
        world.add_observer(on_add_subvoxel_instance_state);
        world.add_observer(on_remove_subvoxel_instance_state);

        let mut schedule = Schedule::default();
        schedule.add_systems(sync_subvoxel_render_instances_system);

        let recipe_a = SubvoxelRecipe {
            generator_hash: gen_hash,
            seed: 42,
            stage: 1,
            flags: 0,
            params: [0; 4],
        };
        let recipe_b = SubvoxelRecipe {
            generator_hash: gen_hash,
            seed: 99,
            stage: 1,
            flags: 0,
            params: [0; 4],
        };

        let e1 = world
            .spawn((
                VoxelPosition([1, 2, 3]),
                VoxelBlockId(10),
                recipe_a,
                SubvoxelInstanceState::default(),
            ))
            .id();
        let e2 = world
            .spawn((
                VoxelPosition([4, 2, 3]),
                VoxelBlockId(10),
                recipe_a,
                SubvoxelInstanceState::default(),
            ))
            .id();
        let _e3 = world
            .spawn((
                VoxelPosition([7, 2, 3]),
                VoxelBlockId(10),
                recipe_b,
                SubvoxelInstanceState::default(),
            ))
            .id();

        schedule.run(&mut world);
        let buffer = world.resource::<SubvoxelRenderBuffer>();
        assert_eq!(buffer.instances.len(), 3);
        let slot_1 = world.get::<SubvoxelInstanceState>(e1).unwrap().shape_id;
        let slot_2 = world.get::<SubvoxelInstanceState>(e2).unwrap().shape_id;
        assert_eq!(slot_1, slot_2);
        assert_eq!(world.resource::<SubvoxelShapePool>().active_shape_count(), 2);
        assert_eq!(world.resource::<SubvoxelWorldIndex>().len(), 3);

        world.despawn(e1);
        assert_eq!(world.resource::<SubvoxelWorldIndex>().len(), 2);
        assert!(world.resource::<SubvoxelShapePool>().get_grid(slot_2).is_some());
    }
}
