use bevy_ecs::prelude::{Commands, Query, Res, ResMut, Resource, With, Without};
use glam::Vec3;
use serde_json::Value;

use crate::biome_lookup::BiomeLookup;
use crate::ecs::{FluidHandle, PlayerTag, Transform};
use crate::growth_clock::hash_mix;
use crate::mob::{
    DormantEntityStore, MobHabitat, MobSpawnRequest, MobSpawnerState, MobSpeciesCatalog,
    MobSpeciesId, MobSpeciesSpec, MobVitals, is_swimmable, spawn_mob_with_commands,
};
use crate::mob_lifecycle::MobDying;
use crate::tick_schedule::SimulationClock;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_fluid_worker::FluidBridge;
use crate::voxel_mirror::MirrorManager;
use crate::wasm_ecs_runtime::{MirrorHandle, WasmFrameContext};
use crate::world_clock::{WorldClock, is_inside_day_range};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MobSpawnLayer {
    Surface,
    Cave,
    Water,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MobSpawnRule {
    pub(crate) species_id: u16,
    pub(crate) layer: MobSpawnLayer,
    pub(crate) biomes: Option<Vec<u16>>,
    pub(crate) soil_block_ids: Option<Vec<u16>>,
    pub(crate) altitude: [i32; 2],
    pub(crate) water_distance: Option<[i32; 2]>,
    pub(crate) time_of_day: Option<[f32; 2]>,
    pub(crate) group_min: u32,
    pub(crate) group_max: u32,
    pub(crate) weight: u32,
    pub(crate) max_per_area: usize,
    pub(crate) area_radius: f32,
}

#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct MobSpawnCatalog {
    rules: Vec<MobSpawnRule>,
}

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

impl MobSpawnCatalog {
    pub(crate) fn from_assets(
        assets: &VoxelAssets,
        catalog: &MobSpeciesCatalog,
        biome_lookup: &BiomeLookup,
    ) -> Self {
        let mut rules = Vec::new();
        for (species_index, species) in assets.mob_species.iter().enumerate() {
            let Ok(root) = serde_json::from_str::<Value>(&species.json_source) else {
                continue;
            };
            let Some(spec) = catalog.get(species_index as u16) else {
                continue;
            };
            let entries = root
                .get("spawn")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default();
            for entry in entries {
                match parse_spawn_rule(entry, spec, assets, biome_lookup) {
                    Ok(rule) => rules.push(rule),
                    Err(message) => {
                        tracing::warn!("mob '{}': regra 'spawn' ignorada: {message}", spec.name);
                    }
                }
            }
        }
        Self { rules }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn mob_spawning_system(
    mut commands: Commands,
    clock: Res<SimulationClock>,
    world_clock: Res<WorldClock>,
    spawn_catalog: Res<MobSpawnCatalog>,
    species_catalog: Res<MobSpeciesCatalog>,
    mut biome_lookup: ResMut<BiomeLookup>,
    spawner: Res<MobSpawnerState>,
    dormant: Res<DormantEntityStore>,
    frame_context: Option<Res<WasmFrameContext>>,
    mirror_handle: Option<Res<MirrorHandle>>,
    fluid_handle: Option<Res<FluidHandle>>,
    player_query: Query<&Transform, With<PlayerTag>>,
    mob_query: Query<(&MobSpeciesId, &Transform), Without<MobDying>>,
) {
    if !spawner.enabled || spawn_catalog.is_empty() {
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
        day_fraction: world_clock.day_fraction(),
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
            &spawn_catalog.rules,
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
        .column_at(world_x, world_z)
        .map(|column| column.terrain_height);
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
    rules: &'a [MobSpawnRule],
    species_catalog: &MobSpeciesCatalog,
    view: &SpawnWorldView<'_>,
    biome_lookup: &mut BiomeLookup,
    site: &SpawnSite,
    seed: u64,
) -> Option<&'a MobSpawnRule> {
    let candidates: Vec<&MobSpawnRule> = rules
        .iter()
        .filter(|rule| {
            rule_accepts_site(rule, view, biome_lookup, site)
                && species_catalog.get(rule.species_id).is_some_and(|spec| {
                    is_open_position(spec, view.mirror, view.fluid, site.feet_voxel)
                })
        })
        .collect();
    let total_weight: u64 = candidates.iter().map(|rule| u64::from(rule.weight)).sum();
    if total_weight == 0 {
        return None;
    }
    let mut roll = seed % total_weight;
    candidates.into_iter().find(|rule| {
        let weight = u64::from(rule.weight);
        let is_chosen = roll < weight;
        roll = roll.saturating_sub(weight);
        is_chosen
    })
}

fn rule_accepts_site(
    rule: &MobSpawnRule,
    view: &SpawnWorldView<'_>,
    biome_lookup: &mut BiomeLookup,
    site: &SpawnSite,
) -> bool {
    let [world_x, world_y, world_z] = site.feet_voxel;
    if rule.layer != site.layer
        || world_y < rule.altitude[0]
        || world_y > rule.altitude[1]
        || rule
            .time_of_day
            .is_some_and(|[from, to]| !is_inside_day_range(view.day_fraction, from, to))
        || rule
            .soil_block_ids
            .as_ref()
            .is_some_and(|soil| !soil.contains(&site.soil_block_id))
    {
        return false;
    }
    if let Some(biomes) = &rule.biomes {
        let biome = match rule.layer {
            MobSpawnLayer::Cave => biome_lookup.cave_biome_at(world_x, world_y, world_z),
            MobSpawnLayer::Surface | MobSpawnLayer::Water => {
                biome_lookup.biome_at(world_x, world_z)
            }
        };
        if !biome.is_some_and(|biome| biomes.contains(&biome)) {
            return false;
        }
    }
    rule.water_distance.is_none_or(|[minimum, maximum]| {
        view.fluid
            .and_then(|fluid| nearest_water_distance(fluid, site.feet_voxel, maximum))
            .map_or(minimum > 0 && maximum >= WATER_DISTANCE_MAX, |distance| {
                distance >= minimum && distance <= maximum
            })
    })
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

fn parse_spawn_rule(
    entry: &Value,
    spec: &MobSpeciesSpec,
    assets: &VoxelAssets,
    biome_lookup: &BiomeLookup,
) -> Result<MobSpawnRule, String> {
    let layer = match entry.get("layer").and_then(Value::as_str) {
        Some("surface") => MobSpawnLayer::Surface,
        Some("cave") => MobSpawnLayer::Cave,
        Some("water") => MobSpawnLayer::Water,
        Some(other) => return Err(format!("camada '{other}' desconhecida")),
        None if spec.habitat == MobHabitat::Water => MobSpawnLayer::Water,
        None => MobSpawnLayer::Surface,
    };
    let namespace = spec.name.split(':').next().unwrap_or("core");
    let qualify = |name: &str| {
        if name.contains(':') {
            name.to_owned()
        } else {
            format!("{namespace}:{name}")
        }
    };
    let biomes = string_list(entry, "biomes")
        .map(|names| {
            names
                .into_iter()
                .map(|name| {
                    biome_lookup
                        .biome_index_by_name(&qualify(name))
                        .ok_or_else(|| format!("bioma '{name}' não existe"))
                })
                .collect::<Result<Vec<u16>, String>>()
        })
        .transpose()?;
    let soil_block_ids = string_list(entry, "soil")
        .map(|names| {
            let mut block_ids = Vec::new();
            for name in names {
                if let Some(tag) = name.strip_prefix('#') {
                    block_ids.extend(assets.blocks_with_tag(tag));
                    continue;
                }
                let block_name = qualify(name);
                let block_id = assets
                    .block_names
                    .iter()
                    .position(|candidate| *candidate == block_name)
                    .ok_or_else(|| format!("bloco '{name}' não existe"))?;
                block_ids.push(block_id as u16);
            }
            Ok::<Vec<u16>, String>(block_ids)
        })
        .transpose()?;
    let integer = |group: &str, key: &str| {
        entry
            .get(group)
            .and_then(|value| value.get(key))
            .and_then(Value::as_f64)
            .map(|value| value as i32)
    };
    let group_min = integer("group", "min").unwrap_or(1).max(1) as u32;
    let group_max = integer("group", "max")
        .map_or(group_min, |maximum| maximum.max(1) as u32)
        .max(group_min);
    let time_of_day = entry.get("time_of_day").map(|window| {
        ["from", "to"].map(|key| {
            window
                .get(key)
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .rem_euclid(1.0) as f32
        })
    });
    let number = |key: &str, default: f64| entry.get(key).and_then(Value::as_f64).unwrap_or(default);
    Ok(MobSpawnRule {
        species_id: spec.id,
        layer,
        biomes,
        soil_block_ids,
        altitude: [
            integer("altitude", "min").unwrap_or(i32::MIN),
            integer("altitude", "max").unwrap_or(i32::MAX),
        ],
        water_distance: entry.get("water_distance").map(|_| {
            [
                integer("water_distance", "min").unwrap_or(0),
                integer("water_distance", "max").unwrap_or(WATER_DISTANCE_MAX),
            ]
        }),
        time_of_day,
        group_min,
        group_max,
        weight: number("weight", 10.0).max(0.0) as u32,
        max_per_area: number("max_per_area", 12.0).max(0.0) as usize,
        area_radius: number("area_radius", 96.0).max(1.0) as f32,
    })
}

fn string_list<'a>(entry: &'a Value, key: &str) -> Option<Vec<&'a str>> {
    let names: Vec<&str> = entry
        .get(key)?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    (!names.is_empty()).then_some(names)
}
