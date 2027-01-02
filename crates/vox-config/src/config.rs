use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use thiserror::Error;
use tracing::{info, warn};

use crate::ini_writer::replace_file;

pub const CONFIG_DEFAULT_PATH: &str = "vox.ini";
pub const ASSETS_DEFAULT_PACK_PATH: &str = "game.vpack";
pub const MAX_FRAMES_IN_FLIGHT: u32 = 4;
pub const MAX_LIGHT_JOBS_PER_FLUSH: u32 = 1024;
pub const BRICKS_PER_CHUNK: u64 = 1024;
pub const WORK_QUEUE_STATE_WORDS: u32 = 8;
pub const WORK_ITEM_CAPACITY_LIMIT: u64 = 1 << 20;
pub const COARSE_WORK_ITEM_CAPACITY_LIMIT: u64 = 1 << 19;
pub const HIZ_REJECTED_STATE_WORDS: u64 = 8;
pub const COARSE_REGIONS_PER_CHUNK: u64 = 64;
pub const COARSE_WORK_QUEUE_STATE_WORDS: u32 = 8;
pub const CLOUD_HEIGHT_DEFAULT: u32 = 288;
pub const CLOUD_HEIGHT_MIN: u32 = 64;
pub const CLOUD_HEIGHT_MAX: u32 = 1024;
pub const CLOUD_THICKNESS_DEFAULT: u32 = 16;
pub const CLOUD_THICKNESS_MIN: u32 = 4;
pub const CLOUD_THICKNESS_MAX: u32 = 32;
pub const CLOUD_COVERAGE_DEFAULT: u32 = 42;
pub const CLOUD_COVERAGE_MIN: u32 = 0;
pub const CLOUD_COVERAGE_MAX: u32 = 90;
pub const CLOUD_SPEED_DEFAULT: u32 = 72;
pub const CLOUD_SPEED_MIN: u32 = 0;
pub const CLOUD_SPEED_MAX: u32 = 600;
pub const SURFACE_CACHE_RAY_BUDGET_DEFAULT: u32 = 200_000;
pub const SURFACE_CACHE_RAY_BUDGET_MIN: u32 = 32_768;
pub const SURFACE_CACHE_RAY_BUDGET_MAX: u32 = 524_288;

pub const FLUID_SIM_HZ_DEFAULT: u32 = 20;
pub const FLUID_MAX_DENSE_PAGES_DEFAULT: u32 = 256;
pub const FLUID_GPU_SLOTS_DEFAULT: u32 = 256;
pub const FLUID_MICRO_PARTICLE_CAPACITY_DEFAULT: u32 = 65536;
pub const FLUID_ACTIVE_BRICK_BUDGET_DEFAULT: u32 = 4096;
pub const FLUID_UPLOAD_CHUNKS_PER_FRAME_DEFAULT: u32 = 8;

pub const SUBVOXEL_MAX_SHAPES_DEFAULT: u32 = 4096;
pub const SUBVOXEL_MAX_INSTANCES_DEFAULT: u32 = 32768;
pub const SUBVOXEL_RENDER_RADIUS_DEFAULT: u32 = 6;
pub const SUBVOXEL_EXACT_COLLIDER_REBUILD_BUDGET_DEFAULT: u32 = 4;

pub const SCHEDULER_BACKGROUND_WORKERS_DEFAULT: u32 = 0;
pub const SCHEDULER_BACKGROUND_WORKERS_MAX: u32 = 8;
pub const SCHEDULER_WIND_INTERVAL_TICKS_DEFAULT: u32 = 30;
pub const SCHEDULER_WIND_INTERVAL_TICKS_MAX: u32 = 600;
pub const SCHEDULER_WIND_PAGES_PER_TICK_DEFAULT: u32 = 8;
pub const SCHEDULER_WIND_PAGES_PER_TICK_MAX: u32 = 64;
pub const SCHEDULER_FLUID_INTERVAL_TICKS_DEFAULT: u32 = 3;
pub const SCHEDULER_FLUID_INTERVAL_TICKS_MAX: u32 = 60;
pub const SCHEDULER_FLUID_AUDIT_INTERVAL_TICKS_DEFAULT: u32 = 15;
pub const SCHEDULER_FLUID_AUDIT_INTERVAL_TICKS_MAX: u32 = 600;
pub const SCHEDULER_FLUID_SUBSTEPS_PER_TICK_DEFAULT: u32 = 4;
pub const SCHEDULER_FLUID_SUBSTEPS_PER_TICK_MAX: u32 = 8;
pub const SCHEDULER_BIOME_MAP_INTERVAL_TICKS_DEFAULT: u32 = 1;
pub const SCHEDULER_BIOME_MAP_INTERVAL_TICKS_MAX: u32 = 60;
pub const SCHEDULER_BIOME_TILES_PER_STEP_DEFAULT: u32 = 1;
pub const SCHEDULER_BIOME_TILES_PER_STEP_MAX: u32 = 16;
pub const SCHEDULER_COLLIDER_INTERVAL_TICKS_DEFAULT: u32 = 1;
pub const SCHEDULER_COLLIDER_INTERVAL_TICKS_MAX: u32 = 30;
pub const SCHEDULER_COLLIDER_DISPATCH_BUDGET_DEFAULT: u32 = 4;
pub const SCHEDULER_COLLIDER_DISPATCH_BUDGET_MAX: u32 = 16;
pub const SCHEDULER_HYDROLOGY_INTERVAL_TICKS_DEFAULT: u32 = 1;
pub const SCHEDULER_HYDROLOGY_INTERVAL_TICKS_MAX: u32 = 60;
pub const SCHEDULER_HYDROLOGY_ROWS_PER_BAND_DEFAULT: u32 = 8;
pub const SCHEDULER_HYDROLOGY_ROWS_PER_BAND_MIN: u32 = 4;
pub const SCHEDULER_HYDROLOGY_ROWS_PER_BAND_MAX: u32 = 64;
pub const SCHEDULER_LARGE_AREAS_INTERVAL_TICKS_DEFAULT: u32 = 1;
pub const SCHEDULER_LARGE_AREAS_INTERVAL_TICKS_MAX: u32 = 60;
pub const SCHEDULER_CHUNK_TICKER_INTERVAL_TICKS_DEFAULT: u32 = 3;
pub const SCHEDULER_CHUNK_TICKER_INTERVAL_TICKS_MAX: u32 = 60;

const SUBVOXEL_SLOT_GPU_BYTES: u64 = 10_768;
const SUBVOXEL_HASH_CAPACITY: u64 = 65_536;

pub const AUTOSAVE_MINUTES_DEFAULT: u32 = 5;
pub const AUTOSAVE_MINUTES_MAX: u32 = 60;
pub const AUDIO_VOLUME_PERCENT_MAX: u32 = 100;
pub const WORLD_DAY_LENGTH_MINUTES_DEFAULT: u32 = 20;
pub const WORLD_DAY_LENGTH_MINUTES_MIN: u32 = 5;
pub const WORLD_DAY_LENGTH_MINUTES_MAX: u32 = 120;

const SURFACE_CACHE_PERSISTENT_ESTIMATE_BYTES: u64 = 26_738_688;

const MIRROR_PAGE_FACTOR_NUMERATOR: u64 = 3;
const MIRROR_PAGE_FACTOR_DENOMINATOR: u64 = 2;
const MIRROR_MIN_SIMULATED_CHUNKS: u64 = 27;
const CONFIG_BUDGET_MARGIN_NUMERATOR: u64 = 9;
const CONFIG_BUDGET_MARGIN_DENOMINATOR: u64 = 10;
const TEXTURE_ANISOTROPY_MIN: u32 = 1;
const TEXTURE_ANISOTROPY_MAX: u32 = 16;
const TEXTURE_LOD_BIAS_MIN: f32 = -2.0;
const TEXTURE_LOD_BIAS_MAX: f32 = 2.0;
const TEXTURE_MAX_MIP_LEVELS_MAX: u32 = 9;
const CONFIG_PACK_PATH_MAX_BYTES: usize = 512;
const RENDER_SCALE_PERCENT_MIN: u32 = 50;
const RENDER_SCALE_PERCENT_MAX: u32 = 100;
const VISION_LIMIT_MIN: u32 = 4;
const VISION_LIMIT_MAX: u32 = 25;
const VISION_LIMIT_GENERATION_MARGIN: u32 = 2;
const VISION_LIMIT_UNLOAD_MARGIN: u32 = 3;
const VISION_LIMIT_FULL_DETAIL_MARGIN: u32 = 2;
const VISION_LIMIT_COARSE_MARGIN: u32 = 6;
const VISION_LIMIT_COARSE_UNLOAD_MARGIN: u32 = 8;
const MEBIBYTE: u64 = 1024 * 1024;
const DISCRETE_LOW_MINIMUM_BUDGET_BYTES: u64 = 1536 * MEBIBYTE;
const DISCRETE_MEDIUM_MINIMUM_BUDGET_BYTES: u64 = 2560 * MEBIBYTE;
const DISCRETE_HIGH_MINIMUM_BUDGET_BYTES: u64 = 3072 * MEBIBYTE;
const DISCRETE_HIGH_GI_MINIMUM_BUDGET_BYTES: u64 = 7168 * MEBIBYTE;
const DISCRETE_ULTRA_MINIMUM_BUDGET_BYTES: u64 = 11264 * MEBIBYTE;
const SHARED_MEMORY_LOW_MINIMUM_BUDGET_BYTES: u64 = 1536 * MEBIBYTE;
pub(crate) const RENDER_QUALITY_PRESETS: [RenderQualityPreset; 7] = [
    RenderQualityPreset::Unlit,
    RenderQualityPreset::Light,
    RenderQualityPreset::Low,
    RenderQualityPreset::Medium,
    RenderQualityPreset::High,
    RenderQualityPreset::HighGi,
    RenderQualityPreset::Ultra,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AcousticQuality {
    Off,
    Occlusion,
    #[default]
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioConfig {
    pub master: u32,
    pub ambience: u32,
    pub effects: u32,
    pub mobs: u32,
    pub music: u32,
    pub ui: u32,
    pub quality: AcousticQuality,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureFilterMode {
    Trilinear,
    NearestMipLinear,
    Nearest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightingMode {
    Unlit,
    Lit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowMode {
    Off,
    SunOnly,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AoMode {
    Off,
    VoxelCorner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectLightMode {
    Off,
    GridDirect,
    RestirDi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiMode {
    Off,
    WavefrontPtRestirGi,
    SurfaceCacheGi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceCacheFilterMode {
    Bilinear,
    Nearest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudMode {
    Off,
    Simple,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleMode {
    Off,
    Low,
    Full,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GeometryPipelinePreference {
    #[default]
    Auto,
    MeshShader,
    Compute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderQualityPreset {
    Unlit,
    Light,
    Low,
    Medium,
    High,
    HighGi,
    Ultra,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GiQuality {
    Full,
    Reduced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicsDeviceKind {
    Discrete,
    Integrated,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderQualityProfile {
    pub features: RenderFeatureSettings,
    pub render_scale_percent: u32,
    pub shadow_distance: u32,
    pub vision_limit: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StreamingDistances {
    pub(crate) radius_vision: u32,
    pub(crate) radius_generation: u32,
    pub(crate) radius_unload: u32,
    pub(crate) shadow_distance: u32,
    pub(crate) path_tracing_radius: u32,
    pub(crate) lod_radius_full: u32,
    pub(crate) lod_radius_coarse: u32,
    pub(crate) lod_radius_coarse_unload: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamingPoolSignature {
    pub radius_vision: u32,
    pub radius_generation: u32,
    pub radius_unload: u32,
    pub radius_simulation: u32,
    pub full_radius_vision: u32,
    pub full_radius_generation: u32,
    pub full_radius_unload: u32,
    pub lod_radius_full: u32,
    pub lod_radius_coarse: u32,
    pub lod_radius_coarse_unload: u32,
    pub light_radius: u32,
    pub light_unload_radius: u32,
    pub resident_slots: u32,
    pub visible_capacity: u32,
    pub work_queue_slot_words: u32,
    pub mirror_pages: u32,
    pub mirror_ring_slots: u32,
    pub coarse_resident_slots: u32,
    pub coarse_visible_capacity: u32,
    pub coarse_work_queue_slot_words: u32,
    pub light_resident_slots: u32,
    pub hydrology_window_side: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamingReconfigRequest {
    pub vision_limit: Option<u32>,
    pub radius_vision: Option<u32>,
    pub radius_generation: Option<u32>,
    pub radius_unload: Option<u32>,
    pub radius_simulation: Option<u32>,
    pub shadow_distance: Option<u32>,
    pub path_tracing_radius: Option<u32>,
    pub lod_radius_full: Option<u32>,
    pub lod_radius_coarse: Option<u32>,
    pub lod_radius_coarse_unload: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderFeatureSettings {
    pub lighting_mode: LightingMode,
    pub shadow_mode: ShadowMode,
    pub ao_mode: AoMode,
    pub direct_light_mode: DirectLightMode,
    pub gi_mode: GiMode,
    pub gi_bounce_shadows: bool,
    pub surface_cache_filter: SurfaceCacheFilterMode,
    pub gi_quality: GiQuality,
    pub clouds: CloudMode,
    pub ground_fog: bool,
    pub particles: ParticleMode,
}

impl Default for RenderFeatureSettings {
    fn default() -> Self {
        Self {
            lighting_mode: LightingMode::Lit,
            shadow_mode: ShadowMode::Full,
            ao_mode: AoMode::VoxelCorner,
            direct_light_mode: DirectLightMode::RestirDi,
            gi_mode: GiMode::WavefrontPtRestirGi,
            gi_bounce_shadows: true,
            surface_cache_filter: SurfaceCacheFilterMode::Bilinear,
            gi_quality: GiQuality::Full,
            clouds: CloudMode::Full,
            ground_fog: true,
            particles: ParticleMode::Full,
        }
    }
}

impl RenderQualityProfile {
    pub fn from_preset(preset: RenderQualityPreset) -> Self {
        let (render_scale_percent, shadow_distance, vision_limit) = match preset {
            RenderQualityPreset::Unlit => (75, 4, 10),
            RenderQualityPreset::Light => (75, 4, 8),
            RenderQualityPreset::Low => (100, 4, 10),
            RenderQualityPreset::Medium => (100, 4, 12),
            RenderQualityPreset::High
            | RenderQualityPreset::HighGi
            | RenderQualityPreset::Ultra => (100, 6, 0),
        };
        Self {
            features: RenderFeatureSettings::from_preset(preset),
            render_scale_percent,
            shadow_distance,
            vision_limit,
        }
    }
}

impl GeometryPipelinePreference {
    pub const ALL: [Self; 3] = [Self::Auto, Self::MeshShader, Self::Compute];

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|preference| preference.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::MeshShader => "mesh_shader",
            Self::Compute => "compute",
        }
    }
}

impl RenderFeatureSettings {
    pub fn is_lit(&self) -> bool {
        self.lighting_mode == LightingMode::Lit
    }

    pub fn sun_shadows_active(&self) -> bool {
        self.is_lit() && matches!(self.shadow_mode, ShadowMode::SunOnly | ShadowMode::Full)
    }

    pub fn entity_shadows_active(&self) -> bool {
        self.is_lit() && self.shadow_mode == ShadowMode::Full
    }

    pub fn voxel_ao_active(&self) -> bool {
        self.is_lit() && self.ao_mode == AoMode::VoxelCorner
    }

    pub fn sky_exposure_active(&self) -> bool {
        self.voxel_ao_active()
    }

    pub fn clouds_active(&self) -> bool {
        self.clouds != CloudMode::Off
    }

    pub fn cloud_shadows_active(&self) -> bool {
        self.is_lit() && self.clouds == CloudMode::Full
    }

    pub fn particles_active(&self) -> bool {
        self.particles != ParticleMode::Off
    }

    pub fn direct_grid_active(&self) -> bool {
        self.is_lit() && self.direct_light_mode == DirectLightMode::GridDirect
    }

    pub fn direct_restir_active(&self) -> bool {
        self.is_lit() && self.direct_light_mode == DirectLightMode::RestirDi
    }

    pub fn gi_wavefront_restir_active(&self) -> bool {
        self.is_lit() && self.gi_mode == GiMode::WavefrontPtRestirGi
    }

    pub fn gi_surface_cache_active(&self) -> bool {
        self.is_lit() && self.gi_mode == GiMode::SurfaceCacheGi
    }

    pub fn gi_active(&self) -> bool {
        self.gi_wavefront_restir_active() || self.gi_surface_cache_active()
    }

    pub fn gi_bounce_shadows_active(&self) -> bool {
        self.gi_active() && self.gi_bounce_shadows
    }

    pub fn needs_light_grid(&self) -> bool {
        self.direct_grid_active() || self.direct_restir_active() || self.gi_active()
    }

    pub fn composite_variant(&self) -> usize {
        if !self.is_lit() {
            0
        } else if self.sun_shadows_active()
            || (self.direct_grid_active() && self.entity_shadows_active())
        {
            2
        } else {
            1
        }
    }

    pub fn topology_signature(&self) -> u32 {
        // bits 0 = needs_light_grid | 1 = direct_grid | 2 = direct_restir | 3 = gi_wavefront_restir | 4 = gi_bounce_shadows | 5 = gi_surface_cache | 6 = sky_exposure | 7 = clouds | 8 = particles | 9 = particles_full
        let mut signature = 0u32;
        if self.needs_light_grid() {
            signature |= 1 << 0;
        }
        if self.direct_grid_active() {
            signature |= 1 << 1;
        }
        if self.direct_restir_active() {
            signature |= 1 << 2;
        }
        if self.gi_wavefront_restir_active() {
            signature |= 1 << 3;
        }
        if self.gi_bounce_shadows_active() {
            signature |= 1 << 4;
        }
        if self.gi_surface_cache_active() {
            signature |= 1 << 5;
        }
        if self.sky_exposure_active() {
            signature |= 1 << 6;
        }
        if self.clouds_active() {
            signature |= 1 << 7;
        }
        if self.particles_active() {
            signature |= 1 << 8;
        }
        if self.particles == ParticleMode::Full {
            signature |= 1 << 9;
        }
        signature
    }

    pub fn effective_path_tracing_radius(&self, config: &Config) -> u32 {
        if !self.gi_active() {
            return 0;
        }
        let max_radius = config.full_radius_vision.max(1);
        if config.path_tracing_radius > 0 {
            config.path_tracing_radius.min(max_radius)
        } else {
            4u32.min(max_radius).max(1)
        }
    }

    fn from_preset(preset: RenderQualityPreset) -> Self {
        match preset {
            RenderQualityPreset::Unlit => Self {
                lighting_mode: LightingMode::Unlit,
                shadow_mode: ShadowMode::Off,
                ao_mode: AoMode::Off,
                direct_light_mode: DirectLightMode::Off,
                gi_mode: GiMode::Off,
                gi_bounce_shadows: false,
                surface_cache_filter: SurfaceCacheFilterMode::Bilinear,
                gi_quality: GiQuality::Full,
                clouds: CloudMode::Off,
                ground_fog: false,
                particles: ParticleMode::Off,
            },
            RenderQualityPreset::Light => Self {
                clouds: CloudMode::Off,
                particles: ParticleMode::Off,
                ..Self::from_preset(RenderQualityPreset::Low)
            },
            RenderQualityPreset::Low => Self {
                lighting_mode: LightingMode::Lit,
                shadow_mode: ShadowMode::Off,
                ao_mode: AoMode::VoxelCorner,
                direct_light_mode: DirectLightMode::GridDirect,
                gi_mode: GiMode::Off,
                gi_bounce_shadows: false,
                surface_cache_filter: SurfaceCacheFilterMode::Bilinear,
                gi_quality: GiQuality::Full,
                clouds: CloudMode::Simple,
                ground_fog: true,
                particles: ParticleMode::Low,
            },
            RenderQualityPreset::Medium => Self {
                lighting_mode: LightingMode::Lit,
                shadow_mode: ShadowMode::SunOnly,
                ao_mode: AoMode::VoxelCorner,
                direct_light_mode: DirectLightMode::GridDirect,
                gi_mode: GiMode::Off,
                gi_bounce_shadows: false,
                surface_cache_filter: SurfaceCacheFilterMode::Bilinear,
                gi_quality: GiQuality::Full,
                clouds: CloudMode::Full,
                ground_fog: true,
                particles: ParticleMode::Full,
            },
            RenderQualityPreset::High => Self {
                lighting_mode: LightingMode::Lit,
                shadow_mode: ShadowMode::Full,
                ao_mode: AoMode::VoxelCorner,
                direct_light_mode: DirectLightMode::RestirDi,
                gi_mode: GiMode::Off,
                gi_bounce_shadows: false,
                surface_cache_filter: SurfaceCacheFilterMode::Bilinear,
                gi_quality: GiQuality::Full,
                clouds: CloudMode::Full,
                ground_fog: true,
                particles: ParticleMode::Full,
            },
            RenderQualityPreset::HighGi => Self {
                gi_mode: GiMode::SurfaceCacheGi,
                gi_bounce_shadows: true,
                ..Self::from_preset(RenderQualityPreset::High)
            },
            RenderQualityPreset::Ultra => Self {
                lighting_mode: LightingMode::Lit,
                shadow_mode: ShadowMode::Full,
                ao_mode: AoMode::VoxelCorner,
                direct_light_mode: DirectLightMode::RestirDi,
                gi_mode: GiMode::WavefrontPtRestirGi,
                gi_bounce_shadows: true,
                surface_cache_filter: SurfaceCacheFilterMode::Bilinear,
                gi_quality: GiQuality::Full,
                clouds: CloudMode::Full,
                ground_fog: true,
                particles: ParticleMode::Full,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub radius_vision: u32,
    pub radius_generation: u32,
    pub radius_unload: u32,
    pub radius_simulation: u32,
    pub shadow_distance: u32,
    pub path_tracing_radius: u32,
    pub light_max_jobs_per_frame: u32,
    pub lod_radius_full: u32,
    pub lod_radius_coarse: u32,
    pub lod_radius_coarse_unload: u32,
    pub lod_transition_ms: u32,
    pub lod_hysteresis_half_chunks: u32,
    pub chunks_per_batch: u32,
    pub batches_in_flight: u32,
    pub frames_in_flight: u32,
    pub texture_mipmaps: bool,
    pub texture_filter: TextureFilterMode,
    pub texture_anisotropy: u32,
    pub texture_lod_bias: f32,
    pub texture_max_mip_levels: u32,
    pub occlusion_hiz: bool,
    pub lighting_direct_restir: bool,
    pub legacy_block_light: bool,
    pub render_features: RenderFeatureSettings,
    pub geometry_pipeline: GeometryPipelinePreference,
    pub(crate) mesh_shader_available: bool,
    pub render_scale_percent: u32,
    pub vision_limit: u32,
    pub auto_fit_memory: bool,
    pub quality_selected_by_player: bool,
    pub(crate) applied_vision_limit: u32,
    pub(crate) memory_fit_limit: u32,
    pub(crate) requested_distances: StreamingDistances,
    pub surface_cache_ray_budget: u32,
    pub max_light_instances: u32,
    pub full_radius_vision: u32,
    pub full_radius_generation: u32,
    pub full_radius_unload: u32,
    pub light_radius: u32,
    pub light_unload_radius: u32,
    pub light_resident_slots: u32,
    pub visible_capacity: u32,
    pub resident_slots: u32,
    pub scratch_chunks: u32,
    pub mirror_pages: u32,
    pub mirror_ring_slots: u32,
    pub work_item_capacity: u32,
    pub work_queue_slot_words: u32,
    pub coarse_visible_capacity: u32,
    pub coarse_resident_slots: u32,
    pub coarse_work_item_capacity: u32,
    pub coarse_work_queue_slot_words: u32,
    pub provisioned_device_bytes: u64,
    pub pack_path: String,
    pub telemetry_hardware_counters: bool,
    pub fluids_enabled: bool,
    pub fluid_sim_hz: u32,
    pub fluid_max_dense_pages: u32,
    pub fluid_gpu_slots: u32,
    pub fluid_micro_particle_capacity: u32,
    pub fluid_active_brick_budget_per_tick: u32,
    pub fluid_upload_chunks_per_frame: u32,
    pub subvoxel_max_shapes: u32,
    pub subvoxel_max_instances: u32,
    pub subvoxel_render_radius: u32,
    pub subvoxel_exact_collider_rebuild_budget: u32,
    pub autosave_minutes: u32,
    pub audio: AudioConfig,
    pub world_day_length_minutes: u32,
    pub world_fixed_time: Option<f32>,
    pub cloud_height: u32,
    pub cloud_thickness: u32,
    pub cloud_coverage: u32,
    pub cloud_speed: u32,
    pub wind_push: bool,
    pub scheduler: SimulationSchedulerConfig,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedulerPreset {
    Performance,
    Balanced,
    HighFidelity,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimulationSchedulerConfig {
    pub background_workers: u32,
    pub wind_interval_ticks: u32,
    pub wind_pages_per_tick: u32,
    pub fluid_interval_ticks: u32,
    pub fluid_audit_interval_ticks: u32,
    pub fluid_substeps_per_tick: u32,
    pub biome_map_interval_ticks: u32,
    pub biome_tiles_per_step: u32,
    pub collider_interval_ticks: u32,
    pub collider_dispatch_budget: u32,
    pub hydrology_interval_ticks: u32,
    pub hydrology_settlement_rows_per_band: u32,
    pub large_areas_interval_ticks: u32,
    pub chunk_ticker_interval_ticks: u32,
}

impl Default for SimulationSchedulerConfig {
    fn default() -> Self {
        Self::for_preset(SchedulerPreset::Balanced)
    }
}

impl SimulationSchedulerConfig {
    pub fn for_preset(preset: SchedulerPreset) -> Self {
        match preset {
            SchedulerPreset::Performance => Self {
                background_workers: 2,
                wind_interval_ticks: 60,
                wind_pages_per_tick: 4,
                fluid_interval_ticks: 6,
                fluid_audit_interval_ticks: 30,
                fluid_substeps_per_tick: 2,
                biome_map_interval_ticks: 4,
                biome_tiles_per_step: 1,
                collider_interval_ticks: 2,
                collider_dispatch_budget: 2,
                hydrology_interval_ticks: 4,
                hydrology_settlement_rows_per_band: 8,
                large_areas_interval_ticks: 4,
                chunk_ticker_interval_ticks: 6,
            },
            SchedulerPreset::Balanced => Self {
                background_workers: SCHEDULER_BACKGROUND_WORKERS_DEFAULT,
                wind_interval_ticks: SCHEDULER_WIND_INTERVAL_TICKS_DEFAULT,
                wind_pages_per_tick: SCHEDULER_WIND_PAGES_PER_TICK_DEFAULT,
                fluid_interval_ticks: SCHEDULER_FLUID_INTERVAL_TICKS_DEFAULT,
                fluid_audit_interval_ticks: SCHEDULER_FLUID_AUDIT_INTERVAL_TICKS_DEFAULT,
                fluid_substeps_per_tick: SCHEDULER_FLUID_SUBSTEPS_PER_TICK_DEFAULT,
                biome_map_interval_ticks: SCHEDULER_BIOME_MAP_INTERVAL_TICKS_DEFAULT,
                biome_tiles_per_step: SCHEDULER_BIOME_TILES_PER_STEP_DEFAULT,
                collider_interval_ticks: SCHEDULER_COLLIDER_INTERVAL_TICKS_DEFAULT,
                collider_dispatch_budget: SCHEDULER_COLLIDER_DISPATCH_BUDGET_DEFAULT,
                hydrology_interval_ticks: SCHEDULER_HYDROLOGY_INTERVAL_TICKS_DEFAULT,
                hydrology_settlement_rows_per_band: SCHEDULER_HYDROLOGY_ROWS_PER_BAND_DEFAULT,
                large_areas_interval_ticks: SCHEDULER_LARGE_AREAS_INTERVAL_TICKS_DEFAULT,
                chunk_ticker_interval_ticks: SCHEDULER_CHUNK_TICKER_INTERVAL_TICKS_DEFAULT,
            },
            SchedulerPreset::HighFidelity => Self {
                background_workers: 6,
                wind_interval_ticks: 15,
                wind_pages_per_tick: 16,
                fluid_interval_ticks: 1,
                fluid_audit_interval_ticks: 10,
                fluid_substeps_per_tick: 4,
                biome_map_interval_ticks: 1,
                biome_tiles_per_step: 2,
                collider_interval_ticks: 1,
                collider_dispatch_budget: 8,
                hydrology_interval_ticks: 1,
                hydrology_settlement_rows_per_band: 16,
                large_areas_interval_ticks: 1,
                chunk_ticker_interval_ticks: 1,
            },
        }
    }

    pub fn detect_preset(&self) -> Option<SchedulerPreset> {
        [
            SchedulerPreset::Performance,
            SchedulerPreset::Balanced,
            SchedulerPreset::HighFidelity,
        ]
        .into_iter()
        .find(|&preset| *self == Self::for_preset(preset))
    }

    pub fn apply_preset(&mut self, preset: SchedulerPreset) {
        *self = Self::for_preset(preset);
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("{0}")]
    Invalid(String),
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            master: 80,
            ambience: 80,
            effects: 100,
            mobs: 100,
            music: 70,
            ui: 80,
            quality: AcousticQuality::Full,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        let mut configuration = Self {
            radius_vision: 8,
            radius_generation: 9,
            radius_unload: 10,
            radius_simulation: 5,
            shadow_distance: 4,
            path_tracing_radius: 4,
            light_max_jobs_per_frame: 128,
            lod_radius_full: 8,
            lod_radius_coarse: 24,
            lod_radius_coarse_unload: 26,
            lod_transition_ms: 250,
            lod_hysteresis_half_chunks: 1,
            chunks_per_batch: 16,
            batches_in_flight: 3,
            frames_in_flight: 2,
            texture_mipmaps: true,
            texture_filter: TextureFilterMode::Trilinear,
            texture_anisotropy: 8,
            texture_lod_bias: 0.0,
            texture_max_mip_levels: 0,
            occlusion_hiz: true,
            lighting_direct_restir: true,
            legacy_block_light: false,
            render_features: RenderFeatureSettings::default(),
            geometry_pipeline: GeometryPipelinePreference::default(),
            mesh_shader_available: true,
            render_scale_percent: RENDER_SCALE_PERCENT_MAX,
            vision_limit: 0,
            auto_fit_memory: true,
            quality_selected_by_player: false,
            applied_vision_limit: 0,
            memory_fit_limit: 0,
            requested_distances: StreamingDistances {
                radius_vision: 0,
                radius_generation: 0,
                radius_unload: 0,
                shadow_distance: 0,
                path_tracing_radius: 0,
                lod_radius_full: 0,
                lod_radius_coarse: 0,
                lod_radius_coarse_unload: 0,
            },
            surface_cache_ray_budget: SURFACE_CACHE_RAY_BUDGET_DEFAULT,
            max_light_instances: 16384,
            full_radius_vision: 0,
            full_radius_generation: 0,
            full_radius_unload: 0,
            light_radius: 0,
            light_unload_radius: 0,
            light_resident_slots: 0,
            visible_capacity: 0,
            resident_slots: 0,
            scratch_chunks: 0,
            mirror_pages: 0,
            mirror_ring_slots: 0,
            work_item_capacity: 0,
            work_queue_slot_words: 0,
            coarse_visible_capacity: 0,
            coarse_resident_slots: 0,
            coarse_work_item_capacity: 0,
            coarse_work_queue_slot_words: 0,
            provisioned_device_bytes: 0,
            pack_path: ASSETS_DEFAULT_PACK_PATH.to_owned(),
            telemetry_hardware_counters: false,
            fluids_enabled: true,
            fluid_sim_hz: FLUID_SIM_HZ_DEFAULT,
            fluid_max_dense_pages: FLUID_MAX_DENSE_PAGES_DEFAULT,
            fluid_gpu_slots: FLUID_GPU_SLOTS_DEFAULT,
            fluid_micro_particle_capacity: FLUID_MICRO_PARTICLE_CAPACITY_DEFAULT,
            fluid_active_brick_budget_per_tick: FLUID_ACTIVE_BRICK_BUDGET_DEFAULT,
            fluid_upload_chunks_per_frame: FLUID_UPLOAD_CHUNKS_PER_FRAME_DEFAULT,
            subvoxel_max_shapes: SUBVOXEL_MAX_SHAPES_DEFAULT,
            subvoxel_max_instances: SUBVOXEL_MAX_INSTANCES_DEFAULT,
            subvoxel_render_radius: SUBVOXEL_RENDER_RADIUS_DEFAULT,
            subvoxel_exact_collider_rebuild_budget: SUBVOXEL_EXACT_COLLIDER_REBUILD_BUDGET_DEFAULT,
            autosave_minutes: AUTOSAVE_MINUTES_DEFAULT,
            audio: AudioConfig::default(),
            world_day_length_minutes: WORLD_DAY_LENGTH_MINUTES_DEFAULT,
            world_fixed_time: None,
            cloud_height: CLOUD_HEIGHT_DEFAULT,
            cloud_thickness: CLOUD_THICKNESS_DEFAULT,
            cloud_coverage: CLOUD_COVERAGE_DEFAULT,
            cloud_speed: CLOUD_SPEED_DEFAULT,
            wind_push: true,
            scheduler: SimulationSchedulerConfig::default(),
        };
        configuration.requested_distances = configuration.current_distances();
        configuration
    }
}

impl Config {
    pub fn hydrology_window_reach(&self) -> u32 {
        crate::hydrology_window_reach(self.full_radius_unload.max(self.lod_radius_coarse_unload))
    }

    pub fn hydrology_window_side(&self) -> u32 {
        crate::hydrology_window_side(self.hydrology_window_reach())
    }

    pub fn load(config_path: Option<&Path>) -> Result<Self, ConfigError> {
        let target_path = config_path.unwrap_or_else(|| Path::new(CONFIG_DEFAULT_PATH));
        let mut configuration = Config::default();

        match fs::read_to_string(target_path) {
            Ok(text) => {
                parse_ini(
                    &text,
                    &target_path.display().to_string(),
                    &mut configuration,
                )?;
            }
            Err(err) => {
                configuration.quality_selected_by_player = err.kind() != ErrorKind::NotFound;
                warn!(
                    "Arquivo de configuracao {} nao encontrado; usando defaults",
                    target_path.display()
                );
            }
        }

        derive_and_validate(&mut configuration)?;
        Ok(configuration)
    }

    pub fn parse_from_str(text: &str, label: &str) -> Result<Self, ConfigError> {
        let mut configuration = Config::default();
        parse_ini(text, label, &mut configuration)?;
        derive_and_validate(&mut configuration)?;
        Ok(configuration)
    }

    pub fn apply_quality_preset(&mut self, preset: RenderQualityPreset) {
        let profile = RenderQualityProfile::from_preset(preset);
        self.render_features = profile.features;
        self.render_scale_percent = profile.render_scale_percent;
        self.vision_limit = profile.vision_limit;
        self.set_shadow_distance(profile.shadow_distance);
        self.lighting_direct_restir = profile.features.direct_restir_active();
    }

    pub fn detect_quality_preset(&self) -> Option<RenderQualityPreset> {
        RENDER_QUALITY_PRESETS.into_iter().find(|preset| {
            let profile = RenderQualityProfile::from_preset(*preset);
            self.render_features == profile.features
                && self.render_scale_percent == profile.render_scale_percent
                && self.vision_limit == profile.vision_limit
                && self.requested_distances.shadow_distance
                    == profile
                        .shadow_distance
                        .min(self.requested_distances.radius_vision)
        })
    }

    pub fn choose_first_launch_quality(
        &self,
        device_kind: GraphicsDeviceKind,
        budget_bytes: u64,
        replaying: bool,
    ) -> Result<Option<(Config, RenderQualityPreset)>, ConfigError> {
        if self.quality_selected_by_player || replaying || budget_bytes == 0 {
            return Ok(None);
        }
        let preset = if self.mesh_shader_available {
            recommend_quality_preset(device_kind, budget_bytes)
        } else {
            recommend_preset_without_mesh_shader(device_kind, budget_bytes)
        };
        let mut chosen = self.clone();
        chosen.apply_quality_preset(preset);
        chosen.restore_requested_distances();
        derive_and_validate(&mut chosen)?;
        chosen.quality_selected_by_player = true;
        Ok(Some((chosen, preset)))
    }

    pub fn with_mesh_shader_available(&self, available: bool) -> Result<Config, ConfigError> {
        let mut adjusted = self.clone();
        adjusted.mesh_shader_available = available;
        adjusted.restore_requested_distances();
        derive_and_validate(&mut adjusted)?;
        Ok(adjusted)
    }

    pub fn expands_geometry_in_compute(&self) -> bool {
        self.geometry_pipeline == GeometryPipelinePreference::Compute || !self.mesh_shader_available
    }

    pub fn shadow_distance_setting(&self) -> u32 {
        self.requested_distances.shadow_distance
    }

    pub fn set_shadow_distance(&mut self, chunks: u32) {
        let shadow_distance = chunks.min(self.requested_distances.radius_vision);
        self.requested_distances.shadow_distance = shadow_distance;
        self.shadow_distance = shadow_distance.min(self.radius_vision);
    }

    pub fn vision_limit_pending_restart(&self) -> bool {
        self.has_pending_streaming_reconfig()
    }

    pub fn has_pending_streaming_reconfig(&self) -> bool {
        self.vision_limit != self.applied_vision_limit
    }

    pub fn rollback_pending_vision_limit(&mut self) {
        self.vision_limit = self.applied_vision_limit;
    }

    pub fn streaming_pool_signature(&self) -> StreamingPoolSignature {
        StreamingPoolSignature {
            radius_vision: self.radius_vision,
            radius_generation: self.radius_generation,
            radius_unload: self.radius_unload,
            radius_simulation: self.radius_simulation,
            full_radius_vision: self.full_radius_vision,
            full_radius_generation: self.full_radius_generation,
            full_radius_unload: self.full_radius_unload,
            lod_radius_full: self.lod_radius_full,
            lod_radius_coarse: self.lod_radius_coarse,
            lod_radius_coarse_unload: self.lod_radius_coarse_unload,
            light_radius: self.light_radius,
            light_unload_radius: self.light_unload_radius,
            resident_slots: self.resident_slots,
            visible_capacity: self.visible_capacity,
            work_queue_slot_words: self.work_queue_slot_words,
            mirror_pages: self.mirror_pages,
            mirror_ring_slots: self.mirror_ring_slots,
            coarse_resident_slots: self.coarse_resident_slots,
            coarse_visible_capacity: self.coarse_visible_capacity,
            coarse_work_queue_slot_words: self.coarse_work_queue_slot_words,
            light_resident_slots: self.light_resident_slots,
            hydrology_window_side: self.hydrology_window_side(),
        }
    }

    pub fn reconfigure_streaming(
        &self,
        request: StreamingReconfigRequest,
        budget_bytes: u64,
    ) -> Result<Config, ConfigError> {
        let mut candidate = self.clone();
        candidate.restore_requested_distances();
        candidate.memory_fit_limit = 0;
        if let Some(vision_limit) = request.vision_limit {
            candidate.vision_limit = vision_limit;
        }
        if let Some(radius_vision) = request.radius_vision {
            candidate.radius_vision = radius_vision;
        }
        if let Some(radius_generation) = request.radius_generation {
            candidate.radius_generation = radius_generation;
        }
        if let Some(radius_unload) = request.radius_unload {
            candidate.radius_unload = radius_unload;
        }
        if let Some(radius_simulation) = request.radius_simulation {
            candidate.radius_simulation = radius_simulation;
        }
        if let Some(shadow_distance) = request.shadow_distance {
            candidate.shadow_distance = shadow_distance;
        }
        if let Some(path_tracing_radius) = request.path_tracing_radius {
            candidate.path_tracing_radius = path_tracing_radius;
        }
        if let Some(lod_radius_full) = request.lod_radius_full {
            candidate.lod_radius_full = lod_radius_full;
        }
        if let Some(lod_radius_coarse) = request.lod_radius_coarse {
            candidate.lod_radius_coarse = lod_radius_coarse;
        }
        if let Some(lod_radius_coarse_unload) = request.lod_radius_coarse_unload {
            candidate.lod_radius_coarse_unload = lod_radius_coarse_unload;
        }
        derive_and_validate(&mut candidate)?;
        candidate.fit_to_memory_budget(budget_bytes)
    }

    pub fn apply_pending_vision_limit(&self, budget_bytes: u64) -> Result<Config, ConfigError> {
        self.reconfigure_streaming(
            StreamingReconfigRequest {
                vision_limit: Some(self.vision_limit),
                ..Default::default()
            },
            budget_bytes,
        )
    }

    pub fn distance_reduced_by_memory(&self) -> bool {
        self.memory_fit_limit > 0
    }

    pub fn fit_to_memory_budget(&self, budget_bytes: u64) -> Result<Config, ConfigError> {
        let allowed_budget = allowed_device_budget(budget_bytes);
        if allowed_budget == 0
            || self.provisioned_device_bytes <= allowed_budget
            || !self.auto_fit_memory
        {
            self.validate_machine_budget(budget_bytes, self.provisioned_device_bytes)?;
            return Ok(self.clone());
        }
        let first_limit = self
            .radius_vision
            .max(
                self.lod_radius_coarse
                    .saturating_sub(VISION_LIMIT_COARSE_MARGIN),
            )
            .min(VISION_LIMIT_MAX);
        let mut fitted = self.clone();
        for limit in (VISION_LIMIT_MIN..=first_limit).rev() {
            fitted = self.clone();
            fitted.restore_requested_distances();
            fitted.memory_fit_limit = limit;
            derive_and_validate(&mut fitted)?;
            if fitted.provisioned_device_bytes <= allowed_budget {
                info!(
                    "Distancia reduzida para caber na memoria: limite={} visao={} coarse={} ({} -> {} bytes, permitido {})",
                    limit,
                    fitted.radius_vision,
                    fitted.lod_radius_coarse,
                    self.provisioned_device_bytes,
                    fitted.provisioned_device_bytes,
                    allowed_budget
                );
                return Ok(fitted);
            }
        }
        fitted.validate_machine_budget(budget_bytes, fitted.provisioned_device_bytes)?;
        Ok(fitted)
    }

    pub fn summary(&self) -> String {
        format!(
            "cfg: visao={} full={}/{}/{} luz={}/{} pt={} simulacao={} lote={}x{} vis_cap={} slots={} light_slots={} scratch={} mirror={}",
            self.radius_vision,
            self.full_radius_vision,
            self.full_radius_generation,
            self.full_radius_unload,
            self.light_radius,
            self.light_unload_radius,
            self.path_tracing_radius,
            self.radius_simulation,
            self.chunks_per_batch,
            self.batches_in_flight,
            self.visible_capacity,
            self.resident_slots,
            self.light_resident_slots,
            self.scratch_chunks,
            self.mirror_pages,
        )
    }

    pub fn log_effective(&self) {
        info!(
            "Config efetiva: visao={} geracao={} descarga={} full_efetivo={}/{}/{} luz_efetivo={}/{} pt_raio={} simulacao={} sombra={} luz_lote={} lote={}x{} frames={} -> visiveis={} slots={} light_slots={} scratch={} paginas_mirror={} ring_mirror={} itens_fila={} | lod: full={} coarse={} coarse_unload={} transicao={}ms histerese={}/2 -> visiveis_coarse={} slots_coarse={} | [textures]: mipmaps={} filter={} anisotropy={} lod_bias={:.2} max_mip_levels={} | [occlusion]: hiz={} | [lighting]: direct_restir={} legacy_block_light={} max_light_instances={}",
            self.radius_vision,
            self.radius_generation,
            self.radius_unload,
            self.full_radius_vision,
            self.full_radius_generation,
            self.full_radius_unload,
            self.light_radius,
            self.light_unload_radius,
            self.path_tracing_radius,
            self.radius_simulation,
            self.shadow_distance,
            self.light_max_jobs_per_frame,
            self.chunks_per_batch,
            self.batches_in_flight,
            self.frames_in_flight,
            self.visible_capacity,
            self.resident_slots,
            self.light_resident_slots,
            self.scratch_chunks,
            self.mirror_pages,
            self.mirror_ring_slots,
            self.work_item_capacity,
            self.lod_radius_full,
            self.lod_radius_coarse,
            self.lod_radius_coarse_unload,
            self.lod_transition_ms,
            self.lod_hysteresis_half_chunks,
            self.coarse_visible_capacity,
            self.coarse_resident_slots,
            self.texture_mipmaps,
            texture_filter_name(self.texture_filter),
            self.texture_anisotropy,
            self.texture_lod_bias,
            self.texture_max_mip_levels,
            self.occlusion_hiz,
            self.lighting_direct_restir,
            self.legacy_block_light,
            self.max_light_instances,
        );
        info!(
            "Render features efetivas: mode={} shadows={} ao={} direct={} gi={} gi_bounce_shadows={} surface_cache_filter={} surface_cache_ray_budget={} needs_light_grid={} composite_variant={} gi_quality={} render_scale={}% vision_limit={}",
            lighting_mode_name(self.render_features.lighting_mode),
            shadow_mode_name(self.render_features.shadow_mode),
            ao_mode_name(self.render_features.ao_mode),
            direct_light_mode_name(self.render_features.direct_light_mode),
            gi_mode_name(self.render_features.gi_mode),
            self.render_features.gi_bounce_shadows,
            surface_cache_filter_name(self.render_features.surface_cache_filter),
            self.surface_cache_ray_budget,
            self.render_features.needs_light_grid(),
            self.render_features.composite_variant(),
            gi_quality_name(self.render_features.gi_quality),
            self.render_scale_percent,
            self.vision_limit,
        );
    }

    pub fn save_render_features(&self, path: &Path) -> Result<(), ConfigError> {
        let existing = fs::read_to_string(path).unwrap_or_default();
        let line_ending = if existing.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let ray_budget_text = self.surface_cache_ray_budget.to_string();
        let render_scale_text = self.render_scale_percent.to_string();
        let shadow_distance_text = self.requested_distances.shadow_distance.to_string();
        let vision_limit_text = self.vision_limit.to_string();
        let desired_pairs = [
            ("mode", lighting_mode_name(self.render_features.lighting_mode)),
            ("shadows", shadow_mode_name(self.render_features.shadow_mode)),
            ("ao", ao_mode_name(self.render_features.ao_mode)),
            (
                "direct_mode",
                direct_light_mode_name(self.render_features.direct_light_mode),
            ),
            ("gi_mode", gi_mode_name(self.render_features.gi_mode)),
            (
                "gi_bounce_shadows",
                if self.render_features.gi_bounce_shadows {
                    "true"
                } else {
                    "false"
                },
            ),
            (
                "surface_cache_filter",
                surface_cache_filter_name(self.render_features.surface_cache_filter),
            ),
            ("surface_cache_ray_budget", ray_budget_text.as_str()),
            ("render_scale", render_scale_text.as_str()),
            (
                "gi_quality",
                gi_quality_name(self.render_features.gi_quality),
            ),
            (
                "direct_restir",
                if self.render_features.direct_restir_active() {
                    "true"
                } else {
                    "false"
                },
            ),
        ];

        let lighting_updated =
            update_ini_section_keys(&existing, "lighting", &desired_pairs, line_ending);
        let graphics_updated = update_ini_section_keys(
            &lighting_updated,
            "graphics",
            &[
                ("clouds", cloud_mode_name(self.render_features.clouds)),
                (
                    "ground_fog",
                    ground_fog_name(self.render_features.ground_fog),
                ),
                (
                    "particles",
                    particle_mode_name(self.render_features.particles),
                ),
            ],
            line_ending,
        );
        let scheduler = &self.scheduler;
        let bg_workers_text = scheduler.background_workers.to_string();
        let wind_interval_text = scheduler.wind_interval_ticks.to_string();
        let wind_pages_text = scheduler.wind_pages_per_tick.to_string();
        let fluid_interval_text = scheduler.fluid_interval_ticks.to_string();
        let fluid_audit_text = scheduler.fluid_audit_interval_ticks.to_string();
        let fluid_substeps_text = scheduler.fluid_substeps_per_tick.to_string();
        let biome_interval_text = scheduler.biome_map_interval_ticks.to_string();
        let biome_tiles_text = scheduler.biome_tiles_per_step.to_string();
        let collider_interval_text = scheduler.collider_interval_ticks.to_string();
        let collider_budget_text = scheduler.collider_dispatch_budget.to_string();
        let hydrology_interval_text = scheduler.hydrology_interval_ticks.to_string();
        let hydrology_rows_text = scheduler.hydrology_settlement_rows_per_band.to_string();
        let large_areas_interval_text = scheduler.large_areas_interval_ticks.to_string();
        let chunk_ticker_interval_text = scheduler.chunk_ticker_interval_ticks.to_string();
        let preset_text = match scheduler.detect_preset() {
            Some(preset) => scheduler_preset_name(preset),
            None => "custom",
        };
        let scheduler_pairs = [
            ("preset", preset_text),
            ("background_workers", bg_workers_text.as_str()),
            ("wind_interval_ticks", wind_interval_text.as_str()),
            ("wind_pages_per_tick", wind_pages_text.as_str()),
            ("fluid_interval_ticks", fluid_interval_text.as_str()),
            ("fluid_audit_interval_ticks", fluid_audit_text.as_str()),
            ("fluid_substeps_per_tick", fluid_substeps_text.as_str()),
            ("biome_map_interval_ticks", biome_interval_text.as_str()),
            ("biome_tiles_per_step", biome_tiles_text.as_str()),
            ("collider_interval_ticks", collider_interval_text.as_str()),
            ("collider_dispatch_budget", collider_budget_text.as_str()),
            ("hydrology_interval_ticks", hydrology_interval_text.as_str()),
            (
                "hydrology_settlement_rows_per_band",
                hydrology_rows_text.as_str(),
            ),
            (
                "large_areas_interval_ticks",
                large_areas_interval_text.as_str(),
            ),
            (
                "chunk_ticker_interval_ticks",
                chunk_ticker_interval_text.as_str(),
            ),
        ];
        let streaming_updated = update_ini_section_keys(
            &graphics_updated,
            "streaming",
            &[
                ("shadow_distance", shadow_distance_text.as_str()),
                ("vision_limit", vision_limit_text.as_str()),
            ],
            line_ending,
        );
        let scheduler_updated = update_ini_section_keys(
            &streaming_updated,
            "scheduler",
            &scheduler_pairs,
            line_ending,
        );
        let audio = &self.audio;
        let volume_texts = [
            audio.master,
            audio.ambience,
            audio.effects,
            audio.mobs,
            audio.music,
            audio.ui,
        ]
        .map(|volume| volume.to_string());
        let updated = update_ini_section_keys(
            &scheduler_updated,
            "audio",
            &[
                ("master", volume_texts[0].as_str()),
                ("ambience", volume_texts[1].as_str()),
                ("effects", volume_texts[2].as_str()),
                ("mobs", volume_texts[3].as_str()),
                ("music", volume_texts[4].as_str()),
                ("ui", volume_texts[5].as_str()),
                ("quality", acoustic_quality_name(audio.quality)),
            ],
            line_ending,
        );
        replace_file(path, &updated)
    }

    pub fn validate_machine_budget(
        &self,
        device_local_budget_bytes: u64,
        estimated_device_bytes: u64,
    ) -> Result<(), ConfigError> {
        let allowed_budget = allowed_device_budget(device_local_budget_bytes);
        if allowed_budget > 0 && estimated_device_bytes > allowed_budget {
            return Err(ConfigError::Invalid(format!(
                "Limite de maquina excedido: requer {} bytes device-local, budget disponivel com margem de 10% e {} bytes",
                estimated_device_bytes, allowed_budget
            )));
        }
        info!(
            "validacao de maquina OK — {} bytes provisionados (device-local) de {} disponiveis (budget x 0.9)",
            estimated_device_bytes, allowed_budget
        );
        Ok(())
    }

    fn current_distances(&self) -> StreamingDistances {
        StreamingDistances {
            radius_vision: self.radius_vision,
            radius_generation: self.radius_generation,
            radius_unload: self.radius_unload,
            shadow_distance: self.shadow_distance,
            path_tracing_radius: self.path_tracing_radius,
            lod_radius_full: self.lod_radius_full,
            lod_radius_coarse: self.lod_radius_coarse,
            lod_radius_coarse_unload: self.lod_radius_coarse_unload,
        }
    }

    pub(crate) fn restore_requested_distances(&mut self) {
        let requested = self.requested_distances;
        self.radius_vision = requested.radius_vision;
        self.radius_generation = requested.radius_generation;
        self.radius_unload = requested.radius_unload;
        self.shadow_distance = requested.shadow_distance;
        self.path_tracing_radius = requested.path_tracing_radius;
        self.lod_radius_full = requested.lod_radius_full;
        self.lod_radius_coarse = requested.lod_radius_coarse;
        self.lod_radius_coarse_unload = requested.lod_radius_coarse_unload;
    }

    fn apply_distance_limit(&mut self) {
        let limit = [self.vision_limit, self.memory_fit_limit]
            .into_iter()
            .filter(|limit| *limit > 0)
            .min();
        let Some(limit) = limit else {
            return;
        };
        self.radius_vision = self.radius_vision.min(limit);
        self.radius_generation = self
            .radius_generation
            .min(limit + VISION_LIMIT_GENERATION_MARGIN);
        self.radius_unload = self.radius_unload.min(limit + VISION_LIMIT_UNLOAD_MARGIN);
        self.shadow_distance = self.shadow_distance.min(limit);
        self.path_tracing_radius = self.path_tracing_radius.min(limit);
        self.lod_radius_full = self
            .lod_radius_full
            .min(limit - VISION_LIMIT_FULL_DETAIL_MARGIN);
        self.lod_radius_coarse = self
            .lod_radius_coarse
            .min(limit + VISION_LIMIT_COARSE_MARGIN);
        self.lod_radius_coarse_unload = self
            .lod_radius_coarse_unload
            .min(limit + VISION_LIMIT_COARSE_UNLOAD_MARGIN);
    }
}

pub fn recommend_quality_preset(
    device_kind: GraphicsDeviceKind,
    budget_bytes: u64,
) -> RenderQualityPreset {
    match device_kind {
        GraphicsDeviceKind::Discrete => {
            if budget_bytes < DISCRETE_LOW_MINIMUM_BUDGET_BYTES {
                RenderQualityPreset::Unlit
            } else if budget_bytes < DISCRETE_MEDIUM_MINIMUM_BUDGET_BYTES {
                RenderQualityPreset::Low
            } else if budget_bytes < DISCRETE_HIGH_MINIMUM_BUDGET_BYTES {
                RenderQualityPreset::Medium
            } else if budget_bytes < DISCRETE_HIGH_GI_MINIMUM_BUDGET_BYTES {
                RenderQualityPreset::High
            } else if budget_bytes < DISCRETE_ULTRA_MINIMUM_BUDGET_BYTES {
                RenderQualityPreset::HighGi
            } else {
                RenderQualityPreset::Ultra
            }
        }
        GraphicsDeviceKind::Integrated | GraphicsDeviceKind::Other => {
            if budget_bytes < SHARED_MEMORY_LOW_MINIMUM_BUDGET_BYTES {
                RenderQualityPreset::Unlit
            } else {
                RenderQualityPreset::Low
            }
        }
    }
}

pub fn recommend_preset_without_mesh_shader(
    device_kind: GraphicsDeviceKind,
    budget_bytes: u64,
) -> RenderQualityPreset {
    let preset = recommend_quality_preset(device_kind, budget_bytes);
    if preset == RenderQualityPreset::Unlit {
        preset
    } else {
        RenderQualityPreset::Light
    }
}

pub fn texture_mip_chain_level_count(
    width: u32,
    height: u32,
    max_mip_levels: u32,
    mipmaps_enabled: bool,
) -> u32 {
    if !mipmaps_enabled {
        return 1;
    }
    let maximum_dimension = width.max(height);
    if maximum_dimension == 0 {
        return 1;
    }
    let mut full_levels: u32 = 0;
    let mut remaining = maximum_dimension;
    while remaining > 0 {
        full_levels += 1;
        remaining >>= 1;
    }
    if max_mip_levels > 0 && max_mip_levels < full_levels {
        return max_mip_levels;
    }
    full_levels
}

pub fn texture_mip_chain_total_bytes(width: u32, height: u32, layers: u32, mip_levels: u32) -> u64 {
    if width == 0 || height == 0 || layers == 0 || mip_levels == 0 {
        return 0;
    }
    let mut total_bytes: u64 = 0;
    for level_index in 0..mip_levels {
        let shift_amount = level_index.min(31);
        let level_width = (width as u64 >> shift_amount).max(1);
        let level_height = (height as u64 >> shift_amount).max(1);
        total_bytes += level_width * level_height * (layers as u64) * 4;
    }
    total_bytes
}

fn is_quality_key(section: &str, key: &str) -> bool {
    match section {
        "lighting" => matches!(
            key,
            "mode"
                | "shadows"
                | "ao"
                | "direct_mode"
                | "direct_restir"
                | "gi_mode"
                | "gi_bounce_shadows"
                | "surface_cache_filter"
                | "render_scale"
                | "gi_quality"
        ),
        "graphics" => matches!(key, "clouds" | "ground_fog" | "particles"),
        "streaming" => matches!(key, "vision_limit" | "shadow_distance"),
        _ => false,
    }
}

pub(crate) fn parse_ini(text: &str, path: &str, configuration: &mut Config) -> Result<(), ConfigError> {
    let mut section = String::new();
    let mut explicit_direct_mode = false;
    let mut explicit_gi_mode = false;
    let mut legacy_direct_restir: Option<bool> = None;
    let mut explicit_graphics = false;
    let mut explicit_fluid_sim_hz = false;
    let mut explicit_scheduler_fluid_interval = false;
    let mut explicit_scheduler_preset = false;
    for (line_index, line_raw) in text.lines().enumerate() {
        let mut line = line_raw.trim();
        if let Some(comment_index) = line.find(';') {
            line = line[..comment_index].trim();
        }
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if line.len() < 2 || !line.ends_with(']') {
                return Err(ConfigError::Invalid(format!(
                    "{}:{}: seção malformada '{}'",
                    path,
                    line_index + 1,
                    line
                )));
            }
            section = line[1..line.len() - 1].to_owned();
            if !is_valid_ini_section(&section) {
                warn!(
                    "{}:{}: secao desconhecida '[{}]'; chaves nela serao ignoradas",
                    path,
                    line_index + 1,
                    section
                );
            }
            continue;
        }

        let Some(equals_index) = line.find('=') else {
            return Err(ConfigError::Invalid(format!(
                "{}:{}: linha malformada '{}'",
                path,
                line_index + 1,
                line
            )));
        };
        let key = line[..equals_index].trim();
        let value_raw = line[equals_index + 1..].trim();

        if !is_valid_ini_section(&section) {
            continue;
        }

        if is_quality_key(&section, key) {
            configuration.quality_selected_by_player = true;
        }

        if section == "world" {
            match key {
                "day_length_minutes" => {
                    configuration.world_day_length_minutes =
                        parse_u32_value(value_raw, path, line_index, "[world] day_length_minutes")?;
                }
                "fixed_time" => {
                    configuration.world_fixed_time = if value_raw.is_empty() {
                        None
                    } else {
                        let parsed = value_raw.parse::<f32>().map_err(|_| {
                            ConfigError::Invalid(format!(
                                "{}:{}: valor malformado '{}' para '[world] fixed_time'",
                                path,
                                line_index + 1,
                                value_raw
                            ))
                        })?;
                        if !parsed.is_finite() || !(0.0..=1.0).contains(&parsed) {
                            return Err(ConfigError::Invalid(format!(
                                "{}:{}: '[world] fixed_time' = {} fora do intervalo valido 0.0..=1.0",
                                path,
                                line_index + 1,
                                parsed
                            )));
                        }
                        Some(if parsed == 1.0 { 0.0 } else { parsed })
                    };
                }
                "cloud_height" => {
                    configuration.cloud_height =
                        parse_u32_value(value_raw, path, line_index, "[world] cloud_height")?;
                }
                "cloud_thickness" => {
                    configuration.cloud_thickness =
                        parse_u32_value(value_raw, path, line_index, "[world] cloud_thickness")?;
                }
                "cloud_coverage" => {
                    configuration.cloud_coverage =
                        parse_u32_value(value_raw, path, line_index, "[world] cloud_coverage")?;
                }
                "cloud_speed" => {
                    configuration.cloud_speed =
                        parse_u32_value(value_raw, path, line_index, "[world] cloud_speed")?;
                }
                "wind_push" => {
                    configuration.wind_push = parse_wind_push(value_raw, path, line_index)?;
                }
                _ => {
                    warn!(
                        "{}:{}: chave desconhecida '[world] {}'; ignorada",
                        path,
                        line_index + 1,
                        key
                    );
                }
            }
            continue;
        }

        if section == "occlusion" {
            match key {
                "hiz" => {
                    configuration.occlusion_hiz =
                        parse_bool_value(value_raw, path, line_index, "[occlusion] hiz")?;
                }
                _ => {
                    return Err(ConfigError::Invalid(format!(
                        "{}:{}: chave desconhecida '[occlusion] {}'",
                        path,
                        line_index + 1,
                        key
                    )));
                }
            }
            continue;
        }

        if section == "assets" {
            match key {
                "pack" => {
                    if value_raw.is_empty() {
                        return Err(ConfigError::Invalid(format!(
                            "{}:{}: '[assets] pack' nao pode ser vazio",
                            path,
                            line_index + 1
                        )));
                    }
                    if value_raw.len() > CONFIG_PACK_PATH_MAX_BYTES {
                        return Err(ConfigError::Invalid(format!(
                            "{}:{}: '[assets] pack' excede {} bytes",
                            path,
                            line_index + 1,
                            CONFIG_PACK_PATH_MAX_BYTES
                        )));
                    }
                    configuration.pack_path = value_raw.to_owned();
                }
                _ => {
                    warn!(
                        "{}:{}: chave desconhecida '[assets] {}'; ignorada",
                        path,
                        line_index + 1,
                        key
                    );
                }
            }
            continue;
        }

        if section == "textures" {
            match key {
                "mipmaps" => {
                    configuration.texture_mipmaps =
                        parse_bool_value(value_raw, path, line_index, "[textures] mipmaps")?;
                }
                "filter" => {
                    configuration.texture_filter = match value_raw {
                        "trilinear" => TextureFilterMode::Trilinear,
                        "nearest_mip_linear" => TextureFilterMode::NearestMipLinear,
                        "nearest" => TextureFilterMode::Nearest,
                        _ => {
                            return Err(ConfigError::Invalid(format!(
                                "{}:{}: valor malformado '{}' para '[textures] filter'",
                                path,
                                line_index + 1,
                                value_raw
                            )));
                        }
                    };
                }
                "anisotropy" => {
                    configuration.texture_anisotropy =
                        parse_u32_value(value_raw, path, line_index, "[textures] anisotropy")?;
                }
                "lod_bias" => {
                    configuration.texture_lod_bias = value_raw.parse::<f32>().map_err(|_| {
                        ConfigError::Invalid(format!(
                            "{}:{}: valor malformado '{}' para '[textures] lod_bias'",
                            path,
                            line_index + 1,
                            value_raw
                        ))
                    })?;
                }
                "max_mip_levels" => {
                    configuration.texture_max_mip_levels =
                        parse_u32_value(value_raw, path, line_index, "[textures] max_mip_levels")?;
                }
                _ => {
                    warn!(
                        "{}:{}: chave desconhecida '[textures] {}'; ignorada",
                        path,
                        line_index + 1,
                        key
                    );
                }
            }
            continue;
        }

        if section == "graphics" {
            match key {
                "clouds" => {
                    configuration.render_features.clouds =
                        parse_cloud_mode(value_raw, path, line_index)?;
                    explicit_graphics = true;
                }
                "ground_fog" => {
                    configuration.render_features.ground_fog =
                        parse_ground_fog(value_raw, path, line_index)?;
                    explicit_graphics = true;
                }
                "particles" => {
                    configuration.render_features.particles =
                        parse_particle_mode(value_raw, path, line_index)?;
                    explicit_graphics = true;
                }
                "geometry_pipeline" => {
                    configuration.geometry_pipeline =
                        parse_geometry_pipeline(value_raw, path, line_index)?;
                }
                _ => {
                    warn!(
                        "{}:{}: chave desconhecida '[graphics] {}'; ignorada",
                        path,
                        line_index + 1,
                        key
                    );
                }
            }
            continue;
        }

        if section == "lighting" {
            match key {
                "direct_restir" => {
                    let parsed =
                        parse_bool_value(value_raw, path, line_index, "[lighting] direct_restir")?;
                    configuration.lighting_direct_restir = parsed;
                    legacy_direct_restir = Some(parsed);
                    continue;
                }
                "legacy_block_light" => {
                    configuration.legacy_block_light = parse_bool_value(
                        value_raw,
                        path,
                        line_index,
                        "[lighting] legacy_block_light",
                    )?;
                    continue;
                }
                "mode" => {
                    configuration.render_features.lighting_mode =
                        parse_lighting_mode(value_raw, path, line_index)?;
                    continue;
                }
                "shadows" => {
                    configuration.render_features.shadow_mode =
                        parse_shadow_mode(value_raw, path, line_index)?;
                    continue;
                }
                "ao" => {
                    configuration.render_features.ao_mode =
                        parse_ao_mode(value_raw, path, line_index)?;
                    continue;
                }
                "direct_mode" => {
                    configuration.render_features.direct_light_mode =
                        parse_direct_light_mode(value_raw, path, line_index)?;
                    explicit_direct_mode = true;
                    continue;
                }
                "gi_mode" => {
                    configuration.render_features.gi_mode =
                        parse_gi_mode(value_raw, path, line_index)?;
                    explicit_gi_mode = true;
                    continue;
                }
                "gi_bounce_shadows" => {
                    configuration.render_features.gi_bounce_shadows = parse_bool_value(
                        value_raw,
                        path,
                        line_index,
                        "[lighting] gi_bounce_shadows",
                    )?;
                    continue;
                }
                "surface_cache_filter" => {
                    configuration.render_features.surface_cache_filter =
                        parse_surface_cache_filter_mode(value_raw, path, line_index)?;
                    continue;
                }
                "gi_quality" => {
                    configuration.render_features.gi_quality =
                        parse_gi_quality(value_raw, path, line_index)?;
                    continue;
                }
                _ => {}
            }
        }

        let full_key = format!("{section}.{key}");
        if full_key == "telemetry.hardware_counters" {
            configuration.telemetry_hardware_counters =
                parse_bool_value(value_raw, path, line_index, &full_key)?;
            continue;
        }
        if full_key == "fluids.enabled" {
            configuration.fluids_enabled =
                parse_bool_value(value_raw, path, line_index, &full_key)?;
            continue;
        }
        if full_key == "streaming.auto_fit_memory" {
            configuration.auto_fit_memory =
                parse_bool_value(value_raw, path, line_index, &full_key)?;
            continue;
        }
        if full_key == "scheduler.preset" {
            explicit_scheduler_preset = true;
            match value_raw {
                "performance" => configuration.scheduler.apply_preset(SchedulerPreset::Performance),
                "balanced" => configuration.scheduler.apply_preset(SchedulerPreset::Balanced),
                "high_fidelity" => {
                    configuration
                        .scheduler
                        .apply_preset(SchedulerPreset::HighFidelity);
                }
                "custom" => {}
                _ => {
                    return Err(ConfigError::Invalid(format!(
                        "{}:{}: valor malformado '{}' para '[scheduler] preset'",
                        path,
                        line_index + 1,
                        value_raw
                    )));
                }
            }
            continue;
        }
        if full_key == "audio.quality" {
            configuration.audio.quality = parse_acoustic_quality(value_raw, path, line_index)?;
            continue;
        }
        if full_key == "fluids.sim_hz" {
            explicit_fluid_sim_hz = true;
        }
        if full_key == "scheduler.fluid_interval_ticks" {
            explicit_scheduler_fluid_interval = true;
        }
        let target_field: &mut u32 = match full_key.as_str() {
            "scheduler.background_workers" => &mut configuration.scheduler.background_workers,
            "scheduler.wind_interval_ticks" => &mut configuration.scheduler.wind_interval_ticks,
            "scheduler.wind_pages_per_tick" => &mut configuration.scheduler.wind_pages_per_tick,
            "scheduler.fluid_interval_ticks" => &mut configuration.scheduler.fluid_interval_ticks,
            "scheduler.fluid_audit_interval_ticks" => {
                &mut configuration.scheduler.fluid_audit_interval_ticks
            }
            "scheduler.fluid_substeps_per_tick" => {
                &mut configuration.scheduler.fluid_substeps_per_tick
            }
            "scheduler.biome_map_interval_ticks" => {
                &mut configuration.scheduler.biome_map_interval_ticks
            }
            "scheduler.biome_tiles_per_step" => &mut configuration.scheduler.biome_tiles_per_step,
            "scheduler.collider_interval_ticks" => {
                &mut configuration.scheduler.collider_interval_ticks
            }
            "scheduler.collider_dispatch_budget" => {
                &mut configuration.scheduler.collider_dispatch_budget
            }
            "scheduler.hydrology_interval_ticks" => {
                &mut configuration.scheduler.hydrology_interval_ticks
            }
            "scheduler.hydrology_settlement_rows_per_band" => {
                &mut configuration.scheduler.hydrology_settlement_rows_per_band
            }
            "scheduler.large_areas_interval_ticks" => {
                &mut configuration.scheduler.large_areas_interval_ticks
            }
            "scheduler.chunk_ticker_interval_ticks" => {
                &mut configuration.scheduler.chunk_ticker_interval_ticks
            }
            "fluids.sim_hz" => &mut configuration.fluid_sim_hz,
            "fluids.max_dense_pages" => &mut configuration.fluid_max_dense_pages,
            "fluids.gpu_fluid_slots" => &mut configuration.fluid_gpu_slots,
            "fluids.micro_particle_capacity" => &mut configuration.fluid_micro_particle_capacity,
            "fluids.active_brick_budget_per_tick" => {
                &mut configuration.fluid_active_brick_budget_per_tick
            }
            "fluids.upload_chunks_per_frame" => &mut configuration.fluid_upload_chunks_per_frame,
            "subvoxels.max_shapes" => &mut configuration.subvoxel_max_shapes,
            "subvoxels.max_instances" => &mut configuration.subvoxel_max_instances,
            "subvoxels.render_radius" => &mut configuration.subvoxel_render_radius,
            "subvoxels.exact_collider_rebuild_budget" => {
                &mut configuration.subvoxel_exact_collider_rebuild_budget
            }
            "streaming.vision" => &mut configuration.radius_vision,
            "streaming.generation" => &mut configuration.radius_generation,
            "streaming.unload" => &mut configuration.radius_unload,
            "streaming.simulation" => &mut configuration.radius_simulation,
            "streaming.shadow_distance" => &mut configuration.shadow_distance,
            "streaming.vision_limit" => &mut configuration.vision_limit,
            "lighting.render_scale" => &mut configuration.render_scale_percent,
            "lighting.max_jobs_per_frame" => &mut configuration.light_max_jobs_per_frame,
            "lighting.path_tracing_radius" => &mut configuration.path_tracing_radius,
            "lighting.surface_cache_ray_budget" => &mut configuration.surface_cache_ray_budget,
            "lighting.max_light_instances" => &mut configuration.max_light_instances,
            "lod.radius_full" => &mut configuration.lod_radius_full,
            "lod.radius_coarse" => &mut configuration.lod_radius_coarse,
            "lod.radius_coarse_unload" => &mut configuration.lod_radius_coarse_unload,
            "lod.transition_ms" => &mut configuration.lod_transition_ms,
            "lod.hysteresis_half_chunks" => &mut configuration.lod_hysteresis_half_chunks,
            "compute.chunks_per_batch" => &mut configuration.chunks_per_batch,
            "compute.batches_in_flight" => &mut configuration.batches_in_flight,
            "sync.frames_in_flight" => &mut configuration.frames_in_flight,
            "save.autosave_minutes" => &mut configuration.autosave_minutes,
            "audio.master" => &mut configuration.audio.master,
            "audio.ambience" => &mut configuration.audio.ambience,
            "audio.effects" => &mut configuration.audio.effects,
            "audio.mobs" => &mut configuration.audio.mobs,
            "audio.music" => &mut configuration.audio.music,
            "audio.ui" => &mut configuration.audio.ui,
            _ => {
                warn!(
                    "{}:{}: chave desconhecida '[{}] {}'; ignorada",
                    path,
                    line_index + 1,
                    section,
                    key
                );
                continue;
            }
        };
        *target_field = parse_u32_value(value_raw, path, line_index, &full_key)?;
    }

    if !explicit_direct_mode
        && let Some(enabled) = legacy_direct_restir
    {
        configuration.render_features.direct_light_mode = if enabled {
            DirectLightMode::RestirDi
        } else {
            DirectLightMode::Off
        };
    }
    if !explicit_gi_mode && configuration.path_tracing_radius == 0 {
        configuration.render_features.gi_mode = GiMode::Off;
        configuration.quality_selected_by_player = true;
    }
    if !explicit_graphics {
        adopt_matching_preset_graphics(&mut configuration.render_features);
    }
    if explicit_fluid_sim_hz && !explicit_scheduler_fluid_interval && !explicit_scheduler_preset {
        configuration.scheduler.fluid_interval_ticks =
            (60 / configuration.fluid_sim_hz.max(1)).clamp(1, SCHEDULER_FLUID_INTERVAL_TICKS_MAX);
    }
    configuration.lighting_direct_restir = configuration.render_features.direct_restir_active();
    Ok(())
}

pub(crate) fn derive_and_validate(configuration: &mut Config) -> Result<(), ConfigError> {
    if configuration.radius_vision < 1 || configuration.radius_vision > 25 {
        return Err(ConfigError::Invalid(format!(
            "streaming.vision = {} fora do intervalo valido 1..25",
            configuration.radius_vision
        )));
    }
    if configuration.radius_simulation < 1 {
        return Err(ConfigError::Invalid(format!(
            "streaming.simulation = {} deve ser >= 1",
            configuration.radius_simulation
        )));
    }
    for (key, value, minimum, maximum) in [
        (
            "cloud_height",
            configuration.cloud_height,
            CLOUD_HEIGHT_MIN,
            CLOUD_HEIGHT_MAX,
        ),
        (
            "cloud_thickness",
            configuration.cloud_thickness,
            CLOUD_THICKNESS_MIN,
            CLOUD_THICKNESS_MAX,
        ),
        (
            "cloud_coverage",
            configuration.cloud_coverage,
            CLOUD_COVERAGE_MIN,
            CLOUD_COVERAGE_MAX,
        ),
        (
            "cloud_speed",
            configuration.cloud_speed,
            CLOUD_SPEED_MIN,
            CLOUD_SPEED_MAX,
        ),
    ] {
        if !(minimum..=maximum).contains(&value) {
            return Err(ConfigError::Invalid(format!(
                "world.{key} = {value} fora do intervalo valido {minimum}..{maximum}"
            )));
        }
    }
    if configuration.shadow_distance < 1 {
        return Err(ConfigError::Invalid(format!(
            "streaming.shadow_distance = {} deve ser >= 1",
            configuration.shadow_distance
        )));
    }
    if configuration.light_max_jobs_per_frame < 1
        || configuration.light_max_jobs_per_frame > MAX_LIGHT_JOBS_PER_FLUSH
    {
        return Err(ConfigError::Invalid(format!(
            "lighting.max_jobs_per_frame = {} fora do intervalo valido 1..{}",
            configuration.light_max_jobs_per_frame, MAX_LIGHT_JOBS_PER_FLUSH
        )));
    }
    if configuration.shadow_distance > configuration.radius_vision {
        return Err(ConfigError::Invalid(format!(
            "streaming.shadow_distance ({}) deve ser <= streaming.vision ({})",
            configuration.shadow_distance, configuration.radius_vision
        )));
    }
    if configuration.path_tracing_radius > 25 {
        return Err(ConfigError::Invalid(format!(
            "lighting.path_tracing_radius = {} fora do intervalo valido 0..25",
            configuration.path_tracing_radius
        )));
    }
    if configuration.path_tracing_radius > configuration.radius_vision {
        return Err(ConfigError::Invalid(format!(
            "lighting.path_tracing_radius ({}) deve ser <= streaming.vision ({})",
            configuration.path_tracing_radius, configuration.radius_vision
        )));
    }
    if configuration.radius_generation < configuration.radius_vision {
        return Err(ConfigError::Invalid(format!(
            "streaming.generation ({}) deve ser >= streaming.vision ({})",
            configuration.radius_generation, configuration.radius_vision
        )));
    }
    if configuration.radius_generation >= configuration.radius_unload {
        return Err(ConfigError::Invalid(format!(
            "streaming.unload ({}) deve ser > streaming.generation ({})",
            configuration.radius_unload, configuration.radius_generation
        )));
    }
    if configuration.chunks_per_batch < 1 || configuration.chunks_per_batch > 64 {
        return Err(ConfigError::Invalid(format!(
            "compute.chunks_per_batch = {} fora do intervalo valido 1..64",
            configuration.chunks_per_batch
        )));
    }
    if configuration.batches_in_flight < 1 || configuration.batches_in_flight > 8 {
        return Err(ConfigError::Invalid(format!(
            "compute.batches_in_flight = {} fora do intervalo valido 1..8",
            configuration.batches_in_flight
        )));
    }
    let audio = &configuration.audio;
    for (key, volume) in [
        ("master", audio.master),
        ("ambience", audio.ambience),
        ("effects", audio.effects),
        ("mobs", audio.mobs),
        ("music", audio.music),
        ("ui", audio.ui),
    ] {
        if volume > AUDIO_VOLUME_PERCENT_MAX {
            return Err(ConfigError::Invalid(format!(
                "audio.{key} = {volume} fora do intervalo valido 0..{AUDIO_VOLUME_PERCENT_MAX}"
            )));
        }
    }
    if configuration.autosave_minutes > AUTOSAVE_MINUTES_MAX {
        return Err(ConfigError::Invalid(format!(
            "save.autosave_minutes = {} fora do intervalo valido 0..{}",
            configuration.autosave_minutes, AUTOSAVE_MINUTES_MAX
        )));
    }
    if !(WORLD_DAY_LENGTH_MINUTES_MIN..=WORLD_DAY_LENGTH_MINUTES_MAX)
        .contains(&configuration.world_day_length_minutes)
    {
        return Err(ConfigError::Invalid(format!(
            "world.day_length_minutes = {} fora do intervalo valido {}..{}",
            configuration.world_day_length_minutes,
            WORLD_DAY_LENGTH_MINUTES_MIN,
            WORLD_DAY_LENGTH_MINUTES_MAX
        )));
    }
    if let Some(fixed_time) = configuration.world_fixed_time
        && (!fixed_time.is_finite() || !(0.0..=1.0).contains(&fixed_time))
    {
        return Err(ConfigError::Invalid(format!(
            "world.fixed_time = {} fora do intervalo valido 0.0..=1.0",
            fixed_time
        )));
    }
    if configuration.frames_in_flight < 2 || configuration.frames_in_flight > MAX_FRAMES_IN_FLIGHT {
        return Err(ConfigError::Invalid(format!(
            "sync.frames_in_flight = {} fora do intervalo valido 2..{}",
            configuration.frames_in_flight, MAX_FRAMES_IN_FLIGHT
        )));
    }
    if configuration.lod_radius_full < 1
        || configuration.lod_radius_full > configuration.radius_vision
    {
        return Err(ConfigError::Invalid(format!(
            "lod.radius_full ({}) deve ser >= 1 e <= streaming.vision ({})",
            configuration.lod_radius_full, configuration.radius_vision
        )));
    }
    if configuration.lod_radius_coarse <= configuration.lod_radius_full {
        return Err(ConfigError::Invalid(format!(
            "lod.radius_coarse ({}) deve ser > lod.radius_full ({})",
            configuration.lod_radius_coarse, configuration.lod_radius_full
        )));
    }
    if configuration.lod_radius_coarse > 25 {
        return Err(ConfigError::Invalid(format!(
            "lod.radius_coarse = {} excede o limite de formato 25",
            configuration.lod_radius_coarse
        )));
    }
    if configuration.lod_radius_coarse_unload <= configuration.lod_radius_coarse {
        return Err(ConfigError::Invalid(format!(
            "lod.radius_coarse_unload ({}) deve ser > lod.radius_coarse ({})",
            configuration.lod_radius_coarse_unload, configuration.lod_radius_coarse
        )));
    }
    if configuration.lod_transition_ms > 1000 {
        return Err(ConfigError::Invalid(format!(
            "lod.transition_ms = {} fora do intervalo valido 0..1000",
            configuration.lod_transition_ms
        )));
    }
    if configuration.lod_hysteresis_half_chunks < 1 || configuration.lod_hysteresis_half_chunks > 4
    {
        return Err(ConfigError::Invalid(format!(
            "lod.hysteresis_half_chunks = {} fora do intervalo valido 1..4",
            configuration.lod_hysteresis_half_chunks
        )));
    }
    if configuration.texture_anisotropy < TEXTURE_ANISOTROPY_MIN
        || configuration.texture_anisotropy > TEXTURE_ANISOTROPY_MAX
    {
        return Err(ConfigError::Invalid(format!(
            "[textures] anisotropy = {} fora do intervalo valido {}..{}",
            configuration.texture_anisotropy, TEXTURE_ANISOTROPY_MIN, TEXTURE_ANISOTROPY_MAX
        )));
    }
    if !(TEXTURE_LOD_BIAS_MIN..=TEXTURE_LOD_BIAS_MAX).contains(&configuration.texture_lod_bias) {
        return Err(ConfigError::Invalid(format!(
            "[textures] lod_bias = {} fora do intervalo valido {:.1}..{:.1}",
            configuration.texture_lod_bias, TEXTURE_LOD_BIAS_MIN, TEXTURE_LOD_BIAS_MAX
        )));
    }
    if configuration.texture_max_mip_levels > TEXTURE_MAX_MIP_LEVELS_MAX {
        return Err(ConfigError::Invalid(format!(
            "[textures] max_mip_levels = {} fora do intervalo valido 0..{}",
            configuration.texture_max_mip_levels, TEXTURE_MAX_MIP_LEVELS_MAX
        )));
    }
    if configuration.max_light_instances < 64 || configuration.max_light_instances > 65536 {
        return Err(ConfigError::Invalid(format!(
            "[lighting] max_light_instances = {} fora do intervalo valido 64..65536",
            configuration.max_light_instances
        )));
    }
    if !(SURFACE_CACHE_RAY_BUDGET_MIN..=SURFACE_CACHE_RAY_BUDGET_MAX)
        .contains(&configuration.surface_cache_ray_budget)
    {
        return Err(ConfigError::Invalid(format!(
            "[lighting] surface_cache_ray_budget = {} fora do intervalo valido {}..{}",
            configuration.surface_cache_ray_budget,
            SURFACE_CACHE_RAY_BUDGET_MIN,
            SURFACE_CACHE_RAY_BUDGET_MAX
        )));
    }

    if configuration.fluid_sim_hz < 1 || configuration.fluid_sim_hz > 60 {
        return Err(ConfigError::Invalid(format!(
            "[fluids] sim_hz = {} fora do intervalo valido 1..60",
            configuration.fluid_sim_hz
        )));
    }
    validate_scheduler_config(&configuration.scheduler)?;
    if configuration.fluid_max_dense_pages < 16 || configuration.fluid_max_dense_pages > 2048 {
        return Err(ConfigError::Invalid(format!(
            "[fluids] max_dense_pages = {} fora do intervalo valido 16..2048",
            configuration.fluid_max_dense_pages
        )));
    }
    if configuration.fluid_gpu_slots < 64 || configuration.fluid_gpu_slots > 4096 {
        return Err(ConfigError::Invalid(format!(
            "[fluids] gpu_fluid_slots = {} fora do intervalo valido 64..4096",
            configuration.fluid_gpu_slots
        )));
    }
    if configuration.fluid_micro_particle_capacity > 262144 {
        return Err(ConfigError::Invalid(format!(
            "[fluids] micro_particle_capacity = {} fora do intervalo valido 0..262144",
            configuration.fluid_micro_particle_capacity
        )));
    }
    if configuration.fluid_active_brick_budget_per_tick < 64
        || configuration.fluid_active_brick_budget_per_tick > 65536
    {
        return Err(ConfigError::Invalid(format!(
            "[fluids] active_brick_budget_per_tick = {} fora do intervalo valido 64..65536",
            configuration.fluid_active_brick_budget_per_tick
        )));
    }
    if configuration.fluid_upload_chunks_per_frame < 1
        || configuration.fluid_upload_chunks_per_frame > 256
    {
        return Err(ConfigError::Invalid(format!(
            "[fluids] upload_chunks_per_frame = {} fora do intervalo valido 1..256",
            configuration.fluid_upload_chunks_per_frame
        )));
    }
    if !(64..=32768).contains(&configuration.subvoxel_max_shapes) {
        return Err(ConfigError::Invalid(format!(
            "[subvoxels] max_shapes = {} fora do intervalo valido 64..32768",
            configuration.subvoxel_max_shapes
        )));
    }
    if !(256..=131072).contains(&configuration.subvoxel_max_instances) {
        return Err(ConfigError::Invalid(format!(
            "[subvoxels] max_instances = {} fora do intervalo valido 256..131072",
            configuration.subvoxel_max_instances
        )));
    }
    if !(1..=25).contains(&configuration.subvoxel_render_radius) {
        return Err(ConfigError::Invalid(format!(
            "[subvoxels] render_radius = {} fora do intervalo valido 1..25",
            configuration.subvoxel_render_radius
        )));
    }
    if !(1..=64).contains(&configuration.subvoxel_exact_collider_rebuild_budget) {
        return Err(ConfigError::Invalid(format!(
            "[subvoxels] exact_collider_rebuild_budget = {} fora do intervalo valido 1..64",
            configuration.subvoxel_exact_collider_rebuild_budget
        )));
    }

    if !(RENDER_SCALE_PERCENT_MIN..=RENDER_SCALE_PERCENT_MAX)
        .contains(&configuration.render_scale_percent)
    {
        return Err(ConfigError::Invalid(format!(
            "[lighting] render_scale = {} fora do intervalo valido {}..{}",
            configuration.render_scale_percent, RENDER_SCALE_PERCENT_MIN, RENDER_SCALE_PERCENT_MAX
        )));
    }
    if configuration.vision_limit != 0
        && !(VISION_LIMIT_MIN..=VISION_LIMIT_MAX).contains(&configuration.vision_limit)
    {
        return Err(ConfigError::Invalid(format!(
            "[streaming] vision_limit = {} invalido (0 = sem limite, ou {}..{})",
            configuration.vision_limit, VISION_LIMIT_MIN, VISION_LIMIT_MAX
        )));
    }

    configuration.requested_distances = configuration.current_distances();
    configuration.applied_vision_limit = configuration.vision_limit;
    configuration.apply_distance_limit();

    let hysteresis_margin = configuration.lod_hysteresis_half_chunks.div_ceil(2) + 1;
    let desired_full_vision = (configuration.lod_radius_full + hysteresis_margin).max(
        configuration.radius_simulation.max(
            configuration
                .path_tracing_radius
                .max(configuration.shadow_distance),
        ),
    );
    configuration.full_radius_vision = configuration.radius_vision.min(desired_full_vision);

    let desired_full_generation =
        (configuration.full_radius_vision + 1).max(configuration.path_tracing_radius + 2);
    configuration.full_radius_generation = configuration
        .radius_generation
        .min(desired_full_generation)
        .max(configuration.full_radius_vision);

    let unload_delta = (configuration.radius_unload - configuration.radius_generation).clamp(1, 2);
    configuration.full_radius_unload = configuration
        .radius_unload
        .min(configuration.full_radius_generation + unload_delta);
    if configuration.full_radius_unload <= configuration.full_radius_generation {
        configuration.full_radius_unload = configuration.full_radius_generation + 1;
    }

    configuration.light_radius = configuration
        .full_radius_vision
        .min((configuration.lod_radius_full + 1).max(configuration.path_tracing_radius + 1));
    configuration.light_unload_radius = configuration
        .full_radius_unload
        .min(configuration.light_radius + 1);
    if configuration.light_unload_radius <= configuration.light_radius {
        configuration.light_unload_radius = configuration.light_radius + 1;
    }

    let visible = sphere_count(configuration.full_radius_vision);
    let resident = (sphere_count(configuration.full_radius_unload) * 105).div_ceil(100);
    let light_resident = (sphere_count(configuration.light_unload_radius) * 105).div_ceil(100);
    let simulation = sphere_count(configuration.radius_simulation);
    let scratch =
        (configuration.batches_in_flight as u64) * (configuration.chunks_per_batch as u64);

    if resident >= 65535 {
        return Err(ConfigError::Invalid(format!(
            "full_radius_unload = {} produz {} slots residentes (>= 65535)",
            configuration.full_radius_unload, resident
        )));
    }
    if light_resident >= 65535 {
        return Err(ConfigError::Invalid(format!(
            "light_unload_radius = {} produz {} slots de luz (>= 65535)",
            configuration.light_unload_radius, light_resident
        )));
    }
    if scratch > 256 {
        return Err(ConfigError::Invalid(format!(
            "scratch_chunks = {} excede o limite de 256",
            scratch
        )));
    }

    let work_items = (visible * BRICKS_PER_CHUNK).min(WORK_ITEM_CAPACITY_LIMIT);
    let mirrored = simulation.max(MIRROR_MIN_SIMULATED_CHUNKS);
    let pages =
        (mirrored * MIRROR_PAGE_FACTOR_NUMERATOR).div_ceil(MIRROR_PAGE_FACTOR_DENOMINATOR);
    let ring = next_power_of_two(scratch).max(64);

    configuration.visible_capacity = visible as u32;
    configuration.resident_slots = resident as u32;
    configuration.light_resident_slots = light_resident as u32;
    configuration.scratch_chunks = scratch as u32;
    configuration.mirror_pages = pages as u32;
    configuration.mirror_ring_slots = ring as u32;
    configuration.work_item_capacity = work_items as u32;
    configuration.work_queue_slot_words = WORK_QUEUE_STATE_WORDS + configuration.work_item_capacity;

    let coarse_visible = sphere_count(configuration.lod_radius_coarse);
    let coarse_resident =
        (sphere_count(configuration.lod_radius_coarse_unload) * 105).div_ceil(100);
    if coarse_visible == 0 || coarse_visible > 65535 {
        return Err(ConfigError::Invalid(format!(
            "lod.radius_coarse = {} produz {} visiveis coarse (> 65535)",
            configuration.lod_radius_coarse, coarse_visible
        )));
    }
    let coarse_items =
        (coarse_visible * COARSE_REGIONS_PER_CHUNK).min(COARSE_WORK_ITEM_CAPACITY_LIMIT);
    configuration.coarse_visible_capacity = coarse_visible as u32;
    configuration.coarse_resident_slots = coarse_resident as u32;
    configuration.coarse_work_item_capacity = coarse_items as u32;
    configuration.coarse_work_queue_slot_words =
        COARSE_WORK_QUEUE_STATE_WORDS + configuration.coarse_work_item_capacity;

    let frames = configuration.frames_in_flight as u64;
    let scratch_bytes = scratch * 32768 * 4;
    let full_pool_bytes = resident * (3170 * 4 + 8192 * 4 + 2064 + 33 * 4);
    let work_queue_bytes = frames * (configuration.work_queue_slot_words as u64) * 4;
    let heavy_queue_bytes = frames * 131072 * 12;
    let coarse_pool_bytes = coarse_resident * (16 * 4 + 512 * 2 + 16);
    let coarse_queue_bytes = frames * (configuration.coarse_work_queue_slot_words as u64) * 4;
    let rejected_queue_bytes = frames
        * (6 * HIZ_REJECTED_STATE_WORDS * 4
            + (2 * visible + coarse_visible + work_items + coarse_items) * 4
            + 131072 * 12);
    let legacy_light_bytes = if configuration.legacy_block_light {
        light_resident * 32768 * 2
    } else {
        0
    };
    let entity_light_bytes = if configuration.render_features.needs_light_grid() {
        frames
            * ((configuration.max_light_instances as u64) * 64
                + 65536 * 8
                + 131072 * 8
                + 1048576 * 4)
    } else {
        0
    };
    let surface_cache_bytes = if configuration.render_features.gi_surface_cache_active() {
        SURFACE_CACHE_PERSISTENT_ESTIMATE_BYTES
    } else {
        0
    };
    let sky_exposure_bytes = if configuration.render_features.sky_exposure_active() {
        crate::SKY_EXPOSURE_BYTES
    } else {
        0
    };
    let cloud_bytes = if configuration.render_features.clouds_active() {
        crate::CLOUD_MAP_BYTES
    } else {
        0
    };
    let particle_bytes = if configuration.render_features.particles_active() {
        crate::PARTICLE_POOL_BYTES
    } else {
        0
    };
    let fluid_bytes = if configuration.fluids_enabled {
        let meso_pool_bytes = (configuration.fluid_gpu_slots as u64) * (1024 * 4 + 32768 * 4);
        let meso_wq_bytes = (configuration.frames_in_flight as u64)
            * (8 + (configuration.fluid_gpu_slots.min(visible as u32) as u64) * 4096)
            * 4;
        let micro_ring_bytes = (configuration.fluid_micro_particle_capacity as u64) * 32;
        let hydrology_side = configuration.hydrology_window_side();
        let hydrology_tiles_bytes = crate::hydrology_tiles_bytes(hydrology_side);
        let settled_surfaces_bytes = crate::settled_surfaces_bytes(hydrology_side);
        meso_pool_bytes
            + meso_wq_bytes
            + micro_ring_bytes
            + hydrology_tiles_bytes
            + settled_surfaces_bytes
    } else {
        0
    };
    let subvoxel_pool_bytes = (configuration.subvoxel_max_shapes as u64) * SUBVOXEL_SLOT_GPU_BYTES;
    let subvoxel_instances_and_queues_bytes = (configuration.frames_in_flight as u64)
        * (configuration.subvoxel_max_instances as u64)
        * 32
        + (configuration.subvoxel_max_instances as u64) * 3 * 4;
    let subvoxel_hash_bytes = SUBVOXEL_HASH_CAPACITY * 16;
    let subvoxel_bytes = subvoxel_pool_bytes + subvoxel_instances_and_queues_bytes + subvoxel_hash_bytes;

    let geometry_list_bytes = if configuration.expands_geometry_in_compute() {
        crate::GEOMETRY_LIST_BYTES
    } else {
        0
    };

    configuration.provisioned_device_bytes = scratch_bytes
        + full_pool_bytes
        + work_queue_bytes
        + heavy_queue_bytes
        + coarse_pool_bytes
        + coarse_queue_bytes
        + rejected_queue_bytes
        + legacy_light_bytes
        + entity_light_bytes
        + surface_cache_bytes
        + sky_exposure_bytes
        + crate::BIOME_TINT_MAP_BYTES
        + 2 * crate::WIND_FIELD_BYTES
        + cloud_bytes
        + particle_bytes
        + fluid_bytes
        + subvoxel_bytes
        + geometry_list_bytes;

    Ok(())
}

fn scheduler_preset_name(preset: SchedulerPreset) -> &'static str {
    match preset {
        SchedulerPreset::Performance => "performance",
        SchedulerPreset::Balanced => "balanced",
        SchedulerPreset::HighFidelity => "high_fidelity",
    }
}

fn validate_scheduler_config(scheduler: &SimulationSchedulerConfig) -> Result<(), ConfigError> {
    let checks: [(&str, u32, u32, u32); 14] = [
        (
            "[scheduler] background_workers",
            scheduler.background_workers,
            0,
            SCHEDULER_BACKGROUND_WORKERS_MAX,
        ),
        (
            "[scheduler] wind_interval_ticks",
            scheduler.wind_interval_ticks,
            1,
            SCHEDULER_WIND_INTERVAL_TICKS_MAX,
        ),
        (
            "[scheduler] wind_pages_per_tick",
            scheduler.wind_pages_per_tick,
            1,
            SCHEDULER_WIND_PAGES_PER_TICK_MAX,
        ),
        (
            "[scheduler] fluid_interval_ticks",
            scheduler.fluid_interval_ticks,
            1,
            SCHEDULER_FLUID_INTERVAL_TICKS_MAX,
        ),
        (
            "[scheduler] fluid_audit_interval_ticks",
            scheduler.fluid_audit_interval_ticks,
            1,
            SCHEDULER_FLUID_AUDIT_INTERVAL_TICKS_MAX,
        ),
        (
            "[scheduler] fluid_substeps_per_tick",
            scheduler.fluid_substeps_per_tick,
            1,
            SCHEDULER_FLUID_SUBSTEPS_PER_TICK_MAX,
        ),
        (
            "[scheduler] biome_map_interval_ticks",
            scheduler.biome_map_interval_ticks,
            1,
            SCHEDULER_BIOME_MAP_INTERVAL_TICKS_MAX,
        ),
        (
            "[scheduler] biome_tiles_per_step",
            scheduler.biome_tiles_per_step,
            1,
            SCHEDULER_BIOME_TILES_PER_STEP_MAX,
        ),
        (
            "[scheduler] collider_interval_ticks",
            scheduler.collider_interval_ticks,
            1,
            SCHEDULER_COLLIDER_INTERVAL_TICKS_MAX,
        ),
        (
            "[scheduler] collider_dispatch_budget",
            scheduler.collider_dispatch_budget,
            1,
            SCHEDULER_COLLIDER_DISPATCH_BUDGET_MAX,
        ),
        (
            "[scheduler] hydrology_interval_ticks",
            scheduler.hydrology_interval_ticks,
            1,
            SCHEDULER_HYDROLOGY_INTERVAL_TICKS_MAX,
        ),
        (
            "[scheduler] hydrology_settlement_rows_per_band",
            scheduler.hydrology_settlement_rows_per_band,
            SCHEDULER_HYDROLOGY_ROWS_PER_BAND_MIN,
            SCHEDULER_HYDROLOGY_ROWS_PER_BAND_MAX,
        ),
        (
            "[scheduler] large_areas_interval_ticks",
            scheduler.large_areas_interval_ticks,
            1,
            SCHEDULER_LARGE_AREAS_INTERVAL_TICKS_MAX,
        ),
        (
            "[scheduler] chunk_ticker_interval_ticks",
            scheduler.chunk_ticker_interval_ticks,
            1,
            SCHEDULER_CHUNK_TICKER_INTERVAL_TICKS_MAX,
        ),
    ];
    for (name, value, minimum, maximum) in checks {
        if !(minimum..=maximum).contains(&value) {
            return Err(ConfigError::Invalid(format!(
                "{name} = {value} fora do intervalo valido {minimum}..={maximum}"
            )));
        }
    }
    Ok(())
}

fn is_valid_ini_section(section: &str) -> bool {
    matches!(
        section,
        "streaming"
            | "compute"
            | "sync"
            | "lod"
            | "lighting"
            | "textures"
            | "occlusion"
            | "assets"
            | "fluids"
            | "subvoxels"
            | "save"
            | "graphics"
            | "world"
            | "scheduler"
            | "audio"
    )
}

fn allowed_device_budget(device_local_budget_bytes: u64) -> u64 {
    (device_local_budget_bytes * CONFIG_BUDGET_MARGIN_NUMERATOR) / CONFIG_BUDGET_MARGIN_DENOMINATOR
}

fn parse_acoustic_quality(
    value_raw: &str,
    path: &str,
    line_index: usize,
) -> Result<AcousticQuality, ConfigError> {
    [
        AcousticQuality::Off,
        AcousticQuality::Occlusion,
        AcousticQuality::Full,
    ]
    .into_iter()
    .find(|quality| acoustic_quality_name(*quality) == value_raw)
    .ok_or_else(|| {
        ConfigError::Invalid(format!(
            "{}:{}: valor malformado '{}' para '[audio] quality' (esperado off, occlusion ou full)",
            path,
            line_index + 1,
            value_raw
        ))
    })
}

fn parse_bool_value(
    value_raw: &str,
    path: &str,
    line_index: usize,
    key_label: &str,
) -> Result<bool, ConfigError> {
    match value_raw {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ConfigError::Invalid(format!(
            "{}:{}: valor malformado '{}' para '{}' (esperado true ou false)",
            path,
            line_index + 1,
            value_raw,
            key_label
        ))),
    }
}

fn parse_u32_value(
    value_raw: &str,
    path: &str,
    line_index: usize,
    key_label: &str,
) -> Result<u32, ConfigError> {
    value_raw.parse::<u32>().map_err(|_| {
        ConfigError::Invalid(format!(
            "{}:{}: valor malformado '{}' para '{}'",
            path,
            line_index + 1,
            value_raw,
            key_label
        ))
    })
}

pub(crate) fn texture_filter_name(filter: TextureFilterMode) -> &'static str {
    match filter {
        TextureFilterMode::Trilinear => "trilinear",
        TextureFilterMode::NearestMipLinear => "nearest_mip_linear",
        TextureFilterMode::Nearest => "nearest",
    }
}

pub(crate) fn gi_quality_name(quality: GiQuality) -> &'static str {
    match quality {
        GiQuality::Full => "full",
        GiQuality::Reduced => "reduced",
    }
}

pub(crate) fn lighting_mode_name(mode: LightingMode) -> &'static str {
    match mode {
        LightingMode::Unlit => "unlit",
        LightingMode::Lit => "lit",
    }
}

pub(crate) fn shadow_mode_name(mode: ShadowMode) -> &'static str {
    match mode {
        ShadowMode::Off => "off",
        ShadowMode::SunOnly => "sun_only",
        ShadowMode::Full => "full",
    }
}

pub(crate) fn ao_mode_name(mode: AoMode) -> &'static str {
    match mode {
        AoMode::Off => "off",
        AoMode::VoxelCorner => "voxel_corner",
    }
}

pub(crate) fn direct_light_mode_name(mode: DirectLightMode) -> &'static str {
    match mode {
        DirectLightMode::Off => "off",
        DirectLightMode::GridDirect => "grid_direct",
        DirectLightMode::RestirDi => "restir_di",
    }
}

pub(crate) fn gi_mode_name(mode: GiMode) -> &'static str {
    match mode {
        GiMode::Off => "off",
        GiMode::WavefrontPtRestirGi => "wavefront_pt",
        GiMode::SurfaceCacheGi => "surface_cache",
    }
}

pub(crate) fn surface_cache_filter_name(mode: SurfaceCacheFilterMode) -> &'static str {
    match mode {
        SurfaceCacheFilterMode::Bilinear => "bilinear",
        SurfaceCacheFilterMode::Nearest => "nearest",
    }
}

pub(crate) fn cloud_mode_name(mode: CloudMode) -> &'static str {
    match mode {
        CloudMode::Off => "off",
        CloudMode::Simple => "simple",
        CloudMode::Full => "full",
    }
}

pub(crate) fn ground_fog_name(enabled: bool) -> &'static str {
    if enabled { "on" } else { "off" }
}

pub(crate) fn acoustic_quality_name(quality: AcousticQuality) -> &'static str {
    match quality {
        AcousticQuality::Off => "off",
        AcousticQuality::Occlusion => "occlusion",
        AcousticQuality::Full => "full",
    }
}

pub(crate) fn wind_push_name(enabled: bool) -> &'static str {
    if enabled { "on" } else { "off" }
}

pub(crate) fn particle_mode_name(mode: ParticleMode) -> &'static str {
    match mode {
        ParticleMode::Off => "off",
        ParticleMode::Low => "low",
        ParticleMode::Full => "full",
    }
}

fn adopt_matching_preset_graphics(features: &mut RenderFeatureSettings) {
    let matching = RENDER_QUALITY_PRESETS
        .into_iter()
        .filter(|preset| *preset != RenderQualityPreset::Light)
        .map(RenderFeatureSettings::from_preset)
        .find(|candidate| {
            *candidate
                == RenderFeatureSettings {
                    clouds: candidate.clouds,
                    ground_fog: candidate.ground_fog,
                    particles: candidate.particles,
                    ..*features
                }
        });
    if let Some(preset_features) = matching {
        *features = preset_features;
    }
}

fn parse_geometry_pipeline(
    value_raw: &str,
    path: &str,
    line_index: usize,
) -> Result<GeometryPipelinePreference, ConfigError> {
    GeometryPipelinePreference::from_name(value_raw)
        .ok_or_else(|| malformed_value(path, line_index, value_raw, "[graphics] geometry_pipeline"))
}

fn parse_cloud_mode(
    value_raw: &str,
    path: &str,
    line_index: usize,
) -> Result<CloudMode, ConfigError> {
    match value_raw {
        "off" => Ok(CloudMode::Off),
        "simple" => Ok(CloudMode::Simple),
        "full" => Ok(CloudMode::Full),
        _ => Err(malformed_value(path, line_index, value_raw, "[graphics] clouds")),
    }
}

fn parse_ground_fog(value_raw: &str, path: &str, line_index: usize) -> Result<bool, ConfigError> {
    match value_raw {
        "off" => Ok(false),
        "on" => Ok(true),
        _ => Err(malformed_value(path, line_index, value_raw, "[graphics] ground_fog")),
    }
}

fn parse_wind_push(value_raw: &str, path: &str, line_index: usize) -> Result<bool, ConfigError> {
    match value_raw {
        "off" => Ok(false),
        "on" => Ok(true),
        _ => Err(malformed_value(path, line_index, value_raw, "[world] wind_push")),
    }
}

fn parse_particle_mode(
    value_raw: &str,
    path: &str,
    line_index: usize,
) -> Result<ParticleMode, ConfigError> {
    match value_raw {
        "off" => Ok(ParticleMode::Off),
        "low" => Ok(ParticleMode::Low),
        "full" => Ok(ParticleMode::Full),
        _ => Err(malformed_value(path, line_index, value_raw, "[graphics] particles")),
    }
}

fn malformed_value(path: &str, line_index: usize, value_raw: &str, key_label: &str) -> ConfigError {
    ConfigError::Invalid(format!(
        "{}:{}: valor malformado '{}' para '{}'",
        path,
        line_index + 1,
        value_raw,
        key_label
    ))
}

fn parse_lighting_mode(
    value_raw: &str,
    path: &str,
    line_index: usize,
) -> Result<LightingMode, ConfigError> {
    match value_raw {
        "lit" => Ok(LightingMode::Lit),
        "unlit" => Ok(LightingMode::Unlit),
        _ => Err(ConfigError::Invalid(format!(
            "{}:{}: valor malformado '{}' para '[lighting] mode'",
            path,
            line_index + 1,
            value_raw
        ))),
    }
}

fn parse_shadow_mode(
    value_raw: &str,
    path: &str,
    line_index: usize,
) -> Result<ShadowMode, ConfigError> {
    match value_raw {
        "off" => Ok(ShadowMode::Off),
        "sun_only" => Ok(ShadowMode::SunOnly),
        "full" => Ok(ShadowMode::Full),
        _ => Err(ConfigError::Invalid(format!(
            "{}:{}: valor malformado '{}' para '[lighting] shadows'",
            path,
            line_index + 1,
            value_raw
        ))),
    }
}

fn parse_ao_mode(value_raw: &str, path: &str, line_index: usize) -> Result<AoMode, ConfigError> {
    match value_raw {
        "off" => Ok(AoMode::Off),
        "voxel_corner" => Ok(AoMode::VoxelCorner),
        _ => Err(ConfigError::Invalid(format!(
            "{}:{}: valor malformado '{}' para '[lighting] ao'",
            path,
            line_index + 1,
            value_raw
        ))),
    }
}

fn parse_direct_light_mode(
    value_raw: &str,
    path: &str,
    line_index: usize,
) -> Result<DirectLightMode, ConfigError> {
    match value_raw {
        "off" => Ok(DirectLightMode::Off),
        "grid_direct" => Ok(DirectLightMode::GridDirect),
        "restir_di" => Ok(DirectLightMode::RestirDi),
        _ => Err(ConfigError::Invalid(format!(
            "{}:{}: valor malformado '{}' para '[lighting] direct_mode'",
            path,
            line_index + 1,
            value_raw
        ))),
    }
}

fn parse_gi_mode(value_raw: &str, path: &str, line_index: usize) -> Result<GiMode, ConfigError> {
    match value_raw {
        "off" => Ok(GiMode::Off),
        "wavefront_pt" => Ok(GiMode::WavefrontPtRestirGi),
        "surface_cache" => Ok(GiMode::SurfaceCacheGi),
        _ => Err(ConfigError::Invalid(format!(
            "{}:{}: valor malformado '{}' para '[lighting] gi_mode'",
            path,
            line_index + 1,
            value_raw
        ))),
    }
}

fn parse_gi_quality(
    value_raw: &str,
    path: &str,
    line_index: usize,
) -> Result<GiQuality, ConfigError> {
    match value_raw {
        "full" => Ok(GiQuality::Full),
        "reduced" => Ok(GiQuality::Reduced),
        _ => Err(ConfigError::Invalid(format!(
            "{}:{}: valor malformado '{}' para '[lighting] gi_quality'",
            path,
            line_index + 1,
            value_raw
        ))),
    }
}

fn parse_surface_cache_filter_mode(
    value_raw: &str,
    path: &str,
    line_index: usize,
) -> Result<SurfaceCacheFilterMode, ConfigError> {
    match value_raw {
        "bilinear" => Ok(SurfaceCacheFilterMode::Bilinear),
        "nearest" => Ok(SurfaceCacheFilterMode::Nearest),
        _ => Err(ConfigError::Invalid(format!(
            "{}:{}: valor malformado '{}' para '[lighting] surface_cache_filter'",
            path,
            line_index + 1,
            value_raw
        ))),
    }
}

pub(crate) fn update_ini_section_keys(
    existing: &str,
    target_section: &str,
    desired_pairs: &[(&str, &str)],
    line_ending: &str,
) -> String {
    let mut output_lines: Vec<String> = Vec::new();
    let mut written_keys = vec![false; desired_pairs.len()];
    let mut current_section = String::new();
    let mut saw_target_section = false;
    let mut flushed_missing_for_target = false;

    for raw_line in existing.lines() {
        let trimmed = raw_line.trim();
        let without_comment = match trimmed.find(';') {
            Some(index) => trimmed[..index].trim(),
            None => trimmed,
        };
        if without_comment.starts_with('[') && without_comment.ends_with(']') && without_comment.len() >= 2 {
            if current_section == target_section && !flushed_missing_for_target {
                for (index, (key, value)) in desired_pairs.iter().enumerate() {
                    if !written_keys[index] {
                        output_lines.push(format!("{key}={value}"));
                        written_keys[index] = true;
                    }
                }
                flushed_missing_for_target = true;
            }
            current_section = without_comment[1..without_comment.len() - 1].to_owned();
            if current_section == target_section {
                saw_target_section = true;
            }
            output_lines.push(raw_line.to_owned());
            continue;
        }
        if current_section == target_section
            && !without_comment.is_empty()
            && let Some(equals_index) = without_comment.find('=')
        {
            let key = without_comment[..equals_index].trim();
            if let Some(pair_index) = desired_pairs.iter().position(|(k, _)| *k == key) {
                let (desired_key, desired_value) = desired_pairs[pair_index];
                output_lines.push(format!(
                    "{desired_key}={desired_value}{}",
                    inline_comment(raw_line)
                ));
                written_keys[pair_index] = true;
                continue;
            }
        }
        output_lines.push(raw_line.to_owned());
    }

    if saw_target_section && !flushed_missing_for_target {
        for (index, (key, value)) in desired_pairs.iter().enumerate() {
            if !written_keys[index] {
                output_lines.push(format!("{key}={value}"));
            }
        }
    } else if !saw_target_section {
        if !output_lines.is_empty() && !output_lines.last().is_some_and(String::is_empty) {
            output_lines.push(String::new());
        }
        output_lines.push(format!("[{target_section}]"));
        for (key, value) in desired_pairs {
            output_lines.push(format!("{key}={value}"));
        }
    }

    let mut result = output_lines.join(line_ending);
    result.push_str(line_ending);
    result
}

fn inline_comment(raw_line: &str) -> &str {
    match raw_line.find(';') {
        Some(index) => &raw_line[raw_line[..index].trim_end().len()..],
        None => "",
    }
}

fn sphere_count(radius: u32) -> u64 {
    let radius_i64 = radius as i64;
    let radius_squared = radius_i64 * radius_i64;
    let mut count: u64 = 0;
    for x in -radius_i64..=radius_i64 {
        for y in -radius_i64..=radius_i64 {
            for z in -radius_i64..=radius_i64 {
                if x * x + y * y + z * z <= radius_squared {
                    count += 1;
                }
            }
        }
    }
    count
}

fn next_power_of_two(value: u64) -> u64 {
    let mut power_of_two: u64 = 1;
    while power_of_two < value {
        power_of_two *= 2;
    }
    power_of_two
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_real_vox_ini_and_profiling_ini() {
        let vox_ini = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vox.ini");
        assert!(vox_ini.is_file(), "fixture vox.ini deve existir");
        let cfg = Config::load(Some(&vox_ini)).expect("vox.ini deve carregar");
        assert!((8..=25).contains(&cfg.radius_vision));
        assert_eq!(cfg.radius_generation, 22);
        assert_eq!(cfg.radius_unload, 23);
        assert!(cfg.lod_radius_full >= 1 && cfg.lod_radius_full <= cfg.radius_vision);
        assert_eq!(cfg.lod_radius_coarse, 24);
        assert_eq!(cfg.pack_path, "game.vpack");
        assert!(cfg.resident_slots > 0);
        assert!(cfg.coarse_resident_slots > 0);
        assert!(cfg.provisioned_device_bytes > 0);
        assert_eq!(
            cfg.work_item_capacity as u64,
            (cfg.visible_capacity as u64 * 1024).min(WORK_ITEM_CAPACITY_LIMIT)
        );

        let prof_ini = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.agents/skills/vox-performance-analysis/resources/vox_profiling.ini");
        assert!(prof_ini.is_file(), "vox_profiling.ini deve existir");
        let prof_cfg = Config::load(Some(&prof_ini)).expect("vox_profiling.ini deve carregar");
        assert!(prof_cfg.visible_capacity > 0);
        assert!(prof_cfg.provisioned_device_bytes > 0);
    }

    #[test]
    fn mirror_pool_holds_every_neighbour_of_the_camera_chunk() {
        let nearest = Config::parse_from_str("[streaming]\nsimulation=1\n", "nearest").unwrap();
        assert!(u64::from(nearest.mirror_pages) >= MIRROR_MIN_SIMULATED_CHUNKS);
    }

    #[test]
    fn work_queues_stop_growing_at_the_capacity_limit() {
        let far = Config::parse_from_str(
            "[streaming]\nvision=24\ngeneration=24\nunload=25\n[lod]\nradius_full=14\nradius_coarse=24\n",
            "far",
        )
        .unwrap();
        assert_eq!(far.work_item_capacity as u64, WORK_ITEM_CAPACITY_LIMIT);
        assert_eq!(
            far.coarse_work_item_capacity as u64,
            COARSE_WORK_ITEM_CAPACITY_LIMIT
        );
        assert_eq!(
            far.work_queue_slot_words,
            WORK_QUEUE_STATE_WORDS + far.work_item_capacity
        );
    }

    #[test]
    fn reject_invalid_streaming_and_scratch_rules() {
        let bad_unload = "[streaming]\nvision=8\ngeneration=10\nunload=10\n";
        assert!(Config::parse_from_str(bad_unload, "bad_unload").is_err());

        let bad_vision = "[streaming]\nvision=26\ngeneration=26\nunload=27\n";
        assert!(Config::parse_from_str(bad_vision, "bad_vision").is_err());

        let bad_scratch = "[compute]\nchunks_per_batch=64\nbatches_in_flight=5\n";
        assert!(Config::parse_from_str(bad_scratch, "bad_scratch").is_err());
    }

    #[test]
    fn parse_render_features_and_legacy_aliases() {
        let cfg = Config::parse_from_str(
            "[lighting]\nmode=lit\nshadows=sun_only\nao=voxel_corner\ndirect_mode=grid_direct\ngi_mode=wavefront_pt\ngi_bounce_shadows=false\n",
            "features",
        )
        .expect("features validas");
        assert_eq!(cfg.render_features.lighting_mode, LightingMode::Lit);
        assert_eq!(cfg.render_features.shadow_mode, ShadowMode::SunOnly);
        assert_eq!(cfg.render_features.ao_mode, AoMode::VoxelCorner);
        assert_eq!(cfg.render_features.direct_light_mode, DirectLightMode::GridDirect);
        assert_eq!(cfg.render_features.gi_mode, GiMode::WavefrontPtRestirGi);
        assert!(!cfg.render_features.gi_bounce_shadows);
        assert!(cfg.render_features.needs_light_grid());
        assert!(!cfg.lighting_direct_restir);

        let legacy_off = Config::parse_from_str(
            "[lighting]\ndirect_restir=false\npath_tracing_radius=0\n",
            "legacy_off",
        )
        .expect("legacy off valido");
        assert_eq!(legacy_off.render_features.direct_light_mode, DirectLightMode::Off);
        assert_eq!(legacy_off.render_features.gi_mode, GiMode::Off);
        assert!(!legacy_off.render_features.needs_light_grid());

        let ultra_cfg = Config::parse_from_str("[lighting]\ngi_mode=wavefront_pt\n", "ultra")
            .expect("ultra valido");
        assert!(ultra_cfg.provisioned_device_bytes > legacy_off.provisioned_device_bytes);
        assert_eq!(
            RenderFeatureSettings::from_preset(RenderQualityPreset::Unlit).composite_variant(),
            0
        );
        assert_eq!(
            RenderFeatureSettings::from_preset(RenderQualityPreset::Low).composite_variant(),
            1
        );
        assert_eq!(
            RenderFeatureSettings::from_preset(RenderQualityPreset::Ultra).composite_variant(),
            2
        );
    }

    #[test]
    fn save_render_features_roundtrip_preserves_comments() {
        let temp_path = std::env::temp_dir().join(format!(
            "vox_lft_roundtrip_{}.ini",
            std::process::id()
        ));
        let initial = "; header comment\n[streaming]\nvision=8\ngeneration=9\nunload=10\n\n[lighting]\n; keep this comment\ndirect_restir=true\nmax_jobs_per_frame=64\n";
        fs::write(&temp_path, initial).expect("escrever ini temporario");

        let mut cfg = Config::load(Some(&temp_path)).expect("carregar ini temporario");
        cfg.render_features = RenderFeatureSettings::from_preset(RenderQualityPreset::Medium);
        cfg.render_features.gi_bounce_shadows = false;
        cfg.save_render_features(&temp_path)
            .expect("salvar render features");

        let saved_text = fs::read_to_string(&temp_path).expect("ler ini salvo");
        assert!(saved_text.contains("; header comment"));
        assert!(saved_text.contains("; keep this comment"));
        assert!(saved_text.contains("max_jobs_per_frame=64"));

        let reloaded = Config::load(Some(&temp_path)).expect("recarregar ini salvo");
        assert_eq!(reloaded.render_features, cfg.render_features);
        assert_eq!(reloaded.light_max_jobs_per_frame, 64);

        let _ = fs::remove_file(&temp_path);
    }

    #[test]
    fn surface_cache_gi_config_signature_budget_and_roundtrip() {
        let cfg = Config::parse_from_str(
            "[lighting]\ngi_mode=surface_cache\nsurface_cache_filter=nearest\nsurface_cache_ray_budget=163840\n",
            "scgi",
        )
        .expect("surface cache config valido");
        assert_eq!(cfg.render_features.gi_mode, GiMode::SurfaceCacheGi);
        assert!(cfg.render_features.gi_active());
        assert!(cfg.render_features.gi_surface_cache_active());
        assert!(!cfg.render_features.gi_wavefront_restir_active());
        assert_eq!(
            cfg.render_features.surface_cache_filter,
            SurfaceCacheFilterMode::Nearest
        );
        assert_eq!(cfg.surface_cache_ray_budget, 163_840);
        assert!(cfg.render_features.needs_light_grid());

        let wf_cfg = Config::parse_from_str("[lighting]\ngi_mode=wavefront_pt\n", "wf")
            .expect("wavefront config valido");
        let off_cfg = Config::parse_from_str("[lighting]\ngi_mode=off\n", "off")
            .expect("off config valido");
        assert_ne!(
            cfg.render_features.topology_signature(),
            wf_cfg.render_features.topology_signature()
        );
        assert!(cfg.provisioned_device_bytes > off_cfg.provisioned_device_bytes);

        let low_budget =
            "[lighting]\ngi_mode=surface_cache\nsurface_cache_ray_budget=1024\n";
        assert!(Config::parse_from_str(low_budget, "low_budget").is_err());

        let high_budget =
            "[lighting]\ngi_mode=surface_cache\nsurface_cache_ray_budget=1000000\n";
        assert!(Config::parse_from_str(high_budget, "high_budget").is_err());

        let temp_path = std::env::temp_dir().join(format!(
            "vox_scgi_roundtrip_{}.ini",
            std::process::id()
        ));
        let initial = "; scgi header\n[streaming]\nvision=8\ngeneration=9\nunload=10\n\n[lighting]\n; keep me\ngi_mode=off\n";
        fs::write(&temp_path, initial).expect("escrever ini temporario");
        cfg.save_render_features(&temp_path)
            .expect("salvar surface cache features");
        let saved = fs::read_to_string(&temp_path).expect("ler ini salvo");
        assert!(saved.contains("; scgi header"));
        assert!(saved.contains("; keep me"));
        let reloaded = Config::load(Some(&temp_path)).expect("recarregar ini salvo");
        assert_eq!(reloaded.render_features.gi_mode, GiMode::SurfaceCacheGi);
        assert_eq!(
            reloaded.render_features.surface_cache_filter,
            SurfaceCacheFilterMode::Nearest
        );
        assert_eq!(reloaded.surface_cache_ray_budget, 163_840);
        let _ = fs::remove_file(&temp_path);
    }

    fn large_streaming_config(extra: &str) -> Config {
        let text = format!(
            "[streaming]\nvision=16\ngeneration=22\nunload=23\nshadow_distance=6\n{extra}[lod]\nradius_full=14\nradius_coarse=24\nradius_coarse_unload=26\n"
        );
        Config::parse_from_str(&text, "large").unwrap()
    }

    #[test]
    fn legacy_ini_keeps_current_values() {
        let cfg = large_streaming_config("");
        assert_eq!(cfg.current_distances(), cfg.requested_distances);
        assert_eq!(cfg.radius_vision, 16);
        assert_eq!(cfg.radius_generation, 22);
        assert_eq!(cfg.radius_unload, 23);
        assert_eq!(cfg.lod_radius_full, 14);
        assert_eq!(cfg.lod_radius_coarse, 24);
        assert_eq!(cfg.lod_radius_coarse_unload, 26);
        assert_eq!(cfg.render_scale_percent, 100);
        assert_eq!(cfg.render_features.gi_quality, GiQuality::Full);
        assert_eq!(cfg.vision_limit, 0);
        assert!(cfg.auto_fit_memory);
    }

    #[test]
    fn quality_presets_round_trip_through_ini() {
        let directory = std::env::temp_dir().join(format!("vox_presets_{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("vox.ini");
        for preset in RENDER_QUALITY_PRESETS {
            fs::write(&path, "; topo\n[streaming]\n; visao\nvision=16\ngeneration=22\nunload=23\n[lighting]\n; luz\nmode=lit\n[lod]\nradius_coarse=24\nradius_coarse_unload=26\n").unwrap();
            let mut cfg = Config::load(Some(&path)).unwrap();
            cfg.apply_quality_preset(preset);
            assert_eq!(cfg.detect_quality_preset(), Some(preset));
            cfg.save_render_features(&path).unwrap();
            let saved = fs::read_to_string(&path).unwrap();
            assert!(
                saved.contains("; topo") && saved.contains("; visao") && saved.contains("; luz")
            );
            assert!(saved.contains("vision=16"));
            let reloaded = Config::load(Some(&path)).unwrap();
            assert_eq!(reloaded.detect_quality_preset(), Some(preset));
        }
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn graphics_settings_parse_and_follow_the_lighting_preset() {
        let explicit = Config::parse_from_str(
            "[graphics]\nclouds=simple\nground_fog=off\nparticles=low\n[world]\nday_length_minutes=40\nfixed_time=0.5\nwind_push=off\n",
            "graficos",
        )
        .expect("valores validos");
        assert_eq!(explicit.render_features.clouds, CloudMode::Simple);
        assert!(!explicit.render_features.ground_fog);
        assert_eq!(explicit.render_features.particles, ParticleMode::Low);
        assert_eq!(explicit.world_day_length_minutes, 40);
        assert!(!explicit.wind_push);
        assert_eq!(explicit.world_fixed_time, Some(0.5));

        let low = Config::parse_from_str(
            "[lighting]\nmode=lit\nshadows=off\nao=voxel_corner\ndirect_mode=grid_direct\ngi_mode=off\ngi_bounce_shadows=false\n",
            "arquivo antigo",
        )
        .expect("arquivo antigo valido");
        assert_eq!(low.render_features.clouds, CloudMode::Simple);
        assert_eq!(low.render_features.particles, ParticleMode::Low);

        for invalid in [
            "[graphics]\nclouds=muitas\n",
            "[world]\nfixed_time=1.5\n",
            "[world]\nday_length_minutes=2\n",
        ] {
            assert!(Config::parse_from_str(invalid, "invalido").is_err());
        }
    }

    #[test]
    fn preset_shadow_distance_is_clamped_to_vision() {
        let mut cfg = Config::parse_from_str(
            "[streaming]\nvision=5\ngeneration=6\nunload=7\n[lod]\nradius_full=4\n",
            "small",
        )
        .unwrap();
        cfg.apply_quality_preset(RenderQualityPreset::Ultra);
        assert_eq!(cfg.shadow_distance, 5);
        assert_eq!(
            cfg.detect_quality_preset(),
            Some(RenderQualityPreset::Ultra)
        );
    }

    #[test]
    fn vision_limit_reduces_effective_distances_only() {
        let cfg = large_streaming_config("vision_limit=10\n");
        assert_eq!(cfg.radius_vision, 10);
        assert_eq!(cfg.radius_generation, 12);
        assert_eq!(cfg.radius_unload, 13);
        assert_eq!(cfg.lod_radius_full, 8);
        assert_eq!(cfg.lod_radius_coarse, 16);
        assert_eq!(cfg.lod_radius_coarse_unload, 18);
        assert_eq!(cfg.requested_distances.radius_vision, 16);
        assert_eq!(cfg.requested_distances.lod_radius_coarse, 24);

        for limit in [4, 5, 7, 12, 16, 20, 25] {
            let cfg = large_streaming_config(&format!("vision_limit={limit}\n"));
            assert!(cfg.radius_vision <= limit);
            assert!(cfg.radius_vision <= cfg.radius_generation);
            assert!(cfg.radius_generation < cfg.radius_unload);
            assert!(cfg.lod_radius_full >= 1 && cfg.lod_radius_full <= cfg.radius_vision);
            assert!(cfg.lod_radius_coarse > cfg.lod_radius_full);
            assert!(cfg.lod_radius_coarse_unload > cfg.lod_radius_coarse);
            assert!(cfg.shadow_distance <= cfg.radius_vision);
            assert!(cfg.path_tracing_radius <= cfg.radius_vision);
        }

        let small = Config::parse_from_str("[streaming]\nvision_limit=10\n", "small").unwrap();
        assert_eq!(
            (
                small.radius_vision,
                small.radius_generation,
                small.radius_unload
            ),
            (8, 9, 10)
        );

        for invalid in ["vision_limit=3", "vision_limit=26"] {
            let text = format!("[streaming]\n{invalid}\n");
            assert!(Config::parse_from_str(&text, "invalid").is_err());
        }
        for invalid in ["render_scale=49", "render_scale=101", "gi_quality=half"] {
            let text = format!("[lighting]\n{invalid}\n");
            assert!(Config::parse_from_str(&text, "invalid").is_err());
        }
    }

    #[test]
    fn memory_fit_lowers_distance_until_budget() {
        const GIBIBYTE: u64 = 1024 * 1024 * 1024;
        let cfg = large_streaming_config("");
        let mut previous_vision = 0;
        for gibibytes in [1, 2, 4] {
            let budget = gibibytes * GIBIBYTE;
            let fitted = cfg.fit_to_memory_budget(budget).unwrap();
            println!(
                "{gibibytes} GiB: visao={} coarse={} bytes={} (sem ajuste {})",
                fitted.radius_vision,
                fitted.lod_radius_coarse,
                fitted.provisioned_device_bytes,
                cfg.provisioned_device_bytes
            );
            assert!(fitted.provisioned_device_bytes <= allowed_device_budget(budget));
            assert!(fitted.radius_vision >= previous_vision);
            assert_eq!(fitted.vision_limit, 0);
            assert_eq!(fitted.requested_distances, cfg.requested_distances);
            previous_vision = fitted.radius_vision;
        }

        let tight = cfg.provisioned_device_bytes;
        let fitted = cfg.fit_to_memory_budget(tight).unwrap();
        assert!(fitted.memory_fit_limit >= VISION_LIMIT_MIN);
        assert!(fitted.provisioned_device_bytes <= allowed_device_budget(tight));

        let fixed = large_streaming_config("auto_fit_memory=false\n");
        assert!(fixed.fit_to_memory_budget(tight).is_err());
        assert!(cfg.fit_to_memory_budget(1024 * 1024).is_err());
    }

    #[test]
    fn recommended_preset_follows_budget_thresholds() {
        use GraphicsDeviceKind::{Discrete, Integrated, Other};
        use RenderQualityPreset::{High, HighGi, Low, Medium, Ultra, Unlit};
        for (threshold, below, at) in [
            (DISCRETE_LOW_MINIMUM_BUDGET_BYTES, Unlit, Low),
            (DISCRETE_MEDIUM_MINIMUM_BUDGET_BYTES, Low, Medium),
            (DISCRETE_HIGH_MINIMUM_BUDGET_BYTES, Medium, High),
            (DISCRETE_HIGH_GI_MINIMUM_BUDGET_BYTES, High, HighGi),
            (DISCRETE_ULTRA_MINIMUM_BUDGET_BYTES, HighGi, Ultra),
        ] {
            assert_eq!(recommend_quality_preset(Discrete, threshold - 1), below);
            assert_eq!(recommend_quality_preset(Discrete, threshold), at);
        }
        for kind in [Integrated, Other] {
            let threshold = SHARED_MEMORY_LOW_MINIMUM_BUDGET_BYTES;
            assert_eq!(recommend_quality_preset(kind, threshold - 1), Unlit);
            assert_eq!(recommend_quality_preset(kind, threshold), Low);
            assert_eq!(recommend_quality_preset(kind, 64 * 1024 * MEBIBYTE), Low);
        }
    }

    #[test]
    fn quality_keys_in_ini_count_as_player_choice() {
        for text in [
            "",
            "[streaming]\nvision=16\ngeneration=22\nunload=23\n",
            "[lighting]\nmax_jobs_per_frame=32\npath_tracing_radius=4\nmax_light_instances=16384\n",
            "[lighting]\n; mode=lit\n",
        ] {
            let cfg = Config::parse_from_str(text, "untouched").unwrap();
            assert!(!cfg.quality_selected_by_player, "{text}");
        }
        for text in [
            "[lighting]\nmode=lit\n",
            "[lighting]\nshadows=full\n",
            "[lighting]\nao=off\n",
            "[lighting]\ndirect_mode=off\n",
            "[lighting]\ndirect_restir=true\n",
            "[lighting]\ngi_mode=off\n",
            "[lighting]\ngi_bounce_shadows=true\n",
            "[lighting]\nsurface_cache_filter=nearest\n",
            "[lighting]\nrender_scale=85\n",
            "[lighting]\ngi_quality=full\n",
            "[lighting]\npath_tracing_radius=0\n",
            "[streaming]\nvision_limit=0\n",
            "[streaming]\nshadow_distance=4\n",
        ] {
            let cfg = Config::parse_from_str(text, "chosen").unwrap();
            assert!(cfg.quality_selected_by_player, "{text}");
            assert_eq!(
                cfg.choose_first_launch_quality(
                    GraphicsDeviceKind::Discrete,
                    4096 * MEBIBYTE,
                    false
                )
                .unwrap(),
                None,
                "{text}"
            );
        }
        let custom = Config::parse_from_str("[lighting]\nrender_scale=85\n", "custom").unwrap();
        assert_eq!(custom.render_scale_percent, 85);
    }

    #[test]
    fn replay_and_unknown_budget_keep_the_configuration() {
        let cfg = Config::default();
        let kind = GraphicsDeviceKind::Discrete;
        assert_eq!(
            cfg.choose_first_launch_quality(kind, 4096 * MEBIBYTE, true)
                .unwrap(),
            None
        );
        assert_eq!(
            cfg.choose_first_launch_quality(kind, 0, false).unwrap(),
            None
        );
    }

    #[test]
    fn geometry_pipeline_preference_is_read_and_counted_in_memory() {
        let automatic = Config::parse_from_str("", "automatico").unwrap();
        assert_eq!(
            automatic.geometry_pipeline,
            GeometryPipelinePreference::Auto
        );
        assert!(!automatic.expands_geometry_in_compute());
        for preference in GeometryPipelinePreference::ALL {
            let text = format!("[graphics]\ngeometry_pipeline={}\n", preference.name());
            let chosen = Config::parse_from_str(&text, "escolha").unwrap();
            assert_eq!(chosen.geometry_pipeline, preference);
            assert_eq!(
                chosen.detect_quality_preset(),
                automatic.detect_quality_preset()
            );
            let without_mesh_shader = chosen.with_mesh_shader_available(false).unwrap();
            assert!(without_mesh_shader.expands_geometry_in_compute());
            assert_eq!(
                without_mesh_shader.provisioned_device_bytes,
                automatic.provisioned_device_bytes + crate::GEOMETRY_LIST_BYTES
            );
            assert_eq!(without_mesh_shader.geometry_pipeline, preference);
        }
        assert!(Config::parse_from_str("[graphics]\ngeometry_pipeline=outro\n", "x").is_err());
    }

    #[test]
    fn device_without_mesh_shader_starts_on_the_light_preset() {
        let base = Config::parse_from_str("", "primeira_abertura").unwrap();
        let limited = base.with_mesh_shader_available(false).unwrap();
        let preset_for = |config: &Config, kind, mebibytes| {
            let (chosen, preset) = config
                .choose_first_launch_quality(kind, mebibytes * MEBIBYTE, false)
                .unwrap()
                .unwrap();
            assert_eq!(chosen.detect_quality_preset(), Some(preset));
            preset
        };
        use GraphicsDeviceKind::{Discrete, Integrated};
        for (kind, mebibytes, expected) in [
            (Discrete, 1024, RenderQualityPreset::Unlit),
            (Discrete, 3584, RenderQualityPreset::Light),
            (Discrete, 10240, RenderQualityPreset::Light),
            (Integrated, 4096, RenderQualityPreset::Light),
        ] {
            assert_eq!(preset_for(&limited, kind, mebibytes), expected);
        }
        assert_eq!(preset_for(&base, Discrete, 3584), RenderQualityPreset::High);
    }

    #[test]
    fn light_preset_costs_less_memory_than_low_and_keeps_its_lighting() {
        let base = Config::parse_from_str("[streaming]\nvision=16\ngeneration=22\nunload=23\n[lod]\nradius_full=14\nradius_coarse=24\nradius_coarse_unload=26\n", "leve").unwrap();
        let with_preset = |preset| {
            let values = crate::preset_values(&base, preset);
            crate::apply_values(&base, &values).unwrap()
        };
        let light = with_preset(RenderQualityPreset::Light);
        let low = with_preset(RenderQualityPreset::Low);
        assert_eq!(
            light.detect_quality_preset(),
            Some(RenderQualityPreset::Light)
        );
        assert!(light.provisioned_device_bytes < low.provisioned_device_bytes);
        assert!(light.render_features.is_lit());
        assert!(!light.render_features.sun_shadows_active());
        assert!(!light.render_features.gi_active());
    }

    #[test]
    fn first_launch_applies_preset_and_derives_distances_again() {
        let cfg = large_streaming_config("");
        let untouched = Config::parse_from_str(
            "[streaming]\nvision=16\ngeneration=22\nunload=23\n[lod]\nradius_full=14\nradius_coarse=24\nradius_coarse_unload=26\n",
            "first_launch",
        )
        .unwrap();
        let (chosen, preset) = untouched
            .choose_first_launch_quality(GraphicsDeviceKind::Integrated, 4096 * MEBIBYTE, false)
            .unwrap()
            .unwrap();
        assert_eq!(preset, RenderQualityPreset::Low);
        assert_eq!(chosen.detect_quality_preset(), Some(preset));
        assert_eq!(chosen.vision_limit, 10);
        assert_eq!(chosen.radius_vision, 10);
        assert_eq!(chosen.lod_radius_coarse, 16);
        assert_eq!(chosen.requested_distances.radius_vision, 16);
        assert!(chosen.provisioned_device_bytes < cfg.provisioned_device_bytes);
        assert!(!chosen.vision_limit_pending_restart());
        assert!(chosen.quality_selected_by_player);

        let directory = std::env::temp_dir().join(format!("vox_first_{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("vox.ini");
        chosen.save_render_features(&path).unwrap();
        let reloaded = Config::load(Some(&path)).unwrap();
        assert!(reloaded.quality_selected_by_player);
        assert_eq!(reloaded.detect_quality_preset(), Some(preset));
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn missing_file_allows_the_automatic_choice() {
        let path = std::env::temp_dir().join(format!("vox_absent_{}.ini", std::process::id()));
        assert!(
            !Config::load(Some(&path))
                .unwrap()
                .quality_selected_by_player
        );
        fs::write(&path, [0xFF_u8, 0xFE, 0x00]).unwrap();
        assert!(
            Config::load(Some(&path))
                .unwrap()
                .quality_selected_by_player
        );
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn changed_vision_limit_waits_for_restart() {
        let mut cfg = large_streaming_config("vision_limit=10\n");
        assert!(!cfg.vision_limit_pending_restart());
        assert!(!cfg.distance_reduced_by_memory());
        cfg.vision_limit = 12;
        assert!(cfg.vision_limit_pending_restart());
        assert_eq!(cfg.radius_vision, 10);
        cfg.vision_limit = 10;
        assert!(!cfg.vision_limit_pending_restart());
        let tight = cfg.provisioned_device_bytes;
        let fitted = cfg.fit_to_memory_budget(tight).unwrap();
        assert!(fitted.distance_reduced_by_memory());
        assert!(!fitted.vision_limit_pending_restart());
    }

    #[test]
    fn audio_volumes_and_quality_parse_and_range() {
        let parsed = Config::parse_from_str(
            "[audio]\nmaster=0\nmusic=100\nquality=occlusion\n",
            "teste",
        )
        .unwrap();
        assert_eq!(parsed.audio.master, 0);
        assert_eq!(parsed.audio.music, 100);
        assert_eq!(parsed.audio.effects, AudioConfig::default().effects);
        assert_eq!(parsed.audio.quality, AcousticQuality::Occlusion);
        assert!(Config::parse_from_str("[audio]\nmaster=101\n", "teste").is_err());
        assert!(Config::parse_from_str("[audio]\nquality=alta\n", "teste").is_err());
    }

    #[test]
    fn save_autosave_minutes_parse_and_range() {
        assert_eq!(Config::default().autosave_minutes, AUTOSAVE_MINUTES_DEFAULT);
        let disabled = Config::parse_from_str("[save]\nautosave_minutes=0\n", "teste").unwrap();
        assert_eq!(disabled.autosave_minutes, 0);
        let longest = Config::parse_from_str("[save]\nautosave_minutes=60\n", "teste").unwrap();
        assert_eq!(longest.autosave_minutes, 60);
        assert!(Config::parse_from_str("[save]\nautosave_minutes=61\n", "teste").is_err());
        assert!(Config::parse_from_str("[save]\nautosave_minutes=-1\n", "teste").is_err());
    }

    #[test]
    fn reconfigure_streaming_updates_pools_and_restores_zero_limit() {
        let base = large_streaming_config("");
        let base_signature = base.streaming_pool_signature();

        let reduced = base
            .reconfigure_streaming(
                StreamingReconfigRequest {
                    vision_limit: Some(8),
                    ..Default::default()
                },
                0,
            )
            .unwrap();
        assert_eq!(reduced.applied_vision_limit, 8);
        assert_eq!(reduced.radius_vision, 8);
        assert!(!reduced.has_pending_streaming_reconfig());
        assert!(reduced.resident_slots < base.resident_slots);
        assert!(reduced.coarse_resident_slots < base.coarse_resident_slots);
        assert_ne!(reduced.streaming_pool_signature(), base_signature);

        let expanded = reduced
            .reconfigure_streaming(
                StreamingReconfigRequest {
                    vision_limit: Some(12),
                    ..Default::default()
                },
                0,
            )
            .unwrap();
        assert_eq!(expanded.applied_vision_limit, 12);
        assert_eq!(expanded.radius_vision, 12);
        assert!(expanded.resident_slots > reduced.resident_slots);

        let restored = expanded
            .reconfigure_streaming(
                StreamingReconfigRequest {
                    vision_limit: Some(0),
                    ..Default::default()
                },
                0,
            )
            .unwrap();
        assert_eq!(restored.applied_vision_limit, 0);
        assert_eq!(restored.radius_vision, base.radius_vision);
        assert_eq!(restored.streaming_pool_signature(), base_signature);
    }

    #[test]
    fn reconfigure_streaming_rejects_invalid_values_and_respects_budget() {
        let mut base = large_streaming_config("vision_limit=10\n");
        let invalid = base.reconfigure_streaming(
            StreamingReconfigRequest {
                vision_limit: Some(2),
                ..Default::default()
            },
            0,
        );
        assert!(invalid.is_err());
        assert_eq!(base.applied_vision_limit, 10);

        base.vision_limit = 12;
        assert!(base.has_pending_streaming_reconfig());
        let tight_budget = base.provisioned_device_bytes;
        let fitted = base.apply_pending_vision_limit(tight_budget).unwrap();
        assert!(!fitted.has_pending_streaming_reconfig());
        assert!(fitted.distance_reduced_by_memory());

        base.auto_fit_memory = false;
        assert!(base.apply_pending_vision_limit(tight_budget).is_err());
    }

    #[test]
    fn scheduler_presets_parse_legacy_sim_hz_and_validation() {
        let default_config = Config::default();
        assert_eq!(
            default_config.scheduler.detect_preset(),
            Some(SchedulerPreset::Balanced)
        );

        let parsed = Config::parse_from_str(
            "[scheduler]\npreset=performance\nfluid_interval_ticks=4\n",
            "scheduler_override",
        )
        .unwrap();
        assert_eq!(parsed.scheduler.background_workers, 2);
        assert_eq!(parsed.scheduler.fluid_interval_ticks, 4);
        assert_eq!(parsed.scheduler.detect_preset(), None);

        let legacy_fluid = Config::parse_from_str("[fluids]\nsim_hz=10\n", "legacy_fluid").unwrap();
        assert_eq!(legacy_fluid.scheduler.fluid_interval_ticks, 6);

        let invalid = Config::parse_from_str("[scheduler]\nfluid_interval_ticks=0\n", "bad");
        assert!(invalid.is_err());

        let invalid_rows = Config::parse_from_str(
            "[scheduler]\nhydrology_settlement_rows_per_band=2\n",
            "bad_rows",
        );
        assert!(invalid_rows.is_err());
    }

    #[test]
    fn scheduler_roundtrip_saves_and_reloads_from_ini() {
        let temp_path = std::env::temp_dir().join(format!(
            "vox_scheduler_roundtrip_{}.ini",
            std::process::id()
        ));
        let initial = "; scheduler comment\n[streaming]\nvision=8\ngeneration=9\nunload=10\n";
        fs::write(&temp_path, initial).expect("escrever ini temporario");

        let mut config = Config::load(Some(&temp_path)).expect("carregar ini");
        config.scheduler.apply_preset(SchedulerPreset::HighFidelity);
        config.scheduler.wind_interval_ticks = 22;
        config
            .save_render_features(&temp_path)
            .expect("salvar config");

        let saved_text = fs::read_to_string(&temp_path).expect("ler ini salvo");
        assert!(saved_text.contains("; scheduler comment"));
        assert!(saved_text.contains("[scheduler]"));
        let reloaded = Config::load(Some(&temp_path)).expect("recarregar ini");
        assert_eq!(reloaded.scheduler, config.scheduler);
        let _ = fs::remove_file(&temp_path);
    }
}
