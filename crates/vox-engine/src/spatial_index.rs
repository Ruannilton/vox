use std::collections::HashMap;

use bevy_ecs::prelude::{Entity, Query, Res, ResMut, Resource, Without};
use glam::Vec3;
use vox_mod_abi::{
    SPATIAL_FILTER_ANY, SPATIAL_FILTER_MOB_SPECIES, SPATIAL_FILTER_MOB_TAG, SPATIAL_FILTER_PLAYER,
    SpatialEntityHit,
};

use crate::ecs::{PlayerTag, Transform};
use crate::mob::MobSpeciesId;
use crate::mob_lifecycle::MobDying;
use crate::voxel_engine::{chunk_coordinate_from_world, floor_div_i32};
use crate::voxel_types::ChunkCoordinate;

pub const SPATIAL_CELL_SIZE: i32 = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialEntityEntry {
    pub entity: Entity,
    pub position: Vec3,
    pub species_id: Option<u16>,
    pub is_player: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpatialEntityFilter {
    pub kind: u32,
    pub value: u64,
}

impl Default for SpatialEntityFilter {
    fn default() -> Self {
        Self {
            kind: SPATIAL_FILTER_ANY,
            value: 0,
        }
    }
}

#[derive(Resource, Default, Debug)]
pub struct SpatialEntityGrid {
    by_chunk: HashMap<ChunkCoordinate, Vec<SpatialEntityEntry>>,
    by_cell: HashMap<[i32; 3], Vec<SpatialEntityEntry>>,
    mob_tag_members: HashMap<u64, Vec<u16>>,
    total_entities: usize,
}

impl SpatialEntityGrid {
    pub fn clear(&mut self) {
        self.by_chunk.clear();
        self.by_cell.clear();
        self.total_entities = 0;
    }

    pub fn set_mob_tag_members(&mut self, tag_members: HashMap<u64, Vec<u16>>) {
        self.mob_tag_members = tag_members;
    }

    pub fn insert(&mut self, entry: SpatialEntityEntry) {
        let chunk = chunk_coordinate_from_world(entry.position.to_array());
        let cell = spatial_cell_from_world(entry.position);
        self.by_chunk.entry(chunk).or_default().push(entry);
        self.by_cell.entry(cell).or_default().push(entry);
        self.total_entities += 1;
    }

    pub fn entities_in_chunk(&self, chunk: ChunkCoordinate) -> &[SpatialEntityEntry] {
        self.by_chunk
            .get(&chunk)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn populated_chunks(&self) -> impl Iterator<Item = &ChunkCoordinate> {
        self.by_chunk.keys()
    }

    pub fn entity_count(&self) -> usize {
        self.total_entities
    }

    pub fn query_sphere(
        &self,
        center: Vec3,
        radius: f32,
        filter: SpatialEntityFilter,
        max_results: usize,
    ) -> Vec<SpatialEntityHit> {
        if radius < 0.0 || max_results == 0 || self.total_entities == 0 {
            return Vec::new();
        }
        let radius_sq = radius * radius;
        let min_cell = spatial_cell_from_world(center - Vec3::splat(radius));
        let max_cell = spatial_cell_from_world(center + Vec3::splat(radius));
        let mut hits = Vec::new();

        for cell_x in min_cell[0]..=max_cell[0] {
            for cell_y in min_cell[1]..=max_cell[1] {
                for cell_z in min_cell[2]..=max_cell[2] {
                    let Some(entries) = self.by_cell.get(&[cell_x, cell_y, cell_z]) else {
                        continue;
                    };
                    for entry in entries {
                        if !self.matches_filter(entry, filter) {
                            continue;
                        }
                        let distance_sq = entry.position.distance_squared(center);
                        if distance_sq <= radius_sq {
                            hits.push(SpatialEntityHit {
                                entity_bits: entry.entity.to_bits(),
                                position: entry.position.to_array(),
                                distance_sq,
                            });
                        }
                    }
                }
            }
        }

        hits.sort_by(|left, right| {
            left.distance_sq
                .total_cmp(&right.distance_sq)
                .then_with(|| left.entity_bits.cmp(&right.entity_bits))
        });
        hits.truncate(max_results);
        hits
    }

    pub fn find_nearest(
        &self,
        center: Vec3,
        radius: f32,
        filter: SpatialEntityFilter,
    ) -> Option<SpatialEntityHit> {
        self.query_sphere(center, radius, filter, 1).into_iter().next()
    }

    fn matches_filter(&self, entry: &SpatialEntityEntry, filter: SpatialEntityFilter) -> bool {
        match filter.kind {
            SPATIAL_FILTER_ANY => true,
            SPATIAL_FILTER_PLAYER => entry.is_player,
            SPATIAL_FILTER_MOB_SPECIES => {
                entry.species_id.is_some_and(|species| u64::from(species) == filter.value)
            }
            SPATIAL_FILTER_MOB_TAG => {
                let Some(species_id) = entry.species_id else {
                    return false;
                };
                self.mob_tag_members
                    .get(&filter.value)
                    .is_some_and(|species_list| species_list.contains(&species_id))
            }
            _ => false,
        }
    }
}

pub(crate) fn update_spatial_entity_grid_system(
    mut grid: ResMut<SpatialEntityGrid>,
    mob_tags: Option<Res<crate::wasm_ecs_runtime::MobTagLookup>>,
    entities: Query<
        (
            Entity,
            &Transform,
            Option<&MobSpeciesId>,
            Option<&PlayerTag>,
        ),
        Without<MobDying>,
    >,
) {
    let _zone = vox_tracy::zone_span("spatial_index_update");
    grid.clear();
    if let Some(lookup) = mob_tags
        && grid.mob_tag_members.is_empty()
        && !lookup.0.is_empty()
    {
        let converted = lookup
            .0
            .iter()
            .map(|(&hash, list)| {
                let species = list.iter().map(|&id| id as u16).collect();
                (hash, species)
            })
            .collect();
        grid.set_mob_tag_members(converted);
    }
    for (entity, transform, species_id, player_tag) in &entities {
        grid.insert(SpatialEntityEntry {
            entity,
            position: transform.position,
            species_id: species_id.map(|value| value.0),
            is_player: player_tag.is_some(),
        });
    }
}

fn spatial_cell_from_world(position: Vec3) -> [i32; 3] {
    [
        floor_div_i32(position.x.floor() as i32, SPATIAL_CELL_SIZE),
        floor_div_i32(position.y.floor() as i32, SPATIAL_CELL_SIZE),
        floor_div_i32(position.z.floor() as i32, SPATIAL_CELL_SIZE),
    ]
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::World;

    use super::*;

    #[test]
    fn spatial_grid_queries_filters_and_sorts_deterministically() {
        let mut world = World::new();
        let player = world.spawn_empty().id();
        let wolf = world.spawn_empty().id();
        let sheep = world.spawn_empty().id();

        let mut grid = SpatialEntityGrid::default();
        let predator_hash = vox_mod_abi::fnv1a_64_hash(b"predator");
        let mut tags = HashMap::new();
        tags.insert(predator_hash, vec![2u16]);
        grid.set_mob_tag_members(tags);

        grid.insert(SpatialEntityEntry {
            entity: player,
            position: Vec3::new(1.0, 2.0, 1.0),
            species_id: None,
            is_player: true,
        });
        grid.insert(SpatialEntityEntry {
            entity: wolf,
            position: Vec3::new(4.0, 2.0, 1.0),
            species_id: Some(2),
            is_player: false,
        });
        grid.insert(SpatialEntityEntry {
            entity: sheep,
            position: Vec3::new(2.0, 2.0, 1.0),
            species_id: Some(1),
            is_player: false,
        });

        assert_eq!(grid.entity_count(), 3);
        assert_eq!(grid.entities_in_chunk([0, 0, 0]).len(), 3);

        let all = grid.query_sphere(Vec3::new(0.0, 2.0, 1.0), 10.0, SpatialEntityFilter::default(), 10);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].entity_bits, player.to_bits());
        assert_eq!(all[1].entity_bits, sheep.to_bits());
        assert_eq!(all[2].entity_bits, wolf.to_bits());

        let nearest_player = grid.find_nearest(
            Vec3::new(10.0, 2.0, 1.0),
            20.0,
            SpatialEntityFilter {
                kind: SPATIAL_FILTER_PLAYER,
                value: 0,
            },
        );
        assert_eq!(nearest_player.unwrap().entity_bits, player.to_bits());

        let predators = grid.query_sphere(
            Vec3::new(0.0, 2.0, 1.0),
            10.0,
            SpatialEntityFilter {
                kind: SPATIAL_FILTER_MOB_TAG,
                value: predator_hash,
            },
            10,
        );
        assert_eq!(predators.len(), 1);
        assert_eq!(predators[0].entity_bits, wolf.to_bits());

        let species_one = grid.query_sphere(
            Vec3::new(0.0, 2.0, 1.0),
            10.0,
            SpatialEntityFilter {
                kind: SPATIAL_FILTER_MOB_SPECIES,
                value: 1,
            },
            10,
        );
        assert_eq!(species_one.len(), 1);
        assert_eq!(species_one[0].entity_bits, sheep.to_bits());
    }
}
