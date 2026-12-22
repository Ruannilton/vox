use serde_json::Value;

use crate::vmesh::PreviewVertex;

pub const BLOCKBENCH_PIXELS_PER_VOXEL: f32 = 16.0;
pub const MAX_RIG_BONES: usize = 255;
pub const MAX_STOPMOTION_SLOTS: usize = 8;

#[derive(Clone, Debug)]
pub struct ParsedBone {
    pub name: String,
    pub parent_index: i32,
    pub rest_translation: [f32; 3],
    pub rest_rotation_quat: [f32; 4],
    pub pivot: [f32; 3],
}

#[derive(Clone, Debug)]
pub struct ParsedCuboid {
    pub bone_index: usize,
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub color_rgba: u32,
}

#[derive(Clone, Debug)]
pub struct ParsedVmeshPart {
    pub bone_index: usize,
    pub mesh_name: String,
}

#[derive(Clone, Debug)]
pub struct ParsedStopMotionFrame {
    pub cuboids: Vec<ParsedCuboid>,
}

#[derive(Clone, Debug)]
pub struct ParsedStopMotionSlot {
    pub name: String,
    pub bone_index: usize,
    pub frames: Vec<ParsedStopMotionFrame>,
}

#[derive(Clone, Debug)]
pub struct ParsedBbTextureMeta {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub has_embedded_data: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ParsedRigDocument {
    pub name: String,
    pub bones: Vec<ParsedBone>,
    pub cuboids: Vec<ParsedCuboid>,
    pub vmesh_parts: Vec<ParsedVmeshPart>,
    pub stop_motion_slots: Vec<ParsedStopMotionSlot>,
    pub textures: Vec<ParsedBbTextureMeta>,
    pub animation_count: usize,
    pub source_format: String,
}

pub fn parse_bbmodel_json(json_str: &str) -> Result<ParsedRigDocument, String> {
    let root: Value = serde_json::from_str(json_str).map_err(|err| err.to_string())?;
    let name = root
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("unnamed_bbmodel")
        .to_owned();
    let animation_count = root
        .get("animations")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);

    let mut textures = Vec::new();
    if let Some(tex_arr) = root.get("textures").and_then(Value::as_array) {
        for tex in tex_arr {
            let tex_name = tex
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("texture")
                .to_owned();
            let width = tex.get("width").and_then(Value::as_u64).unwrap_or(16) as u32;
            let height = tex.get("height").and_then(Value::as_u64).unwrap_or(16) as u32;
            let has_embedded_data = tex
                .get("source")
                .and_then(Value::as_str)
                .is_some_and(|src| src.starts_with("data:image/"));
            textures.push(ParsedBbTextureMeta {
                name: tex_name,
                width,
                height,
                has_embedded_data,
            });
        }
    }

    let mut elements_by_uuid = std::collections::HashMap::<String, ([f32; 3], [f32; 3], u32)>::new();
    let mut element_order: Vec<String> = Vec::new();
    if let Some(elements) = root.get("elements").and_then(Value::as_array) {
        for (index, elem) in elements.iter().enumerate() {
            let uuid = elem
                .get("uuid")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("elem_{index}"));
            let from = read_vec3(elem.get("from"), [-4.0, 0.0, -4.0]);
            let to = read_vec3(elem.get("to"), [4.0, 8.0, 4.0]);
            let color_idx = elem.get("color").and_then(Value::as_u64).unwrap_or(index as u64);
            let color_rgba = bbmodel_palette_color(color_idx as usize);
            elements_by_uuid.insert(
                uuid.clone(),
                (
                    scale_bb_vec3(from),
                    scale_bb_vec3(to),
                    color_rgba,
                ),
            );
            element_order.push(uuid);
        }
    }

    let mut bones = Vec::new();
    let mut cuboids = Vec::new();
    let mut assigned = std::collections::HashSet::<String>::new();

    if let Some(outliner) = root.get("outliner").and_then(Value::as_array) {
        for node in outliner {
            collect_bbmodel_outliner_node(
                node,
                -1,
                &mut bones,
                &mut cuboids,
                &elements_by_uuid,
                &mut assigned,
            );
        }
    }

    if bones.is_empty() {
        bones.push(ParsedBone {
            name: "root".to_owned(),
            parent_index: -1,
            rest_translation: [0.0, 0.0, 0.0],
            rest_rotation_quat: [0.0, 0.0, 0.0, 1.0],
            pivot: [0.0, 0.0, 0.0],
        });
    }

    for uuid in element_order {
        if !assigned.contains(&uuid)
            && let Some(&(from, to, color_rgba)) = elements_by_uuid.get(&uuid)
        {
            cuboids.push(ParsedCuboid {
                bone_index: 0,
                from,
                to,
                color_rgba,
            });
        }
    }

    if bones.len() > MAX_RIG_BONES {
        return Err(format!(
            "modelo Blockbench excede limite de ossos ({} > {})",
            bones.len(),
            MAX_RIG_BONES
        ));
    }

    Ok(ParsedRigDocument {
        name,
        bones,
        cuboids,
        vmesh_parts: Vec::new(),
        stop_motion_slots: Vec::new(),
        textures,
        animation_count,
        source_format: "bbmodel".to_owned(),
    })
}

pub fn parse_rig_json(json_str: &str) -> Result<ParsedRigDocument, String> {
    let root: Value = serde_json::from_str(json_str).map_err(|err| err.to_string())?;
    let name = root
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("unnamed_rig")
        .to_owned();

    let mut raw_bones: Vec<(String, Option<String>, [f32; 3], [f32; 4], [f32; 3])> = Vec::new();
    if let Some(arr) = root.get("bones").and_then(Value::as_array) {
        for bone in arr {
            let bone_name = bone
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("bone")
                .to_owned();
            let parent = bone
                .get("parent")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let rest_translation = read_vec3(bone.get("rest_translation"), [0.0, 0.0, 0.0]);
            let rest_rotation = read_vec4(bone.get("rest_rotation"), [0.0, 0.0, 0.0, 1.0]);
            let pivot = read_vec3(bone.get("pivot"), [0.0, 0.0, 0.0]);
            raw_bones.push((bone_name, parent, rest_translation, rest_rotation, pivot));
        }
    }
    if raw_bones.is_empty() {
        raw_bones.push(("root".to_owned(), None, [0.0; 3], [0.0, 0.0, 0.0, 1.0], [0.0; 3]));
    }
    if raw_bones.len() > MAX_RIG_BONES {
        return Err(format!(
            "rig excede limite de ossos ({} > {})",
            raw_bones.len(),
            MAX_RIG_BONES
        ));
    }

    let mut name_to_index = std::collections::HashMap::<String, usize>::new();
    for (idx, (bone_name, _, _, _, _)) in raw_bones.iter().enumerate() {
        name_to_index.insert(bone_name.clone(), idx);
    }

    let mut bones = Vec::with_capacity(raw_bones.len());
    for (bone_name, parent_name, rest_translation, rest_rotation_quat, pivot) in raw_bones {
        let parent_index = parent_name
            .as_deref()
            .and_then(|p| name_to_index.get(p).copied())
            .map_or(-1, |idx| idx as i32);
        bones.push(ParsedBone {
            name: bone_name,
            parent_index,
            rest_translation,
            rest_rotation_quat,
            pivot,
        });
    }

    let mut cuboids = Vec::new();
    let mut vmesh_parts = Vec::new();
    if let Some(parts) = root.get("parts").and_then(Value::as_array) {
        for part in parts {
            let bone_index = part
                .get("bone")
                .and_then(Value::as_str)
                .and_then(|b| name_to_index.get(b).copied())
                .unwrap_or(0);
            if let Some(vmesh_name) = part.get("vmesh").and_then(Value::as_str) {
                vmesh_parts.push(ParsedVmeshPart {
                    bone_index,
                    mesh_name: vmesh_name.to_owned(),
                });
                continue;
            }
            let from = read_vec3(part.get("from"), [-0.25, -0.25, -0.25]);
            let to = read_vec3(part.get("to"), [0.25, 0.25, 0.25]);
            let color_rgba = parse_hex_color_rgba(part.get("color").and_then(Value::as_str))
                .unwrap_or(0xFFD8_D8D8);
            cuboids.push(ParsedCuboid {
                bone_index,
                from,
                to,
                color_rgba,
            });
        }
    }

    let mut stop_motion_slots = Vec::new();
    if let Some(slots) = root.get("stop_motion_slots").and_then(Value::as_array) {
        if slots.len() > MAX_STOPMOTION_SLOTS {
            return Err(format!(
                "rig excede limite de slots stop-motion ({} > {})",
                slots.len(),
                MAX_STOPMOTION_SLOTS
            ));
        }
        for slot in slots {
            let slot_name = slot
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("slot")
                .to_owned();
            let bone_index = slot
                .get("bone")
                .and_then(Value::as_str)
                .and_then(|b| name_to_index.get(b).copied())
                .unwrap_or(0);
            let mut frames = Vec::new();
            if let Some(frame_arr) = slot.get("frames").and_then(Value::as_array) {
                for frame in frame_arr {
                    let mut frame_cuboids = Vec::new();
                    if let Some(parts) = frame.get("parts").and_then(Value::as_array) {
                        for part in parts {
                            let from = read_vec3(part.get("from"), [-0.05; 3]);
                            let to = read_vec3(part.get("to"), [0.05; 3]);
                            let color_rgba =
                                parse_hex_color_rgba(part.get("color").and_then(Value::as_str))
                                    .unwrap_or(0xFF22_2222);
                            frame_cuboids.push(ParsedCuboid {
                                bone_index,
                                from,
                                to,
                                color_rgba,
                            });
                        }
                    }
                    frames.push(ParsedStopMotionFrame {
                        cuboids: frame_cuboids,
                    });
                }
            }
            stop_motion_slots.push(ParsedStopMotionSlot {
                name: slot_name,
                bone_index,
                frames,
            });
        }
    }

    Ok(ParsedRigDocument {
        name,
        bones,
        cuboids,
        vmesh_parts,
        stop_motion_slots,
        textures: Vec::new(),
        animation_count: 0,
        source_format: "rig.json".to_owned(),
    })
}

pub fn rig_world_bone_translations(doc: &ParsedRigDocument) -> Vec<[f32; 3]> {
    let mut world = vec![[0.0f32; 3]; doc.bones.len()];
    for (idx, bone) in doc.bones.iter().enumerate() {
        let base = if bone.parent_index >= 0 && (bone.parent_index as usize) < idx {
            world[bone.parent_index as usize]
        } else {
            [0.0, 0.0, 0.0]
        };
        world[idx] = [
            base[0] + bone.rest_translation[0],
            base[1] + bone.rest_translation[1],
            base[2] + bone.rest_translation[2],
        ];
    }
    world
}

pub fn rig_skeleton_lines(doc: &ParsedRigDocument) -> Vec<([f32; 3], [f32; 3])> {
    let world = rig_world_bone_translations(doc);
    let mut lines = Vec::new();
    for (idx, bone) in doc.bones.iter().enumerate() {
        if bone.parent_index >= 0 && (bone.parent_index as usize) < world.len() {
            lines.push((world[bone.parent_index as usize], world[idx]));
        }
    }
    lines
}

pub fn rig_preview_vertices(doc: &ParsedRigDocument) -> Vec<PreviewVertex> {
    let bone_world = rig_world_bone_translations(doc);
    let mut out = Vec::with_capacity(doc.cuboids.len() * 36);
    for cuboid in &doc.cuboids {
        let offset = bone_world
            .get(cuboid.bone_index)
            .copied()
            .unwrap_or([0.0; 3]);
        append_cuboid_preview_vertices(&mut out, cuboid, offset);
    }
    for slot in &doc.stop_motion_slots {
        if let Some(first_frame) = slot.frames.first() {
            for cuboid in &first_frame.cuboids {
                let offset = bone_world
                    .get(slot.bone_index)
                    .copied()
                    .unwrap_or([0.0; 3]);
                append_cuboid_preview_vertices(&mut out, cuboid, offset);
            }
        }
    }
    out
}

fn collect_bbmodel_outliner_node(
    node: &Value,
    parent_index: i32,
    bones: &mut Vec<ParsedBone>,
    cuboids: &mut Vec<ParsedCuboid>,
    elements_by_uuid: &std::collections::HashMap<String, ([f32; 3], [f32; 3], u32)>,
    assigned: &mut std::collections::HashSet<String>,
) {
    if let Some(uuid) = node.as_str() {
        if let Some(&(from, to, color_rgba)) = elements_by_uuid.get(uuid) {
            let bone_index = if parent_index >= 0 {
                parent_index as usize
            } else {
                0
            };
            cuboids.push(ParsedCuboid {
                bone_index,
                from,
                to,
                color_rgba,
            });
            assigned.insert(uuid.to_owned());
        }
        return;
    }

    let Some(obj) = node.as_object() else {
        return;
    };
    let bone_name = obj
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("group")
        .to_owned();
    let origin = scale_bb_vec3(read_vec3(obj.get("origin"), [0.0, 0.0, 0.0]));
    let bone_index = bones.len() as i32;
    bones.push(ParsedBone {
        name: bone_name,
        parent_index,
        rest_translation: [0.0, 0.0, 0.0],
        rest_rotation_quat: [0.0, 0.0, 0.0, 1.0],
        pivot: origin,
    });
    if let Some(children) = obj.get("children").and_then(Value::as_array) {
        for child in children {
            collect_bbmodel_outliner_node(
                child,
                bone_index,
                bones,
                cuboids,
                elements_by_uuid,
                assigned,
            );
        }
    }
}

fn append_cuboid_preview_vertices(
    out: &mut Vec<PreviewVertex>,
    cuboid: &ParsedCuboid,
    offset: [f32; 3],
) {
    let min = [
        cuboid.from[0].min(cuboid.to[0]) + offset[0],
        cuboid.from[1].min(cuboid.to[1]) + offset[1],
        cuboid.from[2].min(cuboid.to[2]) + offset[2],
    ];
    let max = [
        cuboid.from[0].max(cuboid.to[0]) + offset[0],
        cuboid.from[1].max(cuboid.to[1]) + offset[1],
        cuboid.from[2].max(cuboid.to[2]) + offset[2],
    ];
    let color = [
        (cuboid.color_rgba & 0xFF) as f32 / 255.0,
        ((cuboid.color_rgba >> 8) & 0xFF) as f32 / 255.0,
        ((cuboid.color_rgba >> 16) & 0xFF) as f32 / 255.0,
        ((cuboid.color_rgba >> 24) & 0xFF) as f32 / 255.0,
    ];
    let faces: [([f32; 3], [[f32; 3]; 4], u32); 6] = [
        (
            [1.0, 0.0, 0.0],
            [
                [max[0], min[1], min[2]],
                [max[0], min[1], max[2]],
                [max[0], max[1], max[2]],
                [max[0], max[1], min[2]],
            ],
            0,
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [min[0], min[1], max[2]],
                [min[0], min[1], min[2]],
                [min[0], max[1], min[2]],
                [min[0], max[1], max[2]],
            ],
            1,
        ),
        (
            [0.0, 1.0, 0.0],
            [
                [min[0], max[1], max[2]],
                [max[0], max[1], max[2]],
                [max[0], max[1], min[2]],
                [min[0], max[1], min[2]],
            ],
            2,
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [min[0], min[1], min[2]],
                [max[0], min[1], min[2]],
                [max[0], min[1], max[2]],
                [min[0], min[1], max[2]],
            ],
            3,
        ),
        (
            [0.0, 0.0, 1.0],
            [
                [min[0], min[1], max[2]],
                [max[0], min[1], max[2]],
                [max[0], max[1], max[2]],
                [min[0], max[1], max[2]],
            ],
            4,
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [max[0], min[1], min[2]],
                [min[0], min[1], min[2]],
                [min[0], max[1], min[2]],
                [max[0], max[1], min[2]],
            ],
            5,
        ),
    ];
    for (normal, corners, face_index) in faces {
        for index in [0usize, 1, 2, 0, 2, 3] {
            out.push(PreviewVertex {
                position: corners[index],
                normal,
                uv: [0.0, 0.0],
                color,
                face_index,
            });
        }
    }
}

fn read_vec3(value: Option<&Value>, default: [f32; 3]) -> [f32; 3] {
    let Some(arr) = value.and_then(Value::as_array) else {
        return default;
    };
    if arr.len() < 3 {
        return default;
    }
    [
        arr[0].as_f64().unwrap_or(default[0] as f64) as f32,
        arr[1].as_f64().unwrap_or(default[1] as f64) as f32,
        arr[2].as_f64().unwrap_or(default[2] as f64) as f32,
    ]
}

fn read_vec4(value: Option<&Value>, default: [f32; 4]) -> [f32; 4] {
    let Some(arr) = value.and_then(Value::as_array) else {
        return default;
    };
    if arr.len() < 4 {
        return default;
    }
    [
        arr[0].as_f64().unwrap_or(default[0] as f64) as f32,
        arr[1].as_f64().unwrap_or(default[1] as f64) as f32,
        arr[2].as_f64().unwrap_or(default[2] as f64) as f32,
        arr[3].as_f64().unwrap_or(default[3] as f64) as f32,
    ]
}

fn scale_bb_vec3(value: [f32; 3]) -> [f32; 3] {
    let inv = 1.0 / BLOCKBENCH_PIXELS_PER_VOXEL;
    [value[0] * inv, value[1] * inv, value[2] * inv]
}

fn parse_hex_color_rgba(input: Option<&str>) -> Option<u32> {
    let raw = input?.trim().trim_start_matches('#');
    if raw.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&raw[0..2], 16).ok()?;
    let g = u8::from_str_radix(&raw[2..4], 16).ok()?;
    let b = u8::from_str_radix(&raw[4..6], 16).ok()?;
    Some((r as u32) | ((g as u32) << 8) | ((b as u32) << 16) | 0xFF00_0000)
}

fn bbmodel_palette_color(index: usize) -> u32 {
    const PALETTE: [u32; 8] = [
        0xFFE6_DEC8,
        0xFFA8_C6D4,
        0xFF88_CC88,
        0xFF66_AADD,
        0xFFCC_88EE,
        0xFF66_DDDD,
        0xFF88_88EE,
        0xFFBB_BBCC,
    ];
    PALETTE[index % PALETTE.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bbmodel_outliner_and_elements_at_voxel_scale() {
        let sample = r#"{
            "name": "test_cow",
            "elements": [
                { "uuid": "u1", "from": [-8, 0, -8], "to": [8, 16, 8], "color": 0 }
            ],
            "outliner": [
                { "name": "body", "origin": [0, 8, 0], "children": ["u1"] }
            ],
            "animations": [ { "name": "walk" } ]
        }"#;
        let doc = parse_bbmodel_json(sample).unwrap();
        assert_eq!(doc.name, "test_cow");
        assert_eq!(doc.bones.len(), 1);
        assert_eq!(doc.cuboids.len(), 1);
        assert_eq!(doc.animation_count, 1);
        assert!((doc.cuboids[0].to[1] - 1.0).abs() < 1e-5);
        assert_eq!(rig_preview_vertices(&doc).len(), 36);
    }
}
