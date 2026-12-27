use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glam::Vec3;
use tracing::warn;
use vox_save::{
    NamePalette, NamePalettes, RegionData, SavedComponent, SavedMob, SavedStructure,
    SavedStructureSpawn, SavedVoxelEntity, SavedVoxelLight, region_of_chunk,
};

use crate::mob::{DormantMobRecord, MobVitals};
use crate::stateful_voxel::{
    DormantDynamicComponent, DormantStructureRecord, DormantVoxelRecord, DynamicVoxelLight,
};
use crate::voxel_edit::voxel_chunk_and_index;
use crate::voxel_multiblock::SpawnedStructure;
use crate::voxel_types::ChunkCoordinate;
use crate::world_edits::ChunkEdits;
use crate::world_save::VoxelCapture;
use crate::world_save::content::{ContentNames, PaletteBinding};
use crate::world_save::ecs_state::EcsRecords;

pub(super) const MAXIMUM_WORLD_COORDINATE: f32 = 1_000_000.0;

#[derive(Debug, Default)]
pub(super) struct RestoredLiving {
    pub(super) voxel_entities: Vec<DormantVoxelRecord>,
    pub(super) structures: BTreeMap<(u32, [i32; 3]), DormantStructureRecord>,
    pub(super) spawned_structures: Vec<SpawnedStructure>,
    pub(super) mobs: Vec<DormantMobRecord>,
}

struct PaletteWriter<'a> {
    palette: &'a mut NamePalette,
    names: &'a [String],
}

impl PaletteWriter<'_> {
    fn index_of(&mut self, id: u32) -> Option<u32> {
        let name = self
            .names
            .get(id as usize)
            .filter(|name| !name.is_empty())?;
        Some(self.palette.index_of_or_insert(name))
    }
}

pub(super) fn take_living_records(
    regions: &mut BTreeMap<[i32; 3], RegionData>,
    bindings: &PaletteBinding,
    edits: &HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
) -> RestoredLiving {
    let mut living = RestoredLiving::default();
    for region in regions.values_mut() {
        for records in region.voxel_entities.values_mut() {
            records.retain(|record| {
                let Some(block_id) = resolve(&bindings.blocks, record.block) else {
                    return true;
                };
                let (chunk, voxel_index) = voxel_chunk_and_index(record.world_voxel);
                let replaced = edits
                    .get(&chunk)
                    .and_then(|chunk_edits| chunk_edits.block(voxel_index as u16))
                    .is_some_and(|current| u32::from(current) != block_id);
                if !replaced {
                    living.voxel_entities.push(DormantVoxelRecord {
                        world_voxel: record.world_voxel,
                        block_id,
                        last_simulated_tick: record.last_simulated_tick,
                        dynamic_light: record.light.map(restore_light),
                        dynamic_components: restore_components(&record.components),
                    });
                }
                false
            });
        }
        region
            .voxel_entities
            .retain(|_, records| !records.is_empty());
        for records in region.structures.values_mut() {
            records.retain(|record| {
                let Some(structure_id) = resolve(&bindings.structures, record.structure) else {
                    return true;
                };
                if let Some(spawn) = record.spawned {
                    living.spawned_structures.push(SpawnedStructure {
                        definition_index: structure_id,
                        anchor: record.anchor,
                        rotation_yaw: spawn.rotation_yaw,
                        instance_seed: spawn.instance_seed,
                    });
                }
                let has_state = record.last_simulated_tick != 0 || !record.components.is_empty();
                if record.spawned.is_none() || has_state {
                    living.structures.insert(
                        (structure_id, record.anchor),
                        DormantStructureRecord {
                            last_simulated_tick: record.last_simulated_tick,
                            dynamic_components: restore_components(&record.components),
                        },
                    );
                }
                false
            });
        }
        region.structures.retain(|_, records| !records.is_empty());
        for records in region.mobs.values_mut() {
            records.retain(|record| {
                let restored = DormantMobRecord {
                    species_id: 0,
                    position: Vec3::from_array(record.position),
                    yaw_radians: record.yaw_radians,
                    vitals: MobVitals {
                        health: record.health,
                        hunger: record.hunger,
                        fear: record.fear,
                        energy: record.energy,
                        ai_phase: record.ai_phase,
                        reserved: 0,
                    },
                    dynamic_components: restore_components(&record.components),
                };
                if !is_valid_mob(&restored) {
                    warn!("Mob com valores invalidos descartado do mundo salvo");
                    return false;
                }
                let Some(species_id) = resolve(&bindings.mobs, record.species)
                    .and_then(|species_id| u16::try_from(species_id).ok())
                else {
                    return true;
                };
                living.mobs.push(DormantMobRecord {
                    species_id,
                    ..restored
                });
                false
            });
        }
        region.mobs.retain(|_, records| !records.is_empty());
    }
    living
}

pub(super) fn encode_living_records(
    regions: &mut BTreeMap<[i32; 3], RegionData>,
    palettes: &mut NamePalettes,
    names: &ContentNames,
    ecs: &EcsRecords,
    voxel: &VoxelCapture,
) {
    encode_voxel_entities(
        regions,
        PaletteWriter {
            palette: &mut palettes.blocks,
            names: &names.blocks,
        },
        &ecs.voxel_entities,
        &voxel.chunks,
    );
    encode_structures(
        regions,
        PaletteWriter {
            palette: &mut palettes.structures,
            names: &names.structures,
        },
        ecs,
        &voxel.spawned_structures,
    );
    encode_mobs(
        regions,
        PaletteWriter {
            palette: &mut palettes.mobs,
            names: &names.mobs,
        },
        &ecs.mobs,
    );
}

fn encode_voxel_entities(
    regions: &mut BTreeMap<[i32; 3], RegionData>,
    mut palette: PaletteWriter<'_>,
    records: &[DormantVoxelRecord],
    edits: &HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
) {
    let captured: HashSet<[i32; 3]> = records.iter().map(|record| record.world_voxel).collect();
    for region in regions.values_mut() {
        for preserved in region.voxel_entities.values_mut() {
            preserved.retain(|record| {
                let (chunk, voxel_index) = voxel_chunk_and_index(record.world_voxel);
                let untouched = edits.get(&chunk).is_none_or(|chunk_edits| {
                    chunk_edits.block(voxel_index as u16).is_none()
                        || chunk_edits.orphan(voxel_index as u16) == Some(record.block)
                });
                untouched && !captured.contains(&record.world_voxel)
            });
        }
        region
            .voxel_entities
            .retain(|_, records| !records.is_empty());
    }
    for record in records {
        let (chunk, voxel_index) = voxel_chunk_and_index(record.world_voxel);
        let replaced = edits
            .get(&chunk)
            .and_then(|chunk_edits| chunk_edits.block(voxel_index as u16))
            .is_some_and(|current| u32::from(current) != record.block_id);
        if replaced {
            continue;
        }
        let Some(block) = palette.index_of(record.block_id) else {
            continue;
        };
        regions
            .entry(region_of_chunk(chunk))
            .or_default()
            .voxel_entities
            .entry(chunk)
            .or_default()
            .push(SavedVoxelEntity {
                world_voxel: record.world_voxel,
                block,
                last_simulated_tick: record.last_simulated_tick,
                light: record.dynamic_light.map(save_light),
                components: save_components(&record.dynamic_components),
            });
    }
}

fn encode_structures(
    regions: &mut BTreeMap<[i32; 3], RegionData>,
    mut palette: PaletteWriter<'_>,
    ecs: &EcsRecords,
    spawned: &[SpawnedStructure],
) {
    let mut structures: BTreeMap<
        (u32, [i32; 3]),
        (Option<&DormantStructureRecord>, Option<SavedStructureSpawn>),
    > = ecs
        .structures
        .iter()
        .map(|(&key, record)| (key, (Some(record), None)))
        .collect();
    for structure in spawned {
        structures
            .entry((structure.definition_index, structure.anchor))
            .or_default()
            .1 = Some(SavedStructureSpawn {
            rotation_yaw: structure.rotation_yaw,
            instance_seed: structure.instance_seed,
        });
    }
    for ((structure_id, anchor), (record, spawn)) in structures {
        let Some(structure) = palette.index_of(structure_id) else {
            continue;
        };
        let (chunk, _) = voxel_chunk_and_index(anchor);
        regions
            .entry(region_of_chunk(chunk))
            .or_default()
            .structures
            .entry(chunk)
            .or_default()
            .push(SavedStructure {
                structure,
                anchor,
                last_simulated_tick: record.map_or(0, |record| record.last_simulated_tick),
                spawned: spawn,
                components: record.map_or_else(Vec::new, |record| {
                    save_components(&record.dynamic_components)
                }),
            });
    }
}

fn encode_mobs(
    regions: &mut BTreeMap<[i32; 3], RegionData>,
    mut palette: PaletteWriter<'_>,
    records: &[DormantMobRecord],
) {
    for record in records.iter().filter(|record| is_valid_mob(record)) {
        let Some(species) = palette.index_of(u32::from(record.species_id)) else {
            continue;
        };
        let (chunk, _) = voxel_chunk_and_index(record.position.floor().as_ivec3().to_array());
        regions
            .entry(region_of_chunk(chunk))
            .or_default()
            .mobs
            .entry(chunk)
            .or_default()
            .push(SavedMob {
                species,
                position: record.position.to_array(),
                yaw_radians: record.yaw_radians,
                health: record.vitals.health,
                hunger: record.vitals.hunger,
                fear: record.vitals.fear,
                energy: record.vitals.energy,
                ai_phase: record.vitals.ai_phase,
                components: save_components(&record.dynamic_components),
            });
    }
}

fn resolve(binding: &[Option<u32>], index: u32) -> Option<u32> {
    binding.get(index as usize).copied().flatten()
}

fn is_valid_mob(record: &DormantMobRecord) -> bool {
    record
        .position
        .to_array()
        .iter()
        .all(|axis| axis.is_finite() && axis.abs() <= MAXIMUM_WORLD_COORDINATE)
        && [
            record.yaw_radians,
            record.vitals.health,
            record.vitals.hunger,
            record.vitals.fear,
            record.vitals.energy,
        ]
        .iter()
        .all(|value| value.is_finite())
}

fn restore_light(light: SavedVoxelLight) -> DynamicVoxelLight {
    DynamicVoxelLight {
        intensity_scale: light.intensity_scale,
        range_scale: light.range_scale,
        flicker_boost: light.flicker_boost,
        active: light.active,
    }
}

fn save_light(light: DynamicVoxelLight) -> SavedVoxelLight {
    SavedVoxelLight {
        intensity_scale: light.intensity_scale,
        range_scale: light.range_scale,
        flicker_boost: light.flicker_boost,
        active: light.active,
    }
}

fn restore_components(components: &[SavedComponent]) -> Vec<DormantDynamicComponent> {
    components
        .iter()
        .map(|component| DormantDynamicComponent {
            component_name: component.name.clone(),
            bytes: component.bytes.clone(),
        })
        .collect()
}

fn save_components(components: &[DormantDynamicComponent]) -> Vec<SavedComponent> {
    components
        .iter()
        .map(|component| SavedComponent {
            name: component.component_name.clone(),
            bytes: component.bytes.clone(),
        })
        .collect()
}
