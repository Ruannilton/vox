use serde::Deserialize;

use crate::format::VpackBiomeProperties;
use crate::particles::{
    ParticleCatalog, ParticleEmitter, ParticleEmitterSource, ParticleError, check_range,
};

pub const TINT_MULTIPLIER_LIMIT: f32 = 2.0;
pub const FOG_DENSITY_LIMIT: f32 = 0.1;
pub const FOG_ALTITUDE_LIMIT: f32 = 1024.0;
pub const FOG_HEIGHT_LIMIT: f32 = 256.0;
pub const WIND_STRENGTH_LIMIT: f32 = 3.0;
pub const DEFAULT_WIND_GUSTINESS: f32 = 0.35;
pub const DEFAULT_FOG_COLOR: [f32; 3] = [0.62, 0.7, 0.78];
pub const DEFAULT_FOG_HEIGHT: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiomeFog {
    pub color: [f32; 3],
    pub density: f32,
    pub base: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiomeWind {
    pub strength: f32,
    pub gustiness: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BiomeAtmosphere {
    pub grass: [f32; 3],
    pub foliage: [f32; 3],
    pub water: [f32; 3],
    pub sky: [f32; 3],
    pub fog: BiomeFog,
    pub wind: BiomeWind,
    pub particles: Vec<ParticleEmitter>,
}

#[derive(Deserialize)]
struct BiomePropertiesSource {
    #[serde(default)]
    atmosphere: AtmosphereSource,
    #[serde(default)]
    particles: Vec<ParticleEmitterSource>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct AtmosphereSource {
    grass: Option<[f32; 3]>,
    foliage: Option<[f32; 3]>,
    water: Option<[f32; 3]>,
    sky: Option<[f32; 3]>,
    fog: Option<FogSource>,
    wind: WindSourceValues,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct WindSourceValues {
    strength: Option<f32>,
    gustiness: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FogSource {
    #[serde(default = "default_fog_color")]
    color: [f32; 3],
    density: f32,
    #[serde(default)]
    base: Option<f32>,
    #[serde(default = "default_fog_height")]
    height: f32,
}

impl Default for BiomeWind {
    fn default() -> Self {
        Self {
            strength: 1.0,
            gustiness: DEFAULT_WIND_GUSTINESS,
        }
    }
}

impl BiomeAtmosphere {
    pub fn neutral(base_height: f32) -> Self {
        Self {
            grass: [1.0; 3],
            foliage: [1.0; 3],
            water: [1.0; 3],
            sky: [1.0; 3],
            fog: BiomeFog {
                color: default_fog_color(),
                density: 0.0,
                base: base_height,
                height: default_fog_height(),
            },
            wind: BiomeWind::default(),
            particles: Vec::new(),
        }
    }
}

pub fn compile_biome_atmospheres(
    properties: &[VpackBiomeProperties],
    base_heights: &[f32],
    particles: &ParticleCatalog,
) -> Result<Vec<BiomeAtmosphere>, ParticleError> {
    base_heights
        .iter()
        .enumerate()
        .map(|(biome_index, base_height)| {
            properties
                .get(biome_index)
                .filter(|entry| !entry.json_source.is_empty())
                .map_or_else(
                    || Ok(BiomeAtmosphere::neutral(*base_height)),
                    |entry| compile_biome_atmosphere(entry, *base_height, particles),
                )
        })
        .collect()
}

fn compile_biome_atmosphere(
    entry: &VpackBiomeProperties,
    base_height: f32,
    particles: &ParticleCatalog,
) -> Result<BiomeAtmosphere, ParticleError> {
    let source: BiomePropertiesSource =
        serde_json::from_str(&entry.json_source).map_err(|error| ParticleError::Json {
            owner: entry.name.clone(),
            message: error.to_string(),
        })?;
    let mut atmosphere = BiomeAtmosphere::neutral(base_height);
    for (field, value, target) in [
        ("atmosphere.grass", source.atmosphere.grass, &mut atmosphere.grass),
        ("atmosphere.foliage", source.atmosphere.foliage, &mut atmosphere.foliage),
        ("atmosphere.water", source.atmosphere.water, &mut atmosphere.water),
        ("atmosphere.sky", source.atmosphere.sky, &mut atmosphere.sky),
    ] {
        if let Some(color) = value {
            check_range(&entry.name, field, &color, 0.0, TINT_MULTIPLIER_LIMIT)?;
            *target = color;
        }
    }
    if let Some(fog) = source.atmosphere.fog {
        let base = fog.base.unwrap_or(base_height);
        check_range(&entry.name, "atmosphere.fog.color", &fog.color, 0.0, 1.0)?;
        check_range(
            &entry.name,
            "atmosphere.fog.density",
            &[fog.density],
            0.0,
            FOG_DENSITY_LIMIT,
        )?;
        check_range(
            &entry.name,
            "atmosphere.fog.base",
            &[base],
            -FOG_ALTITUDE_LIMIT,
            FOG_ALTITUDE_LIMIT,
        )?;
        check_range(
            &entry.name,
            "atmosphere.fog.height",
            &[fog.height],
            1.0,
            FOG_HEIGHT_LIMIT,
        )?;
        atmosphere.fog = BiomeFog {
            color: fog.color,
            density: fog.density,
            base,
            height: fog.height,
        };
    }
    let wind = BiomeWind {
        strength: source
            .atmosphere
            .wind
            .strength
            .unwrap_or(atmosphere.wind.strength),
        gustiness: source
            .atmosphere
            .wind
            .gustiness
            .unwrap_or(atmosphere.wind.gustiness),
    };
    check_range(
        &entry.name,
        "atmosphere.wind.strength",
        &[wind.strength],
        0.0,
        WIND_STRENGTH_LIMIT,
    )?;
    check_range(
        &entry.name,
        "atmosphere.wind.gustiness",
        &[wind.gustiness],
        0.0,
        1.0,
    )?;
    atmosphere.wind = wind;
    atmosphere.particles = particles.resolve_emitters(&entry.name, &source.particles)?;
    Ok(atmosphere)
}

fn default_fog_color() -> [f32; 3] {
    DEFAULT_FOG_COLOR
}

fn default_fog_height() -> f32 {
    DEFAULT_FOG_HEIGHT
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compile(json_source: &str) -> Result<Vec<BiomeAtmosphere>, ParticleError> {
        compile_biome_atmospheres(
            &[VpackBiomeProperties {
                name: "core:pantano".to_owned(),
                json_source: json_source.to_owned(),
            }],
            &[130.0, 150.0],
            &ParticleCatalog::default(),
        )
    }

    #[test]
    fn biome_atmosphere_reads_tints_and_fog() {
        let atmospheres = compile(
            r#"{"atmosphere":{"grass":[0.5,0.8,0.4],"fog":{"density":0.02}},"underground":{"depth":3}}"#,
        )
        .expect("atmosfera valida");
        assert_eq!(atmospheres[0].grass, [0.5, 0.8, 0.4]);
        assert_eq!(atmospheres[0].foliage, [1.0; 3]);
        assert_eq!(atmospheres[0].fog.base, 130.0);
        assert_eq!(atmospheres[1], BiomeAtmosphere::neutral(150.0));
    }

    #[test]
    fn biome_atmosphere_rejects_out_of_range_values() {
        assert!(compile(r#"{"atmosphere":{"grass":[3.0,1.0,1.0]}}"#).is_err());
        assert!(compile(r#"{"atmosphere":{"fog":{"density":1.0}}}"#).is_err());
        assert!(compile(r#"{"atmosphere":{"gras":[1.0,1.0,1.0]}}"#).is_err());
    }
    #[test]
    fn biome_wind_reads_values_and_limits() {
        let atmospheres =
            compile(r#"{"atmosphere":{"wind":{"strength":1.6}}}"#).expect("vento valido");
        assert_eq!(atmospheres[0].wind.strength, 1.6);
        assert_eq!(atmospheres[0].wind.gustiness, DEFAULT_WIND_GUSTINESS);
        assert_eq!(atmospheres[1].wind, BiomeWind::default());
        assert!(compile(r#"{"atmosphere":{"wind":{"strength":9.0}}}"#).is_err());
        assert!(compile(r#"{"atmosphere":{"wind":{"gustiness":-0.1}}}"#).is_err());
        assert!(compile(r#"{"atmosphere":{"wind":{"force":1.0}}}"#).is_err());
    }
}
