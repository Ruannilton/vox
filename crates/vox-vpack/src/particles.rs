use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::format::VpackParticleEffect;

pub const PARTICLE_EFFECT_LIMIT: usize = 255;
pub const PARTICLE_EMITTERS_PER_RESOURCE: usize = 8;
pub const PARTICLE_LIFETIME_LIMIT: f32 = 60.0;
pub const PARTICLE_RATE_LIMIT: f32 = 60.0;
const PARTICLE_SIZE_LIMIT: f32 = 4.0;
pub const PARTICLE_SPEED_LIMIT: f32 = 32.0;
const PARTICLE_GLOW_LIMIT: f32 = 16.0;
const PARTICLE_OFFSET_LIMIT: f32 = 16.0;

#[derive(Debug, Error, PartialEq)]
pub enum ParticleError {
    #[error("{owner}: JSON de particula invalido: {message}")]
    Json { owner: String, message: String },
    #[error("{owner}: campo '{field}' deve ficar entre {minimum} e {maximum}")]
    OutOfRange {
        owner: String,
        field: &'static str,
        minimum: f32,
        maximum: f32,
    },
    #[error("{owner}: '{field}' deve ter o menor valor primeiro")]
    InvertedRange { owner: String, field: &'static str },
    #[error("{owner}: efeito de particula '{effect}' nao existe")]
    UnknownEffect { owner: String, effect: String },
    #[error("{owner}: limite de {limit} {what} excedido")]
    TooMany {
        owner: String,
        what: &'static str,
        limit: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ParticleEffect {
    pub texture: String,
    pub texture_layer: u32,
    pub lifetime: [f32; 2],
    pub velocity: [f32; 3],
    pub spread: f32,
    pub gravity: f32,
    pub wind: f32,
    pub sway: f32,
    pub size: [f32; 2],
    pub color: [f32; 3],
    pub opacity: f32,
    pub glow: f32,
    pub growth: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DayRange {
    pub from: f32,
    pub to: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticleEmitterSource {
    pub effect: String,
    #[serde(default)]
    pub density: f32,
    #[serde(default)]
    pub rate: f32,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default = "default_area")]
    pub area: [f32; 3],
    #[serde(default)]
    pub time_of_day: Option<DayRange>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleEmitter {
    pub effect: u32,
    pub density: f32,
    pub rate: f32,
    pub offset: [f32; 3],
    pub area: [f32; 3],
    pub time_of_day: Option<DayRange>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleCatalog {
    pub names: Vec<String>,
    pub effects: Vec<ParticleEffect>,
    index_by_name: HashMap<String, u32>,
}

#[derive(Deserialize)]
struct ParticleOwner {
    #[serde(default)]
    particles: Vec<ParticleEmitterSource>,
}

impl Default for ParticleEffect {
    fn default() -> Self {
        Self {
            texture: String::new(),
            texture_layer: 0,
            lifetime: [4.0, 6.0],
            velocity: [0.0; 3],
            spread: 0.2,
            gravity: 0.0,
            wind: 1.0,
            sway: 0.0,
            size: [0.1, 0.15],
            color: [1.0; 3],
            opacity: 1.0,
            glow: 0.0,
            growth: 0.0,
        }
    }
}

impl DayRange {
    pub fn contains(&self, day_fraction: f32) -> bool {
        if self.from <= self.to {
            (self.from..=self.to).contains(&day_fraction)
        } else {
            day_fraction >= self.from || day_fraction <= self.to
        }
    }
}

impl ParticleEmitter {
    pub fn is_active(&self, day_fraction: f32) -> bool {
        self.time_of_day
            .is_none_or(|range| range.contains(day_fraction))
    }
}

impl ParticleCatalog {
    pub fn compile(sources: &[VpackParticleEffect]) -> Result<Self, ParticleError> {
        if sources.len() > PARTICLE_EFFECT_LIMIT {
            return Err(ParticleError::TooMany {
                owner: "particles".to_owned(),
                what: "efeitos",
                limit: PARTICLE_EFFECT_LIMIT,
            });
        }
        let mut catalog = Self::default();
        for source in sources {
            let effect: ParticleEffect =
                serde_json::from_str(&source.json_source).map_err(|error| ParticleError::Json {
                    owner: source.name.clone(),
                    message: error.to_string(),
                })?;
            validate_effect(&source.name, &effect)?;
            catalog
                .index_by_name
                .insert(source.name.clone(), catalog.effects.len() as u32);
            catalog.names.push(source.name.clone());
            catalog.effects.push(effect);
        }
        Ok(catalog)
    }

    pub fn index_of(&self, name: &str) -> Option<u32> {
        self.index_by_name.get(name).copied()
    }

    pub fn resolve_emitters(
        &self,
        owner: &str,
        sources: &[ParticleEmitterSource],
    ) -> Result<Vec<ParticleEmitter>, ParticleError> {
        if sources.len() > PARTICLE_EMITTERS_PER_RESOURCE {
            return Err(ParticleError::TooMany {
                owner: owner.to_owned(),
                what: "emissores",
                limit: PARTICLE_EMITTERS_PER_RESOURCE,
            });
        }
        sources
            .iter()
            .map(|source| self.resolve_emitter(owner, source))
            .collect()
    }

    pub fn resolve_owner_json(
        &self,
        owner: &str,
        json_source: &str,
    ) -> Result<Vec<ParticleEmitter>, ParticleError> {
        if !json_source.contains("\"particles\"") {
            return Ok(Vec::new());
        }
        let parsed: ParticleOwner =
            serde_json::from_str(json_source).map_err(|error| ParticleError::Json {
                owner: owner.to_owned(),
                message: error.to_string(),
            })?;
        self.resolve_emitters(owner, &parsed.particles)
    }

    fn resolve_emitter(
        &self,
        owner: &str,
        source: &ParticleEmitterSource,
    ) -> Result<ParticleEmitter, ParticleError> {
        let effect = self
            .index_of(&source.effect)
            .ok_or_else(|| ParticleError::UnknownEffect {
                owner: owner.to_owned(),
                effect: source.effect.clone(),
            })?;
        check_range(owner, "density", &[source.density], 0.0, 1.0)?;
        check_range(owner, "rate", &[source.rate], 0.0, PARTICLE_RATE_LIMIT)?;
        check_range(
            owner,
            "offset",
            &source.offset,
            -PARTICLE_OFFSET_LIMIT,
            PARTICLE_OFFSET_LIMIT,
        )?;
        check_range(owner, "area", &source.area, 0.0, PARTICLE_OFFSET_LIMIT)?;
        if let Some(range) = source.time_of_day {
            check_range(owner, "time_of_day", &[range.from, range.to], 0.0, 1.0)?;
        }
        Ok(ParticleEmitter {
            effect,
            density: source.density,
            rate: source.rate,
            offset: source.offset,
            area: source.area,
            time_of_day: source.time_of_day,
        })
    }
}

pub(crate) fn check_range(
    owner: &str,
    field: &'static str,
    values: &[f32],
    minimum: f32,
    maximum: f32,
) -> Result<(), ParticleError> {
    if values
        .iter()
        .all(|value| value.is_finite() && (minimum..=maximum).contains(value))
    {
        Ok(())
    } else {
        Err(ParticleError::OutOfRange {
            owner: owner.to_owned(),
            field,
            minimum,
            maximum,
        })
    }
}

fn default_area() -> [f32; 3] {
    [1.0; 3]
}

fn validate_effect(owner: &str, effect: &ParticleEffect) -> Result<(), ParticleError> {
    check_range(
        owner,
        "lifetime",
        &effect.lifetime,
        0.1,
        PARTICLE_LIFETIME_LIMIT,
    )?;
    check_range(owner, "size", &effect.size, 0.01, PARTICLE_SIZE_LIMIT)?;
    for (field, range) in [("lifetime", effect.lifetime), ("size", effect.size)] {
        if range[0] > range[1] {
            return Err(ParticleError::InvertedRange {
                owner: owner.to_owned(),
                field,
            });
        }
    }
    let speed = -PARTICLE_SPEED_LIMIT..=PARTICLE_SPEED_LIMIT;
    check_range(
        owner,
        "velocity",
        &effect.velocity,
        *speed.start(),
        *speed.end(),
    )?;
    check_range(owner, "gravity", &[effect.gravity], *speed.start(), *speed.end())?;
    check_range(owner, "spread", &[effect.spread], 0.0, PARTICLE_SPEED_LIMIT)?;
    check_range(owner, "wind", &[effect.wind], 0.0, 4.0)?;
    check_range(owner, "sway", &[effect.sway], 0.0, 4.0)?;
    check_range(owner, "color", &effect.color, 0.0, 1.0)?;
    check_range(owner, "opacity", &[effect.opacity], 0.0, 1.0)?;
    check_range(owner, "glow", &[effect.glow], 0.0, PARTICLE_GLOW_LIMIT)?;
    check_range(owner, "growth", &[effect.growth], -1.0, PARTICLE_SIZE_LIMIT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(name: &str, json_source: &str) -> VpackParticleEffect {
        VpackParticleEffect {
            name: name.to_owned(),
            json_source: json_source.to_owned(),
        }
    }

    #[test]
    fn particles_format_reads_effects_and_emitters() {
        let catalog = ParticleCatalog::compile(&[
            source("core:petalas", r#"{"texture":"core:petala","texture_layer":7}"#),
            source("core:fumaca", r#"{"lifetime":[1,2],"growth":0.4}"#),
        ])
        .expect("efeitos validos");
        assert_eq!(catalog.effects[0].texture_layer, 7);
        assert_eq!(catalog.index_of("core:fumaca"), Some(1));
        let emitters = catalog
            .resolve_owner_json(
                "core:cerejeira",
                r#"{"particles":[{"effect":"core:petalas","rate":0.5,"time_of_day":{"from":0.9,"to":0.1}}]}"#,
            )
            .expect("emissor valido");
        assert_eq!(emitters[0].effect, 0);
        assert!(emitters[0].is_active(0.95));
        assert!(emitters[0].is_active(0.05));
        assert!(!emitters[0].is_active(0.5));
    }

    #[test]
    fn particles_format_rejects_invalid_values() {
        for json_source in [
            r#"{"lifetime":[5,2]}"#,
            r#"{"size":[0.0,1.0]}"#,
            r#"{"opacity":2.0}"#,
            r#"{"desconhecido":1}"#,
        ] {
            assert!(ParticleCatalog::compile(&[source("core:x", json_source)]).is_err());
        }
        let catalog = ParticleCatalog::default();
        assert!(matches!(
            catalog.resolve_owner_json("core:y", r#"{"particles":[{"effect":"core:nada"}]}"#),
            Err(ParticleError::UnknownEffect { .. })
        ));
    }
}
