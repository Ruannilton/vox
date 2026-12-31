use serde_json::{Map, Value};
use vox_vpack::audio::{
    AudioCatalog, AudioEventKind, AudioNames, AudioSources, VpackAudio, audio_entry_name,
};
use vox_vpack::vmod::{VmodEntry, VmodEntryKind};
use vox_vpack::{VpackBlockTag, VpackStructureProperties};

use crate::resolver::{ResolvedPack, canonicalize_resource_id};

pub(crate) struct AudioResourceNames<'a> {
    pub(crate) blocks: &'a [String],
    pub(crate) block_tags: &'a [VpackBlockTag],
    pub(crate) fluids: &'a [String],
    pub(crate) biomes: &'a [String],
    pub(crate) structures: &'a [String],
}

pub(crate) fn register_audio(
    audio: &mut VpackAudio,
    mod_id: &str,
    entry: &VmodEntry,
) -> Result<(), String> {
    let name = canonicalize_resource_id(mod_id, audio_entry_name(entry.kind, &entry.path));
    if entry.kind == VmodEntryKind::SoundAssetOgg {
        upsert(&mut audio.assets, name, entry.data.clone());
        return Ok(());
    }
    let mut document: Value = serde_json::from_slice(&entry.data)
        .map_err(|error| format!("{mod_id}:{}: JSON inválido ({error})", entry.path))?;
    if let Some(fields) = document.as_object_mut() {
        qualify_audio_fields(mod_id, fields);
    }
    let list = match entry.kind {
        VmodEntryKind::SoundJson => &mut audio.events,
        VmodEntryKind::AcousticMaterialJson => &mut audio.materials,
        VmodEntryKind::SoundPatchJson => &mut audio.patches,
        VmodEntryKind::AudioZoneJson => &mut audio.zones,
        _ => return Ok(()),
    };
    upsert(list, name, document.to_string());
    Ok(())
}

pub(crate) fn qualify_trigger_boxes(mod_id: &str, trigger_boxes: &Value) -> Value {
    let mut qualified = trigger_boxes.clone();
    if let Some(entries) = qualified.as_array_mut() {
        for entry in entries.iter_mut().filter_map(Value::as_object_mut) {
            for key in ["zone", "on_enter", "on_exit"] {
                qualify_name(mod_id, entry, key);
            }
        }
    }
    qualified
}

pub(crate) fn build_audio(
    resolved: &ResolvedPack,
    names: &AudioResourceNames<'_>,
    structure_properties: &[VpackStructureProperties],
) -> Result<VpackAudio, String> {
    let audio = resolved.audio.clone();
    let asset_names: Vec<String> = audio.assets.iter().map(|(name, _)| name.clone()).collect();
    let mob_names: Vec<String> = resolved
        .mob_species
        .iter()
        .map(|pair| pair.key.clone())
        .collect();
    let properties: Vec<(String, String)> = structure_properties
        .iter()
        .map(|entry| (entry.name.clone(), entry.json_source.clone()))
        .collect();
    AudioCatalog::compile(
        &AudioSources {
            events: &audio.events,
            materials: &audio.materials,
            patches: &audio.patches,
            zones: &audio.zones,
            asset_names: &asset_names,
            structure_properties: &properties,
        },
        &AudioNames {
            blocks: names.blocks,
            block_tags: names.block_tags,
            mobs: &mob_names,
            fluids: names.fluids,
            biomes: names.biomes,
            structures: names.structures,
        },
    )
    .map_err(|error| error.to_string())?;
    Ok(audio)
}

fn qualify_audio_fields(mod_id: &str, fields: &mut Map<String, Value>) {
    if let Some(event) = fields.get("event").and_then(Value::as_str)
        && AudioEventKind::from_name(event).is_none()
    {
        qualify_name(mod_id, fields, "event");
    }
    for key in ["on_enter", "on_exit"] {
        qualify_name(mod_id, fields, key);
    }
    for key in ["targets", "blocks"] {
        qualify_list(mod_id, fields, key);
    }
    if let Some(condition) = fields.get_mut("match").and_then(Value::as_object_mut) {
        for key in ["biomes", "structures"] {
            qualify_list(mod_id, condition, key);
        }
    }
    if let Some(layers) = fields.get_mut("layers").and_then(Value::as_array_mut) {
        for layer in layers.iter_mut().filter_map(Value::as_object_mut) {
            for key in ["asset", "patch"] {
                qualify_name(mod_id, layer, key);
            }
        }
    }
}

fn qualify_name(mod_id: &str, fields: &mut Map<String, Value>, key: &str) {
    if let Some(value) = fields.get_mut(key)
        && let Some(name) = value.as_str()
    {
        *value = Value::String(canonicalize_resource_id(mod_id, name));
    }
}

fn qualify_list(mod_id: &str, fields: &mut Map<String, Value>, key: &str) {
    let Some(values) = fields.get_mut(key).and_then(Value::as_array_mut) else {
        return;
    };
    for value in values {
        if let Some(name) = value.as_str()
            && !name.starts_with('#')
        {
            *value = Value::String(canonicalize_resource_id(mod_id, name));
        }
    }
}

fn upsert<Content>(list: &mut Vec<(String, Content)>, name: String, content: Content) {
    match list.iter_mut().find(|(existing, _)| *existing == name) {
        Some(entry) => entry.1 = content,
        None => list.push((name, content)),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn sounds_format_qualifies_names_but_keeps_tags_and_builtin_events() {
        let mut document = json!({
            "event": "block.break",
            "targets": ["#leaves", "stone", "core:glass"],
            "layers": [{"asset": "passo"}, {"patch": "core:toc"}]
        });
        qualify_audio_fields("mod", document.as_object_mut().expect("objeto"));
        assert_eq!(
            document,
            json!({
                "event": "block.break",
                "targets": ["#leaves", "mod:stone", "core:glass"],
                "layers": [{"asset": "mod:passo"}, {"patch": "core:toc"}]
            })
        );
        let mut custom = json!({"event": "sino", "layers": []});
        qualify_audio_fields("mod", custom.as_object_mut().expect("objeto"));
        assert_eq!(custom["event"], "mod:sino");
        let boxes = qualify_trigger_boxes("mod", &json!([{"zone": "cripta", "min": [0, 0, 0]}]));
        assert_eq!(boxes[0]["zone"], "mod:cripta");
    }
}
