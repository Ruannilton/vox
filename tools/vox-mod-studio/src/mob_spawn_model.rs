use serde_json::{Map, Value, json};
use vox_vpack::format::VpackMobSpecies;
use vox_vpack::mob_spawn_rules::{
    MOB_SPAWN_DEFAULT_AREA_RADIUS, MOB_SPAWN_DEFAULT_MAX_PER_AREA, MOB_SPAWN_DEFAULT_WEIGHT,
    MOB_SPAWN_MAX_GROUP_SIZE, MOB_SPAWN_MAX_PER_AREA_LIMIT, MobSpawnCatalog, MobSpawnRules,
};

use crate::model::ModProject;
use crate::vegetation_model::{number_value, set_or_remove};
use crate::vegetation_rules::canonical_name;

pub(crate) const SPAWN_BIOMES_FIELD: &str = "biomes";
pub(crate) const SPAWN_SOIL_FIELD: &str = "soil";
pub(crate) const SPAWN_LAYERS: [(&str, &str); 3] =
    [("surface", "Superfície"), ("cave", "Caverna"), ("water", "Água")];
pub(crate) const SPAWN_RANGE_FIELDS: [MobSpawnRangeField; 2] = [
    MobSpawnRangeField {
        key: "altitude",
        label: "Altitude do chão (altura no mundo, em blocos)",
        is_integer: true,
    },
    MobSpawnRangeField {
        key: "water_distance",
        label: "Distância até a água (blocos, busca até 32)",
        is_integer: false,
    },
];

const SPAWN_FIELD: &str = "spawn";
const HABITAT_FIELD: &str = "habitat";
const LAYER_FIELD: &str = "layer";
const GROUP_FIELD: &str = "group";
const TIME_FIELD: &str = "time_of_day";
const WEIGHT_FIELD: &str = "weight";
const MAX_PER_AREA_FIELD: &str = "max_per_area";
const AREA_RADIUS_FIELD: &str = "area_radius";
const RANGE_SIDES: [&str; 2] = ["min", "max"];
const TIME_SIDES: [&str; 2] = ["from", "to"];
const DEFAULT_TIME_OF_DAY: [f64; 2] = [0.75, 0.25];
const MINUTES_PER_DAY: f64 = 1440.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MobSpawnRangeField {
    pub(crate) key: &'static str,
    pub(crate) label: &'static str,
    pub(crate) is_integer: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MobSpawnRuleFields {
    fields: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MobSpawnDocument {
    pub(crate) rules: Vec<MobSpawnRuleFields>,
    pub(crate) default_layer: &'static str,
}

impl MobSpawnRuleFields {
    pub(crate) fn layer<'a>(&'a self, default_layer: &'a str) -> &'a str {
        self.value(LAYER_FIELD).and_then(Value::as_str).unwrap_or(default_layer)
    }

    pub(crate) fn set_layer(&mut self, layer: &str) {
        self.fields.insert(LAYER_FIELD.to_string(), json!(layer));
    }

    pub(crate) fn texts(&self, key: &str) -> Vec<&str> {
        self.value(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }

    pub(crate) fn add_text(&mut self, key: &str, text: &str) {
        let mut texts: Vec<String> = self.texts(key).into_iter().map(str::to_string).collect();
        if !text.is_empty() && !texts.iter().any(|present| present == text) {
            texts.push(text.to_string());
            self.fields.insert(key.to_string(), json!(texts));
        }
    }

    pub(crate) fn remove_text(&mut self, key: &str, text: &str) {
        let kept: Vec<String> = self
            .texts(key)
            .into_iter()
            .filter(|present| *present != text)
            .map(str::to_string)
            .collect();
        set_or_remove(&mut self.fields, key, (!kept.is_empty()).then(|| json!(kept)));
    }

    pub(crate) fn range(&self, key: &str) -> [Option<f64>; 2] {
        self.pair(key, RANGE_SIDES)
    }

    pub(crate) fn set_range_side(
        &mut self,
        field: MobSpawnRangeField,
        side: usize,
        limit: Option<f64>,
    ) {
        let mut limits = self.range(field.key);
        if limits[side] != limit {
            limits[side] = limit;
            self.set_pair(field.key, RANGE_SIDES, limits, field.is_integer);
        }
    }

    pub(crate) fn time_of_day(&self) -> Option<[f64; 2]> {
        let [from, to] = self.pair(TIME_FIELD, TIME_SIDES);
        Some([from?, to?])
    }

    pub(crate) fn has_time_of_day(&self) -> bool {
        self.value(TIME_FIELD).is_some()
    }

    pub(crate) fn toggle_time_of_day(&mut self, is_limited: bool) {
        let limits = if is_limited { DEFAULT_TIME_OF_DAY.map(Some) } else { [None; 2] };
        self.set_pair(TIME_FIELD, TIME_SIDES, limits, false);
    }

    pub(crate) fn set_time_side(&mut self, side: usize, fraction: f64) {
        let mut limits = self.time_of_day().unwrap_or(DEFAULT_TIME_OF_DAY);
        limits[side] = fraction;
        self.set_pair(TIME_FIELD, TIME_SIDES, limits.map(Some), false);
    }

    pub(crate) fn group(&self) -> [f64; 2] {
        let [minimum, maximum] = self.range(GROUP_FIELD);
        let minimum = minimum.unwrap_or(1.0);
        [minimum, maximum.unwrap_or(minimum)]
    }

    pub(crate) fn set_group_side(&mut self, side: usize, size: f64) {
        let mut sizes = self.group();
        sizes[side] = size;
        self.set_pair(GROUP_FIELD, RANGE_SIDES, sizes.map(Some), true);
    }

    pub(crate) fn weight(&self) -> f64 {
        self.number(WEIGHT_FIELD, f64::from(MOB_SPAWN_DEFAULT_WEIGHT))
    }

    pub(crate) fn set_weight(&mut self, weight: f64) {
        self.set_number(WEIGHT_FIELD, weight, weight.fract() == 0.0);
    }

    pub(crate) fn max_per_area(&self) -> f64 {
        self.number(MAX_PER_AREA_FIELD, MOB_SPAWN_DEFAULT_MAX_PER_AREA as f64)
    }

    pub(crate) fn set_max_per_area(&mut self, count: f64) {
        self.set_number(MAX_PER_AREA_FIELD, count, true);
    }

    pub(crate) fn area_radius(&self) -> f64 {
        self.number(AREA_RADIUS_FIELD, f64::from(MOB_SPAWN_DEFAULT_AREA_RADIUS))
    }

    pub(crate) fn set_area_radius(&mut self, radius: f64) {
        self.set_number(AREA_RADIUS_FIELD, radius, radius.fract() == 0.0);
    }

    pub(crate) fn summary(&self, default_layer: &str) -> String {
        let layer = self.layer(default_layer);
        let layer_label = SPAWN_LAYERS
            .iter()
            .find(|(key, _)| *key == layer)
            .map_or(layer, |(_, label)| *label);
        let biomes = self.texts(SPAWN_BIOMES_FIELD);
        let place = match biomes.as_slice() {
            [] => "qualquer bioma".to_string(),
            [biome] => (*biome).to_string(),
            [first, others @ ..] => format!("{first} e mais {}", others.len()),
        };
        format!("{layer_label} · {place}")
    }

    fn value(&self, key: &str) -> Option<&Value> {
        self.fields.get(key).filter(|value| !value.is_null())
    }

    fn number(&self, key: &str, default_value: f64) -> f64 {
        self.value(key).and_then(Value::as_f64).unwrap_or(default_value)
    }

    fn set_number(&mut self, key: &str, number: f64, is_integer: bool) {
        self.fields.insert(key.to_string(), number_value(number, is_integer));
    }

    fn pair(&self, key: &str, sides: [&str; 2]) -> [Option<f64>; 2] {
        sides.map(|side| self.value(key)?.get(side)?.as_f64())
    }

    fn set_pair(
        &mut self,
        key: &str,
        sides: [&str; 2],
        limits: [Option<f64>; 2],
        is_integer: bool,
    ) {
        let pair: Map<String, Value> = sides
            .into_iter()
            .zip(limits)
            .filter_map(|(side, limit)| {
                Some((side.to_string(), number_value(limit?, is_integer)))
            })
            .collect();
        set_or_remove(&mut self.fields, key, (!pair.is_empty()).then_some(Value::Object(pair)));
    }
}

pub(crate) fn read_spawn_document(mob_json: &str) -> Result<MobSpawnDocument, String> {
    let fields: Map<String, Value> =
        serde_json::from_str(mob_json).map_err(|error| format!("JSON de mob inválido: {error}"))?;
    let default_layer = match fields.get(HABITAT_FIELD).and_then(Value::as_str) {
        Some("water") => "water",
        _ => "surface",
    };
    let rules = match fields.get(SPAWN_FIELD) {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(index, item)| match item {
                Value::Object(fields) => Ok(MobSpawnRuleFields { fields: fields.clone() }),
                _ => Err(format!("a regra {} de \"spawn\" deve ser um objeto", index + 1)),
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("\"spawn\" deve ser uma lista de regras".to_string()),
    };
    Ok(MobSpawnDocument { rules, default_layer })
}

pub(crate) fn edit_spawn_rules(
    mob_json: &str,
    change: impl FnOnce(&mut Vec<MobSpawnRuleFields>),
) -> Option<String> {
    let previous = read_spawn_document(mob_json).ok()?.rules;
    let mut rules = previous.clone();
    change(&mut rules);
    if rules == previous {
        return None;
    }
    let mut fields: Map<String, Value> = serde_json::from_str(mob_json).ok()?;
    let items: Vec<Value> = rules.into_iter().map(|rule| Value::Object(rule.fields)).collect();
    set_or_remove(&mut fields, SPAWN_FIELD, (!items.is_empty()).then_some(Value::Array(items)));
    serde_json::to_string_pretty(&fields).ok()
}

pub(crate) fn spawn_problems(project: &ModProject, mob_name: &str, mob_json: &str) -> Vec<String> {
    let rules = match read_spawn_document(mob_json) {
        Ok(document) => document.rules,
        Err(message) => return vec![message],
    };
    let mut problems = Vec::new();
    for (index, rule) in rules.iter().enumerate() {
        problems.extend(
            rule_problems(project, rule)
                .into_iter()
                .map(|problem| format!("regra de nascimento {}: {problem}", index + 1)),
        );
    }
    if problems.is_empty() && !rules.is_empty() {
        problems.extend(engine_problem(&project.manifest.id, mob_name, mob_json, &rules));
    }
    problems
}

pub(crate) fn format_day_time(fraction: f64) -> String {
    let minutes = (fraction.rem_euclid(1.0) * MINUTES_PER_DAY).round() as u32 % 1440;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn rule_problems(project: &ModProject, rule: &MobSpawnRuleFields) -> Vec<String> {
    let mod_id = &project.manifest.id;
    let mut problems = Vec::new();
    for biome in rule.texts(SPAWN_BIOMES_FIELD) {
        if is_missing_in_mod(mod_id, biome, project.biomes.iter().map(|biome| &biome.name)) {
            problems.push(format!("o bioma '{biome}' não existe neste mod; remova ou troque"));
        }
    }
    for soil in rule.texts(SPAWN_SOIL_FIELD) {
        if !soil.starts_with('#')
            && is_missing_in_mod(mod_id, soil, project.blocks.iter().map(|block| &block.name))
        {
            problems.push(format!("o bloco '{soil}' não existe neste mod; remova ou troque"));
        }
    }
    for (key, label) in [("altitude", "altitude"), ("water_distance", "distância até a água")] {
        if let [Some(minimum), Some(maximum)] = rule.range(key)
            && minimum > maximum
        {
            problems.push(format!("{label}: o mínimo deve ser menor ou igual ao máximo"));
        }
    }
    if rule.range("water_distance").into_iter().flatten().any(|limit| limit < 0.0) {
        problems.push("distância até a água: use 0 ou mais".to_string());
    }
    if rule.has_time_of_day()
        && !rule
            .time_of_day()
            .is_some_and(|limits| limits.iter().all(|limit| (0.0..=1.0).contains(limit)))
    {
        problems.push("horário: informe início e fim entre 0 e 1".to_string());
    }
    let [smallest, largest] = rule.group();
    if smallest > largest {
        problems.push("grupo: o mínimo deve ser menor ou igual ao máximo".to_string());
    }
    if [smallest, largest]
        .iter()
        .any(|size| !(1.0..=f64::from(MOB_SPAWN_MAX_GROUP_SIZE)).contains(size))
    {
        problems.push(format!("grupo: use de 1 a {MOB_SPAWN_MAX_GROUP_SIZE}"));
    }
    if rule.weight() <= 0.0 {
        problems.push("peso: use um valor maior que 0".to_string());
    }
    if !(1.0..=MOB_SPAWN_MAX_PER_AREA_LIMIT as f64).contains(&rule.max_per_area()) {
        problems.push(format!("máximo na área: use de 1 a {MOB_SPAWN_MAX_PER_AREA_LIMIT}"));
    }
    if rule.area_radius() <= 0.0 {
        problems.push("raio da área: use um valor maior que 0".to_string());
    }
    problems
}

fn is_missing_in_mod<'a>(
    mod_id: &str,
    name: &str,
    mut known: impl Iterator<Item = &'a String>,
) -> bool {
    let canonical = canonical_name(mod_id, name);
    canonical.starts_with(&format!("{mod_id}:"))
        && !known.any(|candidate| canonical_name(mod_id, candidate) == canonical)
}

fn engine_problem(
    mod_id: &str,
    mob_name: &str,
    mob_json: &str,
    rules: &[MobSpawnRuleFields],
) -> Option<String> {
    let names = |key: &str| -> Vec<String> {
        rules
            .iter()
            .flat_map(|rule| rule.texts(key))
            .map(|name| canonical_name(mod_id, name))
            .collect()
    };
    let biome_names = names(SPAWN_BIOMES_FIELD);
    let block_names = names(SPAWN_SOIL_FIELD);
    let catalog = MobSpawnCatalog {
        biome_names: &biome_names,
        biome_count: biome_names.len(),
        block_names: &block_names,
        block_tags: &[],
    };
    let species = VpackMobSpecies {
        species_name: canonical_name(mod_id, mob_name),
        json_source: mob_json.to_string(),
    };
    MobSpawnRules::compile(&[species], &catalog)
        .err()
        .map(|error| format!("regras de nascimento recusadas pela engine: {error}"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const BAT: &str = r##"{"rig":"morcego","campo_futuro":7,"spawn":[{"soil":["#solo"],"weight":5},{"layer":"cave","group":{"min":2,"max":4}}],"tags":["voador"]}"##;

    fn edited(mob_json: &str, change: impl FnOnce(&mut Vec<MobSpawnRuleFields>)) -> Value {
        let content = edit_spawn_rules(mob_json, change).expect("a regra deveria mudar");
        serde_json::from_str(&content).expect("JSON válido")
    }

    fn core_project() -> ModProject {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
        crate::io::load_mod_directory(&root).expect("abrir mods/core")
    }

    #[test]
    fn edits_keep_the_other_fields_and_rules() {
        let changed = edited(BAT, |rules| {
            rules[0].set_layer("water");
            rules[0].add_text(SPAWN_BIOMES_FIELD, "pantano");
            rules[0].set_range_side(SPAWN_RANGE_FIELDS[0], 1, Some(40.0));
        });
        let expected = json!({
            "rig": "morcego",
            "campo_futuro": 7,
            "spawn": [
                {
                    "soil": ["#solo"],
                    "weight": 5,
                    "layer": "water",
                    "biomes": ["pantano"],
                    "altitude": {"max": 40}
                },
                {"layer": "cave", "group": {"min": 2, "max": 4}}
            ],
            "tags": ["voador"]
        });
        assert_eq!(changed, expected);
    }

    #[test]
    fn unchanged_or_invalid_documents_are_not_rewritten() {
        assert_eq!(edit_spawn_rules(BAT, |rules| rules[0].set_weight(5.0)), None);
        assert_eq!(edit_spawn_rules("{", Vec::clear), None);
        assert_eq!(edit_spawn_rules(r#"{"spawn":3}"#, Vec::clear), None);
        assert!(read_spawn_document(r#"{"spawn":[1]}"#).is_err());
    }

    #[test]
    fn removing_the_last_rule_removes_the_field() {
        assert!(edited(BAT, Vec::clear).get("spawn").is_none());
    }

    #[test]
    fn a_new_rule_uses_the_engine_defaults() {
        let document = read_spawn_document(r#"{"habitat":"water","spawn":[{}]}"#).unwrap();
        let rule = &document.rules[0];
        assert_eq!(rule.layer(document.default_layer), "water");
        assert_eq!(rule.group(), [1.0, 1.0]);
        assert_eq!([rule.weight(), rule.max_per_area(), rule.area_radius()], [10.0, 8.0, 96.0]);
        assert_eq!(rule.summary(document.default_layer), "Água · qualquer bioma");
    }

    #[test]
    fn time_of_day_is_written_whole_and_shown_as_a_clock() {
        let changed = edited(BAT, |rules| {
            rules[0].toggle_time_of_day(true);
            rules[0].set_time_side(1, 0.3);
        });
        assert_eq!(changed["spawn"][0]["time_of_day"], json!({"from": 0.75, "to": 0.3}));
        assert_eq!(format_day_time(0.75), "18:00");
        assert_eq!(format_day_time(1.0), "00:00");
    }

    #[test]
    fn core_mobs_have_no_spawn_problems() {
        let project = core_project();
        assert!(!project.mob_definitions.is_empty());
        for (mob_name, mob_json) in &project.mob_definitions {
            assert_eq!(spawn_problems(&project, mob_name, mob_json), Vec::<String>::new());
        }
    }

    #[test]
    fn problems_say_what_to_fix() {
        let project = core_project();
        let problems_of = |rule: Value| {
            spawn_problems(&project, "teste", &json!({ "spawn": [rule] }).to_string())
        };
        assert!(problems_of(json!({"biomes": ["inexistente"]}))[0].contains("inexistente"));
        assert!(problems_of(json!({"biomes": ["outro_mod:deserto"]})).is_empty());
        assert!(problems_of(json!({"group": {"min": 5, "max": 2}}))[0].contains("grupo"));
        assert!(problems_of(json!({"altitude": {"min": 9, "max": 2}}))[0].contains("altitude"));
        assert!(problems_of(json!({"time_of_day": {"from": 0.5}}))[0].contains("horário"));
        assert_eq!(problems_of(json!({"campo_desconhecido": 1})).len(), 1);
    }
}
