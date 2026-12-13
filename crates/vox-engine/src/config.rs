use std::fs;
use std::path::Path;

use thiserror::Error;
use tracing::{info, warn};

pub const CONFIG_DEFAULT_PATH: &str = "vox.ini";
pub const ASSETS_DEFAULT_PACK_PATH: &str = "game.vpack";
pub const MAX_FRAMES_IN_FLIGHT: u32 = 4;
pub const MAX_LIGHT_JOBS_PER_FLUSH: u32 = 1024;
pub const BRICKS_PER_CHUNK: u64 = 1024;
pub const WORK_QUEUE_STATE_WORDS: u32 = 8;
pub const COARSE_REGIONS_PER_CHUNK: u64 = 64;
pub const COARSE_WORK_QUEUE_STATE_WORDS: u32 = 8;

const MIRROR_PAGE_FACTOR_NUMERATOR: u64 = 3;
const MIRROR_PAGE_FACTOR_DENOMINATOR: u64 = 2;
const CONFIG_BUDGET_MARGIN_NUMERATOR: u64 = 9;
const CONFIG_BUDGET_MARGIN_DENOMINATOR: u64 = 10;
const TEXTURE_ANISOTROPY_MIN: u32 = 1;
const TEXTURE_ANISOTROPY_MAX: u32 = 16;
const TEXTURE_LOD_BIAS_MIN: f32 = -2.0;
const TEXTURE_LOD_BIAS_MAX: f32 = 2.0;
const TEXTURE_MAX_MIP_LEVELS_MAX: u32 = 9;
const CONFIG_PACK_PATH_MAX_BYTES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureFilterMode {
    Trilinear,
    NearestMipLinear,
    Nearest,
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
    pub coarse_work_queue_slot_words: u32,
    pub provisioned_device_bytes: u64,
    pub pack_path: String,
    pub telemetry_hardware_counters: bool,
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("{0}")]
    Invalid(String),
}

impl Default for Config {
    fn default() -> Self {
        Self {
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
            coarse_work_queue_slot_words: 0,
            provisioned_device_bytes: 0,
            pack_path: ASSETS_DEFAULT_PACK_PATH.to_owned(),
            telemetry_hardware_counters: false,
        }
    }
}

impl Config {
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
            Err(_) => {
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
    }

    pub fn validate_machine_budget(
        &self,
        device_local_budget_bytes: u64,
        estimated_device_bytes: u64,
    ) -> Result<(), ConfigError> {
        let allowed_budget = (device_local_budget_bytes * CONFIG_BUDGET_MARGIN_NUMERATOR)
            / CONFIG_BUDGET_MARGIN_DENOMINATOR;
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

fn parse_ini(text: &str, path: &str, configuration: &mut Config) -> Result<(), ConfigError> {
    let mut section = String::new();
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

        if section == "lighting" {
            if key == "direct_restir" {
                configuration.lighting_direct_restir =
                    parse_bool_value(value_raw, path, line_index, "[lighting] direct_restir")?;
                continue;
            }
            if key == "legacy_block_light" {
                configuration.legacy_block_light =
                    parse_bool_value(value_raw, path, line_index, "[lighting] legacy_block_light")?;
                continue;
            }
        }

        let full_key = format!("{section}.{key}");
        if full_key == "telemetry.hardware_counters" {
            configuration.telemetry_hardware_counters =
                parse_bool_value(value_raw, path, line_index, &full_key)?;
            continue;
        }
        let target_field: &mut u32 = match full_key.as_str() {
            "streaming.vision" => &mut configuration.radius_vision,
            "streaming.generation" => &mut configuration.radius_generation,
            "streaming.unload" => &mut configuration.radius_unload,
            "streaming.simulation" => &mut configuration.radius_simulation,
            "streaming.shadow_distance" => &mut configuration.shadow_distance,
            "lighting.max_jobs_per_frame" => &mut configuration.light_max_jobs_per_frame,
            "lighting.path_tracing_radius" => &mut configuration.path_tracing_radius,
            "lighting.max_light_instances" => &mut configuration.max_light_instances,
            "lod.radius_full" => &mut configuration.lod_radius_full,
            "lod.radius_coarse" => &mut configuration.lod_radius_coarse,
            "lod.radius_coarse_unload" => &mut configuration.lod_radius_coarse_unload,
            "lod.transition_ms" => &mut configuration.lod_transition_ms,
            "lod.hysteresis_half_chunks" => &mut configuration.lod_hysteresis_half_chunks,
            "compute.chunks_per_batch" => &mut configuration.chunks_per_batch,
            "compute.batches_in_flight" => &mut configuration.batches_in_flight,
            "sync.frames_in_flight" => &mut configuration.frames_in_flight,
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
    Ok(())
}

fn derive_and_validate(configuration: &mut Config) -> Result<(), ConfigError> {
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

    let work_items = visible * BRICKS_PER_CHUNK;
    let pages =
        (simulation * MIRROR_PAGE_FACTOR_NUMERATOR).div_ceil(MIRROR_PAGE_FACTOR_DENOMINATOR);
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
    let coarse_items = coarse_visible * COARSE_REGIONS_PER_CHUNK;
    configuration.coarse_visible_capacity = coarse_visible as u32;
    configuration.coarse_resident_slots = coarse_resident as u32;
    configuration.coarse_work_queue_slot_words =
        COARSE_WORK_QUEUE_STATE_WORDS + coarse_items as u32;

    let frames = configuration.frames_in_flight as u64;
    let scratch_bytes = scratch * 32768 * 4;
    let full_pool_bytes = resident * (3170 * 4 + 8192 * 4 + 2064 + 256 * 12 + 33 * 4);
    let work_queue_bytes = frames * (configuration.work_queue_slot_words as u64) * 4;
    let heavy_queue_bytes = frames * 131072 * 12;
    let coarse_pool_bytes = coarse_resident * (16 * 4 + 512 * 2 + 16);
    let coarse_queue_bytes = frames * (configuration.coarse_work_queue_slot_words as u64) * 4;
    let legacy_light_bytes = if configuration.legacy_block_light {
        light_resident * 32768 * 2
    } else {
        0
    };
    let entity_light_bytes = frames
        * ((configuration.max_light_instances as u64) * 64
            + 65536 * 8
            + 131072 * 8
            + 1048576 * 4);
    configuration.provisioned_device_bytes = scratch_bytes
        + full_pool_bytes
        + work_queue_bytes
        + heavy_queue_bytes
        + coarse_pool_bytes
        + coarse_queue_bytes
        + legacy_light_bytes
        + entity_light_bytes;

    Ok(())
}

fn is_valid_ini_section(section: &str) -> bool {
    matches!(
        section,
        "streaming" | "compute" | "sync" | "lod" | "lighting" | "textures" | "occlusion" | "assets"
    )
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

fn texture_filter_name(filter: TextureFilterMode) -> &'static str {
    match filter {
        TextureFilterMode::Trilinear => "trilinear",
        TextureFilterMode::NearestMipLinear => "nearest_mip_linear",
        TextureFilterMode::Nearest => "nearest",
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
        let vox_ini = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/vox.ini");
        let cfg = Config::load(Some(&vox_ini)).expect("bin/vox.ini deve carregar");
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
            cfg.visible_capacity as u64 * 1024
        );

        let prof_ini = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/vox_profiling.ini");
        let prof_cfg = Config::load(Some(&prof_ini)).expect("bin/vox_profiling.ini deve carregar");
        assert!(prof_cfg.visible_capacity > 0);
        assert!(prof_cfg.provisioned_device_bytes > 0);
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
}
