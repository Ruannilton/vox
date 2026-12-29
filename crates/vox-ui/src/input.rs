use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key, NamedKey};

use crate::schema::{UiAction, UiActionDef};

#[derive(Clone, Debug)]
pub struct HitTarget {
    pub screen_id: String,
    pub node_key: String,
    pub rect: [f32; 4],
    pub clip_rect: [f32; 4],
    pub kind: HitTargetKind,
    pub enabled: bool,
    pub context_entity: u64,
}

#[derive(Clone, Debug)]
pub enum HitTargetKind {
    Button { on_click: Option<UiActionDef> },
    Toggle { value_key: String, on_change: Option<UiActionDef> },
    Slider { value_key: String, min: f64, max: f64, step: Option<f64>, on_change: Option<UiActionDef> },
    TextInput { value_key: String, on_change: Option<UiActionDef>, on_submit: Option<UiActionDef> },
    Scroll { max_scroll_y: f32 },
}

#[derive(Clone, Debug, Default)]
pub struct UiInputState {
    pub cursor_pos: [f32; 2],
    pub hovered_node: Option<String>,
    pub pressed_node: Option<String>,
    pub focused_node: Option<String>,
    pub active_slider: Option<String>,
    pub scroll_offsets: std::collections::HashMap<String, f32>,
    pub text_buffers: std::collections::HashMap<String, String>,
    pending_actions: Vec<UiAction>,
}

impl UiInputState {
    pub fn take_actions(&mut self) -> Vec<UiAction> {
        std::mem::take(&mut self.pending_actions)
    }

    pub fn push_action(&mut self, action: UiAction) {
        self.pending_actions.push(action);
    }

    pub fn process_window_event(
        &mut self,
        event: &WindowEvent,
        scale_factor: f32,
        hit_targets: &[HitTarget],
    ) -> bool {
        let scale = scale_factor.max(0.5);
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = [position.x as f32 / scale, position.y as f32 / scale];
                self.hovered_node = find_top_hit(hit_targets, self.cursor_pos, false)
                    .map(|target| target.node_key.clone());
                if let Some(slider_key) = self.active_slider.clone()
                    && let Some(target) = hit_targets
                        .iter()
                        .find(|item| item.node_key == slider_key)
                    && let HitTargetKind::Slider {
                        value_key,
                        min,
                        max,
                        step,
                        on_change,
                    } = &target.kind
                {
                    let value = compute_slider_value(
                        self.cursor_pos[0],
                        target.rect,
                        *min,
                        *max,
                        *step,
                    );
                    self.pending_actions.push(UiAction::SetState {
                        key: value_key.clone(),
                        value: serde_json::json!(value),
                    });
                    if let Some(action_def) = on_change {
                        self.emit_action_def(action_def, &target.screen_id, target.context_entity);
                    }
                    return true;
                }
                false
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let Some(target) = find_top_hit(hit_targets, self.cursor_pos, false) else {
                    self.focused_node = None;
                    return false;
                };
                if !target.enabled {
                    return true;
                }
                self.pressed_node = Some(target.node_key.clone());
                self.focused_node = Some(target.node_key.clone());
                if let HitTargetKind::Slider {
                    value_key,
                    min,
                    max,
                    step,
                    on_change,
                } = &target.kind
                {
                    self.active_slider = Some(target.node_key.clone());
                    let value = compute_slider_value(
                        self.cursor_pos[0],
                        target.rect,
                        *min,
                        *max,
                        *step,
                    );
                    self.pending_actions.push(UiAction::SetState {
                        key: value_key.clone(),
                        value: serde_json::json!(value),
                    });
                    if let Some(action_def) = on_change {
                        self.emit_action_def(action_def, &target.screen_id, target.context_entity);
                    }
                }
                true
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                self.active_slider = None;
                let pressed = self.pressed_node.take();
                let Some(pressed_key) = pressed else {
                    return false;
                };
                let Some(target) = find_top_hit(hit_targets, self.cursor_pos, false) else {
                    return false;
                };
                if target.node_key != pressed_key || !target.enabled {
                    return true;
                }
                match &target.kind {
                    HitTargetKind::Button { on_click } => {
                        if let Some(action_def) = on_click {
                            self.emit_action_def(
                                action_def,
                                &target.screen_id,
                                target.context_entity,
                            );
                        }
                    }
                    HitTargetKind::Toggle {
                        value_key,
                        on_change,
                    } => {
                        self.pending_actions.push(UiAction::SetState {
                            key: value_key.clone(),
                            value: serde_json::Value::Null,
                        });
                        if let Some(action_def) = on_change {
                            self.emit_action_def(
                                action_def,
                                &target.screen_id,
                                target.context_entity,
                            );
                        }
                    }
                    _ => {}
                }
                true
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let scroll_y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y * 32.0,
                    MouseScrollDelta::PixelDelta(pos) => pos.y as f32 / scale,
                };
                if let Some(target) = find_top_hit(hit_targets, self.cursor_pos, true)
                    && let HitTargetKind::Scroll { max_scroll_y } = &target.kind
                {
                    let entry = self
                        .scroll_offsets
                        .entry(target.node_key.clone())
                        .or_insert(0.0);
                    *entry = (*entry - scroll_y).clamp(0.0, (*max_scroll_y).max(0.0));
                    return true;
                }
                false
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed =>
            {
                let Some(focused_key) = self.focused_node.clone() else {
                    return false;
                };
                let Some(target) = hit_targets.iter().find(|item| item.node_key == focused_key)
                else {
                    return false;
                };
                match &event.logical_key {
                    Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => match &target.kind
                    {
                        HitTargetKind::Button { on_click } => {
                            if let Some(action_def) = on_click {
                                self.emit_action_def(
                                    action_def,
                                    &target.screen_id,
                                    target.context_entity,
                                );
                            }
                            return true;
                        }
                        HitTargetKind::TextInput { on_submit, .. } => {
                            if matches!(event.logical_key, Key::Named(NamedKey::Enter)) {
                                if let Some(action_def) = on_submit {
                                    self.emit_action_def(
                                        action_def,
                                        &target.screen_id,
                                        target.context_entity,
                                    );
                                }
                                return true;
                            }
                        }
                        _ => {}
                    },
                    Key::Named(NamedKey::Backspace) => {
                        if let HitTargetKind::TextInput {
                            value_key,
                            on_change,
                            ..
                        } = &target.kind
                        {
                            let buf = self.text_buffers.entry(value_key.clone()).or_default();
                            buf.pop();
                            let value = buf.clone();
                            self.pending_actions.push(UiAction::SetState {
                                key: value_key.clone(),
                                value: serde_json::json!(value),
                            });
                            if let Some(action_def) = on_change {
                                self.emit_action_def(
                                    action_def,
                                    &target.screen_id,
                                    target.context_entity,
                                );
                            }
                            return true;
                        }
                    }
                    Key::Character(text) => {
                        if let HitTargetKind::TextInput {
                            value_key,
                            on_change,
                            ..
                        } = &target.kind
                        {
                            let buf = self.text_buffers.entry(value_key.clone()).or_default();
                            buf.push_str(text.as_str());
                            let value = buf.clone();
                            self.pending_actions.push(UiAction::SetState {
                                key: value_key.clone(),
                                value: serde_json::json!(value),
                            });
                            if let Some(action_def) = on_change {
                                self.emit_action_def(
                                    action_def,
                                    &target.screen_id,
                                    target.context_entity,
                                );
                            }
                            return true;
                        }
                    }
                    _ => {}
                }
                false
            }
            _ => false,
        }
    }

    fn emit_action_def(&mut self, action_def: &UiActionDef, screen_id: &str, context_entity: u64) {
        let action = match action_def {
            UiActionDef::OpenScreen { screen } => UiAction::OpenScreen {
                screen: screen.clone(),
            },
            UiActionDef::CloseScreen { screen } => UiAction::CloseScreen {
                screen: screen.clone(),
            },
            UiActionDef::ToggleScreen { screen } => UiAction::ToggleScreen {
                screen: screen.clone(),
            },
            UiActionDef::SetState { key, value } => UiAction::SetState {
                key: key.clone(),
                value: value.clone(),
            },
            UiActionDef::EngineCommand { command, arg } => UiAction::EngineCommand {
                command: command.clone(),
                arg: arg.clone(),
            },
            UiActionDef::EmitMessage {
                message,
                action,
                int_param,
                float_param,
            } => UiAction::EmitMessage {
                screen_id: screen_id.to_owned(),
                message: message.clone(),
                action: action.clone(),
                target_entity: context_entity,
                int_param: int_param.unwrap_or(0),
                float_param: float_param.unwrap_or(0.0),
            },
        };
        self.pending_actions.push(action);
    }
}

fn find_top_hit<'a>(
    hit_targets: &'a [HitTarget],
    pos: [f32; 2],
    scroll_only: bool,
) -> Option<&'a HitTarget> {
    hit_targets.iter().rev().find(|target| {
        if scroll_only && !matches!(target.kind, HitTargetKind::Scroll { .. }) {
            return false;
        }
        point_in_rect(pos, target.rect) && point_in_rect(pos, target.clip_rect)
    })
}

fn point_in_rect(pos: [f32; 2], rect: [f32; 4]) -> bool {
    pos[0] >= rect[0] && pos[1] >= rect[1] && pos[0] < rect[2] && pos[1] < rect[3]
}

fn compute_slider_value(x: f32, rect: [f32; 4], min: f64, max: f64, step: Option<f64>) -> f64 {
    let width = (rect[2] - rect[0]).max(1.0);
    let t = ((x - rect[0]) / width).clamp(0.0, 1.0) as f64;
    let raw = min + (max - min) * t;
    if let Some(step_size) = step
        && step_size > 0.0
    {
        return ((raw / step_size).round() * step_size).clamp(min, max);
    }
    raw.clamp(min, max)
}
