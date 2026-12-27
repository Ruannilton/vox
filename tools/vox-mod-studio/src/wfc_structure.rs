use std::collections::BTreeSet;

use serde_json::{Map, Value, json};
use vox_vpack::terrain_fit::{StructureRoadSpec, TerrainFitSpec};
use vox_vpack::{
    MAX_WFC_EXTENT_XZ, MAX_WFC_EXTENT_Y, WfcRules, WfcSolution, WfcSolver, assemble_wfc_voxels,
};

use crate::model::{
    ModProject, StaticStructureAsset, StructureSerializationMode, ValidationIssue,
    ValidationSeverity, strip_mod_prefix,
};

const FACE_DISPLAY_NAMES: [(&str, &str); 6] = [
    ("east", "leste"),
    ("west", "oeste"),
    ("up", "cima"),
    ("down", "baixo"),
    ("south", "sul"),
    ("north", "norte"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct WfcStructureAsset {
    pub name: String,
    pub random_yaw: bool,
    pub anchor_offset: [i32; 3],
    pub weathering: bool,
    pub terrain_fit: Option<TerrainFitSpec>,
    pub roads: Option<StructureRoadSpec>,
    pub rules: WfcRules,
    pub other_fields: Map<String, Value>,
}

#[derive(Clone, Debug)]
pub(crate) struct WfcPreviewSource {
    asset: WfcStructureAsset,
    pieces: Vec<Option<StaticStructureAsset>>,
}

#[derive(Clone, Debug)]
pub(crate) struct WfcPreview {
    pub(crate) canvas: StaticStructureAsset,
    pub(crate) placed_pieces: usize,
    pub(crate) attempts: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WfcSeedReport {
    pub(crate) tested: u32,
    pub(crate) failures: Vec<(u32, String)>,
}

impl WfcStructureAsset {
    pub fn to_json_value(&self) -> Value {
        let mut object = self.other_fields.clone();
        object.insert("name".to_string(), json!(self.name));
        object.insert("kind".to_string(), json!("wfc"));
        object.insert("random_yaw".to_string(), json!(self.random_yaw));
        object.insert("anchor_offset".to_string(), json!(self.anchor_offset));
        if self.weathering {
            object.insert("weathering".to_string(), json!(true));
        }
        if let Some(ref terrain_fit) = self.terrain_fit
            && let Ok(val) = serde_json::to_value(terrain_fit)
        {
            object.insert("terrain_fit".to_string(), val);
        }
        if let Some(ref roads) = self.roads
            && let Ok(val) = serde_json::to_value(roads)
        {
            object.insert("roads".to_string(), val);
        }
        if let Ok(Value::Object(rules)) = serde_json::to_value(&self.rules) {
            object.extend(rules);
        }
        Value::Object(object)
    }

    pub fn from_json_value(value: &Value) -> Result<Self, String> {
        let mut other_fields = value
            .as_object()
            .ok_or_else(|| "a área WFC deve ser um objeto JSON".to_string())?
            .clone();
        let name = other_fields
            .remove("name")
            .and_then(|name| name.as_str().map(str::to_string))
            .ok_or_else(|| "área WFC sem 'name'".to_string())?;
        let rules: WfcRules = serde_json::from_value(value.clone())
            .map_err(|error| format!("área WFC '{name}': {error}"))?;
        let random_yaw = other_fields
            .remove("random_yaw")
            .and_then(|random_yaw| random_yaw.as_bool())
            .unwrap_or(false);
        let anchor_offset = other_fields
            .remove("anchor_offset")
            .and_then(|offset| serde_json::from_value(offset).ok())
            .unwrap_or([0, 0, 0]);
        let weathering = other_fields
            .remove("weathering")
            .and_then(|val| val.as_bool())
            .unwrap_or(false);
        let terrain_fit = other_fields
            .remove("terrain_fit")
            .and_then(|val| serde_json::from_value(val).ok());
        let roads = other_fields
            .remove("roads")
            .and_then(|val| serde_json::from_value(val).ok());
        other_fields.remove("kind");
        if let Ok(Value::Object(rule_fields)) = serde_json::to_value(&rules) {
            for field in rule_fields.keys() {
                other_fields.remove(field);
            }
        }
        Ok(Self {
            name,
            random_yaw,
            anchor_offset,
            weathering,
            terrain_fit,
            roads,
            rules,
            other_fields,
        })
    }

    pub(crate) fn center_anchor(&mut self) {
        let extents = self.rules.extents();
        self.anchor_offset[0] = -((extents[0] / 2) as i32);
        self.anchor_offset[2] = -((extents[2] / 2) as i32);
    }

    pub(crate) fn empty_canvas(&self) -> StaticStructureAsset {
        let extents = self.rules.extents();
        let size = [
            extents[0].clamp(1, MAX_WFC_EXTENT_XZ),
            extents[1].clamp(1, MAX_WFC_EXTENT_Y),
            extents[2].clamp(1, MAX_WFC_EXTENT_XZ),
        ];
        let voxel_count = size.iter().map(|&extent| extent as usize).product();
        StaticStructureAsset {
            name: self.name.clone(),
            handler: None,
            size,
            anchor_offset: self.anchor_offset,
            random_yaw: self.random_yaw,
            events: Vec::new(),
            tick_interval_ms: 0,
            carve_air: self.rules.carve_air,
            weathering: self.weathering,
            terrain_fit: self.terrain_fit.clone(),
            roads: self.roads.clone(),
            serialization_mode: StructureSerializationMode::LayersY,
            voxels: vec![None; voxel_count],
            custom_components: Default::default(),
            other_fields: Default::default(),
        }
    }
}

impl WfcPreviewSource {
    pub(crate) fn collect(project: &ModProject, asset: &WfcStructureAsset) -> Result<Self, String> {
        if let Some(message) = structure_errors(project, asset).into_iter().next() {
            return Err(message);
        }
        let mut pieces = Vec::with_capacity(asset.rules.pieces.len());
        for piece in &asset.rules.pieces {
            let Some(reference) = piece.structure.as_deref() else {
                pieces.push(None);
                continue;
            };
            let structure = find_piece_structure(project, reference).ok_or_else(|| {
                format!("a prévia não mostra a peça '{reference}', que pertence a outro mod")
            })?;
            pieces.push(Some(structure.clone()));
        }
        Ok(Self {
            asset: asset.clone(),
            pieces,
        })
    }

    pub(crate) fn generate(&self, seed: u32) -> Result<WfcPreview, String> {
        let solver = WfcSolver::new(&self.asset.rules).map_err(|error| error.to_string())?;
        let ground_level = -self.asset.anchor_offset[1];
        let solution = solver
            .solve_on_flat_ground(seed, ground_level)
            .map_err(|error| error.to_string())?;
        Ok(WfcPreview {
            canvas: self.assemble(&solution),
            placed_pieces: solution
                .cells
                .iter()
                .flatten()
                .filter(|placement| self.pieces[placement.piece_index].is_some())
                .count(),
            attempts: solution.attempts,
        })
    }

    pub(crate) fn test_seeds(&self, first_seed: u32, count: u32) -> Result<WfcSeedReport, String> {
        let solver = WfcSolver::new(&self.asset.rules).map_err(|error| error.to_string())?;
        let ground_level = -self.asset.anchor_offset[1];
        let failures = (0..count)
            .map(|offset| first_seed.wrapping_add(offset))
            .filter_map(|seed| {
                solver
                    .solve_on_flat_ground(seed, ground_level)
                    .err()
                    .map(|error| (seed, error.to_string()))
            })
            .collect();
        Ok(WfcSeedReport {
            tested: count,
            failures,
        })
    }

    fn assemble(&self, solution: &WfcSolution) -> StaticStructureAsset {
        let mut canvas = self.asset.empty_canvas();
        assemble_wfc_voxels(
            &self.asset.rules,
            solution,
            |piece_index, local| {
                self.pieces[piece_index].as_ref().and_then(|structure| {
                    structure
                        .get(local[0] as i32, local[1] as i32, local[2] as i32)
                        .map(str::to_string)
                })
            },
            |coordinate, block| {
                canvas.set(
                    coordinate[0] as i32,
                    coordinate[1] as i32,
                    coordinate[2] as i32,
                    block,
                );
            },
        );
        canvas
    }
}

pub(crate) fn validate_wfc_structures(project: &ModProject) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    let mut names: BTreeSet<&str> = project
        .static_structures
        .iter()
        .map(|structure| structure.name.as_str())
        .chain(
            project
                .procedural_structures
                .iter()
                .map(|structure| structure.name.as_str()),
        )
        .collect();
    for asset in &project.wfc_structures {
        let scope = format!("structure:{}", asset.name);
        if asset.name.trim().is_empty() || asset.name.contains(':') {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: scope.clone(),
                message: "informe um nome de estrutura sem ':'".to_string(),
            });
        }
        if !names.insert(&asset.name) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: scope.clone(),
                message: format!("já existe outra estrutura chamada '{}'", asset.name),
            });
        }
        issues.extend(structure_errors(project, asset).into_iter().map(|message| {
            ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: scope.clone(),
                message,
            }
        }));
        issues.extend(
            connection_warnings(&asset.rules)
                .into_iter()
                .map(|message| ValidationIssue {
                    severity: ValidationSeverity::Warning,
                    scope: scope.clone(),
                    message,
                }),
        );
    }
    issues
}

pub(crate) fn connection_warnings(rules: &WfcRules) -> Vec<String> {
    rules
        .unmatched_faces()
        .into_iter()
        .filter(|unmatched| !unmatched.label.is_empty())
        .map(|unmatched| {
            format!(
                "nenhuma peça encaixa no lado {} de '{}' (rótulo '{}')",
                face_display_name(unmatched.face_name),
                rules.pieces[unmatched.piece_index].display_name(),
                unmatched.label
            )
        })
        .collect()
}

pub(crate) fn parse_label_list(text: &str) -> Vec<String> {
    let mut labels: Vec<String> = Vec::new();
    for label in text.split(',').map(str::trim) {
        if !label.is_empty() && !labels.iter().any(|existing| existing == label) {
            labels.push(label.to_string());
        }
    }
    labels
}

pub(crate) fn parse_layer_range(text: &str) -> Option<Option<[u32; 2]>> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some(None);
    }
    let (first, last) = trimmed.split_once('-').unwrap_or((trimmed, trimmed));
    let first = first.trim().parse().ok()?;
    let last = last.trim().parse().ok()?;
    (first <= last).then_some(Some([first, last]))
}

pub(crate) fn format_layer_range(layers: Option<[u32; 2]>) -> String {
    match layers {
        None => String::new(),
        Some([first, last]) if first == last => first.to_string(),
        Some([first, last]) => format!("{first}-{last}"),
    }
}

fn structure_errors(project: &ModProject, asset: &WfcStructureAsset) -> Vec<String> {
    let mut errors = Vec::new();
    let extents = asset.rules.extents();
    if extents[0] > MAX_WFC_EXTENT_XZ
        || extents[1] > MAX_WFC_EXTENT_Y
        || extents[2] > MAX_WFC_EXTENT_XZ
    {
        errors.push(format!(
            "a área tem {} × {} × {} voxels; reduza a peça ou a grade para no máximo \
             {MAX_WFC_EXTENT_XZ} × {MAX_WFC_EXTENT_Y} × {MAX_WFC_EXTENT_XZ}",
            extents[0], extents[1], extents[2]
        ));
    }
    if let Err(error) = WfcSolver::new(&asset.rules) {
        errors.push(error.to_string());
    }
    let mut checked = BTreeSet::new();
    for reference in asset
        .rules
        .pieces
        .iter()
        .filter_map(|piece| piece.structure.as_deref())
    {
        if !checked.insert(reference) {
            continue;
        }
        match find_piece_structure(project, reference) {
            Some(structure) if structure.size != asset.rules.piece_size => {
                errors.push(format!(
                    "a peça '{reference}' tem {} × {} × {} voxels; a área usa peças de \
                     {} × {} × {}",
                    structure.size[0],
                    structure.size[1],
                    structure.size[2],
                    asset.rules.piece_size[0],
                    asset.rules.piece_size[1],
                    asset.rules.piece_size[2]
                ));
            }
            Some(_) => {}
            None if is_foreign_reference(project, reference) => {}
            None => errors.push(format!(
                "a peça '{reference}' não é uma estrutura estática deste mod"
            )),
        }
    }
    errors
}

fn find_piece_structure<'a>(
    project: &'a ModProject,
    reference: &str,
) -> Option<&'a StaticStructureAsset> {
    let short_name = strip_mod_prefix(reference, &project.manifest.id);
    project
        .static_structures
        .iter()
        .find(|structure| structure.name == short_name)
}

fn is_foreign_reference(project: &ModProject, reference: &str) -> bool {
    reference
        .split_once(':')
        .is_some_and(|(mod_id, _)| mod_id != project.manifest.id)
}

fn face_display_name(face_name: &str) -> &str {
    FACE_DISPLAY_NAMES
        .iter()
        .find(|(name, _)| *name == face_name)
        .map_or(face_name, |(_, display_name)| display_name)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::io::load_mod_directory;

    fn core_project() -> ModProject {
        let core_directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
        load_mod_directory(&core_directory).expect("mods/core")
    }

    fn core_dungeon(project: &ModProject) -> WfcStructureAsset {
        project
            .wfc_structures
            .iter()
            .find(|asset| asset.name == "masmorra")
            .expect("masmorra")
            .clone()
    }

    #[test]
    fn core_dungeon_loads_validates_and_keeps_unknown_fields() {
        let project = core_project();
        let mut dungeon = core_dungeon(&project);
        assert!(validate_wfc_structures(&project).is_empty());
        dungeon
            .other_fields
            .insert("tick_interval_ms".to_string(), json!(500));
        let restored = WfcStructureAsset::from_json_value(&dungeon.to_json_value()).unwrap();
        assert_eq!(restored, dungeon);
    }

    #[test]
    fn preview_is_repeatable_and_matches_the_area_size() {
        let project = core_project();
        let dungeon = core_dungeon(&project);
        let source = WfcPreviewSource::collect(&project, &dungeon).unwrap();
        let first = source.generate(7).unwrap();
        let second = source.generate(7).unwrap();
        assert_eq!(first.canvas.voxels, second.canvas.voxels);
        assert_eq!(first.canvas.size, dungeon.rules.extents());
        assert!(first.placed_pieces > 0);
        assert_ne!(
            first.canvas.voxels,
            source.generate(8).unwrap().canvas.voxels
        );
        assert!(source.test_seeds(1, 20).unwrap().failures.is_empty());
    }

    #[test]
    fn problems_name_what_to_fix() {
        let mut project = core_project();
        let mut dungeon = core_dungeon(&project);
        dungeon.rules.grid[0] = 20;
        assert!(structure_errors(&project, &dungeon)[0].contains("no máximo"));

        let mut wrong_size = core_dungeon(&project);
        wrong_size.rules.piece_size = [8, 7, 8];
        assert!(
            structure_errors(&project, &wrong_size)[0].contains("a área usa peças de 8 × 7 × 8")
        );

        let mut missing = core_dungeon(&project);
        missing.rules.pieces[1].structure = Some("inexistente".to_string());
        missing.rules.pieces[0].faces.east = "sem_par".to_string();
        project.wfc_structures = vec![missing];
        let issues = validate_wfc_structures(&project);
        assert!(issues.iter().any(|issue| {
            issue.severity == ValidationSeverity::Error && issue.message.contains("'inexistente'")
        }));
        assert!(issues.iter().any(|issue| {
            issue.severity == ValidationSeverity::Warning && issue.message.contains("'sem_par'")
        }));
    }

    #[test]
    fn text_fields_parse_labels_and_layers() {
        assert_eq!(parse_label_list(" rocha, ceu ,,rocha"), ["rocha", "ceu"]);
        assert_eq!(parse_layer_range(""), Some(None));
        assert_eq!(parse_layer_range("2"), Some(Some([2, 2])));
        assert_eq!(parse_layer_range("0 - 3"), Some(Some([0, 3])));
        assert_eq!(parse_layer_range("3-1"), None);
        assert_eq!(parse_layer_range("a"), None);
        assert_eq!(format_layer_range(Some([0, 3])), "0-3");
        assert_eq!(format_layer_range(Some([2, 2])), "2");
    }

    #[test]
    fn wfc_terrain_fit_and_roads_json_round_trip() {
        use vox_vpack::terrain_fit::{RoadExitDirection, TerrainFitMode};

        let project = core_project();
        let mut area = core_dungeon(&project);
        area.weathering = true;
        area.terrain_fit = Some(TerrainFitSpec {
            mode: TerrainFitMode::Level,
            max_fill: 10,
            max_cut: 5,
            margin: 4,
            foundation_block: Some("core:stone".to_string()),
        });
        area.roads = Some(StructureRoadSpec {
            enabled: true,
            width: 3,
            max_slope: 1,
            exits: vec![RoadExitDirection::East, RoadExitDirection::West],
            block: Some("core:dirt".to_string()),
            bridge_block: Some("core:planks".to_string()),
            biome_blocks: Default::default(),
        });

        let json_val = area.to_json_value();
        let parsed = WfcStructureAsset::from_json_value(&json_val).expect("wfc roundtrip");
        assert!(parsed.weathering);
        assert_eq!(parsed.terrain_fit, area.terrain_fit);
        assert_eq!(parsed.roads, area.roads);
        assert!(!parsed.other_fields.contains_key("weathering"));
        assert!(!parsed.other_fields.contains_key("terrain_fit"));
        assert!(!parsed.other_fields.contains_key("roads"));
    }
}
