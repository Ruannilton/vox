use glam::Vec3;

use crate::events::{EventBus, EventPayload, EventType};
use crate::gameplay::GameplayManager;
use crate::player::Player;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::VoxelEngine;

const GLFW_KEY_SPACE: i32 = 32;
const GLFW_KEY_ESCAPE: i32 = 256;
const GLFW_KEY_TAB: i32 = 258;
const GLFW_KEY_F1: i32 = 290;
const GLFW_KEY_F3: i32 = 292;
const GLFW_KEY_F4: i32 = 293;
const GLFW_KEY_F5: i32 = 294;
const GLFW_KEY_F6: i32 = 295;
const GLFW_KEY_F8: i32 = 297;
const GLFW_KEY_F9: i32 = 298;
const GLFW_KEY_F10: i32 = 299;
const GLFW_KEY_F11: i32 = 300;

#[derive(Default)]
pub struct FrameEventActions {
    pub should_exit: bool,
    pub toggle_ui_mode: bool,
    pub toggle_restir_di: bool,
    pub toggle_hiz: bool,
    pub cycle_debug_light_mode: bool,
    pub toggle_torch: bool,
    pub toggle_telemetry: bool,
    pub take_telemetry_snapshot: bool,
    pub toggle_gi: bool,
    pub cycle_gi_debug_view: bool,
}

pub fn process_frame_events(
    events: &mut EventBus,
    voxel_engine: &VoxelEngine,
    assets: &VoxelAssets,
    player: &mut Player,
    gameplay: &mut GameplayManager,
    ui_capture_mouse: bool,
    ui_capture_keyboard: bool,
) -> FrameEventActions {
    let mut actions = FrameEventActions::default();
    let drained = events.drain();
    for event in drained {
        match (event.event_type, event.payload) {
            (EventType::CloseRequested, _) => {
                actions.should_exit = true;
            }
            (EventType::ToggleTelemetry, _) => {
                actions.toggle_telemetry = true;
            }
            (EventType::TelemetrySnapshot, _) => {
                actions.take_telemetry_snapshot = true;
            }
            (EventType::KeyPress, EventPayload::Key(key)) => match key.key {
                GLFW_KEY_ESCAPE => actions.should_exit = true,
                GLFW_KEY_F1 => actions.toggle_ui_mode = true,
                GLFW_KEY_F3 => actions.toggle_restir_di = true,
                GLFW_KEY_F4 => actions.toggle_hiz = true,
                GLFW_KEY_F5 => actions.cycle_debug_light_mode = true,
                GLFW_KEY_F6 => actions.toggle_torch = true,
                GLFW_KEY_F8 => actions.toggle_telemetry = true,
                GLFW_KEY_F9 => actions.take_telemetry_snapshot = true,
                GLFW_KEY_F10 => actions.toggle_gi = true,
                GLFW_KEY_F11 => actions.cycle_gi_debug_view = true,
                GLFW_KEY_SPACE => {
                    if !ui_capture_keyboard {
                        player.on_space(voxel_engine, gameplay, true);
                    }
                }
                GLFW_KEY_TAB => {
                    if !ui_capture_keyboard {
                        gameplay.cycle_selected_block(assets, 1);
                    }
                }
                _ => {}
            },
            (EventType::KeyRelease, EventPayload::Key(key)) => {
                if key.key == GLFW_KEY_SPACE {
                    player.on_space(voxel_engine, gameplay, false);
                }
            }
            (EventType::MouseMove, EventPayload::MouseMove(motion)) => {
                if !ui_capture_mouse {
                    player.on_mouse_move(motion.dx, motion.dy);
                }
            }
            (EventType::MouseButton, EventPayload::MouseButton(button)) => {
                if button.press && !ui_capture_mouse {
                    gameplay.mouse_press(
                        voxel_engine,
                        assets,
                        button.button,
                        player.physics_body_handle,
                    );
                }
            }
            (EventType::TeleportTo, EventPayload::Vec3f(payload)) => {
                player.set_position(voxel_engine, Vec3::from_array(payload.vector));
            }
            (EventType::LookAt, EventPayload::Vec3f(payload)) => {
                player.camera.look_at(Vec3::from_array(payload.vector));
            }
            (EventType::AddBlock, EventPayload::Vec3i(payload)) => {
                voxel_engine.request_voxel_edit(payload.vector, payload.block_id.max(1));
            }
            (EventType::RemoveBlock, EventPayload::Vec3i(payload)) => {
                voxel_engine.request_voxel_edit(payload.vector, 0);
            }
            _ => {}
        }
    }
    actions
}
