use crate::config::{
    AUDIO_VOLUME_PERCENT_MAX, CLOUD_COVERAGE_MAX, CLOUD_COVERAGE_MIN, CLOUD_HEIGHT_MAX, CLOUD_HEIGHT_MIN, CLOUD_SPEED_MAX,
    CLOUD_SPEED_MIN, CLOUD_THICKNESS_MAX, CLOUD_THICKNESS_MIN, Config, ConfigError,
    RENDER_QUALITY_PRESETS, RenderQualityPreset, acoustic_quality_name, ao_mode_name, cloud_mode_name,
    derive_and_validate, direct_light_mode_name, gi_mode_name, gi_quality_name,
    ground_fog_name, lighting_mode_name, parse_ini, particle_mode_name, shadow_mode_name, wind_push_name,
    surface_cache_filter_name, texture_filter_name,
};

const MAX_VISION_RADIUS: u32 = 25;
const MAX_FORMAT_RADIUS: u32 = 25;
const MAX_SCRATCH_CHUNKS: u32 = 256;

const INTERNAL_SETTINGS: &[(&str, &str)] = &[
    ("assets", "pack"),
    ("telemetry", "hardware_counters"),
    ("lighting", "direct_restir"),
    ("lighting", "legacy_block_light"),
    ("scheduler", "background_workers"),
    ("scheduler", "biome_map_interval_ticks"),
    ("scheduler", "biome_tiles_per_step"),
    ("scheduler", "chunk_ticker_interval_ticks"),
    ("scheduler", "collider_dispatch_budget"),
    ("scheduler", "collider_interval_ticks"),
    ("scheduler", "fluid_audit_interval_ticks"),
    ("scheduler", "fluid_interval_ticks"),
    ("scheduler", "fluid_substeps_per_tick"),
    ("scheduler", "hydrology_interval_ticks"),
    ("scheduler", "hydrology_settlement_rows_per_band"),
    ("scheduler", "large_areas_interval_ticks"),
    ("scheduler", "preset"),
    ("scheduler", "wind_interval_ticks"),
    ("scheduler", "wind_pages_per_tick"),
];

const PRESET_SETTINGS: &[(&str, &str)] = &[
    ("lighting", "mode"),
    ("lighting", "shadows"),
    ("lighting", "ao"),
    ("lighting", "direct_mode"),
    ("lighting", "gi_mode"),
    ("lighting", "gi_quality"),
    ("lighting", "gi_bounce_shadows"),
    ("lighting", "surface_cache_filter"),
    ("lighting", "render_scale"),
    ("streaming", "shadow_distance"),
    ("streaming", "vision_limit"),
    ("graphics", "clouds"),
    ("graphics", "ground_fog"),
    ("graphics", "particles"),
];

const LIGHTING_MODES: &[SettingChoice] = &[
    choice("unlit", "Sem iluminação"),
    choice("lit", "Com iluminação"),
];

const SHADOW_MODES: &[SettingChoice] = &[
    choice("off", "Desligadas"),
    choice("sun_only", "Só do sol"),
    choice("full", "Completas"),
];

const AMBIENT_OCCLUSION_MODES: &[SettingChoice] = &[
    choice("off", "Desligada"),
    choice("voxel_corner", "Nos cantos dos blocos"),
];

const DIRECT_LIGHT_MODES: &[SettingChoice] = &[
    choice("off", "Desligada"),
    choice("grid_direct", "Simples"),
    choice("restir_di", "Avançada (ReSTIR)"),
];

const GLOBAL_ILLUMINATION_MODES: &[SettingChoice] = &[
    choice("off", "Desligada"),
    choice("surface_cache", "Cache de superfícies"),
    choice("wavefront_pt", "Traçado de caminhos"),
];

const GLOBAL_ILLUMINATION_QUALITIES: &[SettingChoice] =
    &[choice("reduced", "Reduzida"), choice("full", "Completa")];

const SURFACE_CACHE_FILTERS: &[SettingChoice] = &[
    choice("nearest", "Sem suavização"),
    choice("bilinear", "Suavizado"),
];

const TEXTURE_FILTERS: &[SettingChoice] = &[
    choice("nearest", "Pixelado"),
    choice("nearest_mip_linear", "Pixelado com transição suave"),
    choice("trilinear", "Suave"),
];

const CLOUD_MODES: &[SettingChoice] = &[
    choice("off", "Desligadas"),
    choice("simple", "Sem sombra no chão"),
    choice("full", "Completas"),
];

const GROUND_FOG_MODES: &[SettingChoice] = &[choice("off", "Desligada"), choice("on", "Ligada")];

const WIND_PUSH_MODES: &[SettingChoice] = &[choice("off", "Desligado"), choice("on", "Ligado")];

const ACOUSTIC_QUALITIES: &[SettingChoice] = &[
    choice("off", "Desligada"),
    choice("occlusion", "Paredes abafam o som"),
    choice("full", "Completa (eco e portas)"),
];

const PARTICLE_MODES: &[SettingChoice] = &[
    choice("off", "Desligadas"),
    choice("low", "Poucas"),
    choice("full", "Completas"),
];

const GEOMETRY_PIPELINES: &[SettingChoice] = &[
    choice("auto", "Automático"),
    choice("mesh_shader", "Mesh shader"),
    choice("compute", "Compute"),
];

const WORLD_FIXED_TIME_CHOICES: &[SettingChoice] = &[
    choice("", "Ciclo ligado"),
    choice("0.25", "Amanhecer (6h)"),
    choice("0.375", "Manhã (9h)"),
    choice("0.5", "Meio-dia (12h)"),
    choice("0.75", "Entardecer (18h)"),
    choice("0.0", "Meia-noite (0h)"),
];

const SETTING_CATALOG: &[SettingDescriptor] = &[
    basic(
        "lighting",
        "mode",
        "Iluminação",
        SettingGroup::Lighting,
        SettingKind::Choice(LIGHTING_MODES),
    )
    .advanced(),
    basic(
        "lighting",
        "shadows",
        "Sombras",
        SettingGroup::Lighting,
        SettingKind::Choice(SHADOW_MODES),
    ),
    basic(
        "lighting",
        "ao",
        "Oclusão de ambiente",
        SettingGroup::Lighting,
        SettingKind::Choice(AMBIENT_OCCLUSION_MODES),
    ),
    basic(
        "lighting",
        "direct_mode",
        "Luz das tochas e blocos",
        SettingGroup::Lighting,
        SettingKind::Choice(DIRECT_LIGHT_MODES),
    ),
    basic(
        "lighting",
        "gi_mode",
        "Iluminação indireta",
        SettingGroup::Lighting,
        SettingKind::Choice(GLOBAL_ILLUMINATION_MODES),
    ),
    basic(
        "lighting",
        "gi_quality",
        "Qualidade do traçado de caminhos",
        SettingGroup::Lighting,
        SettingKind::Choice(GLOBAL_ILLUMINATION_QUALITIES),
    ),
    basic(
        "lighting",
        "gi_bounce_shadows",
        "Sombras na luz refletida",
        SettingGroup::Lighting,
        SettingKind::Toggle,
    )
    .advanced(),
    basic(
        "lighting",
        "surface_cache_filter",
        "Suavização do cache de superfícies",
        SettingGroup::Lighting,
        SettingKind::Choice(SURFACE_CACHE_FILTERS),
    )
    .advanced(),
    basic(
        "lighting",
        "surface_cache_ray_budget",
        "Raios do cache de superfícies",
        SettingGroup::Lighting,
        integer(32_768, 524_288, 8_192),
    )
    .advanced(),
    basic(
        "lighting",
        "path_tracing_radius",
        "Alcance da luz indireta (chunks)",
        SettingGroup::Lighting,
        integer(0, 25, 1),
    )
    .advanced(),
    basic(
        "lighting",
        "max_jobs_per_frame",
        "Atualizações de luz por quadro",
        SettingGroup::Performance,
        integer(1, 1_024, 1),
    )
    .advanced(),
    basic(
        "lighting",
        "max_light_instances",
        "Máximo de fontes de luz",
        SettingGroup::Performance,
        integer(64, 65_536, 64),
    )
    .advanced(),
    basic(
        "lighting",
        "render_scale",
        "Escala de resolução (%)",
        SettingGroup::Image,
        integer(50, 100, 5),
    ),
    basic(
        "textures",
        "filter",
        "Filtro de texturas",
        SettingGroup::Image,
        SettingKind::Choice(TEXTURE_FILTERS),
    ),
    basic(
        "textures",
        "anisotropy",
        "Filtragem anisotrópica",
        SettingGroup::Image,
        integer(1, 16, 1),
    ),
    basic(
        "textures",
        "mipmaps",
        "Texturas reduzidas à distância (mipmaps)",
        SettingGroup::Image,
        SettingKind::Toggle,
    )
    .advanced(),
    basic(
        "textures",
        "lod_bias",
        "Nitidez das texturas distantes",
        SettingGroup::Image,
        decimal(-2.0, 2.0, 0.25),
    )
    .advanced(),
    basic(
        "textures",
        "max_mip_levels",
        "Limite de níveis de mipmap (0 = todos)",
        SettingGroup::Image,
        integer(0, 9, 1),
    )
    .advanced(),
    basic(
        "streaming",
        "vision",
        "Distância de visão (chunks)",
        SettingGroup::World,
        integer(1, 25, 1),
    ),
    basic(
        "streaming",
        "shadow_distance",
        "Distância das sombras (chunks)",
        SettingGroup::World,
        integer(1, 25, 1),
    ),
    basic(
        "streaming",
        "vision_limit",
        "Limite de visão (0 = sem limite, ou 4 a 25)",
        SettingGroup::World,
        integer(0, 25, 1),
    ),
    basic(
        "streaming",
        "auto_fit_memory",
        "Reduzir a distância para caber na memória",
        SettingGroup::World,
        SettingKind::Toggle,
    ),
    basic(
        "streaming",
        "generation",
        "Distância de geração (chunks)",
        SettingGroup::World,
        integer(1, 32, 1),
    )
    .advanced(),
    basic(
        "streaming",
        "unload",
        "Distância de descarte (chunks)",
        SettingGroup::World,
        integer(2, 33, 1),
    )
    .advanced(),
    basic(
        "streaming",
        "simulation",
        "Distância de simulação (chunks)",
        SettingGroup::World,
        integer(1, 25, 1),
    )
    .advanced(),
    basic(
        "lod",
        "radius_full",
        "Alcance com detalhe total (chunks)",
        SettingGroup::World,
        integer(1, 24, 1),
    )
    .advanced(),
    basic(
        "lod",
        "radius_coarse",
        "Alcance com detalhe reduzido (chunks)",
        SettingGroup::World,
        integer(2, 25, 1),
    )
    .advanced(),
    basic(
        "lod",
        "radius_coarse_unload",
        "Descarte do detalhe reduzido (chunks)",
        SettingGroup::World,
        integer(3, 32, 1),
    )
    .advanced(),
    basic(
        "lod",
        "transition_ms",
        "Transição entre níveis de detalhe (ms)",
        SettingGroup::World,
        integer(0, 1_000, 50),
    )
    .advanced(),
    basic(
        "lod",
        "hysteresis_half_chunks",
        "Folga na troca de detalhe (meios chunks)",
        SettingGroup::World,
        integer(1, 4, 1),
    )
    .advanced(),
    basic(
        "fluids",
        "enabled",
        "Simulação de líquidos",
        SettingGroup::Fluids,
        SettingKind::Toggle,
    ),
    basic(
        "fluids",
        "sim_hz",
        "Atualizações dos líquidos por segundo",
        SettingGroup::Fluids,
        integer(1, 60, 1),
    )
    .advanced(),
    basic(
        "fluids",
        "max_dense_pages",
        "Máximo de páginas densas de líquido",
        SettingGroup::Fluids,
        integer(16, 2_048, 16),
    )
    .advanced(),
    basic(
        "fluids",
        "gpu_fluid_slots",
        "Chunks com líquido na placa de vídeo",
        SettingGroup::Fluids,
        integer(64, 4_096, 64),
    )
    .advanced(),
    basic(
        "fluids",
        "micro_particle_capacity",
        "Máximo de gotículas",
        SettingGroup::Fluids,
        integer(0, 262_144, 1_024),
    )
    .advanced(),
    basic(
        "fluids",
        "active_brick_budget_per_tick",
        "Blocos de líquido atualizados por passo",
        SettingGroup::Fluids,
        integer(64, 65_536, 64),
    )
    .advanced(),
    basic(
        "subvoxels",
        "max_shapes",
        "Máximo de formas de subvoxel na GPU",
        SettingGroup::World,
        integer(64, 32_768, 64),
    )
    .advanced(),
    basic(
        "subvoxels",
        "max_instances",
        "Máximo de instâncias de subvoxel",
        SettingGroup::World,
        integer(256, 131_072, 256),
    )
    .advanced(),
    basic(
        "subvoxels",
        "render_radius",
        "Alcance de renderização de subvoxels (chunks)",
        SettingGroup::World,
        integer(1, 25, 1),
    )
    .advanced(),
    basic(
        "subvoxels",
        "exact_collider_rebuild_budget",
        "Colisores exatos de subvoxel reconstruídos por quadro",
        SettingGroup::World,
        integer(1, 64, 1),
    )
    .advanced(),
    basic(
        "fluids",
        "upload_chunks_per_frame",
        "Chunks de líquido enviados por quadro",
        SettingGroup::Fluids,
        integer(1, 256, 1),
    )
    .advanced(),
    basic(
        "occlusion",
        "hiz",
        "Ocultar o que está atrás de obstáculos (Hi-Z)",
        SettingGroup::Performance,
        SettingKind::Toggle,
    )
    .advanced(),
    basic(
        "compute",
        "chunks_per_batch",
        "Chunks por lote de geração",
        SettingGroup::Performance,
        integer(1, 64, 1),
    )
    .advanced(),
    basic(
        "compute",
        "batches_in_flight",
        "Lotes de geração simultâneos",
        SettingGroup::Performance,
        integer(1, 8, 1),
    )
    .advanced(),
    basic(
        "sync",
        "frames_in_flight",
        "Quadros preparados com antecedência",
        SettingGroup::Performance,
        integer(2, 4, 1),
    )
    .advanced(),
    basic(
        "save",
        "autosave_minutes",
        "Gravar o mundo a cada (minutos, 0 desliga)",
        SettingGroup::World,
        integer(0, 60, 1),
    ),
    basic(
        "graphics",
        "clouds",
        "Nuvens",
        SettingGroup::Image,
        SettingKind::Choice(CLOUD_MODES),
    ),
    basic(
        "graphics",
        "ground_fog",
        "Neblina junto ao chão",
        SettingGroup::Image,
        SettingKind::Choice(GROUND_FOG_MODES),
    ),
    basic(
        "graphics",
        "particles",
        "Partículas no ar",
        SettingGroup::Image,
        SettingKind::Choice(PARTICLE_MODES),
    ),
    basic(
        "graphics",
        "geometry_pipeline",
        "Pipeline de geometria",
        SettingGroup::Image,
        SettingKind::Choice(GEOMETRY_PIPELINES),
    ),
    basic(
        "world",
        "day_length_minutes",
        "Duração do dia (minutos)",
        SettingGroup::World,
        integer(5, 120, 5),
    ),
    basic(
        "world",
        "fixed_time",
        "Hora fixa do mundo",
        SettingGroup::World,
        SettingKind::Choice(WORLD_FIXED_TIME_CHOICES),
    ),
    basic(
        "world",
        "cloud_height",
        "Altura das nuvens",
        SettingGroup::World,
        integer(CLOUD_HEIGHT_MIN, CLOUD_HEIGHT_MAX, 16),
    ),
    basic(
        "world",
        "cloud_thickness",
        "Espessura das nuvens",
        SettingGroup::World,
        integer(CLOUD_THICKNESS_MIN, CLOUD_THICKNESS_MAX, 4),
    ),
    basic(
        "world",
        "cloud_coverage",
        "Cobertura de nuvens (%)",
        SettingGroup::World,
        integer(CLOUD_COVERAGE_MIN, CLOUD_COVERAGE_MAX, 5),
    ),
    basic(
        "world",
        "cloud_speed",
        "Velocidade das nuvens (blocos por minuto)",
        SettingGroup::World,
        integer(CLOUD_SPEED_MIN, CLOUD_SPEED_MAX, 12),
    ),
    basic(
        "world",
        "wind_push",
        "Vento forte empurra jogador e criaturas",
        SettingGroup::World,
        SettingKind::Choice(WIND_PUSH_MODES),
    ),
    basic(
        "audio",
        "master",
        "Volume geral (%)",
        SettingGroup::Audio,
        integer(0, AUDIO_VOLUME_PERCENT_MAX, 5),
    ),
    basic(
        "audio",
        "ambience",
        "Volume do ambiente (%)",
        SettingGroup::Audio,
        integer(0, AUDIO_VOLUME_PERCENT_MAX, 5),
    ),
    basic(
        "audio",
        "effects",
        "Volume dos efeitos (%)",
        SettingGroup::Audio,
        integer(0, AUDIO_VOLUME_PERCENT_MAX, 5),
    ),
    basic(
        "audio",
        "mobs",
        "Volume das criaturas (%)",
        SettingGroup::Audio,
        integer(0, AUDIO_VOLUME_PERCENT_MAX, 5),
    ),
    basic(
        "audio",
        "music",
        "Volume da música (%)",
        SettingGroup::Audio,
        integer(0, AUDIO_VOLUME_PERCENT_MAX, 5),
    ),
    basic(
        "audio",
        "ui",
        "Volume da interface (%)",
        SettingGroup::Audio,
        integer(0, AUDIO_VOLUME_PERCENT_MAX, 5),
    ),
    basic(
        "audio",
        "quality",
        "Acústica do ambiente",
        SettingGroup::Audio,
        SettingKind::Choice(ACOUSTIC_QUALITIES),
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingGroup {
    Image,
    Lighting,
    World,
    Fluids,
    Performance,
    Audio,
}

impl SettingGroup {
    pub fn label(self) -> &'static str {
        match self {
            SettingGroup::Image => "Imagem",
            SettingGroup::Lighting => "Iluminação",
            SettingGroup::World => "Mundo",
            SettingGroup::Fluids => "Líquidos",
            SettingGroup::Performance => "Desempenho",
            SettingGroup::Audio => "Som",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingLevel {
    Basic,
    Advanced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingChoice {
    pub value: &'static str,
    pub label: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SettingKind {
    Toggle,
    Integer {
        minimum: u32,
        maximum: u32,
        step: u32,
    },
    Decimal {
        minimum: f32,
        maximum: f32,
        step: f32,
    },
    Choice(&'static [SettingChoice]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingDescriptor {
    pub section: &'static str,
    pub key: &'static str,
    pub label: &'static str,
    pub group: SettingGroup,
    pub level: SettingLevel,
    pub kind: SettingKind,
}

impl SettingDescriptor {
    const fn advanced(mut self) -> Self {
        self.level = SettingLevel::Advanced;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    Toggle(bool),
    Integer(u32),
    Decimal(f32),
    Choice(String),
}

impl SettingValue {
    pub fn to_ini_text(&self) -> String {
        match self {
            SettingValue::Toggle(enabled) => enabled.to_string(),
            SettingValue::Integer(number) => number.to_string(),
            SettingValue::Decimal(number) => number.to_string(),
            SettingValue::Choice(value) => value.clone(),
        }
    }
}

struct RelatedRadii {
    vision: u32,
    generation: u32,
    unload: u32,
    shadow_distance: u32,
    path_tracing: u32,
    full: u32,
    coarse: u32,
    coarse_unload: u32,
}

pub fn setting_catalog() -> &'static [SettingDescriptor] {
    SETTING_CATALOG
}

pub fn internal_settings() -> &'static [(&'static str, &'static str)] {
    INTERNAL_SETTINGS
}

pub fn read_setting(configuration: &Config, descriptor: &SettingDescriptor) -> SettingValue {
    let features = &configuration.render_features;
    let requested = &configuration.requested_distances;
    match (descriptor.section, descriptor.key) {
        ("lighting", "mode") => choice_value(lighting_mode_name(features.lighting_mode)),
        ("lighting", "shadows") => choice_value(shadow_mode_name(features.shadow_mode)),
        ("lighting", "ao") => choice_value(ao_mode_name(features.ao_mode)),
        ("lighting", "direct_mode") => {
            choice_value(direct_light_mode_name(features.direct_light_mode))
        }
        ("lighting", "gi_mode") => choice_value(gi_mode_name(features.gi_mode)),
        ("lighting", "gi_quality") => choice_value(gi_quality_name(features.gi_quality)),
        ("lighting", "render_scale") => SettingValue::Integer(configuration.render_scale_percent),
        ("lighting", "gi_bounce_shadows") => SettingValue::Toggle(features.gi_bounce_shadows),
        ("lighting", "surface_cache_filter") => {
            choice_value(surface_cache_filter_name(features.surface_cache_filter))
        }
        ("lighting", "surface_cache_ray_budget") => {
            SettingValue::Integer(configuration.surface_cache_ray_budget)
        }
        ("lighting", "path_tracing_radius") => SettingValue::Integer(requested.path_tracing_radius),
        ("lighting", "max_jobs_per_frame") => {
            SettingValue::Integer(configuration.light_max_jobs_per_frame)
        }
        ("lighting", "max_light_instances") => {
            SettingValue::Integer(configuration.max_light_instances)
        }
        ("textures", "filter") => choice_value(texture_filter_name(configuration.texture_filter)),
        ("textures", "anisotropy") => SettingValue::Integer(configuration.texture_anisotropy),
        ("textures", "mipmaps") => SettingValue::Toggle(configuration.texture_mipmaps),
        ("textures", "lod_bias") => SettingValue::Decimal(configuration.texture_lod_bias),
        ("textures", "max_mip_levels") => {
            SettingValue::Integer(configuration.texture_max_mip_levels)
        }
        ("streaming", "vision") => SettingValue::Integer(requested.radius_vision),
        ("streaming", "shadow_distance") => SettingValue::Integer(requested.shadow_distance),
        ("streaming", "generation") => SettingValue::Integer(requested.radius_generation),
        ("streaming", "unload") => SettingValue::Integer(requested.radius_unload),
        ("streaming", "vision_limit") => SettingValue::Integer(configuration.vision_limit),
        ("streaming", "auto_fit_memory") => SettingValue::Toggle(configuration.auto_fit_memory),
        ("streaming", "simulation") => SettingValue::Integer(configuration.radius_simulation),
        ("lod", "radius_full") => SettingValue::Integer(requested.lod_radius_full),
        ("lod", "radius_coarse") => SettingValue::Integer(requested.lod_radius_coarse),
        ("lod", "radius_coarse_unload") => {
            SettingValue::Integer(requested.lod_radius_coarse_unload)
        }
        ("lod", "transition_ms") => SettingValue::Integer(configuration.lod_transition_ms),
        ("lod", "hysteresis_half_chunks") => {
            SettingValue::Integer(configuration.lod_hysteresis_half_chunks)
        }
        ("fluids", "enabled") => SettingValue::Toggle(configuration.fluids_enabled),
        ("fluids", "sim_hz") => SettingValue::Integer(configuration.fluid_sim_hz),
        ("fluids", "max_dense_pages") => SettingValue::Integer(configuration.fluid_max_dense_pages),
        ("fluids", "gpu_fluid_slots") => SettingValue::Integer(configuration.fluid_gpu_slots),
        ("fluids", "micro_particle_capacity") => {
            SettingValue::Integer(configuration.fluid_micro_particle_capacity)
        }
        ("fluids", "active_brick_budget_per_tick") => {
            SettingValue::Integer(configuration.fluid_active_brick_budget_per_tick)
        }
        ("fluids", "upload_chunks_per_frame") => {
            SettingValue::Integer(configuration.fluid_upload_chunks_per_frame)
        }
        ("subvoxels", "max_shapes") => SettingValue::Integer(configuration.subvoxel_max_shapes),
        ("subvoxels", "max_instances") => {
            SettingValue::Integer(configuration.subvoxel_max_instances)
        }
        ("subvoxels", "render_radius") => {
            SettingValue::Integer(configuration.subvoxel_render_radius)
        }
        ("subvoxels", "exact_collider_rebuild_budget") => {
            SettingValue::Integer(configuration.subvoxel_exact_collider_rebuild_budget)
        }
        ("occlusion", "hiz") => SettingValue::Toggle(configuration.occlusion_hiz),
        ("compute", "chunks_per_batch") => SettingValue::Integer(configuration.chunks_per_batch),
        ("compute", "batches_in_flight") => SettingValue::Integer(configuration.batches_in_flight),
        ("sync", "frames_in_flight") => SettingValue::Integer(configuration.frames_in_flight),
        ("save", "autosave_minutes") => SettingValue::Integer(configuration.autosave_minutes),
        ("audio", "master") => SettingValue::Integer(configuration.audio.master),
        ("audio", "ambience") => SettingValue::Integer(configuration.audio.ambience),
        ("audio", "effects") => SettingValue::Integer(configuration.audio.effects),
        ("audio", "mobs") => SettingValue::Integer(configuration.audio.mobs),
        ("audio", "music") => SettingValue::Integer(configuration.audio.music),
        ("audio", "ui") => SettingValue::Integer(configuration.audio.ui),
        ("audio", "quality") => {
            choice_value(acoustic_quality_name(configuration.audio.quality))
        }
        ("graphics", "clouds") => choice_value(cloud_mode_name(features.clouds)),
        ("graphics", "ground_fog") => choice_value(ground_fog_name(features.ground_fog)),
        ("graphics", "particles") => choice_value(particle_mode_name(features.particles)),
        ("graphics", "geometry_pipeline") => choice_value(configuration.geometry_pipeline.name()),
        ("world", "cloud_height") => SettingValue::Integer(configuration.cloud_height),
        ("world", "cloud_thickness") => SettingValue::Integer(configuration.cloud_thickness),
        ("world", "cloud_coverage") => SettingValue::Integer(configuration.cloud_coverage),
        ("world", "cloud_speed") => SettingValue::Integer(configuration.cloud_speed),
        ("world", "wind_push") => choice_value(wind_push_name(configuration.wind_push)),
        ("world", "day_length_minutes") => {
            SettingValue::Integer(configuration.world_day_length_minutes)
        }
        ("world", "fixed_time") => match configuration.world_fixed_time {
            None => choice_value(""),
            Some(value) => {
                if (value - 0.0).abs() < 1e-4 {
                    choice_value("0.0")
                } else if (value - 0.25).abs() < 1e-4 {
                    choice_value("0.25")
                } else if (value - 0.375).abs() < 1e-4 {
                    choice_value("0.375")
                } else if (value - 0.5).abs() < 1e-4 {
                    choice_value("0.5")
                } else if (value - 0.75).abs() < 1e-4 {
                    choice_value("0.75")
                } else {
                    SettingValue::Choice(value.to_string())
                }
            }
        },
        _ => SettingValue::Choice(String::new()),
    }
}

pub fn dependent_values(
    configuration: &Config,
    descriptor: &SettingDescriptor,
    value: &SettingValue,
) -> Vec<(&'static str, &'static str, String)> {
    let mut values = vec![(descriptor.section, descriptor.key, value.to_ini_text())];
    match (descriptor.section, descriptor.key, value) {
        ("compute", "chunks_per_batch", SettingValue::Integer(chunks)) => {
            let batches = configuration
                .batches_in_flight
                .min(MAX_SCRATCH_CHUNKS / (*chunks).max(1))
                .max(1);
            if batches != configuration.batches_in_flight {
                values.push(("compute", "batches_in_flight", batches.to_string()));
            }
        }
        ("compute", "batches_in_flight", SettingValue::Integer(batches)) => {
            let chunks = configuration
                .chunks_per_batch
                .min(MAX_SCRATCH_CHUNKS / (*batches).max(1))
                .max(1);
            if chunks != configuration.chunks_per_batch {
                values.push(("compute", "chunks_per_batch", chunks.to_string()));
            }
        }
        (_, _, SettingValue::Integer(number)) => {
            push_related_radii(configuration, descriptor, *number, &mut values);
        }
        _ => {}
    }
    values
}

pub fn preset_values(
    configuration: &Config,
    preset: RenderQualityPreset,
) -> Vec<(&'static str, &'static str, String)> {
    let mut chosen = configuration.clone();
    chosen.apply_quality_preset(preset);
    setting_catalog()
        .iter()
        .filter(|descriptor| PRESET_SETTINGS.contains(&(descriptor.section, descriptor.key)))
        .map(|descriptor| {
            (
                descriptor.section,
                descriptor.key,
                read_setting(&chosen, descriptor).to_ini_text(),
            )
        })
        .collect()
}

pub fn preset_label(preset: Option<RenderQualityPreset>) -> &'static str {
    match preset {
        Some(RenderQualityPreset::Unlit) => "Sem iluminação",
        Some(RenderQualityPreset::Light) => "Leve",
        Some(RenderQualityPreset::Low) => "Baixo",
        Some(RenderQualityPreset::Medium) => "Médio",
        Some(RenderQualityPreset::High) => "Alto",
        Some(RenderQualityPreset::HighGi) => "Alto + GI leve",
        Some(RenderQualityPreset::Ultra) => "Ultra",
        None => "Personalizado",
    }
}

pub fn quality_presets() -> &'static [RenderQualityPreset] {
    &RENDER_QUALITY_PRESETS
}

pub(crate) fn apply_values(
    configuration: &Config,
    values: &[(&str, &str, String)],
) -> Result<Config, ConfigError> {
    let mut text = format!(
        "[lighting]\ngi_mode={}\n[graphics]\nclouds={}\n",
        gi_mode_name(configuration.render_features.gi_mode),
        cloud_mode_name(configuration.render_features.clouds)
    );
    for (section, key, value) in values {
        text.push_str(&format!("[{section}]\n{key}={value}\n"));
    }
    let mut updated = configuration.clone();
    updated.restore_requested_distances();
    parse_ini(&text, "launcher", &mut updated)?;
    derive_and_validate(&mut updated)?;
    Ok(updated)
}

const fn choice(value: &'static str, label: &'static str) -> SettingChoice {
    SettingChoice { value, label }
}

const fn basic(
    section: &'static str,
    key: &'static str,
    label: &'static str,
    group: SettingGroup,
    kind: SettingKind,
) -> SettingDescriptor {
    SettingDescriptor {
        section,
        key,
        label,
        group,
        level: SettingLevel::Basic,
        kind,
    }
}

const fn integer(minimum: u32, maximum: u32, step: u32) -> SettingKind {
    SettingKind::Integer {
        minimum,
        maximum,
        step,
    }
}

const fn decimal(minimum: f32, maximum: f32, step: f32) -> SettingKind {
    SettingKind::Decimal {
        minimum,
        maximum,
        step,
    }
}

fn choice_value(value: &str) -> SettingValue {
    SettingValue::Choice(value.to_owned())
}

fn push_related_radii(
    configuration: &Config,
    descriptor: &SettingDescriptor,
    number: u32,
    values: &mut Vec<(&'static str, &'static str, String)>,
) {
    let requested = &configuration.requested_distances;
    let mut radii = RelatedRadii {
        vision: requested.radius_vision,
        generation: requested.radius_generation,
        unload: requested.radius_unload,
        shadow_distance: requested.shadow_distance,
        path_tracing: requested.path_tracing_radius,
        full: requested.lod_radius_full,
        coarse: requested.lod_radius_coarse,
        coarse_unload: requested.lod_radius_coarse_unload,
    };
    match (descriptor.section, descriptor.key) {
        ("streaming", "vision") => radii.vision = number,
        ("streaming", "generation") => {
            radii.generation = number;
            radii.vision = radii.vision.min(number);
        }
        ("streaming", "unload") => {
            radii.unload = number;
            radii.generation = radii.generation.min(number.saturating_sub(1));
            radii.vision = radii.vision.min(radii.generation);
        }
        ("streaming", "shadow_distance") => {
            radii.shadow_distance = number;
            radii.vision = radii.vision.max(number);
        }
        ("lighting", "path_tracing_radius") => {
            radii.path_tracing = number;
            radii.vision = radii.vision.max(number);
        }
        ("lod", "radius_full") => {
            radii.full = number;
            radii.vision = radii.vision.max(number);
        }
        ("lod", "radius_coarse") => {
            radii.coarse = number;
            radii.full = radii.full.min(number.saturating_sub(1));
        }
        ("lod", "radius_coarse_unload") => {
            radii.coarse_unload = number;
            radii.coarse = radii.coarse.min(number.saturating_sub(1));
            radii.full = radii.full.min(radii.coarse.saturating_sub(1));
        }
        _ => return,
    }
    radii.vision = radii.vision.clamp(1, MAX_VISION_RADIUS);
    radii.shadow_distance = radii.shadow_distance.min(radii.vision);
    radii.path_tracing = radii.path_tracing.min(radii.vision);
    radii.full = radii
        .full
        .min(radii.vision)
        .min(MAX_FORMAT_RADIUS - 1)
        .max(1);
    radii.generation = radii.generation.max(radii.vision);
    radii.unload = radii.unload.max(radii.generation.saturating_add(1));
    radii.coarse = radii.coarse.max(radii.full + 1);
    radii.coarse_unload = radii.coarse_unload.max(radii.coarse.saturating_add(1));

    let related = [
        ("streaming", "vision", radii.vision, requested.radius_vision),
        (
            "streaming",
            "generation",
            radii.generation,
            requested.radius_generation,
        ),
        ("streaming", "unload", radii.unload, requested.radius_unload),
        (
            "streaming",
            "shadow_distance",
            radii.shadow_distance,
            requested.shadow_distance,
        ),
        (
            "lighting",
            "path_tracing_radius",
            radii.path_tracing,
            requested.path_tracing_radius,
        ),
        ("lod", "radius_full", radii.full, requested.lod_radius_full),
        (
            "lod",
            "radius_coarse",
            radii.coarse,
            requested.lod_radius_coarse,
        ),
        (
            "lod",
            "radius_coarse_unload",
            radii.coarse_unload,
            requested.lod_radius_coarse_unload,
        ),
    ];
    for (section, key, adjusted, current) in related {
        if adjusted != current && !(section == descriptor.section && key == descriptor.key) {
            values.push((section, key, adjusted.to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_catalog_covers_every_key() {
        let accepted = parser_keys();
        assert!(
            accepted.len() > 40,
            "extracao de chaves falhou: {accepted:?}"
        );
        let cataloged: Vec<String> = SETTING_CATALOG
            .iter()
            .map(|descriptor| format!("{}.{}", descriptor.section, descriptor.key))
            .collect();
        let internal: Vec<String> = INTERNAL_SETTINGS
            .iter()
            .map(|(section, key)| format!("{section}.{key}"))
            .collect();
        for key in &accepted {
            assert!(
                cataloged.contains(key) != internal.contains(key),
                "chave '{key}' deve estar no catalogo ou na lista interna"
            );
        }
        for key in cataloged.iter().chain(&internal) {
            assert!(
                accepted.contains(key),
                "chave '{key}' nao e lida pelo parser"
            );
        }
    }

    #[test]
    fn settings_catalog_values_round_trip_through_the_parser() {
        let defaults = Config::parse_from_str("", "padrao").expect("padroes validos");
        for descriptor in setting_catalog() {
            let value = read_setting(&defaults, descriptor);
            let values = [(descriptor.section, descriptor.key, value.to_ini_text())];
            let applied = apply_values(&defaults, &values).expect("valor padrao valido");
            assert_eq!(
                read_setting(&applied, descriptor),
                value,
                "{}",
                descriptor.key
            );
            if let SettingKind::Choice(choices) = descriptor.kind {
                for option in choices {
                    let values = [(descriptor.section, descriptor.key, option.value.to_owned())];
                    let applied = apply_values(&defaults, &values).expect("escolha valida");
                    assert_eq!(
                        read_setting(&applied, descriptor),
                        choice_value(option.value)
                    );
                }
            }
        }
    }

    #[test]
    fn settings_catalog_every_vision_keeps_the_file_valid() {
        let defaults = Config::parse_from_str("", "padrao").expect("padroes validos");
        let vision = setting_catalog()
            .iter()
            .find(|descriptor| descriptor.key == "vision")
            .expect("vision no catalogo");
        for radius in 1..=MAX_VISION_RADIUS {
            let values = dependent_values(&defaults, vision, &SettingValue::Integer(radius));
            let text = crate::update_settings_text("", &values);
            let parsed = Config::parse_from_str(&text, "visao");
            assert!(parsed.is_ok(), "vision={radius}: {parsed:?}");
        }
    }

    fn parser_keys() -> Vec<String> {
        let source = include_str!("config.rs");
        let start = source.find("fn parse_ini(").expect("parse_ini");
        let end = source
            .find("fn derive_and_validate(")
            .expect("derive_and_validate");
        let mut keys: Vec<String> = Vec::new();
        let mut section = "";
        let mut depth = 0usize;
        let mut key_match_depth: Option<usize> = None;
        for line in source[start..end].lines().map(str::trim) {
            let literal = line.split('"').nth(1).unwrap_or_default();
            if line.starts_with("if section == \"") {
                section = literal;
            }
            if line.starts_with("if full_key == \"") {
                keys.push(literal.to_owned());
            }
            if line.starts_with('"') && line.contains("\" =>") {
                if literal.contains('.') {
                    keys.push(literal.to_owned());
                } else if key_match_depth == Some(depth) {
                    keys.push(format!("{section}.{literal}"));
                }
            }
            depth += line.matches('{').count();
            depth = depth.saturating_sub(line.matches('}').count());
            if line.starts_with("match key {") {
                key_match_depth = Some(depth);
            } else if key_match_depth.is_some_and(|match_depth| depth < match_depth) {
                key_match_depth = None;
            }
        }
        keys.sort();
        keys.dedup();
        keys
    }
}
