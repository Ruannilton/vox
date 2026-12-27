use std::collections::HashSet;

use serde::Deserialize;
use thiserror::Error;

use crate::format::{VpackBlockTag, VpackMobSpecies};

pub const MOB_SPAWN_DEFAULT_WEIGHT: f32 = 10.0;
pub const MOB_SPAWN_DEFAULT_MAX_PER_AREA: usize = 8;
pub const MOB_SPAWN_DEFAULT_AREA_RADIUS: f32 = 96.0;
pub const MOB_SPAWN_MAX_GROUP_SIZE: u32 = 32;
pub const MOB_SPAWN_MAX_PER_AREA_LIMIT: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobSpawnLayer {
    #[default]
    Surface,
    Cave,
    Water,
}

pub struct MobSpawnCatalog<'a> {
    pub biome_names: &'a [String],
    pub biome_count: usize,
    pub block_names: &'a [String],
    pub block_tags: &'a [VpackBlockTag],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeOfDayRange {
    pub from: f32,
    pub to: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MobSpawnRule {
    pub species_id: u16,
    pub species_name: String,
    pub layer: MobSpawnLayer,
    pub biomes: Vec<u32>,
    pub soil_blocks: Vec<u16>,
    pub altitude_min: Option<i32>,
    pub altitude_max: Option<i32>,
    pub water_distance_min: Option<f32>,
    pub water_distance_max: Option<f32>,
    pub time_of_day: Option<TimeOfDayRange>,
    pub group_min: u32,
    pub group_max: u32,
    pub weight: f32,
    pub max_per_area: usize,
    pub area_radius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobSpawnSite {
    pub layer: MobSpawnLayer,
    pub biome_index: u32,
    pub soil_block_id: u16,
    pub altitude: i32,
    pub water_distance: Option<f32>,
    pub day_fraction: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MobSpawnRules {
    pub rules: Vec<MobSpawnRule>,
    pub rules_by_biome: Vec<Vec<usize>>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum MobSpawnRulesError {
    #[error("mob '{species}': JSON invalido ({message})")]
    InvalidJson { species: String, message: String },
    #[error("mob '{species}': {message}")]
    InvalidField { species: String, message: String },
    #[error("mob '{species}': bioma '{biome}' nao encontrado")]
    UnknownBiome { species: String, biome: String },
    #[error("mob '{species}': bloco de solo '{block}' nao encontrado")]
    UnknownBlock { species: String, block: String },
    #[error("mob '{species}': tag de solo '#{tag}' invalida ou vazia")]
    UnknownBlockTag { species: String, tag: String },
}

#[derive(Deserialize)]
struct MobDocument {
    #[serde(default)]
    habitat: Option<String>,
    #[serde(default)]
    spawn: Option<Vec<SpawnRuleDocument>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnRuleDocument {
    #[serde(default)]
    layer: Option<MobSpawnLayer>,
    #[serde(default)]
    biomes: Vec<String>,
    #[serde(default)]
    soil: Vec<String>,
    #[serde(default)]
    altitude: Option<AltitudeRangeDocument>,
    #[serde(default)]
    water_distance: Option<DistanceRangeDocument>,
    #[serde(default)]
    time_of_day: Option<TimeOfDayDocument>,
    #[serde(default)]
    group: Option<GroupDocument>,
    #[serde(default)]
    weight: Option<f32>,
    #[serde(default)]
    max_per_area: Option<usize>,
    #[serde(default)]
    area_radius: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AltitudeRangeDocument {
    min: Option<i32>,
    max: Option<i32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DistanceRangeDocument {
    min: Option<f32>,
    max: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TimeOfDayDocument {
    from: f32,
    to: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupDocument {
    min: Option<u32>,
    max: Option<u32>,
}

impl TimeOfDayRange {
    pub fn contains(&self, day_fraction: f32) -> bool {
        let normalized = day_fraction.rem_euclid(1.0);
        if self.from <= self.to {
            normalized >= self.from && normalized <= self.to
        } else {
            normalized >= self.from || normalized <= self.to
        }
    }
}

impl MobSpawnRule {
    pub fn requires_water_distance(&self) -> bool {
        self.water_distance_min.is_some() || self.water_distance_max.is_some()
    }
}

impl MobSpawnRules {
    pub fn compile(
        species: &[VpackMobSpecies],
        catalog: &MobSpawnCatalog<'_>,
    ) -> Result<Self, MobSpawnRulesError> {
        let biome_count = catalog.biome_count.max(catalog.biome_names.len());
        let mut compiled = Self {
            rules: Vec::new(),
            rules_by_biome: vec![Vec::new(); biome_count],
        };

        for (index, entry) in species.iter().enumerate() {
            let document: MobDocument =
                serde_json::from_str(&entry.json_source).map_err(|error| {
                    MobSpawnRulesError::InvalidJson {
                        species: entry.species_name.clone(),
                        message: error.to_string(),
                    }
                })?;
            let Some(spawn_list) = document.spawn else {
                continue;
            };
            let default_layer = match document.habitat.as_deref() {
                Some("water") => MobSpawnLayer::Water,
                _ => MobSpawnLayer::Surface,
            };
            let mod_namespace = entry
                .species_name
                .split(':')
                .next()
                .unwrap_or("core");

            for (rule_pos, raw_rule) in spawn_list.into_iter().enumerate() {
                let rule = compile_rule(
                    index as u16,
                    &entry.species_name,
                    mod_namespace,
                    rule_pos,
                    default_layer,
                    raw_rule,
                    catalog,
                )?;
                let rule_index = compiled.rules.len();
                if rule.biomes.is_empty() {
                    for bucket in &mut compiled.rules_by_biome {
                        bucket.push(rule_index);
                    }
                } else {
                    for &biome_index in &rule.biomes {
                        if let Some(bucket) = compiled.rules_by_biome.get_mut(biome_index as usize)
                        {
                            bucket.push(rule_index);
                        }
                    }
                }
                compiled.rules.push(rule);
            }
        }

        Ok(compiled)
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn rules_for_biome(&self, biome_index: u32) -> &[usize] {
        self.rules_by_biome
            .get(biome_index as usize)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn matches_conditions(&self, rule_index: usize, site: &MobSpawnSite) -> bool {
        let Some(rule) = self.rules.get(rule_index) else {
            return false;
        };
        if rule.layer != site.layer {
            return false;
        }
        if !rule.biomes.is_empty() && !rule.biomes.contains(&site.biome_index) {
            return false;
        }
        if !rule.soil_blocks.is_empty() && !rule.soil_blocks.contains(&site.soil_block_id) {
            return false;
        }
        if let Some(min_y) = rule.altitude_min
            && site.altitude < min_y
        {
            return false;
        }
        if let Some(max_y) = rule.altitude_max
            && site.altitude > max_y
        {
            return false;
        }
        if rule.requires_water_distance() {
            let Some(distance) = site.water_distance else {
                return false;
            };
            if let Some(min_dist) = rule.water_distance_min
                && distance < min_dist
            {
                return false;
            }
            if let Some(max_dist) = rule.water_distance_max
                && distance > max_dist
            {
                return false;
            }
        }
        if let (Some(range), Some(day_fraction)) = (rule.time_of_day, site.day_fraction)
            && !range.contains(day_fraction)
        {
            return false;
        }
        true
    }
}

fn canonicalize_name(mod_namespace: &str, raw_name: &str) -> String {
    if raw_name.contains(':') {
        raw_name.to_owned()
    } else {
        format!("{mod_namespace}:{raw_name}")
    }
}

fn compile_rule(
    species_id: u16,
    species_name: &str,
    mod_namespace: &str,
    rule_pos: usize,
    default_layer: MobSpawnLayer,
    raw: SpawnRuleDocument,
    catalog: &MobSpawnCatalog<'_>,
) -> Result<MobSpawnRule, MobSpawnRulesError> {
    let mut biomes = Vec::new();
    let mut seen_biomes = HashSet::new();
    for raw_biome in raw.biomes {
        if raw_biome.is_empty() {
            return Err(invalid(
                species_name,
                format!("spawn[{rule_pos}].biomes contem string vazia"),
            ));
        }
        let canonical = canonicalize_name(mod_namespace, &raw_biome);
        let Some(biome_index) = catalog
            .biome_names
            .iter()
            .position(|name| name == &canonical)
        else {
            return Err(MobSpawnRulesError::UnknownBiome {
                species: species_name.to_owned(),
                biome: canonical,
            });
        };
        if seen_biomes.insert(biome_index as u32) {
            biomes.push(biome_index as u32);
        }
    }

    let mut soil_blocks = Vec::new();
    let mut seen_soil = HashSet::new();
    for raw_soil in raw.soil {
        if let Some(tag_name) = raw_soil.strip_prefix('#') {
            if tag_name.is_empty() {
                return Err(MobSpawnRulesError::UnknownBlockTag {
                    species: species_name.to_owned(),
                    tag: String::new(),
                });
            }
            for tag_entry in catalog.block_tags {
                if tag_entry.tag_name == tag_name
                    && let Some(block_index) = catalog
                        .block_names
                        .iter()
                        .position(|name| name == &tag_entry.block_name)
                    && seen_soil.insert(block_index as u16)
                {
                    soil_blocks.push(block_index as u16);
                }
            }
        } else {
            if raw_soil.is_empty() {
                return Err(invalid(
                    species_name,
                    format!("spawn[{rule_pos}].soil contem string vazia"),
                ));
            }
            let canonical = canonicalize_name(mod_namespace, &raw_soil);
            let Some(block_index) = catalog
                .block_names
                .iter()
                .position(|name| name == &canonical)
            else {
                return Err(MobSpawnRulesError::UnknownBlock {
                    species: species_name.to_owned(),
                    block: canonical,
                });
            };
            if seen_soil.insert(block_index as u16) {
                soil_blocks.push(block_index as u16);
            }
        }
    }

    let (altitude_min, altitude_max) = match raw.altitude {
        Some(range) => {
            if let (Some(min_y), Some(max_y)) = (range.min, range.max)
                && min_y > max_y
            {
                return Err(invalid(
                    species_name,
                    format!("spawn[{rule_pos}].altitude.min > max"),
                ));
            }
            (range.min, range.max)
        }
        None => (None, None),
    };

    let (water_distance_min, water_distance_max) = match raw.water_distance {
        Some(range) => {
            if let Some(min_d) = range.min
                && (!min_d.is_finite() || min_d < 0.0)
            {
                return Err(invalid(
                    species_name,
                    format!("spawn[{rule_pos}].water_distance.min deve ser >= 0"),
                ));
            }
            if let Some(max_d) = range.max
                && (!max_d.is_finite() || max_d < 0.0)
            {
                return Err(invalid(
                    species_name,
                    format!("spawn[{rule_pos}].water_distance.max deve ser >= 0"),
                ));
            }
            if let (Some(min_d), Some(max_d)) = (range.min, range.max)
                && min_d > max_d
            {
                return Err(invalid(
                    species_name,
                    format!("spawn[{rule_pos}].water_distance.min > max"),
                ));
            }
            (range.min, range.max)
        }
        None => (None, None),
    };

    let time_of_day = match raw.time_of_day {
        Some(range) => {
            if !range.from.is_finite()
                || !range.to.is_finite()
                || !(0.0..=1.0).contains(&range.from)
                || !(0.0..=1.0).contains(&range.to)
            {
                return Err(invalid(
                    species_name,
                    format!("spawn[{rule_pos}].time_of_day deve estar em [0.0, 1.0]"),
                ));
            }
            Some(TimeOfDayRange {
                from: range.from,
                to: range.to,
            })
        }
        None => None,
    };

    let (group_min, group_max) = match raw.group {
        Some(group) => {
            let min_size = group.min.unwrap_or(1);
            let max_size = group.max.unwrap_or(min_size);
            if min_size == 0 || min_size > MOB_SPAWN_MAX_GROUP_SIZE {
                return Err(invalid(
                    species_name,
                    format!(
                        "spawn[{rule_pos}].group.min deve estar em 1..={MOB_SPAWN_MAX_GROUP_SIZE}"
                    ),
                ));
            }
            if max_size == 0 || max_size > MOB_SPAWN_MAX_GROUP_SIZE {
                return Err(invalid(
                    species_name,
                    format!(
                        "spawn[{rule_pos}].group.max deve estar em 1..={MOB_SPAWN_MAX_GROUP_SIZE}"
                    ),
                ));
            }
            if min_size > max_size {
                return Err(invalid(
                    species_name,
                    format!("spawn[{rule_pos}].group.min > max"),
                ));
            }
            (min_size, max_size)
        }
        None => (1, 1),
    };

    let weight = raw.weight.unwrap_or(MOB_SPAWN_DEFAULT_WEIGHT);
    if !weight.is_finite() || weight <= 0.0 {
        return Err(invalid(
            species_name,
            format!("spawn[{rule_pos}].weight deve ser > 0"),
        ));
    }

    let max_per_area = raw.max_per_area.unwrap_or(MOB_SPAWN_DEFAULT_MAX_PER_AREA);
    if max_per_area == 0 || max_per_area > MOB_SPAWN_MAX_PER_AREA_LIMIT {
        return Err(invalid(
            species_name,
            format!(
                "spawn[{rule_pos}].max_per_area deve estar em 1..={MOB_SPAWN_MAX_PER_AREA_LIMIT}"
            ),
        ));
    }

    let area_radius = raw.area_radius.unwrap_or(MOB_SPAWN_DEFAULT_AREA_RADIUS);
    if !area_radius.is_finite() || area_radius <= 0.0 {
        return Err(invalid(
            species_name,
            format!("spawn[{rule_pos}].area_radius deve ser > 0"),
        ));
    }

    Ok(MobSpawnRule {
        species_id,
        species_name: species_name.to_owned(),
        layer: raw.layer.unwrap_or(default_layer),
        biomes,
        soil_blocks,
        altitude_min,
        altitude_max,
        water_distance_min,
        water_distance_max,
        time_of_day,
        group_min,
        group_max,
        weight,
        max_per_area,
        area_radius,
    })
}

fn invalid(species: &str, message: String) -> MobSpawnRulesError {
    MobSpawnRulesError::InvalidField {
        species: species.to_owned(),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_catalog() -> (Vec<String>, Vec<String>, Vec<VpackBlockTag>) {
        let biome_names = vec![
            "core:planicies".to_owned(),
            "core:pantano".to_owned(),
            "core:montanhoso".to_owned(),
        ];
        let block_names = vec![
            "core:air".to_owned(),
            "core:grama".to_owned(),
            "core:podzol".to_owned(),
            "core:pedra".to_owned(),
        ];
        let block_tags = vec![VpackBlockTag {
            tag_name: "soil".to_owned(),
            block_name: "core:grama".to_owned(),
        }];
        (biome_names, block_names, block_tags)
    }

    fn compile_one(json: &str) -> Result<MobSpawnRules, MobSpawnRulesError> {
        let (biome_names, block_names, block_tags) = test_catalog();
        let catalog = MobSpawnCatalog {
            biome_names: &biome_names,
            biome_count: biome_names.len(),
            block_names: &block_names,
            block_tags: &block_tags,
        };
        let species = vec![VpackMobSpecies {
            species_name: "core:coelho".to_owned(),
            json_source: json.to_owned(),
        }];
        MobSpawnRules::compile(&species, &catalog)
    }

    #[test]
    fn mob_spawn_rules_compile_and_match_conditions() {
        let rules = compile_one(
            r##"{
                "spawn": [{
                    "biomes": ["planicies", "core:pantano"],
                    "soil": ["#soil", "podzol"],
                    "altitude": {"min": 10, "max": 80},
                    "water_distance": {"min": 0.0, "max": 12.0},
                    "time_of_day": {"from": 0.75, "to": 0.25},
                    "group": {"min": 2, "max": 5},
                    "weight": 15,
                    "max_per_area": 12,
                    "area_radius": 64
                }]
            }"##,
        )
        .expect("regra valida");

        assert_eq!(rules.rules.len(), 1);
        assert_eq!(rules.rules_for_biome(0), &[0]);
        assert_eq!(rules.rules_for_biome(1), &[0]);
        assert!(rules.rules_for_biome(2).is_empty());

        let night_site = MobSpawnSite {
            layer: MobSpawnLayer::Surface,
            biome_index: 0,
            soil_block_id: 1,
            altitude: 40,
            water_distance: Some(4.0),
            day_fraction: Some(0.9),
        };
        assert!(rules.matches_conditions(0, &night_site));

        let morning_site = MobSpawnSite {
            day_fraction: Some(0.1),
            ..night_site
        };
        assert!(rules.matches_conditions(0, &morning_site));

        let noon_site = MobSpawnSite {
            day_fraction: Some(0.5),
            ..night_site
        };
        assert!(!rules.matches_conditions(0, &noon_site));

        let unknown_water = MobSpawnSite {
            water_distance: None,
            ..night_site
        };
        assert!(!rules.matches_conditions(0, &unknown_water));

        let cave_site = MobSpawnSite {
            layer: MobSpawnLayer::Cave,
            ..night_site
        };
        assert!(!rules.matches_conditions(0, &cave_site));
    }

    #[test]
    fn mob_spawn_rules_take_the_layer_from_the_rule_or_the_habitat() {
        let rules = compile_one(
            r#"{"habitat":"water","spawn":[{},{"layer":"cave"},{"layer":"surface"}]}"#,
        )
        .expect("regras validas");
        let layers: Vec<MobSpawnLayer> = rules.rules.iter().map(|rule| rule.layer).collect();
        assert_eq!(
            layers,
            [
                MobSpawnLayer::Water,
                MobSpawnLayer::Cave,
                MobSpawnLayer::Surface
            ]
        );
        assert!(compile_one(r#"{"spawn":[{"layer":"sky"}]}"#).is_err());
    }

    #[test]
    fn mob_spawn_rules_reject_unknown_biome_block_and_bad_ranges() {
        assert!(matches!(
            compile_one(r#"{"spawn":[{"biomes":["inexistente"]}]}"#),
            Err(MobSpawnRulesError::UnknownBiome { .. })
        ));
        assert!(matches!(
            compile_one(r#"{"spawn":[{"soil":["bloco_falso"]}]}"#),
            Err(MobSpawnRulesError::UnknownBlock { .. })
        ));
        assert!(matches!(
            compile_one(r#"{"spawn":[{"altitude":{"min":50,"max":10}}]}"#),
            Err(MobSpawnRulesError::InvalidField { .. })
        ));
        assert!(matches!(
            compile_one(r#"{"spawn":[{"water_distance":{"min":-1.0}}]}"#),
            Err(MobSpawnRulesError::InvalidField { .. })
        ));
        assert!(matches!(
            compile_one(r#"{"spawn":[{"campo_extra":1}]}"#),
            Err(MobSpawnRulesError::InvalidJson { .. })
        ));
    }
}
