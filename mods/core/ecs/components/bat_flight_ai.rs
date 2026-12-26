use vox_mod_sdk::{Component, Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Component)]
#[component(name = "core:bat_flight_ai")]
pub struct FlightAi {
    pub target_altitude: f32,
    pub heading_yaw: f32,
    pub retarget_timer: f32,
    pub cruise_speed: f32,
    pub min_height: f32,
    pub max_height: f32,
    pub flap_phase: f32,
    pub mode: i32,
}

impl Default for FlightAi {
    fn default() -> Self {
        Self {
            target_altitude: 148.0f32,
            heading_yaw: 0.0f32,
            retarget_timer: 0.0f32,
            cruise_speed: 3.6f32,
            min_height: 3.0f32,
            max_height: 10.0f32,
            flap_phase: 0.0f32,
            mode: 1i32,
        }
    }
}
