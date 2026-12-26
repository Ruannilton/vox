use vox_mod_sdk::{Component, Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Component)]
#[component(name = "core:torch_fuel")]
pub struct TorchFuel {
    pub remaining: f32,
    pub capacity: f32,
    pub burn_rate_per_tick: f32,
    pub low_fuel_threshold: f32,
    pub min_light_scale: f32,
    pub depleted_block_id: u32,
}

impl Default for TorchFuel {
    fn default() -> Self {
        Self {
            remaining: 3600.0f32,
            capacity: 3600.0f32,
            burn_rate_per_tick: 1.0f32,
            low_fuel_threshold: 0.25f32,
            min_light_scale: 0.2f32,
            depleted_block_id: 0u32,
        }
    }
}
