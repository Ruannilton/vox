#[derive(Clone, Copy, Debug, Default)]
pub struct FrameEventActions {
    pub should_exit: bool,
    pub release_cursor: bool,
    pub toggle_fullscreen: bool,
    pub toggle_ui_mode: bool,
    pub toggle_selector_modal: bool,
    pub toggle_metrics: bool,
    pub toggle_restir_di: bool,
    pub toggle_hiz: bool,
    pub cycle_debug_light_mode: bool,
    pub toggle_torch: bool,
    pub toggle_telemetry: bool,
    pub take_telemetry_snapshot: bool,
    pub toggle_gi: bool,
    pub cycle_gi_debug_view: bool,
    pub marker: Option<crate::events::MarkerPayload>,
}
