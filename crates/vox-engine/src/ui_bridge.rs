use std::collections::{HashMap, HashSet};

use bevy_ecs::entity::Entity;
use vox_ui::{UiAction, UiDataStore, UiValue};

use crate::ecs::EcsWorld;
use crate::ui_hud::display_item_name;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::chunk_coordinate_from_world;
use crate::wasm_ecs_runtime::read_reflected_component_field;

pub struct UiFrameSnapshot<'a> {
    pub loaded_chunks: u32,
    pub visible_chunks: u32,
    pub gpu_milliseconds: Option<f64>,
    pub average_frame_delta_seconds: f64,
    pub ui_overflowed: bool,
    pub heavy_queue_overflowed: bool,
    pub blocking_input: bool,
    pub metrics_visible: bool,
    pub selector_open: bool,
    pub menu_open: bool,
    pub target_block_id: u32,
    pub target_entity_bits: Option<u64>,
    pub selected_block: u32,
    pub selected_block_name: Option<&'a str>,
    pub selected_mob_species: u16,
    pub selected_mob_name: Option<&'a str>,
    pub hotbar_slots: [u32; crate::gameplay::HOTBAR_SLOT_COUNT],
    pub active_hotbar_slot: usize,
    pub hotbar_drop_slot: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiBridgeOutcome {
    pub resume_requested: bool,
    pub exit_requested: bool,
    pub world_save_requested: bool,
    pub select_block: Option<u32>,
    pub select_mob_species: Option<u16>,
    pub select_hotbar_slot: Option<usize>,
    pub set_time_of_day: Option<f32>,
}

pub fn sync_ui_data_store(
    store: &mut UiDataStore,
    active_paths: &HashSet<String>,
    ecs: &EcsWorld,
    assets: &VoxelAssets,
    snapshot: &UiFrameSnapshot<'_>,
    context_entities: &HashMap<String, u64>,
) {
    let _zone = vox_tracy::zone_span("ui_data_sync");

    let (fps, fps_text, cpu_ms, cpu_text) = if snapshot.average_frame_delta_seconds > 0.0 {
        let fps = 1.0 / snapshot.average_frame_delta_seconds;
        let cpu = snapshot.average_frame_delta_seconds * 1000.0;
        (fps, format!("{fps:.1}"), cpu, format!("{cpu:.2} ms"))
    } else {
        (0.0, "aquecendo".to_owned(), 0.0, "aquecendo".to_owned())
    };
    let (gpu_ms, gpu_text) = match snapshot.gpu_milliseconds {
        Some(ms) => (ms, format!("{ms:.2} ms")),
        None => (0.0, "n/d".to_owned()),
    };

    store.set("perf.fps", UiValue::Float(fps));
    store.set("perf.fps_text", UiValue::Text(fps_text));
    store.set("perf.cpu_ms", UiValue::Float(cpu_ms));
    store.set("perf.cpu_text", UiValue::Text(cpu_text));
    store.set("perf.gpu_ms", UiValue::Float(gpu_ms));
    store.set("perf.gpu_text", UiValue::Text(gpu_text));
    store.set("perf.loaded_chunks", UiValue::Int(i64::from(snapshot.loaded_chunks)));
    store.set("perf.visible_chunks", UiValue::Int(i64::from(snapshot.visible_chunks)));
    store.set("perf.ui_overflowed", UiValue::Bool(snapshot.ui_overflowed));
    store.set(
        "perf.heavy_queue_overflowed",
        UiValue::Bool(snapshot.heavy_queue_overflowed),
    );

    let pose = ecs.render_pose();
    let chunk = chunk_coordinate_from_world(pose.position.to_array());
    store.set("player.position_x", UiValue::Float(f64::from(pose.position.x)));
    store.set("player.position_y", UiValue::Float(f64::from(pose.position.y)));
    store.set("player.position_z", UiValue::Float(f64::from(pose.position.z)));
    store.set("player.chunk_x", UiValue::Int(i64::from(chunk[0])));
    store.set("player.chunk_y", UiValue::Int(i64::from(chunk[1])));
    store.set("player.chunk_z", UiValue::Int(i64::from(chunk[2])));

    store.set(
        "player.selected_block",
        UiValue::Int(i64::from(snapshot.selected_block)),
    );
    let block_name = snapshot.selected_block_name.unwrap_or("");
    let block_text = if !block_name.is_empty() {
        format!("{block_name} ({})", snapshot.selected_block)
    } else {
        format!("Bloco {}", snapshot.selected_block)
    };
    store.set("player.selected_block_name", UiValue::Text(block_name.to_owned()));
    store.set("player.selected_block_text", UiValue::Text(block_text));
    let icon_layer = assets
        .registry
        .get(snapshot.selected_block as usize)
        .map(|definition| definition.face_texture_layer(4))
        .unwrap_or(0);
    store.set("player.selected_block_icon", UiValue::Icon(icon_layer));
    store.set(
        "player.selected_mob_species",
        UiValue::Int(i64::from(snapshot.selected_mob_species)),
    );
    store.set(
        "player.selected_mob_name",
        UiValue::Text(snapshot.selected_mob_name.unwrap_or("").to_owned()),
    );
    store.set(
        "player.hotbar_active_slot",
        UiValue::Int(snapshot.active_hotbar_slot as i64),
    );
    store.set(
        "player.hotbar_drop_slot",
        UiValue::Int(i64::from(snapshot.hotbar_drop_slot)),
    );
    for slot_index in 0..crate::gameplay::HOTBAR_SLOT_COUNT {
        let block_id = snapshot.hotbar_slots[slot_index];
        store.set(
            format!("player.hotbar_slot_{slot_index}_block"),
            UiValue::Int(i64::from(block_id)),
        );
        let layer = if block_id != 0 {
            assets
                .registry
                .get(block_id as usize)
                .map(|definition| definition.face_texture_layer(4))
                .unwrap_or(0)
        } else {
            0
        };
        store.set(
            format!("player.hotbar_slot_{slot_index}_icon"),
            UiValue::Icon(layer),
        );
    }

    let sky = ecs.current_sky_state();
    let hour_float = sky.day_fraction * 24.0;
    let hour = hour_float.floor() as i64;
    let minute = ((hour_float - hour as f32) * 60.0).floor() as i64;
    store.set("world.day_fraction", UiValue::Float(f64::from(sky.day_fraction)));
    store.set("world.hour", UiValue::Float(f64::from(hour_float)));
    store.set(
        "world.hour_text",
        UiValue::Text(format!("{hour:02}:{minute:02}")),
    );
    let simulation_tick = ecs
        .world
        .get_resource::<crate::tick_schedule::SimulationClock>()
        .map(|clock| clock.tick)
        .unwrap_or(0);
    let clock = ecs.world_clock();
    store.set(
        "world.day_index",
        UiValue::Int(clock.day_index(simulation_tick) as i64),
    );
    store.set(
        "world.day_phase",
        UiValue::Int(clock.day_phase(simulation_tick) as i64),
    );

    let has_target_block = snapshot.target_block_id != 0;
    store.set("target.has_block", UiValue::Bool(has_target_block));
    store.set(
        "target.block_id",
        UiValue::Int(i64::from(snapshot.target_block_id)),
    );
    let target_block_name = if has_target_block {
        assets
            .block_names
            .get(snapshot.target_block_id as usize)
            .map(|name| display_item_name(name).to_owned())
            .unwrap_or_default()
    } else {
        String::new()
    };
    store.set("target.block_name", UiValue::Text(target_block_name));

    store.set("ui.blocking_input", UiValue::Bool(snapshot.blocking_input));
    store.set("ui.metrics_visible", UiValue::Bool(snapshot.metrics_visible));
    store.set("ui.selector_open", UiValue::Bool(snapshot.selector_open));
    store.set("ui.menu_open", UiValue::Bool(snapshot.menu_open));

    for path in active_paths {
        let Some((entity, component_and_field)) = resolve_ecs_path(path, ecs, snapshot, context_entities)
        else {
            continue;
        };
        let Some((component_name, field_path)) = component_and_field.split_once('.') else {
            continue;
        };
        if let Some(value) =
            read_reflected_component_field(&ecs.world, entity, component_name, field_path)
        {
            store.set(path.clone(), value);
        }
    }
}

pub fn dispatch_ui_actions(actions: &[UiAction], ecs: &mut EcsWorld) -> UiBridgeOutcome {
    let mut outcome = UiBridgeOutcome::default();
    for action in actions {
        match action {
            UiAction::EmitMessage {
                screen_id,
                message,
                action,
                target_entity,
                int_param,
                float_param,
            } => {
                if message == vox_mod_abi::MESSAGE_UI_ACTION {
                    ecs.emit_ui_action_message(
                        screen_id,
                        action,
                        *target_entity,
                        *int_param,
                        *float_param,
                    );
                }
            }
            UiAction::EngineCommand { command, arg } => match command.as_str() {
                "resume" => outcome.resume_requested = true,
                "exit" => outcome.exit_requested = true,
                "save_world" => outcome.world_save_requested = true,
                "select_block" => {
                    if let Some(raw) = arg
                        && let Ok(block_id) = raw.parse::<u32>()
                    {
                        outcome.select_block = Some(block_id);
                    }
                }
                "select_mob" => {
                    if let Some(raw) = arg
                        && let Ok(species_id) = raw.parse::<u16>()
                    {
                        outcome.select_mob_species = Some(species_id);
                    }
                }
                "select_hotbar_slot" => {
                    if let Some(raw) = arg
                        && let Ok(slot_index) = raw.parse::<usize>()
                        && slot_index < crate::gameplay::HOTBAR_SLOT_COUNT
                    {
                        outcome.select_hotbar_slot = Some(slot_index);
                    }
                }
                "set_time_of_day" => {
                    if let Some(raw) = arg
                        && let Ok(fraction) = raw.parse::<f32>()
                    {
                        outcome.set_time_of_day = Some(fraction.clamp(0.0, 1.0));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    outcome
}

fn resolve_ecs_path<'a>(
    path: &'a str,
    ecs: &EcsWorld,
    snapshot: &UiFrameSnapshot<'_>,
    context_entities: &HashMap<String, u64>,
) -> Option<(Entity, &'a str)> {
    if let Some(rest) = path.strip_prefix("ecs.player.") {
        let player = ecs.player_entity?;
        return Some((player, rest));
    }
    if let Some(rest) = path.strip_prefix("ecs.target.") {
        let entity_bits = snapshot.target_entity_bits?;
        let entity = Entity::from_bits(entity_bits);
        return Some((entity, rest));
    }
    if let Some(rest) = path.strip_prefix("ecs.context.") {
        let &entity_bits = context_entities.values().next()?;
        let entity = Entity::from_bits(entity_bits);
        return Some((entity, rest));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ecs::Transform;
    use crate::wasm_ecs_runtime::{ComponentReflectionCatalog, ComponentRegistry, DynamicMessageBus};
    use bevy_ecs::ptr::OwningPtr;
    use core::alloc::Layout;
    use vox_ui::{UiBundle, UiRuntime};
    use vox_vpack::wasm_reflect::{
        ReflectFieldKind, ReflectedComponentSchema, ReflectedFieldSchema,
    };

    #[test]
    fn reflection_reads_native_and_custom_component_and_dispatches_actions() {
        let mut ecs = EcsWorld::new();
        ecs.world
            .insert_resource(ComponentReflectionCatalog::with_native_schemas());
        if ecs.world.get_resource::<ComponentRegistry>().is_none() {
            let registry = ComponentRegistry::with_native_components(&mut ecs.world);
            ecs.world.insert_resource(registry);
        }
        if ecs.world.get_resource::<DynamicMessageBus>().is_none() {
            ecs.world.insert_resource(DynamicMessageBus::default());
        }

        let player = ecs
            .world
            .spawn(Transform {
                position: glam::Vec3::new(12.5, 40.0, -3.0),
                rotation: glam::Vec3::ZERO,
            })
            .id();
        ecs.player_entity = Some(player);

        let value = read_reflected_component_field(
            &ecs.world,
            player,
            vox_mod_abi::COMPONENT_TRANSFORM,
            "position.x",
        );
        assert_eq!(value, Some(UiValue::Float(12.5)));

        let actions = vec![
            UiAction::EmitMessage {
                screen_id: "core:hud".to_owned(),
                message: vox_mod_abi::MESSAGE_UI_ACTION.to_owned(),
                action: "craft".to_owned(),
                target_entity: player.to_bits(),
                int_param: 7,
                float_param: 1.5,
            },
            UiAction::EngineCommand {
                command: "save_world".to_owned(),
                arg: None,
            },
        ];
        let outcome = dispatch_ui_actions(&actions, &mut ecs);
        assert!(outcome.world_save_requested);
    }

    #[test]
    fn second_mod_patches_core_hud_and_binds_reflected_ecs_mana() {
        let mut ecs = EcsWorld::new();
        let mut registry = ComponentRegistry::with_native_components(&mut ecs.world);
        let mut catalog = ComponentReflectionCatalog::with_native_schemas();
        let mana_layout = Layout::from_size_align(8, 4).unwrap();
        let mana_id = registry
            .register_or_resolve(&mut ecs.world, "test_mod:mana", mana_layout.size(), mana_layout.align())
            .expect("componente dinamico deve registrar")
            .component_id;
        catalog.register_schema(ReflectedComponentSchema {
            name: "test_mod:mana".to_owned(),
            size: 8,
            align: 4,
            fields: vec![
                ReflectedFieldSchema {
                    name: "current".to_owned(),
                    kind: ReflectFieldKind::F32,
                    offset: 0,
                    size: 4,
                },
                ReflectedFieldSchema {
                    name: "max".to_owned(),
                    kind: ReflectFieldKind::F32,
                    offset: 4,
                    size: 4,
                },
            ],
        });
        ecs.world.insert_resource(registry);
        ecs.world.insert_resource(catalog);

        let player = ecs.world.spawn_empty().id();
        let mut mana_bytes = [0u8; 8];
        mana_bytes[0..4].copy_from_slice(&65.0f32.to_le_bytes());
        mana_bytes[4..8].copy_from_slice(&100.0f32.to_le_bytes());
        unsafe {
            OwningPtr::make(mana_bytes, |ptr| {
                ecs.world.entity_mut(player).insert_by_id(mana_id, ptr);
            });
        }
        ecs.player_entity = Some(player);

        let core_theme = include_str!("../../../mods/core/ui/styles/core_theme.json").to_owned();
        let core_hud = include_str!("../../../mods/core/ui/screens/hud.json").to_owned();
        let mod_patch = r##"{
            "patches": [
                {
                    "screen": "core:hud",
                    "target": "slot:hud.bottom_center",
                    "op": "append",
                    "node": {
                        "id": "test_mod:mana_bar",
                        "type": "progress_bar",
                        "value": "ecs.player.test_mod:mana.current",
                        "max": "ecs.player.test_mod:mana.max",
                        "fill_color": "#3399ffff",
                        "style": { "width": 160.0, "height": 12.0 }
                    }
                },
                {
                    "screen": "core:hud",
                    "target": "core:hud/selected_block",
                    "op": "modify",
                    "modify": { "style": { "gap": 12.0 } }
                },
                {
                    "screen": "core:hud",
                    "target": "core:hud/target_info",
                    "op": "remove"
                }
            ]
        }"##
        .to_owned();

        let bundle = UiBundle {
            styles: vec![("core:theme".to_owned(), core_theme)],
            screens: vec![("core:hud".to_owned(), core_hud)],
            patches: vec![("test_mod:patch".to_owned(), mod_patch)],
            ..Default::default()
        };

        let mut runtime = UiRuntime::new(512, 512);
        let warnings = runtime.load_bundle(&bundle).expect("bundle deve compor");
        assert!(warnings.is_empty(), "warnings inesperados: {warnings:?}");

        let assets = VoxelAssets::default();
        let snapshot = UiFrameSnapshot {
            loaded_chunks: 10,
            visible_chunks: 8,
            gpu_milliseconds: Some(2.5),
            average_frame_delta_seconds: 1.0 / 60.0,
            ui_overflowed: false,
            heavy_queue_overflowed: false,
            blocking_input: false,
            metrics_visible: true,
            selector_open: false,
            menu_open: false,
            target_block_id: 1,
            target_entity_bits: None,
            selected_block: 1,
            selected_block_name: Some("pedra"),
            selected_mob_species: 0,
            selected_mob_name: None,
            hotbar_slots: [1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            active_hotbar_slot: 0,
            hotbar_drop_slot: -1,
        };
        let active_paths = runtime.active_data_paths().clone();
        assert!(active_paths.contains("ecs.player.test_mod:mana.current"));
        let context_entities = runtime.context_entities();
        sync_ui_data_store(
            runtime.data_store_mut(),
            &active_paths,
            &ecs,
            &assets,
            &snapshot,
            &context_entities,
        );
        assert_eq!(
            runtime.data_store().get("ecs.player.test_mod:mana.current"),
            Some(&UiValue::Float(65.0))
        );
        runtime.update([1280, 720], 1.0, 0.016);
        assert!(!runtime.hud_elements().is_empty());
        assert!(
            runtime
                .hud_elements()
                .iter()
                .any(|element| element.color == 0xFFFF_9933)
        );
    }
}
