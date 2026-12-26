use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::{App, Hsla, SharedString, px, rgb, rgba};

pub const COLOR_BG: u32 = 0x1B1D21;
pub const COLOR_SURFACE: u32 = 0x23262C;
pub const COLOR_RAISED: u32 = 0x2C3037;
pub const COLOR_RAISED_HOVER: u32 = 0x363B44;
pub const COLOR_FIELD: u32 = 0x17191D;
pub const COLOR_BORDER: u32 = 0x363B44;
pub const COLOR_CONTROL_BORDER: u32 = 0x454B56;
pub const COLOR_TEXT: u32 = 0xE8EAED;
pub const COLOR_MUTED: u32 = 0xA4ACB9;
pub const COLOR_ACCENT: u32 = 0xF2B544;
pub const COLOR_ACCENT_HOVER: u32 = 0xF6C361;
pub const COLOR_ACCENT_ACTIVE: u32 = 0xDFA232;
pub const COLOR_ON_ACCENT: u32 = 0x1B1D21;
pub const COLOR_SELECTION_BG: u32 = 0x43391F;
pub const COLOR_DANGER: u32 = 0xF07A72;
pub const COLOR_OK: u32 = 0x6CCB8B;
pub const COLOR_INFO: u32 = 0x6AA9FF;
pub const COLOR_SWATCH_BORDER: u32 = 0x6B7280;
pub const COLOR_GRID_MINOR: u32 = 0x20242B;
pub const COLOR_GRID_MAJOR: u32 = 0x2B303A;
pub const COLOR_SELECTION_BOX_FILL: u32 = 0xF2B54428;

pub const SPACE_1: f32 = 4.0;
pub const SPACE_2: f32 = 8.0;
pub const SPACE_3: f32 = 12.0;
pub const SPACE_4: f32 = 16.0;
pub const SPACE_6: f32 = 24.0;

pub const TOP_BAR_HEIGHT: f32 = 40.0;
pub const TOOLBAR_HEIGHT: f32 = 40.0;
pub const STATUS_BAR_HEIGHT: f32 = 24.0;
pub const CONTROL_HEIGHT: f32 = 28.0;
pub const DENSE_CONTROL_HEIGHT: f32 = 24.0;
pub const LIST_ROW_HEIGHT: f32 = 28.0;
pub const LIST_THUMB_SIZE: f32 = 20.0;
pub const RADIUS_CONTROL: f32 = 4.0;
pub const RADIUS_PANEL: f32 = 6.0;
pub const ICON_SIZE: f32 = 16.0;

pub const MIN_WINDOW_WIDTH: f32 = 1280.0;
pub const MIN_WINDOW_HEIGHT: f32 = 720.0;
pub const NAV_DEFAULT_WIDTH: f32 = 240.0;
pub const NAV_MIN_WIDTH: f32 = 200.0;
pub const NAV_MAX_WIDTH: f32 = 360.0;
pub const INSPECTOR_DEFAULT_WIDTH: f32 = 300.0;
pub const INSPECTOR_MIN_WIDTH: f32 = 280.0;
pub const INSPECTOR_MAX_WIDTH: f32 = 420.0;
pub const DOCK_DEFAULT_HEIGHT: f32 = 232.0;
pub const DOCK_MIN_HEIGHT: f32 = 160.0;
pub const DOCK_MAX_HEIGHT_RATIO: f32 = 0.40;

pub fn studio_bg() -> Hsla {
    rgb(COLOR_BG).into()
}

pub fn studio_surface() -> Hsla {
    rgb(COLOR_SURFACE).into()
}

pub fn studio_raised() -> Hsla {
    rgb(COLOR_RAISED).into()
}

pub fn studio_raised_hover() -> Hsla {
    rgb(COLOR_RAISED_HOVER).into()
}

pub fn studio_field() -> Hsla {
    rgb(COLOR_FIELD).into()
}

pub fn studio_border() -> Hsla {
    rgb(COLOR_BORDER).into()
}

pub fn studio_control_border() -> Hsla {
    rgb(COLOR_CONTROL_BORDER).into()
}

pub fn studio_text() -> Hsla {
    rgb(COLOR_TEXT).into()
}

pub fn studio_muted() -> Hsla {
    rgb(COLOR_MUTED).into()
}

pub fn studio_accent() -> Hsla {
    rgb(COLOR_ACCENT).into()
}

pub fn studio_accent_hover() -> Hsla {
    rgb(COLOR_ACCENT_HOVER).into()
}

pub fn studio_accent_active() -> Hsla {
    rgb(COLOR_ACCENT_ACTIVE).into()
}

pub fn studio_on_accent() -> Hsla {
    rgb(COLOR_ON_ACCENT).into()
}

pub fn studio_selection_bg() -> Hsla {
    rgb(COLOR_SELECTION_BG).into()
}

pub fn studio_danger() -> Hsla {
    rgb(COLOR_DANGER).into()
}

pub fn studio_ok() -> Hsla {
    rgb(COLOR_OK).into()
}

pub fn studio_info() -> Hsla {
    rgb(COLOR_INFO).into()
}

pub fn studio_swatch_border() -> Hsla {
    rgb(COLOR_SWATCH_BORDER).into()
}

pub fn studio_grid_minor() -> Hsla {
    rgb(COLOR_GRID_MINOR).into()
}

pub fn studio_grid_major() -> Hsla {
    rgb(COLOR_GRID_MAJOR).into()
}

pub fn studio_selection_box_fill() -> Hsla {
    rgba(COLOR_SELECTION_BOX_FILL).into()
}

pub fn apply_studio_theme(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);

    let installed_fonts = cx.text_system().all_font_names();
    let has_inter = installed_fonts
        .iter()
        .any(|name| name.eq_ignore_ascii_case("Inter"));
    let has_jetbrains_mono = installed_fonts
        .iter()
        .any(|name| name.eq_ignore_ascii_case("JetBrains Mono"));

    let current_ui_font = cx.theme().font_family.clone();
    let current_mono_font = cx.theme().mono_font_family.clone();

    let ui_font = if has_inter {
        SharedString::from("Inter")
    } else {
        current_ui_font
    };
    let mono_font = if has_jetbrains_mono {
        SharedString::from("JetBrains Mono")
    } else {
        current_mono_font
    };

    Theme::update(cx, |theme| {
        theme.font_family = ui_font;
        theme.mono_font_family = mono_font;
        theme.font_size = px(13.0);
        theme.mono_font_size = px(13.0);
        theme.radius = px(RADIUS_CONTROL);
        theme.radius_lg = px(RADIUS_PANEL);
        theme.focus_ring = true;

        theme.colors.background = studio_bg();
        theme.colors.foreground = studio_text();
        theme.colors.secondary = studio_surface();
        theme.colors.secondary_foreground = studio_text();
        theme.colors.secondary_hover = studio_raised_hover();
        theme.colors.secondary_active = studio_raised();
        theme.colors.sidebar = studio_surface();
        theme.colors.sidebar_foreground = studio_text();
        theme.colors.sidebar_border = studio_border();
        theme.colors.sidebar_accent = studio_selection_bg();
        theme.colors.sidebar_accent_foreground = studio_text();
        theme.colors.sidebar_primary = studio_accent();
        theme.colors.sidebar_primary_foreground = studio_on_accent();
        theme.colors.border = studio_border();
        theme.colors.input = studio_control_border();
        theme.colors.ring = studio_accent();
        theme.colors.caret = studio_accent();
        theme.colors.selection = studio_selection_bg();

        theme.colors.primary = studio_accent();
        theme.colors.primary_foreground = studio_on_accent();
        theme.colors.primary_hover = studio_accent_hover();
        theme.colors.primary_active = studio_accent_active();

        theme.colors.accent = studio_raised();
        theme.colors.accent_foreground = studio_text();
        theme.colors.muted = studio_raised();
        theme.colors.muted_foreground = studio_muted();

        theme.colors.button = studio_raised();
        theme.colors.button_foreground = studio_text();
        theme.colors.button_hover = studio_raised_hover();
        theme.colors.button_active = studio_surface();
        theme.colors.button_primary = studio_accent();
        theme.colors.button_primary_foreground = studio_on_accent();
        theme.colors.button_primary_hover = studio_accent_hover();
        theme.colors.button_primary_active = studio_accent_active();
        theme.colors.button_secondary = studio_raised();
        theme.colors.button_secondary_foreground = studio_text();
        theme.colors.button_secondary_hover = studio_raised_hover();
        theme.colors.button_secondary_active = studio_surface();
        theme.colors.button_danger = studio_danger();
        theme.colors.button_danger_foreground = studio_on_accent();
        theme.colors.button_danger_hover = studio_danger();
        theme.colors.button_danger_active = studio_danger();

        theme.colors.popover = studio_surface();
        theme.colors.popover_foreground = studio_text();
        theme.colors.list = studio_surface();
        theme.colors.list_hover = studio_raised();
        theme.colors.list_active = studio_selection_bg();
        theme.colors.list_active_border = studio_accent();
        theme.colors.list_head = studio_surface();
        theme.colors.list_even = studio_surface();
        theme.colors.list_highlight_foreground = studio_accent();

        theme.colors.tab_bar = studio_surface();
        theme.colors.tab = studio_surface();
        theme.colors.tab_foreground = studio_muted();
        theme.colors.tab_active = studio_surface();
        theme.colors.tab_active_foreground = studio_text();

        theme.colors.status_bar = studio_bg();
        theme.colors.status_bar_border = studio_border();
        theme.colors.title_bar = studio_surface();
        theme.colors.title_bar_border = studio_border();

        theme.colors.slider_bar = studio_accent();
        theme.colors.slider_thumb = studio_accent();
        theme.colors.progress_bar = studio_accent();

        theme.colors.danger = studio_danger();
        theme.colors.danger_foreground = studio_on_accent();
        theme.colors.danger_hover = studio_danger();
        theme.colors.danger_active = studio_danger();
        theme.colors.success = studio_ok();
        theme.colors.success_foreground = studio_on_accent();
        theme.colors.info = studio_info();
        theme.colors.info_foreground = studio_on_accent();
        theme.colors.warning = studio_accent();
        theme.colors.warning_foreground = studio_on_accent();
    });
}
