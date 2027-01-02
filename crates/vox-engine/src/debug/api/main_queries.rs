use std::collections::BTreeMap;
use std::time::Duration;

use bevy_ecs::entity::Entity;
use serde_json::{Map, Value, json};
use vox_tracy::{PoolSnapshot, memory_summary, sample_process_memory_bytes};

use super::mailbox::{ApiError, ApiReply};
use crate::audio_runtime::GameAudio;
use crate::config::{Config, SettingValue, preset_label, read_setting, setting_catalog};
use crate::debug::state::{NameCatalog, Page};
use crate::ecs::{
    EcsWorld, FixedTimeAccumulator, GameplayState, InterpolatedRenderPose, PlayerController,
    Transform,
};
use crate::mob::{
    MOB_ACTION_FLEE, MOB_ACTION_GRAZE, MOB_ACTION_IDLE, MOB_ACTION_WANDER, MobBrainState,
    MobSpeciesCatalog, MobSpeciesId, MobVitals,
};
use crate::physics::PhysicsRayResult;
use crate::tick_schedule::SimulationClock;
use crate::world_clock::WorldClock;
use crate::voxel_engine::{WorldSnapshotMeta, chunk_coordinate_from_world};

pub struct MainView<'a> {
    pub ecs: &'a mut EcsWorld,
    pub config: &'a Config,
    pub audio: Option<&'a GameAudio>,
    pub snapshot: WorldSnapshotMeta,
    pub engine_version: &'a str,
    pub geometry_pipeline: &'a str,
    pub uptime: Duration,
    pub frame: u64,
    pub gpu_milliseconds: Option<f64>,
}

#[derive(Debug)]
pub(crate) enum MainQuery {
    Status,
    Audio,
    Config,
    Player,
    Mobs { species: Option<String>, page: Page },
}

pub(crate) fn answer_main_query(
    query: &MainQuery,
    view: &mut MainView<'_>,
    catalog: &NameCatalog,
) -> ApiReply {
    match query {
        MainQuery::Status => Ok(status_reply(view)),
        MainQuery::Audio => audio_reply(view.audio),
        MainQuery::Config => Ok(config_reply(view.config)),
        MainQuery::Player => player_reply(view.ecs, catalog),
        MainQuery::Mobs { species, page } => Ok(mobs_reply(view.ecs, species.as_deref(), *page)),
    }
}

fn audio_reply(audio: Option<&GameAudio>) -> ApiReply {
    let audio = audio.ok_or_else(|| ApiError::new(404, "Áudio ainda não iniciado"))?;
    Ok(json!(audio.status()))
}

fn status_reply(view: &MainView<'_>) -> Value {
    let world = &view.ecs.world;
    let time = world.resource::<FixedTimeAccumulator>();
    let snapshot = view.snapshot;
    let memory = memory_summary();
    let process = sample_process_memory_bytes().map(|(working_set, private)| {
        json!({ "working_set_bytes": working_set, "private_bytes": private })
    });
    let simulation_tick = world.resource::<SimulationClock>().tick;
    let world_clock = world.resource::<WorldClock>();
    let day_fraction = world_clock.day_fraction(simulation_tick);
    let day_index = world_clock.day_index(simulation_tick);
    let day_phase = world_clock.day_phase(simulation_tick).label();
    json!({
        "version": view.engine_version,
        "geometry_pipeline": view.geometry_pipeline,
        "uptime_seconds": view.uptime.as_secs_f64(),
        "frame": view.frame,
        "tick": simulation_tick,
        "day_fraction": day_fraction,
        "day_index": day_index,
        "day_phase": day_phase,
        "frame_milliseconds": f64::from(time.last_frame_delta_seconds) * 1000.0,
        "gpu_milliseconds": view.gpu_milliseconds,
        "entity_count": world.entity_count(),
        "snapshot": {
            "publish_id": snapshot.publish_id,
            "published_frame": snapshot.published_frame,
            "visible_count": snapshot.visible_count,
            "coarse_visible_count": snapshot.coarse_visible_count,
            "loaded_count": snapshot.loaded_count,
            "camera_chunk": snapshot.camera_chunk,
            "world_revision": snapshot.world_revision,
            "empty_chunks_active": snapshot.empty_chunks_active,
            "slots_saved_total": snapshot.slots_saved_total,
        },
        "memory": {
            "ram": pool_reply(memory.ram),
            "vram": pool_reply(memory.vram),
            "vram_blocks": pool_reply(memory.vram_blocks),
            "vram_by_category": vram_by_category_reply(&memory.vram_by_category),
            "process": process,
        },
    })
}

fn vram_by_category_reply(
    categories: &[(vox_tracy::VramCategory, PoolSnapshot); vox_tracy::VRAM_CATEGORY_COUNT],
) -> Value {
    let mut map = Map::new();
    for (category, snapshot) in categories {
        map.insert(category.name().to_owned(), pool_reply(*snapshot));
    }
    Value::Object(map)
}

fn pool_reply(pool: PoolSnapshot) -> Value {
    json!({
        "live_bytes": pool.live_bytes,
        "live_count": pool.live_count,
        "untracked_frees": pool.untracked_frees,
    })
}

fn config_reply(config: &Config) -> Value {
    let mut settings = Map::new();
    for descriptor in setting_catalog() {
        let value = match read_setting(config, descriptor) {
            SettingValue::Toggle(enabled) => json!(enabled),
            SettingValue::Integer(number) => json!(number),
            SettingValue::Decimal(number) => json!(number),
            SettingValue::Choice(choice) => json!(choice),
        };
        let section = settings
            .entry(descriptor.section)
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(section) = section {
            section.insert(descriptor.key.to_owned(), value);
        }
    }
    let preset = config.detect_quality_preset();
    json!({
        "preset": preset.map(|preset| format!("{preset:?}")),
        "preset_label": preset_label(preset),
        "settings": settings,
        "effective": {
            "radius_vision": config.radius_vision,
            "radius_generation": config.radius_generation,
            "radius_unload": config.radius_unload,
            "radius_simulation": config.radius_simulation,
            "shadow_distance": config.shadow_distance,
            "path_tracing_radius": config.path_tracing_radius,
            "lod_radius_full": config.lod_radius_full,
            "lod_radius_coarse": config.lod_radius_coarse,
            "lod_radius_coarse_unload": config.lod_radius_coarse_unload,
            "full_radius_vision": config.full_radius_vision,
            "full_radius_generation": config.full_radius_generation,
            "full_radius_unload": config.full_radius_unload,
            "vision_limit": config.vision_limit,
            "render_scale_percent": config.render_scale_percent,
            "resident_slots": config.resident_slots,
            "coarse_resident_slots": config.coarse_resident_slots,
            "light_resident_slots": config.light_resident_slots,
            "mirror_pages": config.mirror_pages,
            "visible_capacity": config.visible_capacity,
            "coarse_visible_capacity": config.coarse_visible_capacity,
            "scratch_chunks": config.scratch_chunks,
            "provisioned_device_bytes": config.provisioned_device_bytes,
            "pack_path": config.pack_path,
        },
    })
}

fn player_reply(ecs: &EcsWorld, catalog: &NameCatalog) -> ApiReply {
    let world = &ecs.world;
    let missing = || ApiError::new(404, "Jogador ausente");
    let entity = ecs.player_entity.ok_or_else(missing)?;
    let transform = world.get::<Transform>(entity).ok_or_else(missing)?;
    let controller = world.get::<PlayerController>(entity).ok_or_else(missing)?;
    let position = transform.position.to_array();
    let manager = &world.resource::<GameplayState>().manager;
    let target = manager.target;
    let target_result = match target.result {
        PhysicsRayResult::Hit => "hit",
        PhysicsRayResult::Miss => "miss",
        PhysicsRayResult::Unknown => "unknown",
    };
    let hit = target.result == PhysicsRayResult::Hit;
    Ok(json!({
        "position": position,
        "rotation": transform.rotation.to_array(),
        "direction": world.resource::<InterpolatedRenderPose>().direction.to_array(),
        "chunk": chunk_coordinate_from_world(position),
        "body_min": controller.body_min.to_array(),
        "body_chunk": chunk_coordinate_from_world(controller.body_min.to_array()),
        "velocity": controller.velocity.to_array(),
        "grounded": controller.grounded,
        "frozen": controller.frozen,
        "selected_block": {
            "block_id": manager.selected_block,
            "block_name": catalog.block_name(manager.selected_block),
        },
        "target": {
            "result": target_result,
            "voxel": hit.then_some(target.voxel),
            "block_id": hit.then_some(target.block_id),
            "block_name": hit.then(|| catalog.block_name(u32::from(target.block_id))).flatten(),
            "distance": hit.then_some(target.distance),
            "normal": hit.then_some(target.normal),
            "unknown_chunk": (target.result == PhysicsRayResult::Unknown)
                .then_some(target.unknown_chunk),
        },
    }))
}

fn mobs_reply(ecs: &mut EcsWorld, species: Option<&str>, page: Page) -> Value {
    let mut query = ecs.world.query::<(
        Entity,
        &MobSpeciesId,
        &Transform,
        Option<&MobVitals>,
        Option<&MobBrainState>,
    )>();
    let catalog = ecs.world.resource::<MobSpeciesCatalog>();
    let mut counts_by_species: BTreeMap<String, usize> = BTreeMap::new();
    let mut mobs = Vec::new();
    for (entity, &MobSpeciesId(species_id), transform, vitals, brain) in query.iter(&ecs.world) {
        let name = catalog
            .get(species_id)
            .map_or_else(|| species_id.to_string(), |spec| spec.name.clone());
        if species.is_some_and(|wanted| {
            wanted != name
                && name
                    .split_once(':')
                    .is_none_or(|(_, suffix)| suffix != wanted)
                && wanted.parse() != Ok(species_id)
        }) {
            continue;
        }
        *counts_by_species.entry(name.clone()).or_default() += 1;
        mobs.push((entity.to_bits(), name, species_id, transform, vitals, brain));
    }
    mobs.sort_unstable_by_key(|mob| mob.0);
    let total = mobs.len();
    let list: Vec<Value> = mobs
        .into_iter()
        .skip(page.offset)
        .take(page.limit)
        .map(|(id, name, species_id, transform, vitals, brain)| {
            let position = transform.position.to_array();
            json!({
                "id": id,
                "species": name,
                "species_id": species_id,
                "position": position,
                "rotation": transform.rotation.to_array(),
                "chunk": chunk_coordinate_from_world(position),
                "vitals": vitals.map(|vitals| json!({
                    "health": vitals.health,
                    "hunger": vitals.hunger,
                    "fear": vitals.fear,
                    "energy": vitals.energy,
                })),
                "action": brain.map(|brain| action_name(brain.active_action)),
            })
        })
        .collect();
    json!({
        "total": total,
        "counts_by_species": counts_by_species,
        "offset": page.offset,
        "limit": page.limit,
        "mobs": list,
    })
}

fn action_name(action: u8) -> &'static str {
    match action {
        MOB_ACTION_IDLE => "idle",
        MOB_ACTION_WANDER => "wander",
        MOB_ACTION_GRAZE => "graze",
        MOB_ACTION_FLEE => "flee",
        _ => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;

    fn ask(ecs: &mut EcsWorld, query: MainQuery) -> ApiReply {
        let config = Config::default();
        let mut view = MainView {
            ecs,
            config: &config,
            audio: None,
            snapshot: WorldSnapshotMeta::default(),
            engine_version: "1.2.3",
            geometry_pipeline: "compute",
            uptime: Duration::from_secs(2),
            frame: 9,
            gpu_milliseconds: Some(f64::NAN),
        };
        let catalog = NameCatalog {
            block_names: vec!["core:air".to_owned(), "core:stone".to_owned()],
            ..NameCatalog::default()
        };
        answer_main_query(&query, &mut view, &catalog)
    }

    fn mobs(ecs: &mut EcsWorld, species: Option<&str>, limit: usize) -> Value {
        ask(
            ecs,
            MainQuery::Mobs {
                species: species.map(str::to_owned),
                page: Page { limit, offset: 0 },
            },
        )
        .expect("mobs")
    }

    #[test]
    fn status_keeps_json_valid_with_non_finite_values() {
        let reply = ask(&mut EcsWorld::new(), MainQuery::Status).expect("status");
        assert_eq!(reply["version"], "1.2.3");
        assert_eq!(reply["geometry_pipeline"], "compute");
        assert_eq!(reply["frame"], 9);
        assert_eq!(reply["gpu_milliseconds"], Value::Null);
        assert!(reply["memory"]["ram"]["untracked_frees"].is_u64());
    }

    #[test]
    fn missing_audio_is_404() {
        let error = ask(&mut EcsWorld::new(), MainQuery::Audio).expect_err("sem áudio");
        assert_eq!(error.status, 404);
    }

    #[test]
    fn missing_player_is_404() {
        let error = ask(&mut EcsWorld::new(), MainQuery::Player).expect_err("sem jogador");
        assert_eq!(error.status, 404);
    }

    #[test]
    fn player_at_negative_position_is_in_the_right_chunk() {
        let mut ecs = EcsWorld::new();
        let position = Vec3::new(-0.5, -32.5, 40.0);
        let entity = ecs
            .world
            .spawn((
                Transform {
                    position,
                    rotation: Vec3::ZERO,
                },
                PlayerController {
                    body_min: position,
                    previous_body_min: position,
                    velocity: Vec3::X,
                    desired_velocity_xz: [0.0, 0.0],
                    grounded: true,
                    frozen: false,
                    pending_jump: false,
                    space_pressed: false,
                    jump_tracking: false,
                    jump_base_y: 0.0,
                    jump_apex_y: 0.0,
                },
            ))
            .id();
        ecs.player_entity = Some(entity);
        ecs.world
            .resource_mut::<GameplayState>()
            .manager
            .selected_block = 1;

        let reply = ask(&mut ecs, MainQuery::Player).expect("jogador");
        assert_eq!(reply["chunk"], json!([-1, -2, 1]));
        assert_eq!(reply["velocity"], json!([1.0, 0.0, 0.0]));
        assert_eq!(reply["grounded"], true);
        assert_eq!(reply["selected_block"]["block_name"], "core:stone");
        assert_eq!(reply["target"]["result"], "miss");
        assert_eq!(reply["target"]["voxel"], Value::Null);
    }

    #[test]
    fn mobs_are_counted_and_filtered_by_species() {
        let mut ecs = EcsWorld::new();
        for species_id in [0, 0, 7] {
            ecs.world.spawn((
                MobSpeciesId(species_id),
                Transform::default(),
                MobVitals::default(),
                MobBrainState::default(),
            ));
        }
        let all = mobs(&mut ecs, None, 100);
        assert_eq!(all["total"], 3);
        assert_eq!(
            all["counts_by_species"],
            json!({ "7": 1, "core:herbivore_pilot": 2 })
        );
        let ids: Vec<u64> = all["mobs"]
            .as_array()
            .expect("lista")
            .iter()
            .filter_map(|mob| mob["id"].as_u64())
            .collect();
        assert_eq!(ids.len(), 3);
        assert!(ids.is_sorted());

        let filtered = mobs(&mut ecs, Some("herbivore_pilot"), 0);
        assert_eq!(filtered["total"], 2);
        assert_eq!(filtered["mobs"], json!([]));
        assert_eq!(mobs(&mut ecs, Some("7"), 1)["total"], 1);
    }

    #[test]
    fn config_has_every_catalog_key() {
        let reply = ask(&mut EcsWorld::new(), MainQuery::Config).expect("config");
        for descriptor in setting_catalog() {
            assert!(
                reply["settings"][descriptor.section]
                    .get(descriptor.key)
                    .is_some(),
                "{}.{}",
                descriptor.section,
                descriptor.key
            );
        }
        assert!(reply["effective"]["resident_slots"].is_u64());
    }
}
