use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};
use vox_vpack::vegetation::{
    MAX_VEGETATION_GROUP_DISTANCE, MAX_VEGETATION_RADIUS, MAX_VEGETATION_SPECIES_PER_BIOME,
    VegetationCatalog, VegetationRules, VegetationRulesError,
};
use vox_vpack::{MAX_STRUCTURE_EXTENT_XZ, VpackBlockTag, VpackVegetationRule};

use crate::model::{ModProject, ValidationIssue, ValidationSeverity};
use crate::vegetation_model::{
    AVOID_FIELD, DEFAULT_BLOCK_PRIORITY, DEFAULT_STRUCTURE_PRIORITY, NEAR_FIELD,
    VEGETATION_RANGE_FIELDS, VegetationAsset, VegetationRelation, VegetationRelationTarget,
    VegetationTargetKind, is_valid_species_name,
};

const AIR_BLOCK: &str = "core:air";

pub(crate) struct CompiledVegetation {
    pub(crate) rules: VegetationRules,
    pub(crate) asset_of_species: Vec<usize>,
    pub(crate) block_names: Vec<String>,
    pub(crate) biome_names: Vec<String>,
    pub(crate) problems: Vec<VegetationProblem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VegetationProblem {
    pub(crate) asset_index: Option<usize>,
    pub(crate) severity: ValidationSeverity,
    pub(crate) message: String,
}

struct ProjectNames<'a> {
    project: &'a ModProject,
    blocks: Vec<String>,
    block_tags: Vec<VpackBlockTag>,
    structures: Vec<String>,
    biomes: Vec<String>,
}

struct PreparedSpecies {
    asset_index: usize,
    canonical_name: String,
    document: Map<String, Value>,
}

struct SpeciesReport {
    asset_index: usize,
    problems: Vec<VegetationProblem>,
}

impl CompiledVegetation {
    pub(crate) fn species_of_asset(&self, asset_index: usize) -> Option<usize> {
        self.asset_of_species.iter().position(|&asset| asset == asset_index)
    }

    pub(crate) fn problems_of(
        &self,
        asset_index: usize,
    ) -> impl Iterator<Item = &VegetationProblem> {
        self.problems
            .iter()
            .filter(move |problem| problem.asset_index == Some(asset_index))
    }
}

impl<'a> ProjectNames<'a> {
    fn collect(project: &'a ModProject) -> Self {
        let mod_id = &project.manifest.id;
        let mut names = Self {
            project,
            blocks: vec![AIR_BLOCK.to_string()],
            block_tags: Vec::new(),
            structures: Vec::new(),
            biomes: Vec::new(),
        };
        for block in &project.blocks {
            let block_name = canonical_name(mod_id, &block.name);
            for tag in &block.tags {
                names.block_tags.push(VpackBlockTag {
                    tag_name: tag.clone(),
                    block_name: block_name.clone(),
                });
            }
            names.blocks.push(block_name);
        }
        names.structures = project
            .all_structure_names()
            .iter()
            .map(|name| canonical_name(mod_id, name))
            .collect();
        names.biomes = project
            .biomes
            .iter()
            .map(|biome| canonical_name(mod_id, &biome.name))
            .collect();
        for species in &project.vegetation {
            for biome in species.texts("biomes") {
                let biome = canonical_name(mod_id, biome);
                if names.is_external(&biome) && !names.biomes.contains(&biome) {
                    names.biomes.push(biome);
                }
            }
        }
        names
    }

    fn canonical(&self, name: &str) -> String {
        canonical_name(&self.project.manifest.id, name)
    }

    fn is_external(&self, canonical: &str) -> bool {
        canonical
            .split_once(':')
            .is_some_and(|(prefix, _)| prefix != self.project.manifest.id)
    }

    fn species_index(&self, canonical: &str) -> Option<usize> {
        self.project
            .vegetation
            .iter()
            .position(|species| self.canonical(species.name()) == canonical)
    }

    fn register_external(&mut self, kind: VegetationTargetKind, canonical: &str) {
        let is_external = self.is_external(canonical);
        let names = match kind {
            VegetationTargetKind::Block => &mut self.blocks,
            VegetationTargetKind::Structure => &mut self.structures,
        };
        if is_external && !names.iter().any(|name| name == canonical) {
            names.push(canonical.to_string());
        }
    }
}

impl SpeciesReport {
    fn error(&mut self, message: impl Into<String>) {
        self.add(ValidationSeverity::Error, message.into());
    }

    fn warning(&mut self, message: impl Into<String>) {
        self.add(ValidationSeverity::Warning, message.into());
    }

    fn has_errors(&self) -> bool {
        self.problems
            .iter()
            .any(|problem| problem.severity == ValidationSeverity::Error)
    }

    fn add(&mut self, severity: ValidationSeverity, message: String) {
        self.problems.push(VegetationProblem {
            asset_index: Some(self.asset_index),
            severity,
            message,
        });
    }
}

pub(crate) fn canonical_name(mod_id: &str, name: &str) -> String {
    if name.contains(':') {
        name.to_string()
    } else {
        format!("{mod_id}:{name}")
    }
}

pub(crate) fn validate_vegetation(project: &ModProject) -> Vec<ValidationIssue> {
    compile_project_vegetation(project)
        .problems
        .into_iter()
        .map(|problem| ValidationIssue {
            severity: problem.severity,
            scope: match problem.asset_index {
                Some(index) => format!("vegetação:{}", project.vegetation[index].name()),
                None => "vegetação".to_string(),
            },
            message: problem.message,
        })
        .collect()
}

pub(crate) fn compile_project_vegetation(project: &ModProject) -> CompiledVegetation {
    let mut names = ProjectNames::collect(project);
    let mut problems = Vec::new();
    let mut prepared = Vec::new();
    for asset_index in 0..project.vegetation.len() {
        let mut report = SpeciesReport {
            asset_index,
            problems: Vec::new(),
        };
        let document = prepare_species(&mut names, &mut report);
        if let Some(document) = document
            && !report.has_errors()
        {
            prepared.push(PreparedSpecies {
                asset_index,
                canonical_name: names.canonical(project.vegetation[asset_index].name()),
                document,
            });
        }
        problems.append(&mut report.problems);
    }
    prepared.sort_by(|first, second| first.canonical_name.cmp(&second.canonical_name));
    check_species_per_biome(&names, &mut prepared, &mut problems);
    let rules = compile_valid_species(&names, &mut prepared, &mut problems);
    CompiledVegetation {
        rules,
        asset_of_species: prepared.iter().map(|species| species.asset_index).collect(),
        block_names: names.blocks,
        biome_names: names.biomes,
        problems,
    }
}

fn prepare_species(
    names: &mut ProjectNames<'_>,
    report: &mut SpeciesReport,
) -> Option<Map<String, Value>> {
    let project = names.project;
    let species = &project.vegetation[report.asset_index];
    let fields = match species.fields() {
        Ok(fields) => fields,
        Err(message) => {
            report.error(message);
            return None;
        }
    };
    if !is_valid_species_name(species.name()) {
        report.error("escolha um nome para a espécie, sem ':', '/' ou '\\'");
    }
    let is_repeated = project.vegetation[..report.asset_index]
        .iter()
        .any(|other| other.name() == species.name());
    if is_repeated {
        report.error("outra espécie já usa este nome");
    }

    let mut document: Map<String, Value> = fields
        .iter()
        .filter(|(_, value)| !value.is_null())
        .map(|(key, value)| (key.clone(), with_integral_numbers(value)))
        .collect();
    document.insert("name".to_string(), json!(names.canonical(species.name())));
    prepare_target(names, species, report, &mut document);
    prepare_biomes(names, species, report, &mut document);
    prepare_soil(names, species, report, &mut document);
    for key in [AVOID_FIELD, NEAR_FIELD] {
        prepare_relations(names, species, key, report, &mut document);
    }
    check_limits(species, report);
    Some(document)
}

fn prepare_target(
    names: &mut ProjectNames<'_>,
    species: &VegetationAsset,
    report: &mut SpeciesReport,
    document: &mut Map<String, Value>,
) {
    let has_both = document.contains_key("block") && document.contains_key("structure");
    let Some((kind, target)) = species.target().filter(|_| !has_both) else {
        report.error("escolha um bloco ou uma estrutura para plantar, um dos dois");
        return;
    };
    let canonical = names.canonical(target);
    names.register_external(kind, &canonical);
    let (known, label) = match kind {
        VegetationTargetKind::Block => (&names.blocks[1..], "o bloco"),
        VegetationTargetKind::Structure => (&names.structures[..], "a estrutura"),
    };
    if target.trim().is_empty() {
        report.error(format!("escolha {label} que a espécie planta"));
    } else if !known.contains(&canonical) {
        report.error(format!("{label} '{target}' não existe neste mod"));
    } else if kind == VegetationTargetKind::Structure {
        check_structure(names, target, &canonical, report);
    }
    document.insert(kind.key().to_string(), json!(canonical));
}

fn check_structure(
    names: &ProjectNames<'_>,
    target: &str,
    canonical: &str,
    report: &mut SpeciesReport,
) {
    let project = names.project;
    if project
        .wfc_structures
        .iter()
        .any(|area| names.canonical(&area.name) == canonical)
    {
        report.error(format!(
            "'{target}' é uma área modular; use uma estrutura estática ou procedural"
        ));
    }
    let is_too_wide = project.procedural_structures.iter().any(|structure| {
        names.canonical(&structure.name) == canonical
            && (structure.max_extents[0] > MAX_STRUCTURE_EXTENT_XZ
                || structure.max_extents[2] > MAX_STRUCTURE_EXTENT_XZ)
    });
    if is_too_wide {
        report.error(format!(
            "a estrutura '{target}' passa de {MAX_STRUCTURE_EXTENT_XZ} blocos de largura"
        ));
    }
}

fn prepare_biomes(
    names: &ProjectNames<'_>,
    species: &VegetationAsset,
    report: &mut SpeciesReport,
    document: &mut Map<String, Value>,
) {
    if !document.get("biomes").is_some_and(Value::is_array) {
        return;
    }
    let mut biome_indices = BTreeSet::new();
    for biome in species.texts("biomes") {
        let canonical = names.canonical(biome);
        match names.biomes.iter().position(|name| *name == canonical) {
            Some(index) => {
                biome_indices.insert(index);
            }
            None => report.error(format!("o bioma '{biome}' não existe neste mod")),
        }
    }
    document.insert("biomes".to_string(), json!(biome_indices));
}

fn prepare_soil(
    names: &mut ProjectNames<'_>,
    species: &VegetationAsset,
    report: &mut SpeciesReport,
    document: &mut Map<String, Value>,
) {
    if !document.get("soil").is_some_and(Value::is_array) {
        return;
    }
    let mut accepted = Vec::new();
    for soil in species.texts("soil") {
        if let Some(tag) = soil.strip_prefix('#') {
            if names.block_tags.iter().any(|entry| entry.tag_name == tag) {
                accepted.push(soil.to_string());
            } else {
                report.warning(format!(
                    "nenhum bloco deste mod tem a tag '{tag}'; o solo '{soil}' só vale se outro mod carregado tiver"
                ));
            }
            continue;
        }
        let canonical = names.canonical(soil);
        names.register_external(VegetationTargetKind::Block, &canonical);
        if names.blocks[1..].contains(&canonical) {
            accepted.push(canonical);
        } else {
            report.error(format!("o bloco de solo '{soil}' não existe neste mod"));
        }
    }
    document.insert("soil".to_string(), json!(accepted));
}

fn prepare_relations(
    names: &ProjectNames<'_>,
    species: &VegetationAsset,
    key: &str,
    report: &mut SpeciesReport,
    document: &mut Map<String, Value>,
) {
    if !document.get(key).is_some_and(Value::is_array) {
        return;
    }
    let mut accepted = Vec::new();
    for relation in species.relations(key) {
        if !(1..=MAX_VEGETATION_RADIUS).contains(&relation.radius) {
            report.error(format!(
                "o raio de {} deve ficar entre 1 e {MAX_VEGETATION_RADIUS}",
                relation_label(&relation)
            ));
            continue;
        }
        let targets = relation_targets(names, &relation);
        if targets.is_empty() {
            report_missing_target(names, &relation, report);
            continue;
        }
        if key == NEAR_FIELD {
            let priority = species.priority();
            let is_stronger = |&target: &usize| {
                names.project.vegetation[target].priority() > priority
            };
            if !targets.iter().any(is_stronger) {
                report.error(format!(
                    "para nascer perto de {}, a prioridade dela precisa ser maior que {priority}",
                    relation_label(&relation)
                ));
                continue;
            }
        }
        accepted.push(match &relation.target {
            VegetationRelationTarget::Species(name) => {
                json!({"species": names.canonical(name), "radius": relation.radius})
            }
            VegetationRelationTarget::Tag(name) => {
                json!({"tag": name, "radius": relation.radius})
            }
        });
    }
    let malformed = document[key]
        .as_array()
        .is_some_and(|items| items.len() != species.relations(key).len());
    if malformed {
        report.error(format!("cada item de '{key}' precisa de 'species' ou 'tag'"));
    }
    document.insert(key.to_string(), Value::Array(accepted));
}

fn relation_targets(names: &ProjectNames<'_>, relation: &VegetationRelation) -> Vec<usize> {
    match &relation.target {
        VegetationRelationTarget::Species(name) => {
            names.species_index(&names.canonical(name)).into_iter().collect()
        }
        VegetationRelationTarget::Tag(tag) => names
            .project
            .vegetation
            .iter()
            .enumerate()
            .filter(|(_, species)| species.texts("tags").contains(&tag.as_str()))
            .map(|(index, _)| index)
            .collect(),
    }
}

fn report_missing_target(
    names: &ProjectNames<'_>,
    relation: &VegetationRelation,
    report: &mut SpeciesReport,
) {
    match &relation.target {
        VegetationRelationTarget::Species(name) if !names.is_external(&names.canonical(name)) => {
            report.error(format!("a espécie '{name}' não existe neste mod"));
        }
        VegetationRelationTarget::Species(_) => {}
        VegetationRelationTarget::Tag(tag) => report.warning(format!(
            "nenhuma espécie deste mod tem a tag '{tag}'; a regra só vale se outro mod carregado tiver"
        )),
    }
}

fn relation_label(relation: &VegetationRelation) -> String {
    match &relation.target {
        VegetationRelationTarget::Species(name) => format!("'{name}'"),
        VegetationRelationTarget::Tag(name) => format!("'#{name}'"),
    }
}

fn check_limits(species: &VegetationAsset, report: &mut SpeciesReport) {
    let is_outside = |number: Option<f64>, minimum: f64, maximum: f64| {
        number.is_some_and(|number| !(minimum..=maximum).contains(&number))
    };
    if is_outside(species.number("density"), 0.0, 1.0) {
        report.error("a densidade deve ficar entre 0 e 1");
    }
    if is_outside(species.number("spacing"), 1.0, f64::from(MAX_VEGETATION_RADIUS)) {
        report.error(format!(
            "a distância entre plantas deve ficar entre 1 e {MAX_VEGETATION_RADIUS}"
        ));
    }
    for field in VEGETATION_RANGE_FIELDS {
        let limits = species.range(field.key);
        let [lowest, highest] = [
            field.allowed[0].unwrap_or(f64::NEG_INFINITY),
            field.allowed[1].unwrap_or(f64::INFINITY),
        ];
        if limits.iter().any(|&limit| is_outside(limit, lowest, highest)) {
            report.error(match field.allowed {
                [Some(lowest), Some(highest)] => {
                    format!("{}: use valores entre {lowest} e {highest}", field.label)
                }
                [Some(lowest), None] => {
                    format!("{}: use valores a partir de {lowest}", field.label)
                }
                _ => format!("{}: valor fora do limite", field.label),
            });
        } else if let [Some(minimum), Some(maximum)] = limits
            && minimum > maximum
        {
            report.error(format!("{}: o mínimo é maior que o máximo", field.label));
        }
    }
    if let Some(group) = species.group() {
        if group.radius == 0
            || group.radius > group.distance
            || group.distance > MAX_VEGETATION_GROUP_DISTANCE
        {
            report.error(format!(
                "grupos: o tamanho deve ficar entre 1 e a distância entre grupos, que vai até {MAX_VEGETATION_GROUP_DISTANCE}"
            ));
        }
        if is_outside(Some(group.outside), 0.0, 1.0) {
            report.error("grupos: a densidade fora deles deve ficar entre 0 e 1");
        }
    }
}

fn check_species_per_biome(
    names: &ProjectNames<'_>,
    prepared: &mut Vec<PreparedSpecies>,
    problems: &mut Vec<VegetationProblem>,
) {
    let mut members: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (position, species) in prepared.iter().enumerate() {
        let biomes: Vec<usize> = species
            .document
            .get("biomes")
            .and_then(Value::as_array)
            .map(|biomes| biomes.iter().filter_map(Value::as_u64).map(|index| index as usize).collect())
            .unwrap_or_default();
        let accepted = if biomes.is_empty() {
            (0..names.biomes.len()).collect()
        } else {
            biomes
        };
        for biome in accepted {
            members.entry(biome).or_default().push(position);
        }
    }
    let mut excess = BTreeSet::new();
    for (biome, positions) in members {
        if positions.len() > MAX_VEGETATION_SPECIES_PER_BIOME {
            problems.push(VegetationProblem {
                asset_index: None,
                severity: ValidationSeverity::Error,
                message: format!(
                    "o bioma '{}' tem {} espécies; o máximo é {MAX_VEGETATION_SPECIES_PER_BIOME}",
                    names.biomes[biome],
                    positions.len()
                ),
            });
            excess.extend(positions.into_iter().skip(MAX_VEGETATION_SPECIES_PER_BIOME));
        }
    }
    let mut position = 0;
    prepared.retain(|_| {
        position += 1;
        !excess.contains(&(position - 1))
    });
}

fn compile_valid_species(
    names: &ProjectNames<'_>,
    prepared: &mut Vec<PreparedSpecies>,
    problems: &mut Vec<VegetationProblem>,
) -> VegetationRules {
    let catalog = VegetationCatalog {
        block_names: &names.blocks,
        block_tags: &names.block_tags,
        structure_names: &names.structures,
        biome_count: names.biomes.len(),
    };
    loop {
        drop_unresolved_relations(prepared);
        let sources: Vec<VpackVegetationRule> = prepared
            .iter()
            .map(|species| VpackVegetationRule {
                species_name: species.canonical_name.clone(),
                json_source: Value::Object(species.document.clone()).to_string(),
            })
            .collect();
        let error = match VegetationRules::compile(&sources, &catalog) {
            Ok(rules) => return rules,
            Err(error) => error,
        };
        let (failed, message) = match &error {
            VegetationRulesError::InvalidJson { species, message }
            | VegetationRulesError::InvalidField { species, message } => (
                prepared.iter().position(|entry| entry.canonical_name == *species),
                format!("o jogo recusaria esta espécie: {message}"),
            ),
            VegetationRulesError::TooManySpecies { .. } => (None, error.to_string()),
        };
        problems.push(VegetationProblem {
            asset_index: failed.map(|position| prepared[position].asset_index),
            severity: ValidationSeverity::Error,
            message,
        });
        match failed {
            Some(position) => {
                prepared.remove(position);
            }
            None => prepared.clear(),
        }
    }
}

fn drop_unresolved_relations(prepared: &mut [PreparedSpecies]) {
    let present: Vec<(String, Vec<Value>, i64)> = prepared
        .iter()
        .map(|species| {
            let tags = species.document.get("tags").and_then(Value::as_array);
            (
                species.canonical_name.clone(),
                tags.cloned().unwrap_or_default(),
                document_priority(&species.document),
            )
        })
        .collect();
    for species in prepared {
        let own_priority = document_priority(&species.document);
        for key in [AVOID_FIELD, NEAR_FIELD] {
            let Some(Value::Array(relations)) = species.document.get_mut(key) else {
                continue;
            };
            relations.retain(|relation| match (relation.get("species"), relation.get("tag")) {
                (Some(target), _) => present.iter().any(|(name, _, _)| target == name.as_str()),
                (None, Some(tag)) if key == NEAR_FIELD => present
                    .iter()
                    .any(|(_, tags, priority)| tags.contains(tag) && *priority > own_priority),
                _ => true,
            });
        }
    }
}

fn document_priority(document: &Map<String, Value>) -> i64 {
    document
        .get("priority")
        .and_then(Value::as_i64)
        .unwrap_or(if document.contains_key(VegetationTargetKind::Structure.key()) {
            DEFAULT_STRUCTURE_PRIORITY
        } else {
            DEFAULT_BLOCK_PRIORITY
        })
}

fn with_integral_numbers(value: &Value) -> Value {
    match value {
        Value::Number(number) => match number.as_f64() {
            Some(float) if number.is_f64() && float.fract() == 0.0 && float.abs() < 1e15 => {
                json!(float as i64)
            }
            _ => value.clone(),
        },
        Value::Array(items) => Value::Array(items.iter().map(with_integral_numbers).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), with_integral_numbers(value)))
                .collect(),
        ),
        _ => value.clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn species(fields: Value) -> VegetationAsset {
        let name = fields["name"].as_str().unwrap().to_string();
        VegetationAsset::from_fields(&name, fields.as_object().unwrap().clone())
    }

    fn messages(project: &ModProject) -> Vec<(ValidationSeverity, String)> {
        validate_vegetation(project)
            .into_iter()
            .map(|issue| (issue.severity, issue.message))
            .collect()
    }

    #[test]
    fn core_species_compile_without_problems() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
        let project = crate::io::load_mod_directory(&root).expect("abrir mods/core");
        assert!(project.vegetation.len() >= 29);
        let compiled = compile_project_vegetation(&project);
        assert_eq!(compiled.problems, []);
        assert_eq!(compiled.rules.species.len(), project.vegetation.len());
        for (species_index, compiled_species) in compiled.rules.species.iter().enumerate() {
            let asset = &project.vegetation[compiled.asset_of_species[species_index]];
            assert_eq!(compiled_species.name, format!("core:{}", asset.name()));
        }
    }

    #[test]
    fn one_invalid_species_does_not_hide_the_others() {
        let mut project = ModProject::new_starter();
        project.vegetation = vec![
            species(json!({"name": "a", "block": "grama", "priority": 5, "tags": ["rasteira"]})),
            species(json!({"name": "b", "block": "nada"})),
            species(json!({"name": "c", "block": "terra", "near": [{"species": "b", "radius": 2}], "priority": -1})),
            species(json!({"name": "d", "block": "terra", "campo_futuro": 1})),
        ];
        let compiled = compile_project_vegetation(&project);
        assert_eq!(compiled.asset_of_species, [0, 2]);
        let failed: Vec<_> = compiled.problems.iter().map(|problem| problem.asset_index).collect();
        assert_eq!(failed, [Some(1), Some(3)]);
        assert!(compiled.problems[1].message.contains("campo_futuro"));
    }

    #[test]
    fn references_to_other_mods_are_accepted() {
        let mut project = ModProject::new_starter();
        project.vegetation = vec![species(json!({
            "name": "a", "block": "outro:flor", "biomes": ["outro:mata", "planicies"],
            "soil": ["outro:chao", "#fofo"],
            "avoid": [{"species": "outro:arvore", "radius": 3}, {"tag": "arvore", "radius": 3}]
        }))];
        let compiled = compile_project_vegetation(&project);
        assert_eq!(compiled.rules.species.len(), 1);
        assert_eq!(compiled.biome_names.last().map(String::as_str), Some("outro:mata"));
        assert!(
            compiled.problems.iter().all(|problem| problem.severity == ValidationSeverity::Warning)
        );
        assert_eq!(compiled.problems.len(), 2);
    }

    #[test]
    fn each_mistake_says_what_to_fix() {
        for (fields, expected) in [
            (json!({"name": "a"}), "escolha um bloco ou uma estrutura"),
            (json!({"name": "a", "block": "grama", "structure": "pilar_pedra"}), "um dos dois"),
            (json!({"name": "a", "structure": "nada"}), "a estrutura 'nada'"),
            (json!({"name": "a", "block": "grama", "biomes": ["nada"]}), "o bioma 'nada'"),
            (json!({"name": "a", "block": "grama", "soil": ["nada"]}), "solo 'nada'"),
            (json!({"name": "a", "block": "grama", "density": 2}), "densidade"),
            (json!({"name": "a", "block": "grama", "spacing": 40}), "distância entre plantas"),
            (json!({"name": "a", "block": "grama", "water_distance": {"max": 40}}), "entre 0 e 32"),
            (json!({"name": "a", "block": "grama", "water_depth": {"min": -1}}), "a partir de 0"),
            (json!({"name": "a", "block": "grama", "altitude": {"min": 9, "max": 3}}), "o mínimo é maior"),
            (json!({"name": "a", "block": "grama", "group": {"radius": 9, "distance": 3}}), "grupos"),
            (json!({"name": "a", "block": "grama", "avoid": [{"species": "nada", "radius": 3}]}), "'nada'"),
            (json!({"name": "a", "block": "grama", "avoid": [{"radius": 3}]}), "precisa de 'species'"),
            (json!({"name": "a", "block": "grama", "near": [{"species": "a", "radius": 3}]}), "prioridade"),
        ] {
            let mut project = ModProject::new_starter();
            project.vegetation = vec![species(fields.clone())];
            let messages = messages(&project);
            assert_eq!(messages.len(), 1, "{fields}: {messages:?}");
            assert_eq!(messages[0].0, ValidationSeverity::Error);
            assert!(messages[0].1.contains(expected), "{fields}: {messages:?}");
        }
    }
}
