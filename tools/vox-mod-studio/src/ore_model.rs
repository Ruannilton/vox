use serde_json::{Map, Value, json};

use crate::item_folders::FolderCollection;
use crate::model::{ModProject, ValidationIssue, ValidationSeverity, strip_mod_prefix};

pub(crate) const ORE_DIRECTORY: &str = "ores";
pub(crate) const ORE_VEIN_SHAPES: [&str; 4] = ["cluster", "ellipsoid", "sheet", "scattered"];
pub(crate) const ORE_AIR_MODES: [&str; 3] = ["any", "avoid", "require"];
pub(crate) const ORE_DISTRIBUTIONS: [&str; 2] = ["uniform", "triangular"];

const MAX_VEINS_PER_CHUNK: f64 = 64.0;
const MAX_VEIN_SIZE: f64 = 64.0;
const MAX_PROXIMITY_RADIUS: u32 = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OreReplacePair {
    pub(crate) host: String,
    pub(crate) block: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OreBiomeChance {
    pub(crate) biome: String,
    pub(crate) chance: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OreProximityRule {
    pub(crate) is_tag: bool,
    pub(crate) target: String,
    pub(crate) radius: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OreAsset {
    relative_path: String,
    content: String,
    fields: Result<Map<String, Value>, String>,
    name: String,
}

impl OreAsset {
    pub(crate) fn parse(relative_path: String, content: String) -> Self {
        let fields = serde_json::from_str::<Map<String, Value>>(&content)
            .map_err(|error| format!("o arquivo não é um objeto JSON válido ({error})"));
        let name = fields
            .as_ref()
            .ok()
            .and_then(|map| map.get("name"))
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
        Self::parse(ore_path(name), content)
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

    pub(crate) fn text(&self, key: &str) -> Option<&str> {
        self.value(key).and_then(Value::as_str)
    }

    pub(crate) fn set_text(&mut self, key: &str, text: Option<&str>) {
        self.edit(|fields| {
            set_or_remove(fields, key, text.filter(|value| !value.is_empty()).map(|value| json!(value)));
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

    pub(crate) fn set_number(&mut self, key: &str, value: f64, is_integer: bool) {
        self.edit(|fields| {
            fields.insert(
                key.to_string(),
                if is_integer {
                    json!(value.round() as i64)
                } else {
                    json!((value * 10000.0).round() / 10000.0)
                },
            );
        });
    }

    pub(crate) fn range(&self, key: &str) -> [Option<f64>; 2] {
        ["min", "max"].map(|side| self.value(key)?.get(side)?.as_f64())
    }

    pub(crate) fn set_range_side(&mut self, key: &str, side: usize, limit: Option<f64>, is_integer: bool) {
        let side_name = ["min", "max"][side.min(1)];
        self.edit(|fields| {
            let mut object = fields
                .get(key)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(value) = limit {
                object.insert(
                    side_name.to_string(),
                    if is_integer {
                        json!(value.round() as i64)
                    } else {
                        json!((value * 10000.0).round() / 10000.0)
                    },
                );
            } else {
                object.shift_remove(side_name);
            }
            if object.is_empty() {
                fields.shift_remove(key);
            } else {
                fields.insert(key.to_string(), Value::Object(object));
            }
        });
    }

    pub(crate) fn priority(&self) -> i32 {
        self.number("priority").unwrap_or(0.0).round() as i32
    }

    pub(crate) fn distribution_kind(&self) -> &str {
        self.value("distribution")
            .and_then(|value| value.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("uniform")
    }

    pub(crate) fn distribution_peak(&self) -> Option<i32> {
        self.value("distribution")
            .and_then(|value| value.get("peak"))
            .and_then(Value::as_i64)
            .map(|value| value as i32)
    }

    pub(crate) fn set_distribution(&mut self, kind: &str, peak: Option<i32>) {
        self.edit(|fields| {
            let mut object = Map::new();
            object.insert("kind".to_string(), json!(kind));
            if kind == "triangular"
                && let Some(peak_value) = peak
            {
                object.insert("peak".to_string(), json!(peak_value));
            }
            fields.insert("distribution".to_string(), Value::Object(object));
        });
    }

    pub(crate) fn vein_shape(&self) -> &str {
        self.text("vein_shape").unwrap_or("cluster")
    }

    pub(crate) fn air_exposure(&self) -> &str {
        self.text("air_exposure").unwrap_or("any")
    }

    pub(crate) fn replace_map(&self) -> Vec<OreReplacePair> {
        self.value("replace_map")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let object = item.as_object()?;
                        Some(OreReplacePair {
                            host: object.get("host")?.as_str()?.to_string(),
                            block: object.get("block")?.as_str()?.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn biome_chances(&self) -> Vec<OreBiomeChance> {
        self.value("biome_chances")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let object = item.as_object()?;
                        Some(OreBiomeChance {
                            biome: object.get("biome")?.as_str()?.to_string(),
                            chance: object.get("chance")?.as_f64()?,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn proximity_rules(&self, key: &str) -> Vec<OreProximityRule> {
        self.value(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let object = item.as_object()?;
                        let radius = object.get("radius").and_then(Value::as_u64).unwrap_or(2) as u32;
                        if let Some(block) = object.get("block").and_then(Value::as_str) {
                            Some(OreProximityRule {
                                is_tag: false,
                                target: block.to_string(),
                                radius,
                            })
                        } else {
                            let tag = object.get("tag").and_then(Value::as_str)?;
                            Some(OreProximityRule {
                                is_tag: true,
                                target: tag.to_string(),
                                radius,
                            })
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn rename(&mut self, new_name: &str) {
        let folder = self
            .relative_path
            .rsplit_once('/')
            .map(|(dir, _)| dir.to_string())
            .unwrap_or_else(|| ORE_DIRECTORY.to_string());
        self.name = new_name.to_string();
        self.relative_path = format!("{folder}/{new_name}.json");
        self.edit(|fields| {
            fields.insert("name".to_string(), json!(new_name));
        });
    }

    fn value(&self, key: &str) -> Option<&Value> {
        self.fields.as_ref().ok()?.get(key)
    }

    fn edit(&mut self, update: impl FnOnce(&mut Map<String, Value>)) {
        if let Ok(fields) = &mut self.fields {
            update(fields);
            self.content = serialize_fields(fields);
        }
    }
}

pub(crate) fn ore_path(name: &str) -> String {
    format!("{ORE_DIRECTORY}/{name}.json")
}

pub(crate) fn rename_ore(
    project: &mut ModProject,
    index: usize,
    raw_name: &str,
) -> Result<String, String> {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() {
        return Err("Digite um nome para o minério".to_string());
    }
    if trimmed.contains(':') || trimmed.contains('/') || trimmed.contains('\\') {
        return Err("O nome do minério não pode conter ':', '/' ou '\\'".to_string());
    }
    let duplicate = project
        .ores
        .iter()
        .enumerate()
        .any(|(other_index, ore)| other_index != index && ore.name() == trimmed);
    if duplicate {
        return Err(format!("Já existe um minério chamado '{trimmed}'"));
    }
    let old_name = project.ores[index].name().to_string();
    let folder = project
        .folders
        .collection(FolderCollection::Ores)
        .folder_of(&old_name)
        .map(str::to_string);
    project.ores[index].rename(trimmed);
    if let Some(folder_name) = folder {
        project
            .folders
            .collection_mut(FolderCollection::Ores)
            .assign(trimmed, Some(&folder_name));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn duplicate_ore(project: &mut ModProject, index: usize) -> Option<usize> {
    let source = project.ores.get(index)?;
    let mut fields = source.fields().ok()?.clone();
    let base_name = format!("{}_copia", source.name());
    let unique_name = std::iter::once(base_name.clone())
        .chain((2..).map(|number| format!("{base_name}_{number}")))
        .find(|candidate| !project.ores.iter().any(|ore| ore.name() == candidate))?;
    fields.insert("name".to_string(), json!(unique_name));
    let copy = OreAsset::from_fields(&unique_name, fields);
    let insert_at = project.ores.len();
    project.ores.push(copy);
    Some(insert_at)
}

pub(crate) fn validate_ores(project: &ModProject) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    let mod_id = &project.manifest.id;
    let is_external =
        |reference: &str| reference.split_once(':').is_some_and(|(ns, _)| ns != mod_id);
    let block_exists = |reference: &str| {
        if matches!(reference, "air" | "core:air" | "water" | "core:water") {
            return true;
        }
        let short = strip_mod_prefix(reference, mod_id);
        project.blocks.iter().any(|block| block.name == short) || is_external(reference)
    };
    let biome_exists = |reference: &str| {
        let short = strip_mod_prefix(reference, mod_id);
        project.biomes.iter().any(|biome| biome.name == short) || is_external(reference)
    };

    for ore in &project.ores {
        let scope = format!("Minério '{}'", ore.name());
        if let Err(error) = ore.fields() {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope,
                message: format!("Erro: {error}"),
            });
            continue;
        }
        let Some(block_name) = ore.text("block") else {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope,
                message: "Erro: campo 'block' obrigatório".to_string(),
            });
            continue;
        };
        if !block_exists(block_name) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: scope.clone(),
                message: format!("Erro: bloco '{block_name}' não encontrado"),
            });
        }
        for host in ore.texts("host_blocks") {
            if !host.starts_with('#') && !block_exists(host) {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: scope.clone(),
                    message: format!("Erro: bloco hospedeiro '{host}' não encontrado"),
                });
            }
        }
        for pair in ore.replace_map() {
            if !block_exists(&pair.host) {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: scope.clone(),
                    message: format!("Erro: replace_map.host '{}' não encontrado", pair.host),
                });
            }
            if !block_exists(&pair.block) {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: scope.clone(),
                    message: format!("Erro: replace_map.block '{}' não encontrado", pair.block),
                });
            }
        }
        for biome in ore.texts("biomes") {
            if !biome_exists(biome) {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: scope.clone(),
                    message: format!("Erro: bioma '{biome}' não encontrado"),
                });
            }
        }
        for entry in ore.biome_chances() {
            if !biome_exists(&entry.biome) {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: scope.clone(),
                    message: format!("Erro: bioma '{}' em biome_chances não encontrado", entry.biome),
                });
            }
            if entry.chance < 0.0 {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: scope.clone(),
                    message: format!("Erro: chance para '{}' deve ser >= 0", entry.biome),
                });
            }
        }
        let veins = ore.number("veins_per_chunk").unwrap_or(8.0);
        if !(0.0..=MAX_VEINS_PER_CHUNK).contains(&veins) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: scope.clone(),
                message: format!("Erro: veins_per_chunk deve ficar entre 0 e {MAX_VEINS_PER_CHUNK}"),
            });
        }
        let chance = ore.number("chance").unwrap_or(1.0);
        if !(0.0..=1.0).contains(&chance) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: scope.clone(),
                message: "Erro: chance deve ficar entre 0 e 1".to_string(),
            });
        }
        let discard = ore.number("air_exposure_discard_chance").unwrap_or(0.0);
        if !(0.0..=1.0).contains(&discard) {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: scope.clone(),
                message: "Erro: air_exposure_discard_chance deve ficar entre 0 e 1".to_string(),
            });
        }
        let vein_size = ore.range("vein_size");
        if let (Some(min_size), Some(max_size)) = (vein_size[0], vein_size[1])
            && (min_size < 1.0 || max_size > MAX_VEIN_SIZE || min_size > max_size)
        {
            issues.push(ValidationIssue {
                severity: ValidationSeverity::Error,
                scope: scope.clone(),
                message: format!("Erro: vein_size deve ficar entre 1 e {MAX_VEIN_SIZE} com min <= max"),
            });
        }
        for key in ["altitude", "depth"] {
            let range = ore.range(key);
            if let (Some(min_val), Some(max_val)) = (range[0], range[1])
                && min_val > max_val
            {
                issues.push(ValidationIssue {
                    severity: ValidationSeverity::Error,
                    scope: scope.clone(),
                    message: format!("Erro: '{key}.min' deve ser <= '{key}.max'"),
                });
            }
        }
        for key in ["avoid_blocks", "near_blocks"] {
            for rule in ore.proximity_rules(key) {
                if rule.radius < 1 || rule.radius > MAX_PROXIMITY_RADIUS {
                    issues.push(ValidationIssue {
                        severity: ValidationSeverity::Error,
                        scope: scope.clone(),
                        message: format!(
                            "Erro: raio em '{key}' deve ficar entre 1 e {MAX_PROXIMITY_RADIUS}"
                        ),
                    });
                }
                if !rule.is_tag && !block_exists(&rule.target) {
                    issues.push(ValidationIssue {
                        severity: ValidationSeverity::Error,
                        scope: scope.clone(),
                        message: format!("Erro: bloco '{}' em '{key}' não encontrado", rule.target),
                    });
                }
            }
        }
    }
    issues
}

fn file_stem(relative_path: &str) -> &str {
    relative_path
        .rsplit('/')
        .next()
        .unwrap_or(relative_path)
        .trim_end_matches(".json")
}

fn set_or_remove(fields: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        fields.insert(key.to_string(), value);
    } else {
        fields.shift_remove(key);
    }
}

fn serialize_fields(fields: &Map<String, Value>) -> String {
    let mut text = serde_json::to_string_pretty(&Value::Object(fields.clone()))
        .unwrap_or_else(|_| "{}".to_string());
    text.push('\n');
    text
}
