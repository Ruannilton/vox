use serde::{Deserialize, Serialize};

use crate::style::{UiGradientDef, UiStyleDef};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UiBundle {
    pub screens: Vec<(String, String)>,
    pub styles: Vec<(String, String)>,
    pub patches: Vec<(String, String)>,
    pub textures: Vec<(String, Vec<u8>)>,
    pub fonts: Vec<(String, Vec<u8>)>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum UiLayer {
    #[default]
    Hud,
    Overlay,
    Modal,
    Tooltip,
    Debug,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FillDirection {
    #[default]
    LeftToRight,
    RightToLeft,
    BottomToTop,
    TopToBottom,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScrollAxis {
    #[default]
    Vertical,
    Horizontal,
    Both,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UiTransitionDef {
    #[serde(default = "default_transition_ms")]
    pub duration_ms: f32,
}

fn default_transition_ms() -> f32 {
    120.0
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UiScreenDef {
    pub id: String,
    #[serde(default)]
    pub layer: UiLayer,
    #[serde(default)]
    pub z_index: i32,
    #[serde(default)]
    pub blocks_input: bool,
    #[serde(default)]
    pub default_open: bool,
    pub root: UiNodeDef,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UiNodeDef {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub slot: Option<String>,
    #[serde(default)]
    pub order: i32,
    #[serde(flatten)]
    pub kind: UiNodeKind,
    #[serde(default)]
    pub classes: Vec<String>,
    #[serde(default)]
    pub style: UiStyleDef,
    #[serde(default)]
    pub hover_style: Option<UiStyleDef>,
    #[serde(default)]
    pub pressed_style: Option<UiStyleDef>,
    #[serde(default)]
    pub focused_style: Option<UiStyleDef>,
    #[serde(default)]
    pub disabled_style: Option<UiStyleDef>,
    #[serde(default)]
    pub visible_when: Option<String>,
    #[serde(default)]
    pub enabled_when: Option<String>,
    #[serde(default)]
    pub tooltip: Option<String>,
    #[serde(default)]
    pub transitions: Option<UiTransitionDef>,
    #[serde(default)]
    pub children: Vec<UiNodeDef>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiNodeKind {
    Box,
    Row,
    Column,
    Grid {
        columns: u32,
    },
    Text {
        text: String,
        #[serde(default)]
        font: Option<String>,
        #[serde(default)]
        font_size: Option<f32>,
        #[serde(default)]
        align: TextAlign,
        #[serde(default)]
        wrap: bool,
    },
    Image {
        #[serde(default)]
        texture: Option<String>,
        #[serde(default)]
        icon_binding: Option<String>,
        #[serde(default)]
        nine_slice: Option<[f32; 4]>,
        #[serde(default)]
        tint: Option<String>,
    },
    ProgressBar {
        value: String,
        #[serde(default)]
        min: Option<String>,
        #[serde(default)]
        max: Option<String>,
        #[serde(default)]
        fill_color: Option<String>,
        #[serde(default)]
        fill_gradient: Option<UiGradientDef>,
        #[serde(default)]
        direction: FillDirection,
    },
    Button {
        #[serde(default)]
        on_click: Option<UiActionDef>,
    },
    Toggle {
        value: String,
        #[serde(default)]
        on_change: Option<UiActionDef>,
    },
    Slider {
        value: String,
        min: f64,
        max: f64,
        #[serde(default)]
        step: Option<f64>,
        #[serde(default)]
        on_change: Option<UiActionDef>,
    },
    TextInput {
        value: String,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(default)]
        on_change: Option<UiActionDef>,
        #[serde(default)]
        on_submit: Option<UiActionDef>,
    },
    Scroll {
        #[serde(default)]
        axis: ScrollAxis,
        #[serde(default)]
        item_height: Option<f32>,
    },
    List {
        source: String,
        item_alias: String,
        template: Box<UiNodeDef>,
    },
    Spacer,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UiActionDef {
    OpenScreen {
        screen: String,
    },
    CloseScreen {
        screen: String,
    },
    ToggleScreen {
        screen: String,
    },
    SetState {
        key: String,
        value: serde_json::Value,
    },
    EngineCommand {
        command: String,
        #[serde(default)]
        arg: Option<String>,
    },
    EmitMessage {
        message: String,
        action: String,
        #[serde(default)]
        int_param: Option<i64>,
        #[serde(default)]
        float_param: Option<f32>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiAction {
    OpenScreen {
        screen: String,
    },
    CloseScreen {
        screen: String,
    },
    ToggleScreen {
        screen: String,
    },
    SetState {
        key: String,
        value: serde_json::Value,
    },
    EngineCommand {
        command: String,
        arg: Option<String>,
    },
    EmitMessage {
        screen_id: String,
        message: String,
        action: String,
        target_entity: u64,
        int_param: i64,
        float_param: f32,
    },
}
