use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Deserialize;
use thiserror::Error;
use tracing::{error, info, warn};
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

pub const EVENT_QUEUE_CAPACITY: usize = 4096;
const EVENTS_BUFFER_FLUSH_BYTES: usize = 32 * 1024;
const EVENTS_BUFFER_FLUSH_INTERVAL: Duration = Duration::from_millis(1000);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventType {
    KeyPress,
    KeyRelease,
    MouseMove,
    MouseButton,
    CloseRequested,
    TeleportTo,
    LookAt,
    AddBlock,
    RemoveBlock,
    Wait,
    Marker,
    WaitStreamingIdle,
    ToggleTelemetry,
    TelemetrySnapshot,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyPayload {
    pub key: i32,
    pub scancode: i32,
    pub duration: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MouseMovePayload {
    pub dx: f32,
    pub dy: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseButtonPayload {
    pub button: i32,
    pub press: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec3fPayload {
    pub vector: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vec3iPayload {
    pub vector: [i32; 3],
    pub block_id: u32,
}

pub const MARKER_NAME_MAX_BYTES: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaitPayload {
    pub seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkerPayload {
    pub name_bytes: [u8; MARKER_NAME_MAX_BYTES],
    pub name_len: u8,
}

impl MarkerPayload {
    pub fn from_name(name: &str) -> Self {
        let mut name_bytes = [0u8; MARKER_NAME_MAX_BYTES];
        let trimmed = name.as_bytes();
        let copy_len = trimmed.len().min(MARKER_NAME_MAX_BYTES);
        name_bytes[..copy_len].copy_from_slice(&trimmed[..copy_len]);
        Self {
            name_bytes,
            name_len: copy_len as u8,
        }
    }

    pub fn as_str(&self) -> &str {
        let len = (self.name_len as usize).min(MARKER_NAME_MAX_BYTES);
        std::str::from_utf8(&self.name_bytes[..len]).unwrap_or("")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventPayload {
    Key(KeyPayload),
    MouseMove(MouseMovePayload),
    MouseButton(MouseButtonPayload),
    Vec3f(Vec3fPayload),
    Vec3i(Vec3iPayload),
    Wait(WaitPayload),
    Marker(MarkerPayload),
    Empty,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub timestamp_seconds: f64,
    pub event_type: EventType,
    pub payload: EventPayload,
}

#[derive(Debug, Error)]
pub enum EventError {
    #[error("Arquivo de replay nao encontrado ou ilegivel: {path}")]
    ReplayReadFailed { path: PathBuf, source: io::Error },
    #[error("Replay {path}: JSON invalido na primeira linha")]
    InvalidFirstReplayLine { path: PathBuf },
}

#[derive(Deserialize)]
struct JsonEventLine {
    t: f64,
    #[serde(rename = "type")]
    event_type: String,
    key: Option<i32>,
    duration: Option<f64>,
    dx: Option<f64>,
    dy: Option<f64>,
    button: Option<i32>,
    action: Option<String>,
    position: Option<Vec<f64>>,
    target: Option<Vec<f64>>,
    block_id: Option<u32>,
    seconds: Option<f64>,
    name: Option<String>,
    timeout_seconds: Option<f64>,
}

pub struct EventBus {
    start_instant: Instant,
    queue: VecDeque<Event>,
    overflow_count: u64,
    overflow_warned: bool,
    pressed_keys: HashSet<i32>,
    scheduled_releases: HashMap<i32, f64>,
    record_enabled: bool,
    record_path: Option<PathBuf>,
    record_file: Option<File>,
    record_buffer: String,
    last_record_flush: Instant,
    replay_events: Vec<Event>,
    replay_cursor: usize,
    replay_hold_until: f64,
    waiting_streaming_idle_until: Option<f64>,
    replay_dispatched: u64,
    replay_skipped: u64,
    replay_finished: bool,
    exit_after_replay: bool,
    events_output_directory: PathBuf,
}

impl EventBus {
    pub fn new(
        record_enabled: bool,
        record_path: Option<PathBuf>,
        exit_after_replay: bool,
        events_output_directory: PathBuf,
    ) -> Self {
        let now = Instant::now();
        Self {
            start_instant: now,
            queue: VecDeque::with_capacity(EVENT_QUEUE_CAPACITY),
            overflow_count: 0,
            overflow_warned: false,
            pressed_keys: HashSet::new(),
            scheduled_releases: HashMap::new(),
            record_enabled,
            record_path,
            record_file: None,
            record_buffer: String::with_capacity(64 * 1024),
            last_record_flush: now,
            replay_events: Vec::new(),
            replay_cursor: 0,
            replay_hold_until: 0.0,
            waiting_streaming_idle_until: None,
            replay_dispatched: 0,
            replay_skipped: 0,
            replay_finished: false,
            exit_after_replay,
            events_output_directory,
        }
    }

    pub fn load_replay(&mut self, replay_path: &Path) -> Result<(), EventError> {
        let content =
            fs::read_to_string(replay_path).map_err(|source| EventError::ReplayReadFailed {
                path: replay_path.to_path_buf(),
                source,
            })?;

        let mut parsed_list = Vec::with_capacity(512);
        let mut first_content_line = true;
        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            match parse_event_line(line) {
                Some(parsed_event) => {
                    first_content_line = false;
                    parsed_list.push(parsed_event);
                }
                None => {
                    if first_content_line {
                        return Err(EventError::InvalidFirstReplayLine {
                            path: replay_path.to_path_buf(),
                        });
                    }
                    self.replay_skipped += 1;
                    warn!(
                        "Replay: linha invalida ou tipo desconhecido, pulando: {}",
                        line
                    );
                }
            }
        }

        parsed_list
            .sort_by(|left, right| left.timestamp_seconds.total_cmp(&right.timestamp_seconds));
        self.replay_events = parsed_list;
        self.replay_cursor = 0;
        self.replay_hold_until = 0.0;
        self.replay_dispatched = 0;
        self.replay_finished = false;

        info!(
            "Replay carregado: {} eventos, {} linhas puladas ({})",
            self.replay_events.len(),
            self.replay_skipped,
            replay_path.display()
        );
        Ok(())
    }

    pub fn reset_clock(&mut self) {
        self.start_instant = Instant::now();
        self.last_record_flush = self.start_instant;
        if self.record_enabled {
            self.open_recorder();
        }
    }

    pub fn time_now(&self) -> f64 {
        self.start_instant.elapsed().as_secs_f64()
    }

    pub fn push_now(&mut self, event_type: EventType, payload: EventPayload) {
        let timestamp_seconds = self.time_now();
        self.push_event(Event {
            timestamp_seconds,
            event_type,
            payload,
        });
    }

    pub fn is_pressed(&self, key: i32) -> bool {
        self.pressed_keys.contains(&key)
    }

    pub fn replay_event_count(&self) -> usize {
        self.replay_events.len()
    }

    pub fn replay_skipped_count(&self) -> u64 {
        self.replay_skipped
    }

    pub fn replay_is_finished(&self) -> bool {
        self.replay_finished
    }

    pub fn is_replay_active(&self) -> bool {
        !self.replay_events.is_empty() && !self.replay_finished
    }

    pub fn should_exit_after_replay(&self) -> bool {
        self.exit_after_replay && self.replay_finished
    }

    pub fn replay_feed(&mut self, current_time_seconds: f64) {
        self.replay_feed_with_streaming(current_time_seconds, true);
    }

    pub fn replay_feed_with_streaming(
        &mut self,
        current_time_seconds: f64,
        streaming_idle: bool,
    ) {
        if self.replay_events.is_empty() || self.replay_finished {
            return;
        }
        let _zone = vox_tracy::zone_span("replay_cursor");
        if let Some(deadline) = self.waiting_streaming_idle_until {
            if streaming_idle || current_time_seconds >= deadline {
                self.waiting_streaming_idle_until = None;
            } else {
                return;
            }
        }
        while self.replay_cursor < self.replay_events.len() {
            let event = self.replay_events[self.replay_cursor];
            if event.timestamp_seconds > current_time_seconds {
                break;
            }
            if event.timestamp_seconds < self.replay_hold_until
                && current_time_seconds < self.replay_hold_until
            {
                break;
            }
            self.replay_cursor += 1;
            self.replay_dispatched += 1;
            let now = self.time_now();
            self.push_event(Event {
                timestamp_seconds: now,
                event_type: event.event_type,
                payload: event.payload,
            });
            match event.payload {
                EventPayload::Wait(wait_payload) => {
                    if event.event_type == EventType::WaitStreamingIdle {
                        if !streaming_idle {
                            self.waiting_streaming_idle_until =
                                Some(current_time_seconds + wait_payload.seconds);
                            break;
                        }
                    } else {
                        self.replay_hold_until = event.timestamp_seconds + wait_payload.seconds;
                    }
                }
                EventPayload::Marker(marker_payload) => {
                    vox_tracy::message(&format!("phase:{}", marker_payload.as_str()));
                }
                _ => {}
            }
        }

        if self.replay_cursor >= self.replay_events.len() {
            self.replay_finished = true;
            let ignored_count = self.replay_events.len() - self.replay_cursor;
            info!(
                "REPLAY SUMMARY: despachados={}, pulados(linhas)={}, ignorados(aguardando)={}, duração={:.3}s",
                self.replay_dispatched, self.replay_skipped, ignored_count, current_time_seconds
            );
        }
    }

    pub fn drain(&mut self) -> Vec<Event> {
        let drain_time = self.time_now();

        let expired_keys: Vec<i32> = self
            .scheduled_releases
            .iter()
            .filter_map(|(&key, &until_time)| (until_time <= drain_time).then_some(key))
            .collect();
        for key in expired_keys {
            self.scheduled_releases.remove(&key);
            self.push_event(Event {
                timestamp_seconds: drain_time,
                event_type: EventType::KeyRelease,
                payload: EventPayload::Key(KeyPayload {
                    key,
                    scancode: 0,
                    duration: -1.0,
                }),
            });
        }

        if self.overflow_count > 0 && !self.overflow_warned {
            warn!(
                "Fila de eventos em overflow; {} eventos descartados",
                self.overflow_count
            );
            self.overflow_warned = true;
        }

        let _zone = vox_tracy::zone_span("drain");
        let mut drained = Vec::with_capacity(self.queue.len());
        while let Some(event) = self.queue.pop_front() {
            self.record_line(event);
            self.apply_key_state(event, drain_time);
            drained.push(event);
        }

        if self.record_enabled
            && self.record_file.is_some()
            && !self.record_buffer.is_empty()
            && (self.record_buffer.len() >= EVENTS_BUFFER_FLUSH_BYTES
                || self.last_record_flush.elapsed() >= EVENTS_BUFFER_FLUSH_INTERVAL)
        {
            self.flush_buffer(false);
        }

        drained
    }

    pub fn flush(&mut self) {
        self.flush_buffer(true);
    }

    pub fn clear_pressed_keys(&mut self) {
        self.pressed_keys.clear();
        self.scheduled_releases.clear();
    }

    pub fn pressed_keys(&self) -> &HashSet<i32> {
        &self.pressed_keys
    }

    fn push_event(&mut self, event: Event) {
        if self.queue.len() >= EVENT_QUEUE_CAPACITY {
            self.overflow_count += 1;
            return;
        }
        self.queue.push_back(event);
    }

    fn apply_key_state(&mut self, event: Event, drain_time: f64) {
        if let EventPayload::Key(key_payload) = event.payload {
            match event.event_type {
                EventType::KeyPress => {
                    self.pressed_keys.insert(key_payload.key);
                    if key_payload.duration >= 0.0 {
                        self.scheduled_releases
                            .insert(key_payload.key, drain_time + key_payload.duration);
                    }
                }
                EventType::KeyRelease => {
                    self.pressed_keys.remove(&key_payload.key);
                    self.scheduled_releases.remove(&key_payload.key);
                }
                _ => {}
            }
        }
    }

    fn record_line(&mut self, event: Event) {
        if self.record_file.is_none() {
            return;
        }
        let line = match event.payload {
            EventPayload::Key(payload) => {
                let key_name = glfw_key_name(payload.key);
                if payload.duration >= 0.0 {
                    format!(
                        "{{\"t\": {:.6}, \"type\": \"KeyPress\", \"key\": {}, \"key_name\": \"{}\", \"duration\": {:.3}}}\n",
                        event.timestamp_seconds, payload.key, key_name, payload.duration
                    )
                } else {
                    format!(
                        "{{\"t\": {:.6}, \"type\": \"{}\", \"key\": {}, \"key_name\": \"{}\"}}\n",
                        event.timestamp_seconds,
                        event_type_name(event.event_type),
                        payload.key,
                        key_name
                    )
                }
            }
            EventPayload::MouseMove(payload) => format!(
                "{{\"t\": {:.6}, \"type\": \"MouseMove\", \"dx\": {:.4}, \"dy\": {:.4}}}\n",
                event.timestamp_seconds, payload.dx, payload.dy
            ),
            EventPayload::MouseButton(payload) => {
                let action_name = if payload.press { "press" } else { "release" };
                format!(
                    "{{\"t\": {:.6}, \"type\": \"MouseButton\", \"button\": {}, \"action\": \"{}\"}}\n",
                    event.timestamp_seconds, payload.button, action_name
                )
            }
            EventPayload::Vec3f(payload) => {
                let field_name = if event.event_type == EventType::TeleportTo {
                    "position"
                } else {
                    "target"
                };
                format!(
                    "{{\"t\": {:.6}, \"type\": \"{}\", \"{}\": [{:.4}, {:.4}, {:.4}]}}\n",
                    event.timestamp_seconds,
                    event_type_name(event.event_type),
                    field_name,
                    payload.vector[0],
                    payload.vector[1],
                    payload.vector[2]
                )
            }
            EventPayload::Vec3i(payload) => {
                if event.event_type == EventType::AddBlock {
                    format!(
                        "{{\"t\": {:.6}, \"type\": \"AddBlock\", \"position\": [{}, {}, {}], \"block_id\": {}}}\n",
                        event.timestamp_seconds,
                        payload.vector[0],
                        payload.vector[1],
                        payload.vector[2],
                        payload.block_id
                    )
                } else {
                    format!(
                        "{{\"t\": {:.6}, \"type\": \"RemoveBlock\", \"position\": [{}, {}, {}]}}\n",
                        event.timestamp_seconds,
                        payload.vector[0],
                        payload.vector[1],
                        payload.vector[2]
                    )
                }
            }
            EventPayload::Wait(payload) => {
                if event.event_type == EventType::WaitStreamingIdle {
                    format!(
                        "{{\"t\": {:.6}, \"type\": \"WaitStreamingIdle\", \"timeout_seconds\": {:.3}}}\n",
                        event.timestamp_seconds, payload.seconds
                    )
                } else {
                    format!(
                        "{{\"t\": {:.6}, \"type\": \"Wait\", \"seconds\": {:.3}}}\n",
                        event.timestamp_seconds, payload.seconds
                    )
                }
            }
            EventPayload::Marker(payload) => format!(
                "{{\"t\": {:.6}, \"type\": \"Marker\", \"name\": \"{}\"}}\n",
                event.timestamp_seconds,
                payload.as_str()
            ),
            EventPayload::Empty => format!(
                "{{\"t\": {:.6}, \"type\": \"{}\"}}\n",
                event.timestamp_seconds,
                event_type_name(event.event_type)
            ),
        };
        self.record_buffer.push_str(&line);
    }

    fn flush_buffer(&mut self, force_disk_flush: bool) {
        if let Some(file) = self.record_file.as_mut() {
            if !self.record_buffer.is_empty() {
                let _ = file.write_all(self.record_buffer.as_bytes());
                self.record_buffer.clear();
            }
            if force_disk_flush {
                let _ = file.flush();
            }
        }
        self.last_record_flush = Instant::now();
    }

    fn open_recorder(&mut self) {
        let target_path = self.record_path.clone().unwrap_or_else(|| {
            self.events_output_directory
                .join(format!("events_{}.jsonl", std::process::id()))
        });
        if let Some(parent) = target_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match File::create(&target_path) {
            Ok(file) => {
                info!("Gravacao de eventos em {}", target_path.display());
                self.record_file = Some(file);
                self.record_path = Some(target_path);
            }
            Err(err) => {
                error!(
                    "Falha ao abrir arquivo de eventos {}: {}",
                    target_path.display(),
                    err
                );
                self.record_enabled = false;
            }
        }
    }
}

impl Drop for EventBus {
    fn drop(&mut self) {
        self.flush();
    }
}

pub fn winit_key_to_glfw(key: KeyCode) -> Option<i32> {
    match key {
        KeyCode::Space => Some(32),
        KeyCode::Digit0 => Some(48),
        KeyCode::Digit1 => Some(49),
        KeyCode::Digit2 => Some(50),
        KeyCode::Digit3 => Some(51),
        KeyCode::Digit4 => Some(52),
        KeyCode::Digit5 => Some(53),
        KeyCode::Digit6 => Some(54),
        KeyCode::Digit7 => Some(55),
        KeyCode::Digit8 => Some(56),
        KeyCode::Digit9 => Some(57),
        KeyCode::Numpad0 => Some(320),
        KeyCode::Numpad1 => Some(321),
        KeyCode::Numpad2 => Some(322),
        KeyCode::Numpad3 => Some(323),
        KeyCode::Numpad4 => Some(324),
        KeyCode::Numpad5 => Some(325),
        KeyCode::Numpad6 => Some(326),
        KeyCode::Numpad7 => Some(327),
        KeyCode::Numpad8 => Some(328),
        KeyCode::Numpad9 => Some(329),
        KeyCode::KeyA => Some(65),
        KeyCode::KeyB => Some(66),
        KeyCode::KeyC => Some(67),
        KeyCode::KeyD => Some(68),
        KeyCode::KeyE => Some(69),
        KeyCode::KeyF => Some(70),
        KeyCode::KeyG => Some(71),
        KeyCode::KeyH => Some(72),
        KeyCode::KeyI => Some(73),
        KeyCode::KeyJ => Some(74),
        KeyCode::KeyK => Some(75),
        KeyCode::KeyL => Some(76),
        KeyCode::KeyM => Some(77),
        KeyCode::KeyN => Some(78),
        KeyCode::KeyO => Some(79),
        KeyCode::KeyP => Some(80),
        KeyCode::KeyQ => Some(81),
        KeyCode::KeyR => Some(82),
        KeyCode::KeyS => Some(83),
        KeyCode::KeyT => Some(84),
        KeyCode::KeyU => Some(85),
        KeyCode::KeyV => Some(86),
        KeyCode::KeyW => Some(87),
        KeyCode::KeyX => Some(88),
        KeyCode::KeyY => Some(89),
        KeyCode::KeyZ => Some(90),
        KeyCode::Escape => Some(256),
        KeyCode::Enter => Some(257),
        KeyCode::Tab => Some(258),
        KeyCode::Backspace => Some(259),
        KeyCode::ArrowRight => Some(262),
        KeyCode::ArrowLeft => Some(263),
        KeyCode::ArrowDown => Some(264),
        KeyCode::ArrowUp => Some(265),
        KeyCode::F1 => Some(290),
        KeyCode::F2 => Some(291),
        KeyCode::F3 => Some(292),
        KeyCode::F4 => Some(293),
        KeyCode::F5 => Some(294),
        KeyCode::F6 => Some(295),
        KeyCode::F7 => Some(296),
        KeyCode::F8 => Some(297),
        KeyCode::F9 => Some(298),
        KeyCode::F10 => Some(299),
        KeyCode::F11 => Some(300),
        KeyCode::F12 => Some(301),
        KeyCode::ShiftLeft => Some(340),
        KeyCode::ControlLeft => Some(341),
        KeyCode::AltLeft => Some(342),
        KeyCode::ShiftRight => Some(344),
        KeyCode::ControlRight => Some(345),
        KeyCode::AltRight => Some(346),
        _ => None,
    }
}

pub fn winit_mouse_button_to_glfw(button: MouseButton) -> Option<i32> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Right => Some(1),
        MouseButton::Middle => Some(2),
        _ => None,
    }
}

pub fn glfw_key_name(key: i32) -> &'static str {
    match key {
        32 => "SPACE",
        48 => "0",
        49 => "1",
        50 => "2",
        51 => "3",
        52 => "4",
        53 => "5",
        54 => "6",
        55 => "7",
        56 => "8",
        57 => "9",
        65 => "a",
        66 => "b",
        67 => "c",
        68 => "d",
        69 => "e",
        70 => "f",
        71 => "g",
        72 => "h",
        73 => "i",
        74 => "j",
        75 => "k",
        76 => "l",
        77 => "m",
        78 => "n",
        79 => "o",
        80 => "p",
        81 => "q",
        82 => "r",
        83 => "s",
        84 => "t",
        85 => "u",
        86 => "v",
        87 => "w",
        88 => "x",
        89 => "y",
        90 => "z",
        256 => "ESC",
        257 => "ENTER",
        258 => "TAB",
        259 => "BACKSPACE",
        290 => "F1",
        291 => "F2",
        292 => "F3",
        293 => "F4",
        294 => "F5",
        295 => "F6",
        296 => "F7",
        297 => "F8",
        298 => "F9",
        299 => "F10",
        300 => "F11",
        301 => "F12",
        340 | 344 => "SHIFT",
        341 | 345 => "CTRL",
        342 | 346 => "ALT",
        _ => "?",
    }
}

fn parse_event_line(line: &str) -> Option<Event> {
    let json_item: JsonEventLine = serde_json::from_str(line).ok()?;
    let event_type = event_type_from_name(&json_item.event_type)?;
    let payload = match event_type {
        EventType::KeyPress | EventType::KeyRelease => {
            let key = json_item.key?;
            let duration = json_item.duration.unwrap_or(-1.0);
            EventPayload::Key(KeyPayload {
                key,
                scancode: 0,
                duration,
            })
        }
        EventType::MouseMove => EventPayload::MouseMove(MouseMovePayload {
            dx: json_item.dx? as f32,
            dy: json_item.dy? as f32,
        }),
        EventType::MouseButton => {
            let button = json_item.button?;
            let action = json_item.action.as_deref()?;
            let press = match action {
                "press" => true,
                "release" => false,
                _ => return None,
            };
            EventPayload::MouseButton(MouseButtonPayload { button, press })
        }
        EventType::TeleportTo | EventType::LookAt => {
            let values = if event_type == EventType::LookAt {
                json_item.target?
            } else {
                json_item.position?
            };
            if values.len() != 3 {
                return None;
            }
            EventPayload::Vec3f(Vec3fPayload {
                vector: [values[0] as f32, values[1] as f32, values[2] as f32],
            })
        }
        EventType::AddBlock | EventType::RemoveBlock => {
            let values = json_item.position?;
            if values.len() != 3 {
                return None;
            }
            let block_id = if event_type == EventType::AddBlock {
                let raw = json_item.block_id?;
                if raw == 0 || raw > 65535 {
                    return None;
                }
                raw
            } else {
                0
            };
            EventPayload::Vec3i(Vec3iPayload {
                vector: [values[0] as i32, values[1] as i32, values[2] as i32],
                block_id,
            })
        }
        EventType::Wait => {
            let seconds = json_item.seconds?;
            if seconds < 0.0 {
                return None;
            }
            EventPayload::Wait(WaitPayload { seconds })
        }
        EventType::WaitStreamingIdle => {
            let seconds = json_item.timeout_seconds.unwrap_or(10.0);
            if seconds < 0.0 {
                return None;
            }
            EventPayload::Wait(WaitPayload { seconds })
        }
        EventType::Marker => {
            let name = json_item.name.as_deref()?;
            if name.is_empty() || name.len() > MARKER_NAME_MAX_BYTES {
                return None;
            }
            EventPayload::Marker(MarkerPayload::from_name(name))
        }
        EventType::CloseRequested | EventType::ToggleTelemetry | EventType::TelemetrySnapshot => {
            EventPayload::Empty
        }
    };
    Some(Event {
        timestamp_seconds: json_item.t,
        event_type,
        payload,
    })
}

fn event_type_from_name(name: &str) -> Option<EventType> {
    match name {
        "KeyPress" => Some(EventType::KeyPress),
        "KeyRelease" => Some(EventType::KeyRelease),
        "MouseMove" => Some(EventType::MouseMove),
        "MouseButton" => Some(EventType::MouseButton),
        "CloseRequested" => Some(EventType::CloseRequested),
        "TeleportTo" => Some(EventType::TeleportTo),
        "LookAt" => Some(EventType::LookAt),
        "AddBlock" => Some(EventType::AddBlock),
        "RemoveBlock" => Some(EventType::RemoveBlock),
        "Wait" => Some(EventType::Wait),
        "Marker" => Some(EventType::Marker),
        "WaitStreamingIdle" => Some(EventType::WaitStreamingIdle),
        "ToggleTelemetry" => Some(EventType::ToggleTelemetry),
        "TelemetrySnapshot" => Some(EventType::TelemetrySnapshot),
        _ => None,
    }
}

fn event_type_name(event_type: EventType) -> &'static str {
    match event_type {
        EventType::KeyPress => "KeyPress",
        EventType::KeyRelease => "KeyRelease",
        EventType::MouseMove => "MouseMove",
        EventType::MouseButton => "MouseButton",
        EventType::CloseRequested => "CloseRequested",
        EventType::TeleportTo => "TeleportTo",
        EventType::LookAt => "LookAt",
        EventType::AddBlock => "AddBlock",
        EventType::RemoveBlock => "RemoveBlock",
        EventType::Wait => "Wait",
        EventType::Marker => "Marker",
        EventType::WaitStreamingIdle => "WaitStreamingIdle",
        EventType::ToggleTelemetry => "ToggleTelemetry",
        EventType::TelemetrySnapshot => "TelemetrySnapshot",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_smoke_and_benchmark_replays() {
        let smoke_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/e2e_vs34/fixtures/e2e_replay_smoke.jsonl");
        let mut bus = EventBus::new(false, None, true, PathBuf::from("."));
        bus.load_replay(&smoke_path)
            .expect("e2e_replay_smoke.jsonl deve carregar");
        assert!(bus.replay_event_count() > 0);
        assert_eq!(bus.replay_skipped_count(), 0);

        let benchmark_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.agents/skills/vox-performance-analysis/resources/benchmark_replay.jsonl");
        bus.load_replay(&benchmark_path)
            .expect("benchmark_replay.jsonl deve carregar");
        assert_eq!(bus.replay_event_count(), 149);
        assert_eq!(bus.replay_skipped_count(), 0);
    }

    #[test]
    fn marker_and_wait_streaming_idle_parse_and_gate() {
        let marker = parse_event_line(r#"{"t": 1.0, "type": "Marker", "name": "look_around"}"#)
            .expect("marker valido");
        assert_eq!(marker.event_type, EventType::Marker);
        match marker.payload {
            EventPayload::Marker(payload) => assert_eq!(payload.as_str(), "look_around"),
            _ => panic!("payload esperado: Marker"),
        }

        let wait = parse_event_line(
            r#"{"t": 2.0, "type": "WaitStreamingIdle", "timeout_seconds": 5.0}"#,
        )
        .expect("wait valido");
        assert_eq!(wait.event_type, EventType::WaitStreamingIdle);
        let temp_file = std::env::temp_dir().join("vox_events_marker_wait_test.jsonl");
        let _ = fs::remove_file(&temp_file);
        fs::write(
            &temp_file,
            "{\"t\": 0.0, \"type\": \"Marker\", \"name\": \"warmup\"}\n\
             {\"t\": 0.1, \"type\": \"WaitStreamingIdle\", \"timeout_seconds\": 5.0}\n\
             {\"t\": 0.2, \"type\": \"Marker\", \"name\": \"measure\"}\n",
        )
        .expect("gravar fixture");
        let mut bus = EventBus::new(false, None, false, PathBuf::from("."));
        bus.load_replay(&temp_file).expect("carregar fixture");
        bus.replay_feed_with_streaming(1.0, false);
        assert_eq!(bus.drain().len(), 2);
        assert!(bus.is_replay_active());
        bus.replay_feed_with_streaming(2.0, false);
        assert_eq!(bus.drain().len(), 0);
        bus.replay_feed_with_streaming(2.1, true);
        assert_eq!(bus.drain().len(), 1);
        assert!(!bus.is_replay_active());
        let _ = fs::remove_file(&temp_file);
    }

    #[test]
    fn winit_glfw_translation_and_recording_roundtrip() {
        assert_eq!(winit_key_to_glfw(KeyCode::KeyW), Some(87));
        assert_eq!(winit_key_to_glfw(KeyCode::Space), Some(32));
        assert_eq!(winit_key_to_glfw(KeyCode::F1), Some(290));
        assert_eq!(winit_key_to_glfw(KeyCode::Digit0), Some(48));
        assert_eq!(winit_key_to_glfw(KeyCode::Digit1), Some(49));
        assert_eq!(winit_key_to_glfw(KeyCode::Numpad0), Some(320));
        assert_eq!(winit_key_to_glfw(KeyCode::Numpad9), Some(329));
        assert_eq!(winit_mouse_button_to_glfw(MouseButton::Left), Some(0));

        let temp_file = std::env::temp_dir().join("vox_events_roundtrip_test.jsonl");
        let _ = fs::remove_file(&temp_file);
        {
            let mut bus = EventBus::new(true, Some(temp_file.clone()), false, PathBuf::from("."));
            bus.reset_clock();
            bus.push_now(
                EventType::KeyPress,
                EventPayload::Key(KeyPayload {
                    key: 87,
                    scancode: 0,
                    duration: 0.5,
                }),
            );
            bus.push_now(
                EventType::MouseMove,
                EventPayload::MouseMove(MouseMovePayload { dx: 1.5, dy: -0.5 }),
            );
            bus.push_now(EventType::CloseRequested, EventPayload::Empty);
            let drained = bus.drain();
            assert_eq!(drained.len(), 3);
            assert!(bus.is_pressed(87));
            bus.flush();
        }
        let mut replay_bus = EventBus::new(false, None, false, PathBuf::from("."));
        assert!(!replay_bus.is_replay_active());
        replay_bus
            .load_replay(&temp_file)
            .expect("arquivo gravado deve ser valido");
        assert!(replay_bus.is_replay_active());
        assert_eq!(replay_bus.replay_event_count(), 3);
        replay_bus.replay_feed(10_000.0);
        assert!(!replay_bus.is_replay_active());
        let _ = fs::remove_file(&temp_file);
    }
}
