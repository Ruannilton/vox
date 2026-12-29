use std::sync::Arc;

use bevy_ecs::prelude::{Commands, Query, Res, ResMut, Resource, With, Without};
use glam::Vec3;
use vox_vpack::mob_spawn_rules::{MobSpawnLayer, MobSpawnRule, MobSpawnRules, MobSpawnSite};

use crate::biome_lookup::BiomeLookup;
use crate::ecs::{FluidHandle, PlayerTag, Transform};
use crate::growth_clock::hash_mix;
use crate::mob::{
    DormantEntityStore, MobHabitat, MobSpawnRequest, MobSpawnerState, MobSpeciesCatalog,
    MobSpeciesId, MobSpeciesSpec, MobVitals, is_swimmable, spawn_mob_with_commands,
};
use crate::mob_lifecycle::MobDying;
use crate::tick_schedule::SimulationClock;
use crate::voxel_fluid_worker::FluidBridge;
use crate::voxel_mirror::MirrorManager;
use crate::wasm_ecs_runtime::{MirrorHandle, WasmFrameContext};
use crate::world_clock::WorldClock;

pub(crate) const MOB_SPAWN_MIN_DISTANCE: f32 = 24.0;
pub(crate) const MOB_SPAWN_MAX_DISTANCE: f32 = 96.0;

const SPAWN_ATTEMPTS_PER_STEP: u64 = 6;
const SPAWN_GROUP_RADIUS: i32 = 5;
const OPEN_POSITION_ATTEMPTS: u64 = 12;
const OPEN_POSITION_VERTICAL_RANGE: i32 = 4;
const COLUMN_SCAN_ABOVE_TERRAIN: i32 = 4;
const COLUMN_SCAN_ABOVE_PLAYER: i32 = 12;
const CAVE_MIN_ROOF: i32 = 8;
const CAVE_MAX_DEPTH: i32 = 160;
const CAVE_FLOOR_SCAN: i32 = 24;
const WATER_COLUMN_SCAN: i32 = 64;
const WATER_DISTANCE_STEP: i32 = 2;
const WATER_DISTANCE_MAX: i32 = 32;
const WATER_VERTICAL_RANGE: i32 = 3;
const AI_PHASES: u64 = 6;

#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct MobSpawnCatalog(pub(crate) Arc<MobSpawnRules>);

#[derive(Clone, Copy, Debug)]
struct SpawnSite {
    feet_voxel: [i32; 3],
    soil_block_id: u16,
    layer: MobSpawnLayer,
}

struct SpawnWorldView<'a> {
    mirror: &'a MirrorManager,
    fluid: Option<&'a FluidBridge>,
    day_fraction: f32,
    player_position: Vec3,
}

#[derive(bevy_ecs::system::SystemParam)]
pub(crate) struct MobSpawningResources<'w> {
    clock: Res<'w, SimulationClock>,
    world_clock: Res<'w, WorldClock>,
    spawn_catalog: Res<'w, MobSpawnCatalog>,
    species_catalog: Res<'w, MobSpeciesCatalog>,
    biome_lookup: ResMut<'w, BiomeLookup>,
    spawner: Res<'w, MobSpawnerState>,
    dormant: Res<'w, DormantEntityStore>,
    frame_context: Option<Res<'w, WasmFrameContext>>,
    mirror_handle: Option<Res<'w, MirrorHandle>>,
    fluid_handle: Option<Res<'w, FluidHandle>>,
}

pub(crate) fn mob_spawning_system(
    mut commands: Commands,
    resources: MobSpawningResources<'_>,
    player_query: Query<&Transform, With<PlayerTag>>,
    mob_query: Query<(&MobSpeciesId, &Transform), Without<MobDying>>,
) {
    let MobSpawningResources {
        clock,
        world_clock,
        spawn_catalog,
        species_catalog,
        mut biome_lookup,
        spawner,
        dormant,
        frame_context,
        mirror_handle,
        fluid_handle,
    } = resources;
    if !spawner.enabled || spawn_catalog.0.is_empty() {
        return;
    }
    let _zone = vox_tracy::zone_span("mob_spawning");
    let (Some(mirror_handle), Some(player)) = (mirror_handle, player_query.iter().next()) else {
        return;
    };
    let mut active_mobs: Vec<(u16, Vec3)> = mob_query
        .iter()
        .map(|(species_id, transform)| (species_id.0, transform.position))
        .collect();
    if active_mobs.len() >= spawner.max_active {
        return;
    }
    let mirror = mirror_handle.0.read();
    let view = SpawnWorldView {
        mirror: &mirror,
        fluid: fluid_handle.as_deref().map(|handle| handle.0.as_ref()),
        day_fraction: world_clock.day_fraction(clock.tick),
        player_position: player.position,
    };
    let step_seed = hash_mix(
        frame_context.map_or(0, |context| context.world_seed),
        clock.tick,
    );
    for attempt in 0..SPAWN_ATTEMPTS_PER_STEP {
        let seed = hash_mix(step_seed, attempt + 1);
        let Some(site) = pick_spawn_site(&view, &mut biome_lookup, seed) else {
            continue;
        };
        let Some(rule) = choose_rule(
            &spawn_catalog.0,
            &species_catalog,
            &view,
            &mut biome_lookup,
            &site,
            hash_mix(seed, 1),
        ) else {
            continue;
        };
        let Some(spec) = species_catalog.get(rule.species_id) else {
            continue;
        };
        let center = voxel_center(site.feet_voxel);
        let population = active_mobs
            .iter()
            .filter(|(species_id, position)| {
                *species_id == rule.species_id && position.distance(center) <= rule.area_radius
            })
            .count()
            + dormant.count_species_near(rule.species_id, center, rule.area_radius);
        let room = rule
            .max_per_area
            .saturating_sub(population)
            .min(spawner.max_active.saturating_sub(active_mobs.len()));
        let group_span = u64::from(rule.group_max - rule.group_min + 1);
        let group_size = (rule.group_min + (hash_mix(seed, 2) % group_span) as u32) as usize;
        if room < group_size.min(rule.group_min as usize) {
            continue;
        }
        let mut spawned = 0;
        for member in 0..group_size.min(room) {
            let member_seed = hash_mix(seed, member as u64 + 3);
            let feet_voxel = if member == 0 {
                Some(site.feet_voxel)
            } else {
                find_open_position_near(
                    spec,
                    &mirror,
                    view.fluid,
                    site.feet_voxel,
                    SPAWN_GROUP_RADIUS,
                    member_seed,
                )
            };
            let Some(feet_voxel) = feet_voxel else {
                continue;
            };
            let position = standing_position(feet_voxel, spec);
            spawn_mob_with_commands(
                &mut commands,
                MobSpawnRequest {
                    species_id: rule.species_id,
                    position,
                    yaw_radians: (member_seed & 0xFFFF) as f32 / 65536.0 * std::f32::consts::TAU,
                    vitals: MobVitals {
                        hunger: 0.2 + (member_seed >> 16 & 0xFF) as f32 / 255.0 * 0.3,
                        ai_phase: (member_seed % AI_PHASES) as u16,
                        ..Default::default()
                    },
                    age_seconds: None,
                    mother: None,
                    cause: vox_mod_abi::MOB_SPAWN_CAUSE_NATURAL,
                },
            );
            active_mobs.push((rule.species_id, position));
            spawned += 1;
        }
        if spawned > 0 {
            return;
        }
    }
}

pub(crate) fn find_open_position_near(
    spec: &MobSpeciesSpec,
    mirror: &MirrorManager,
    fluid: Option<&FluidBridge>,
    feet_voxel: [i32; 3],
    radius: i32,
    seed: u64,
) -> Option<[i32; 3]> {
    let span = (radius * 2 + 1) as u64;
    (0..OPEN_POSITION_ATTEMPTS)
        .find_map(|attempt| {
            let hash = hash_mix(seed, attempt);
            let world_x = feet_voxel[0] - radius + (hash % span) as i32;
            let world_z = feet_voxel[2] - radius + ((hash >> 20) % span) as i32;
            find_open_height(spec, mirror, fluid, world_x, feet_voxel[1], world_z)
        })
        .or_else(|| {
            is_open_position(spec, mirror, fluid, feet_voxel).then_some(feet_voxel)
        })
}

pub(crate) fn standing_position(feet_voxel: [i32; 3], spec: &MobSpeciesSpec) -> Vec3 {
    Vec3::new(
        feet_voxel[0] as f32 + 0.5,
        feet_voxel[1] as f32 + spec.half_extents.y,
        feet_voxel[2] as f32 + 0.5,
    )
}

fn find_open_height(
    spec: &MobSpeciesSpec,
    mirror: &MirrorManager,
    fluid: Option<&FluidBridge>,
    world_x: i32,
    base_y: i32,
    world_z: i32,
) -> Option<[i32; 3]> {
    (0..=OPEN_POSITION_VERTICAL_RANGE)
        .flat_map(|offset| [base_y + offset, base_y - offset])
        .map(|world_y| [world_x, world_y, world_z])
        .find(|&candidate| is_open_position(spec, mirror, fluid, candidate))
}

fn is_open_position(
    spec: &MobSpeciesSpec,
    mirror: &MirrorManager,
    fluid: Option<&FluidBridge>,
    feet_voxel: [i32; 3],
) -> bool {
    let body_height = (spec.half_extents.y * 2.0).ceil().max(1.0) as i32;
    let is_body_free = (0..body_height).all(|offset| {
        mirror
            .voxel_get([feet_voxel[0], feet_voxel[1] + offset, feet_voxel[2]])
            .is_some_and(|sample| !sample.solid)
    });
    let is_in_water = || {
        fluid.is_some_and(|fluid| is_swimmable(&fluid.sample_at(feet_voxel)))
    };
    let has_floor = || {
        mirror
            .voxel_get([feet_voxel[0], feet_voxel[1] - 1, feet_voxel[2]])
            .is_some_and(|sample| sample.solid)
    };
    is_body_free
        && match spec.habitat {
            MobHabitat::Land => has_floor(),
            MobHabitat::Water => true,
            MobHabitat::Amphibious => has_floor() || is_in_water(),
        }
        && spec.can_spawn_at(feet_voxel, fluid)
}

fn pick_spawn_site(
    view: &SpawnWorldView<'_>,
    biome_lookup: &mut BiomeLookup,
    seed: u64,
) -> Option<SpawnSite> {
    let angle = (seed & 0xFFFF) as f32 / 65536.0 * std::f32::consts::TAU;
    let distance_factor = (seed >> 16 & 0xFFFF) as f32 / 65536.0;
    let distance = MOB_SPAWN_MIN_DISTANCE
        + (MOB_SPAWN_MAX_DISTANCE - MOB_SPAWN_MIN_DISTANCE) * distance_factor.sqrt();
    let world_x = (view.player_position.x + angle.cos() * distance).floor() as i32;
    let world_z = (view.player_position.z + angle.sin() * distance).floor() as i32;
    let terrain_height = biome_lookup
        .column_info(world_x, world_z)
        .map(|column| column.height as i32);
    let layer_roll = seed >> 32 & 3;
    if layer_roll == 0 {
        return pick_cave_site(view, world_x, world_z, terrain_height, hash_mix(seed, 9));
    }
    let scan_start = terrain_height.map_or(
        view.player_position.y.floor() as i32 + COLUMN_SCAN_ABOVE_PLAYER,
        |height| height + COLUMN_SCAN_ABOVE_TERRAIN,
    );
    let ground_y = view.mirror.column_ground(world_x, world_z, scan_start)?;
    let soil_block_id = view
        .mirror
        .voxel_get([world_x, ground_y, world_z])?
        .block_id;
    let above_ground = [world_x, ground_y + 1, world_z];
    if let Some(fluid) = view.fluid {
        if !fluid.is_water_known(above_ground) {
            return None;
        }
        let water_height = (0..WATER_COLUMN_SCAN)
            .take_while(|offset| {
                is_swimmable(&fluid.sample_at([world_x, ground_y + 1 + offset, world_z]))
            })
            .count() as i32;
        if water_height > 0 {
            let offset = (hash_mix(seed, 10) % water_height as u64) as i32;
            return Some(SpawnSite {
                feet_voxel: [world_x, ground_y + 1 + offset, world_z],
                soil_block_id,
                layer: MobSpawnLayer::Water,
            });
        }
    }
    Some(SpawnSite {
        feet_voxel: above_ground,
        soil_block_id,
        layer: MobSpawnLayer::Surface,
    })
}

fn pick_cave_site(
    view: &SpawnWorldView<'_>,
    world_x: i32,
    world_z: i32,
    terrain_height: Option<i32>,
    seed: u64,
) -> Option<SpawnSite> {
    let terrain_height = terrain_height?;
    let depth_range = (CAVE_MAX_DEPTH - CAVE_MIN_ROOF) as u64;
    let player_depth = terrain_height - view.player_position.y.floor() as i32;
    let depth = if player_depth > CAVE_MIN_ROOF {
        player_depth + (seed % 33) as i32 - 16
    } else {
        CAVE_MIN_ROOF + (seed % depth_range) as i32
    };
    let start_y = terrain_height - depth.max(CAVE_MIN_ROOF);
    let mut is_previous_open = false;
    for world_y in (start_y - CAVE_FLOOR_SCAN..=start_y).rev() {
        let sample = view.mirror.voxel_get([world_x, world_y, world_z])?;
        if sample.solid && is_previous_open {
            return Some(SpawnSite {
                feet_voxel: [world_x, world_y + 1, world_z],
                soil_block_id: sample.block_id,
                layer: MobSpawnLayer::Cave,
            });
        }
        is_previous_open = !sample.solid;
    }
    None
}

fn choose_rule<'a>(
    spawn_rules: &'a MobSpawnRules,
    species_catalog: &MobSpeciesCatalog,
    view: &SpawnWorldView<'_>,
    biome_lookup: &mut BiomeLookup,
    site: &SpawnSite,
    seed: u64,
) -> Option<&'a MobSpawnRule> {
    let biome_index = spawn_biome(biome_lookup, site)?;
    let candidates: Vec<&MobSpawnRule> = spawn_rules
        .rules_for_biome(biome_index)
        .iter()
        .filter_map(|&rule_index| Some((rule_index, spawn_rules.rules.get(rule_index)?)))
        .filter(|&(rule_index, rule)| {
            rule.layer == site.layer
                && species_catalog.get(rule.species_id).is_some_and(|spec| {
                    is_open_position(spec, view.mirror, view.fluid, site.feet_voxel)
                })
                && spawn_rules.matches_conditions(
                    rule_index,
                    &MobSpawnSite {
                        layer: site.layer,
                        biome_index,
                        soil_block_id: site.soil_block_id,
                        altitude: site.feet_voxel[1],
                        water_distance: rule_water_distance(rule, view, site),
                        day_fraction: Some(view.day_fraction),
                    },
                )
        })
        .map(|(_, rule)| rule)
        .collect();
    choose_by_weight(&candidates, seed)
}

fn choose_by_weight<'a>(candidates: &[&'a MobSpawnRule], seed: u64) -> Option<&'a MobSpawnRule> {
    let total_weight: f32 = candidates.iter().map(|rule| rule.weight).sum();
    let mut roll = (seed & 0xFF_FFFF) as f32 / 16_777_216.0 * total_weight;
    candidates
        .iter()
        .find(|rule| {
            roll -= rule.weight;
            roll < 0.0
        })
        .or(candidates.last())
        .copied()
}

fn spawn_biome(biome_lookup: &mut BiomeLookup, site: &SpawnSite) -> Option<u32> {
    let [world_x, world_y, world_z] = site.feet_voxel;
    let cave_biome = (site.layer == MobSpawnLayer::Cave)
        .then(|| biome_lookup.cave_biome_at(world_x, world_y, world_z))
        .flatten();
    cave_biome.or_else(|| biome_lookup.biome_at(world_x, world_z))
}

fn rule_water_distance(
    rule: &MobSpawnRule,
    view: &SpawnWorldView<'_>,
    site: &SpawnSite,
) -> Option<f32> {
    if !rule.requires_water_distance() {
        return None;
    }
    let search_radius = rule
        .water_distance_max
        .or(rule.water_distance_min)
        .unwrap_or(0.0)
        .ceil() as i32;
    Some(
        nearest_water_distance(view.fluid?, site.feet_voxel, search_radius)
            .map_or(f32::INFINITY, |distance| distance as f32),
    )
}

fn nearest_water_distance(
    fluid: &FluidBridge,
    feet_voxel: [i32; 3],
    maximum: i32,
) -> Option<i32> {
    let search_radius = maximum.clamp(0, WATER_DISTANCE_MAX);
    let mut nearest: Option<i32> = None;
    for offset_x in (-search_radius..=search_radius).step_by(WATER_DISTANCE_STEP as usize) {
        for offset_z in (-search_radius..=search_radius).step_by(WATER_DISTANCE_STEP as usize) {
            let distance = offset_x.abs().max(offset_z.abs());
            if nearest.is_some_and(|nearest| distance >= nearest) {
                continue;
            }
            let has_water = (-WATER_VERTICAL_RANGE..=WATER_VERTICAL_RANGE).any(|offset_y| {
                fluid
                    .sample_at([
                        feet_voxel[0] + offset_x,
                        feet_voxel[1] + offset_y,
                        feet_voxel[2] + offset_z,
                    ])
                    .mass
                    > 0
            });
            if has_water {
                nearest = Some(distance);
            }
        }
    }
    nearest
}

fn voxel_center(voxel: [i32; 3]) -> Vec3 {
    Vec3::new(
        voxel[0] as f32 + 0.5,
        voxel[1] as f32 + 0.5,
        voxel[2] as f32 + 0.5,
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use bevy_ecs::prelude::{Schedule, World};
    use parking_lot::RwLock;

    use super::*;
    use crate::voxel_assets::VoxelAssets;
    use crate::voxel_mirror::MirrorPageState;

    const CHUNK_SPAN: i32 = 4;

    fn rule(species_id: u16, weight: f32) -> MobSpawnRule {
        MobSpawnRule {
            species_id,
            species_name: String::new(),
            layer: MobSpawnLayer::Surface,
            biomes: Vec::new(),
            soil_blocks: Vec::new(),
            altitude_min: None,
            altitude_max: None,
            water_distance_min: None,
            water_distance_max: None,
            time_of_day: None,
            group_min: 1,
            group_max: 1,
            weight,
            max_per_area: 8,
            area_radius: 64.0,
        }
    }

    #[test]
    fn mob_spawning_chooses_species_in_proportion_to_the_weight() {
        let common = rule(1, 9.0);
        let rare = rule(2, 1.0);
        let samples = 20_000;
        let rare_count = (0..samples)
            .filter(|&index| {
                choose_by_weight(&[&common, &rare], hash_mix(7, index))
                    .is_some_and(|chosen| chosen.species_id == 2)
            })
            .count();
        let share = rare_count as f32 / samples as f32;
        assert!((share - 0.1).abs() < 0.015, "share={share}");
        assert!(choose_by_weight(&[], 3).is_none());
    }

    #[test]
    fn mob_spawning_of_the_core_stays_on_the_ground_and_under_the_limits() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/game.vpack");
        if !path.exists() {
            return;
        }
        let assets = VoxelAssets::load(&path).expect("game.vpack");
        let mut lookup = BiomeLookup::from_assets(&assets, None);
        let grass_rules: Vec<&MobSpawnRule> = assets
            .mob_spawn_rules
            .rules
            .iter()
            .filter(|rule| {
                rule.layer == MobSpawnLayer::Surface
                    && !rule.soil_blocks.is_empty()
                    && !rule.biomes.is_empty()
                    && rule.time_of_day.is_none()
                    && rule.water_distance_min.is_none()
                    && rule.water_distance_max.is_none()
            })
            .collect();
        let (center, soil_block) = (0..400)
            .map(|step| [step * 64, step * 37])
            .find_map(|[x, z]| {
                let column = lookup.column_info(x, z)?;
                let rule = grass_rules
                    .iter()
                    .find(|rule| rule.biomes.contains(&column.biome_index))?;
                (column.height > 90).then_some(([x, z], rule.soil_blocks[0]))
            })
            .expect("bioma com regra");
        let ground = lookup.column_info(center[0], center[1]).unwrap().height as i32;
        let base = [
            center[0].div_euclid(32),
            ground.div_euclid(32),
            center[1].div_euclid(32),
        ];
        let mut mirror = MirrorManager::new(512, 1);
        for offset_x in -CHUNK_SPAN..=CHUNK_SPAN {
            for offset_z in -CHUNK_SPAN..=CHUNK_SPAN {
                for offset_y in -2..=1 {
                    let coordinate = [base[0] + offset_x, base[1] + offset_y, base[2] + offset_z];
                    let page_index = mirror.acquire_page(coordinate).expect("pagina");
                    let page = &mut mirror.pool[page_index];
                    page.state = MirrorPageState::Materialized;
                    for y in 0..32 {
                        if coordinate[1] * 32 + y > ground {
                            continue;
                        }
                        for column in 0..1024usize {
                            page.solid[column] |= 1u32 << y;
                            page.ids[y as usize | (column << 5)] = soil_block;
                        }
                    }
                }
            }
        }

        let mut world = World::new();
        world.insert_resource(MobSpeciesCatalog::from_assets(&assets));
        world.insert_resource(MobSpawnCatalog(Arc::clone(&assets.mob_spawn_rules)));
        world.insert_resource(lookup);
        world.insert_resource(SimulationClock::default());
        world.insert_resource(WorldClock::from_settings(20, Some(0.5), None, false));
        world.insert_resource(DormantEntityStore::default());
        world.insert_resource(MobSpawnerState {
            enabled: true,
            max_active: 24,
            next_phase: 0,
            seeded_once: false,
        });
        world.insert_resource(MirrorHandle(Arc::new(RwLock::new(mirror))));
        let player_position = Vec3::new(center[0] as f32, ground as f32 + 1.9, center[1] as f32);
        world.spawn((
            PlayerTag,
            Transform {
                position: player_position,
                ..Default::default()
            },
        ));
        let mut schedule = Schedule::default();
        schedule.add_systems(mob_spawning_system);
        for _ in 0..600 {
            world.resource_mut::<SimulationClock>().tick += 60;
            schedule.run(&mut world);
        }
        let mobs: Vec<(u16, Vec3)> = world
            .query::<(&MobSpeciesId, &Transform)>()
            .iter(&world)
            .map(|(species, transform)| (species.0, transform.position))
            .collect();
        assert!(!mobs.is_empty());
        assert!(mobs.len() <= 24);
        for (species_id, position) in &mobs {
            assert!(position.y > ground as f32 + 1.0);
            assert!(assets.mob_spawn_rules.rules.iter().any(|rule| {
                rule.species_id == *species_id && rule.layer == MobSpawnLayer::Surface
            }));
        }
    }
}
