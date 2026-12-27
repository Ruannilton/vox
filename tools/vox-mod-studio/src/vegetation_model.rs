use serde_json::{Map, Value, json};

use crate::item_folders::FolderCollection;
use crate::model::{ModProject, strip_mod_prefix};

pub(crate) const VEGETATION_DIRECTORY: &str = "vegetation";
pub(crate) const AVOID_FIELD: &str = "avoid";
pub(crate) const NEAR_FIELD: &str = "near";
pub(crate) const WATER_DEPTH_FIELD: &str = "water_depth";
pub(crate) const LAYER_FIELD: &str = "layer";
pub(crate) const SURFACE_LAYER: &str = "surface";
pub(crate) const HEIGHT_FIELD: &str = "height";
pub(crate) const GROUP_FIELD: &str = "group";
pub(crate) const DEFAULT_STRUCTURE_PRIORITY: i64 = 100;
pub(crate) const DEFAULT_BLOCK_PRIORITY: i64 = 0;

pub(crate) const VEGETATION_RANGE_FIELDS: &[VegetationRangeField] = &[
    VegetationRangeField {
        key: HEIGHT_FIELD,
        label: "Altura da planta",
        unit: "blocos empilhados",
        allowed: [Some(1.0), Some(8.0)],
        is_integer: true,
        applies_to: VegetationRangeScope::BlockOnly,
    },
    VegetationRangeField {
        key: "altitude",
        label: "Altitude do chão",
        unit: "altura no mundo, em blocos",
        allowed: [None, None],
        is_integer: true,
        applies_to: VegetationRangeScope::Always,
    },
    VegetationRangeField {
        key: "water_distance",
        label: "Distância até a água",
        unit: "de 0 a 32 blocos",
        allowed: [Some(0.0), Some(32.0)],
        is_integer: false,
        applies_to: VegetationRangeScope::Always,
    },
    VegetationRangeField {
        key: WATER_DEPTH_FIELD,
        label: "Profundidade da água",
        unit: "blocos de água acima do chão",
        allowed: [Some(0.0), None],
        is_integer: false,
        applies_to: VegetationRangeScope::UnderwaterOnly,
    },
    VegetationRangeField {
        key: "slope",
        label: "Inclinação do terreno",
        unit: "blocos de subida por bloco",
        allowed: [Some(0.0), None],
        is_integer: false,
        applies_to: VegetationRangeScope::Always,
    },
    VegetationRangeField {
        key: "temperature",
        label: "Temperatura",
        unit: "clima do mundo, cerca de -1 a 1",
        allowed: [None, None],
        is_integer: false,
        applies_to: VegetationRangeScope::Always,
    },
    VegetationRangeField {
        key: "humidity",
        label: "Umidade",
        unit: "clima do mundo, cerca de -1 a 1",
        allowed: [None, None],
        is_integer: false,
        applies_to: VegetationRangeScope::Always,
    },
];

const RANGE_SIDES: [&str; 2] = ["min", "max"];
const DECIMAL_SCALE: f64 = 1_000_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VegetationRangeScope {
    Always,
    BlockOnly,
    UnderwaterOnly,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VegetationRangeField {
    pub(crate) key: &'static str,
    pub(crate) label: &'static str,
    pub(crate) unit: &'static str,
    pub(crate) allowed: [Option<f64>; 2],
    pub(crate) is_integer: bool,
    pub(crate) applies_to: VegetationRangeScope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VegetationTargetKind {
    Block,
    Structure,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum VegetationRelationTarget {
    Species(String),
    Tag(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VegetationRelation {
    pub(crate) target: VegetationRelationTarget,
    pub(crate) radius: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VegetationGroup {
    pub(crate) radius: u32,
    pub(crate) distance: u32,
    pub(crate) outside: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VegetationAsset {
    relative_path: String,
    content: String,
    fields: Result<Map<String, Value>, String>,
    name: String,
}

impl VegetationTargetKind {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Structure => "structure",
        }
    }
}

impl Default for VegetationGroup {
    fn default() -> Self {
        Self {
            radius: 12,
            distance: 60,
            outside: 0.05,
        }
    }
}

impl VegetationAsset {
    pub(crate) fn parse(relative_path: String, content: String) -> Self {
        let fields = serde_json::from_str::<Map<String, Value>>(&content)
            .map_err(|error| format!("o arquivo não é um objeto JSON válido ({error})"));
        let name = fields
            .as_ref()
            .ok()
            .and_then(|fields| fields.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_else(|| file_stem(&relative_path))
            .to_string();
        Self {
            relative_path,
            content,
            fields,
            name,
        }
    }

    pub(crate) fn from_fields(name: &str, mut fields: Map<String, Value>) -> Self {
        fields.insert("name".to_string(), json!(name));
        let content = serialize_fields(&fields);
        Self::parse(species_path(name), content)
    }

    pub(crate) fn relative_path(&self) -> &str {
        &self.relative_path
    }

    pub(crate) fn content(&self) -> &str {
        &self.content
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn fields(&self) -> Result<&Map<String, Value>, &str> {
        self.fields.as_ref().map_err(String::as_str)
    }

    pub(crate) fn target(&self) -> Option<(VegetationTargetKind, &str)> {
        [VegetationTargetKind::Block, VegetationTargetKind::Structure]
            .into_iter()
            .find_map(|kind| Some((kind, self.text(kind.key())?)))
    }

    pub(crate) fn set_target(&mut self, kind: VegetationTargetKind, name: &str) {
        self.edit(|fields| {
            let other = match kind {
                VegetationTargetKind::Block => VegetationTargetKind::Structure,
                VegetationTargetKind::Structure => VegetationTargetKind::Block,
            };
            let position = [kind, other]
                .iter()
                .find_map(|kind| fields.keys().position(|key| key == kind.key()));
            fields.shift_remove(other.key());
            fields.shift_remove(kind.key());
            fields.shift_insert(
                position.unwrap_or(1).min(fields.len()),
                kind.key().to_string(),
                json!(name),
            );
            if kind == VegetationTargetKind::Structure {
                fields.shift_remove(HEIGHT_FIELD);
                if let Some(Value::Object(depth)) = fields.get_mut(WATER_DEPTH_FIELD) {
                    depth.shift_remove("emerge");
                }
            }
        });
    }

    pub(crate) fn texts(&self, key: &str) -> Vec<&str> {
        self.value(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }

    pub(crate) fn set_texts(&mut self, key: &str, texts: &[String]) {
        self.edit(|fields| set_or_remove(fields, key, (!texts.is_empty()).then(|| json!(texts))));
    }

    pub(crate) fn number(&self, key: &str) -> Option<f64> {
        self.value(key).and_then(Value::as_f64)
    }

    pub(crate) fn set_number(&mut self, key: &str, number: f64, is_integer: bool) {
        self.edit(|fields| {
            fields.insert(key.to_string(), number_value(number, is_integer));
        });
    }

    pub(crate) fn range(&self, key: &str) -> [Option<f64>; 2] {
        RANGE_SIDES.map(|side| self.value(key)?.get(side)?.as_f64())
    }

    pub(crate) fn set_range_side(
        &mut self,
        field: &VegetationRangeField,
        side: usize,
        limit: Option<f64>,
    ) {
        self.edit(|fields| {
            let mut range = match fields.get(field.key) {
                Some(Value::Object(range)) => range.clone(),
                _ => Map::new(),
            };
            match limit {
                Some(limit) if side == 0 && !range.contains_key(RANGE_SIDES[0]) => {
                    range.shift_insert(
                        0,
                        RANGE_SIDES[0].to_string(),
                        number_value(limit, field.is_integer),
                    );
                }
                Some(limit) => {
                    range.insert(
                        RANGE_SIDES[side].to_string(),
                        number_value(limit, field.is_integer),
                    );
                }
                None => {
                    range.shift_remove(RANGE_SIDES[side]);
                }
            }
            let is_kept = !range.is_empty() || field.key == WATER_DEPTH_FIELD;
            set_or_remove(fields, field.key, is_kept.then_some(Value::Object(range)));
        });
    }

    pub(crate) fn layer(&self) -> &str {
        self.value(LAYER_FIELD)
            .and_then(Value::as_str)
            .unwrap_or(SURFACE_LAYER)
    }

    pub(crate) fn set_layer(&mut self, layer: &str) {
        self.edit(|fields| {
            let is_cave = layer != SURFACE_LAYER;
            set_or_remove(fields, LAYER_FIELD, is_cave.then(|| json!(layer)));
        });
    }

    pub(crate) fn grows_underwater(&self) -> bool {
        self.value(WATER_DEPTH_FIELD).is_some()
    }

    pub(crate) fn set_grows_underwater(&mut self, is_underwater: bool) {
        if is_underwater != self.grows_underwater() {
            self.edit(|fields| {
                set_or_remove(fields, WATER_DEPTH_FIELD, is_underwater.then(|| json!({})));
            });
        }
    }

    pub(crate) fn emerges(&self) -> bool {
        self.value(WATER_DEPTH_FIELD)
            .and_then(|depth| depth.get("emerge"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub(crate) fn set_emerges(&mut self, can_emerge: bool) {
        self.edit(|fields| {
            if let Some(Value::Object(depth)) = fields.get_mut(WATER_DEPTH_FIELD) {
                set_or_remove(depth, "emerge", can_emerge.then_some(Value::Bool(true)));
            }
        });
    }

    pub(crate) fn group(&self) -> Option<VegetationGroup> {
        let group = self.value(GROUP_FIELD)?;
        let integer = |key: &str| group.get(key).and_then(Value::as_f64).map(|value| value as u32);
        let fallback = VegetationGroup::default();
        Some(VegetationGroup {
            radius: integer("radius").unwrap_or(fallback.radius),
            distance: integer("distance").unwrap_or(fallback.distance),
            outside: group.get("outside").and_then(Value::as_f64).unwrap_or(0.0),
        })
    }

    pub(crate) fn set_group(&mut self, group: Option<VegetationGroup>) {
        self.edit(|fields| {
            let Some(group) = group else {
                fields.shift_remove(GROUP_FIELD);
                return;
            };
            let mut document = match fields.get(GROUP_FIELD) {
                Some(Value::Object(document)) => document.clone(),
                _ => Map::new(),
            };
            document.insert("radius".to_string(), json!(group.radius));
            document.insert("distance".to_string(), json!(group.distance));
            document.insert("outside".to_string(), number_value(group.outside, false));
            fields.insert(GROUP_FIELD.to_string(), Value::Object(document));
        });
    }

    pub(crate) fn relations(&self, key: &str) -> Vec<VegetationRelation> {
        self.value(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(parse_relation).collect())
            .unwrap_or_default()
    }

    pub(crate) fn set_relations(&mut self, key: &str, relations: &[VegetationRelation]) {
        let items: Vec<Value> = relations
            .iter()
            .map(|relation| {
                let (target_key, target) = match &relation.target {
                    VegetationRelationTarget::Species(name) => ("species", name),
                    VegetationRelationTarget::Tag(name) => ("tag", name),
                };
                json!({ target_key: target, "radius": relation.radius })
            })
            .collect();
        self.edit(|fields| {
            set_or_remove(fields, key, (!items.is_empty()).then_some(Value::Array(items)));
        });
    }

    pub(crate) fn priority(&self) -> i64 {
        self.number("priority").map_or_else(
            || match self.target() {
                Some((VegetationTargetKind::Structure, _)) => DEFAULT_STRUCTURE_PRIORITY,
                _ => DEFAULT_BLOCK_PRIORITY,
            },
            |priority| priority as i64,
        )
    }

    pub(crate) fn accepts_range(&self, field: &VegetationRangeField) -> bool {
        match field.applies_to {
            VegetationRangeScope::Always => true,
            VegetationRangeScope::BlockOnly => {
                !matches!(self.target(), Some((VegetationTargetKind::Structure, _)))
            }
            VegetationRangeScope::UnderwaterOnly => self.grows_underwater(),
        }
    }

    fn value(&self, key: &str) -> Option<&Value> {
        self.fields.as_ref().ok()?.get(key).filter(|value| !value.is_null())
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.value(key).and_then(Value::as_str)
    }

    fn edit(&mut self, change: impl FnOnce(&mut Map<String, Value>)) {
        let Ok(fields) = &mut self.fields else {
            return;
        };
        let previous = fields.clone();
        change(fields);
        if *fields != previous {
            self.content = serialize_fields(fields);
        }
    }

    fn rename(&mut self, name: &str) {
        let follows_name = file_stem(&self.relative_path) == self.name;
        self.edit(|fields| {
            fields.insert("name".to_string(), json!(name));
        });
        self.name = name.to_string();
        if follows_name {
            self.relative_path = match self.relative_path.rsplit_once('/') {
                Some((directory, _)) => format!("{directory}/{name}.json"),
                None => species_path(name),
            };
        }
    }
}

pub(crate) fn rename_vegetation(
    project: &mut ModProject,
    index: usize,
    raw_name: &str,
) -> Result<String, String> {
    let name = raw_name.trim();
    let Some(species) = project.vegetation.get(index) else {
        return Err("a espécie não existe mais".to_string());
    };
    if let Err(message) = species.fields() {
        return Err(message.to_string());
    }
    let previous = species.name().to_string();
    if name == previous {
        return Ok(previous);
    }
    if !is_valid_species_name(name) {
        return Err("use um nome sem ':', '/' ou '\\'".to_string());
    }
    if project.vegetation.iter().any(|species| species.name() == name) {
        return Err(format!("Já existe uma espécie chamada '{name}'"));
    }
    let mod_id = project.manifest.id.clone();
    for species in &mut project.vegetation {
        for key in [AVOID_FIELD, NEAR_FIELD] {
            let mut relations = species.relations(key);
            let mut is_changed = false;
            for relation in &mut relations {
                if let VegetationRelationTarget::Species(target) = &mut relation.target
                    && strip_mod_prefix(target, &mod_id) == previous
                {
                    *target = name.to_string();
                    is_changed = true;
                }
            }
            if is_changed {
                species.set_relations(key, &relations);
            }
        }
    }
    project.vegetation[index].rename(name);
    let folders = project.folders.collection_mut(FolderCollection::Vegetation);
    let folder = folders.folder_of(&previous).map(str::to_string);
    folders.assign(&previous, None);
    folders.assign(name, folder.as_deref());
    Ok(name.to_string())
}

pub(crate) fn duplicate_vegetation(species: &VegetationAsset, name: &str) -> VegetationAsset {
    let mut copy = species.clone();
    copy.rename(name);
    copy.relative_path = match species.relative_path.rsplit_once('/') {
        Some((directory, _)) => format!("{directory}/{name}.json"),
        None => species_path(name),
    };
    copy
}

pub(crate) fn is_valid_species_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.contains([':', '/', '\\'])
}

pub(crate) fn vegetation_tags(project: &ModProject) -> Vec<String> {
    let mut tags: Vec<String> = project
        .vegetation
        .iter()
        .flat_map(|species| species.texts("tags"))
        .map(str::to_string)
        .collect();
    tags.sort_unstable();
    tags.dedup();
    tags
}

pub(crate) fn number_value(number: f64, is_integer: bool) -> Value {
    if is_integer {
        json!(number.round() as i64)
    } else {
        json!((number * DECIMAL_SCALE).round() / DECIMAL_SCALE)
    }
}

pub(crate) fn set_or_remove(fields: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    match value {
        Some(value) => {
            fields.insert(key.to_string(), value);
        }
        None => {
            fields.shift_remove(key);
        }
    }
}

fn parse_relation(value: &Value) -> Option<VegetationRelation> {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
    let target = text("species")
        .map(VegetationRelationTarget::Species)
        .or_else(|| text("tag").map(VegetationRelationTarget::Tag))?;
    let radius = value.get("radius").and_then(Value::as_f64).unwrap_or(1.0) as u32;
    Some(VegetationRelation { target, radius })
}

fn species_path(name: &str) -> String {
    format!("{VEGETATION_DIRECTORY}/{name}.json")
}

fn file_stem(relative_path: &str) -> &str {
    let file_name = relative_path.rsplit('/').next().unwrap_or(relative_path);
    file_name.strip_suffix(".json").unwrap_or(file_name)
}

fn serialize_fields(fields: &Map<String, Value>) -> String {
    let mut content = serde_json::to_string_pretty(fields).unwrap_or_default();
    content.push('\n');
    content
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROSE: &str = "{ \"name\": \"rosa\",\n  \"block\": \"rosa\", \"campo_futuro\": [1.50, 2], \"density\": 0.22, \"altitude\": {\"max\": 90} }\n";

    fn rose() -> VegetationAsset {
        VegetationAsset::parse("vegetation/flores/rosa.json".to_string(), ROSE.to_string())
    }

    fn range_field(key: &str) -> &'static VegetationRangeField {
        VEGETATION_RANGE_FIELDS.iter().find(|field| field.key == key).unwrap()
    }

    #[test]
    fn unchanged_values_keep_the_original_text() {
        let mut species = rose();
        species.set_number("density", 0.22, false);
        species.set_grows_underwater(false);
        species.set_range_side(range_field("altitude"), 1, Some(90.0));
        assert_eq!(species.content(), ROSE);
    }

    #[test]
    fn edits_keep_unknown_fields_and_field_order() {
        let mut species = rose();
        species.set_number("density", f64::from(0.3f32), false);
        species.set_range_side(range_field("altitude"), 0, Some(60.0));
        species.set_target(VegetationTargetKind::Structure, "roseira");
        let expected = json!({
            "name": "rosa", "structure": "roseira", "campo_futuro": [1.5, 2],
            "density": 0.3, "altitude": {"min": 60, "max": 90}
        });
        assert_eq!(
            species.content(),
            serialize_fields(expected.as_object().unwrap())
        );
    }

    #[test]
    fn clearing_a_range_removes_it_except_for_water_depth() {
        let mut species = rose();
        species.set_range_side(range_field("altitude"), 1, None);
        assert!(!species.fields().unwrap().contains_key("altitude"));
        species.set_grows_underwater(true);
        species.set_range_side(range_field(WATER_DEPTH_FIELD), 0, Some(4.0));
        species.set_range_side(range_field(WATER_DEPTH_FIELD), 0, None);
        assert!(species.grows_underwater());
        species.set_emerges(true);
        assert!(species.emerges());
        species.set_target(VegetationTargetKind::Structure, "coral");
        assert!(species.grows_underwater() && !species.emerges());
    }

    #[test]
    fn invalid_json_is_kept_and_never_overwritten() {
        let content = "{ \"name\": \"rosa\", ";
        let mut species =
            VegetationAsset::parse("vegetation/rosa.json".to_string(), content.to_string());
        species.set_number("density", 0.5, false);
        assert_eq!(species.name(), "rosa");
        assert!(species.fields().is_err());
        assert_eq!(species.content(), content);
    }

    #[test]
    fn renaming_updates_file_folder_and_other_species() {
        let mut project = ModProject::new_starter();
        let mod_id = project.manifest.id.clone();
        project.vegetation = vec![
            rose(),
            VegetationAsset::parse(
                "vegetation/trevo.json".to_string(),
                json!({"name": "trevo", "block": "trevo", "avoid": [
                    {"species": format!("{mod_id}:rosa"), "radius": 3}, {"tag": "rosa", "radius": 2}
                ]})
                .to_string(),
            ),
        ];
        let folders = project.folders.collection_mut(FolderCollection::Vegetation);
        folders.assign("rosa", Some("Flores"));
        assert!(rename_vegetation(&mut project, 0, "trevo").is_err());
        assert!(rename_vegetation(&mut project, 0, "outra:rosa").is_err());
        rename_vegetation(&mut project, 0, " rosa_branca ").expect("renomear");
        let renamed = &project.vegetation[0];
        assert_eq!(renamed.relative_path(), "vegetation/flores/rosa_branca.json");
        assert_eq!(renamed.name(), "rosa_branca");
        assert_eq!(
            project.vegetation[1].relations(AVOID_FIELD),
            [
                VegetationRelation {
                    target: VegetationRelationTarget::Species("rosa_branca".to_string()),
                    radius: 3,
                },
                VegetationRelation {
                    target: VegetationRelationTarget::Tag("rosa".to_string()),
                    radius: 2,
                },
            ]
        );
        let folders = project.folders.collection(FolderCollection::Vegetation);
        assert_eq!(folders.folder_of("rosa_branca"), Some("Flores"));
        assert_eq!(folders.folder_of("rosa"), None);
    }
}
