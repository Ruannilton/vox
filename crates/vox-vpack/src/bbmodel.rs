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
    pub face_uvs: Option<[[f32; 4]; 6]>,
    pub texture_index: Option<usize>,
    pub face_textures: [Option<usize>; 6],
    pub face_uv_rotations: [u8; 6],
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
    pub uv_width: u32,
    pub uv_height: u32,
    pub has_embedded_data: bool,
    pub png_bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnimationLoopMode {
    #[default]
    Loop,
    Once,
    Hold,
}

#[derive(Clone, Copy, Debug)]
pub struct BoneKeyframe {
    pub time: f32,
    pub value: [f32; 3],
}

#[derive(Clone, Debug, Default)]
pub struct BoneAnimTrack {
    pub bone_index: usize,
    pub bone_name: String,
    pub rotations_deg: Vec<BoneKeyframe>,
    pub positions: Vec<BoneKeyframe>,
    pub scales: Vec<BoneKeyframe>,
}

#[derive(Clone, Copy, Debug)]
pub struct StopMotionKeyframe {
    pub time: f32,
    pub frame_index: u8,
}

#[derive(Clone, Debug, Default)]
pub struct StopMotionTrack {
    pub slot_index: usize,
    pub slot_name: String,
    pub fps: f32,
    pub keyframes: Vec<StopMotionKeyframe>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MobAnimAudioMarker {
    pub time_seconds: f32,
    pub event: String,
    pub intensity: f32,
}

#[derive(Clone, Debug, Default)]
pub struct ParsedAnimationClip {
    pub name: String,
    pub duration: f32,
    pub loop_mode: AnimationLoopMode,
    pub bone_tracks: Vec<BoneAnimTrack>,
    pub stop_motion_tracks: Vec<StopMotionTrack>,
    pub audio_markers: Vec<MobAnimAudioMarker>,
}

#[derive(Clone, Copy, Debug)]
pub struct EvaluatedBonePose {
    pub translation: [f32; 3],
    pub rotation_quat: [f32; 4],
    pub scale: f32,
}

impl Default for EvaluatedBonePose {
    fn default() -> Self {
        Self {
            translation: [0.0, 0.0, 0.0],
            rotation_quat: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ParsedRigDocument {
    pub name: String,
    pub bones: Vec<ParsedBone>,
    pub cuboids: Vec<ParsedCuboid>,
    pub vmesh_parts: Vec<ParsedVmeshPart>,
    pub stop_motion_slots: Vec<ParsedStopMotionSlot>,
    pub textures: Vec<ParsedBbTextureMeta>,
    pub animations: Vec<ParsedAnimationClip>,
    pub animation_count: usize,
    pub source_format: String,
}

pub fn parse_bbmodel_json(json_str: &str) -> Result<ParsedRigDocument, String> {
    let root: Value = serde_json::from_str(json_str).map_err(|err| err.to_string())?;
    let name = root
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            root.get("model_identifier")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("unnamed_bbmodel")
        .to_owned();
    let animation_count = root
        .get("animations")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let res_w = root
        .get("resolution")
        .and_then(|r| r.get("width"))
        .and_then(Value::as_u64)
        .unwrap_or(16) as u32;
    let res_h = root
        .get("resolution")
        .and_then(|r| r.get("height"))
        .and_then(Value::as_u64)
        .unwrap_or(16) as u32;

    let mut textures = Vec::new();
    if let Some(tex_arr) = root.get("textures").and_then(Value::as_array) {
        for tex in tex_arr {
            let tex_name = tex
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("texture")
                .to_owned();
            let width = tex.get("width").and_then(Value::as_u64).unwrap_or(res_w as u64) as u32;
            let height = tex.get("height").and_then(Value::as_u64).unwrap_or(res_h as u64) as u32;
            let uv_width = tex
                .get("uv_width")
                .and_then(Value::as_u64)
                .unwrap_or(width as u64)
                .max(1) as u32;
            let uv_height = tex
                .get("uv_height")
                .and_then(Value::as_u64)
                .unwrap_or(height as u64)
                .max(1) as u32;
            let png_bytes = tex
                .get("source")
                .and_then(Value::as_str)
                .map(decode_data_uri_base64)
                .unwrap_or_default();
            let has_embedded_data = !png_bytes.is_empty();
            textures.push(ParsedBbTextureMeta {
                name: tex_name,
                width,
                height,
                uv_width,
                uv_height,
                has_embedded_data,
                png_bytes,
            });
        }
    }

    let mut elements_by_uuid = std::collections::HashMap::<
        String,
        (
            [f32; 3],
            [f32; 3],
            u32,
            Option<[[f32; 4]; 6]>,
            Option<usize>,
            [Option<usize>; 6],
            [u8; 6],
        ),
    >::new();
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

            let mut texture_index: Option<usize> = None;
            let mut face_uvs: Option<[[f32; 4]; 6]> = None;
            let mut face_textures: [Option<usize>; 6] = [None; 6];
            let mut face_uv_rotations: [u8; 6] = [0; 6];
            if let Some(faces_obj) = elem.get("faces").and_then(Value::as_object) {
                let face_keys = ["east", "west", "up", "down", "south", "north"];
                for (fi, key) in face_keys.iter().enumerate() {
                    if let Some(face_obj) = faces_obj.get(*key) {
                        let face_tex = face_obj
                            .get("texture")
                            .and_then(Value::as_u64)
                            .map(|v| v as usize);
                        face_textures[fi] = face_tex;
                        if texture_index.is_none() && face_tex.is_some() {
                            texture_index = face_tex;
                        }
                        let rot_deg = face_obj
                            .get("rotation")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        face_uv_rotations[fi] = ((rot_deg / 90) % 4) as u8;
                    }
                }
                let mut uvs = [[0.0f32; 4]; 6];
                let mut any_uv = false;
                for (fi, key) in face_keys.iter().enumerate() {
                    if let Some(uv_arr) = faces_obj
                        .get(*key)
                        .and_then(|f| f.get("uv"))
                        .and_then(Value::as_array)
                        && uv_arr.len() >= 4
                    {
                        let (uv_w, uv_h) = face_textures[fi]
                            .or(texture_index)
                            .and_then(|idx| textures.get(idx))
                            .map(|t| (t.uv_width.max(1) as f32, t.uv_height.max(1) as f32))
                            .unwrap_or((res_w.max(1) as f32, res_h.max(1) as f32));
                        uvs[fi] = [
                            uv_arr[0].as_f64().unwrap_or(0.0) as f32 / uv_w,
                            uv_arr[1].as_f64().unwrap_or(0.0) as f32 / uv_h,
                            uv_arr[2].as_f64().unwrap_or(0.0) as f32 / uv_w,
                            uv_arr[3].as_f64().unwrap_or(0.0) as f32 / uv_h,
                        ];
                        any_uv = true;
                    }
                }
                if any_uv {
                    face_uvs = Some(uvs);
                }
            }

            elements_by_uuid.insert(
                uuid.clone(),
                (
                    scale_bb_vec3(from),
                    scale_bb_vec3(to),
                    color_rgba,
                    face_uvs,
                    texture_index,
                    face_textures,
                    face_uv_rotations,
                ),
            );
            element_order.push(uuid);
        }
    }

    let mut group_defs = std::collections::HashMap::<String, (String, [f32; 3], [f32; 3])>::new();
    if let Some(groups) = root.get("groups").and_then(Value::as_array) {
        for group in groups {
            if let Some(uuid) = group.get("uuid").and_then(Value::as_str) {
                let gname = group
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("group")
                    .to_owned();
                let origin = scale_bb_vec3(read_vec3(group.get("origin"), [0.0, 0.0, 0.0]));
                let rot_deg = read_vec3(group.get("rotation"), [0.0, 0.0, 0.0]);
                group_defs.insert(uuid.to_owned(), (gname, origin, rot_deg));
            }
        }
    }

    let mut bones = Vec::new();
    let mut cuboids = Vec::new();
    let mut assigned = std::collections::HashSet::<String>::new();
    let mut group_uuid_to_bone = std::collections::HashMap::<String, usize>::new();

    if let Some(outliner) = root.get("outliner").and_then(Value::as_array) {
        for node in outliner {
            collect_bbmodel_outliner_node(
                node,
                -1,
                [0.0, 0.0, 0.0],
                &group_defs,
                &mut bones,
                &mut cuboids,
                &elements_by_uuid,
                &mut assigned,
                &mut group_uuid_to_bone,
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
            && let Some(&(from, to, color_rgba, face_uvs, texture_index, face_textures, face_uv_rotations)) =
                elements_by_uuid.get(&uuid)
        {
            cuboids.push(ParsedCuboid {
                bone_index: 0,
                from,
                to,
                color_rgba,
                face_uvs,
                texture_index,
                face_textures,
                face_uv_rotations,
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

    let animations = parse_bbmodel_animations(
        root.get("animations").and_then(Value::as_array),
        &bones,
        &group_uuid_to_bone,
    );
    let parsed_anim_count = animations.len().max(animation_count);

    Ok(ParsedRigDocument {
        name,
        bones,
        cuboids,
        vmesh_parts: Vec::new(),
        stop_motion_slots: Vec::new(),
        textures,
        animations,
        animation_count: parsed_anim_count,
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
                face_uvs: None,
                texture_index: None,
                face_textures: [None; 6],
                face_uv_rotations: [0; 6],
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
                                face_uvs: None,
                                texture_index: None,
                                face_textures: [None; 6],
                                face_uv_rotations: [0; 6],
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

    let animations = parse_rig_animations(
        root.get("animations").and_then(Value::as_array),
        &name_to_index,
        &stop_motion_slots,
    );
    let animation_count = animations.len();

    Ok(ParsedRigDocument {
        name,
        bones,
        cuboids,
        vmesh_parts,
        stop_motion_slots,
        textures: Vec::new(),
        animations,
        animation_count,
        source_format: "rig.json".to_owned(),
    })
}

pub fn quat_from_euler_deg_xyz(deg: [f32; 3]) -> [f32; 4] {
    let hx = deg[0].to_radians() * 0.5;
    let hy = deg[1].to_radians() * 0.5;
    let hz = deg[2].to_radians() * 0.5;
    let (sx, cx) = hx.sin_cos();
    let (sy, cy) = hy.sin_cos();
    let (sz, cz) = hz.sin_cos();
    quat_normalize([
        sx * cy * cz + cx * sy * sz,
        cx * sy * cz - sx * cy * sz,
        cx * cy * sz + sx * sy * cz,
        cx * cy * cz - sx * sy * sz,
    ])
}

pub fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

pub fn quat_normalize(q: [f32; 4]) -> [f32; 4] {
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if len <= 1e-6 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let inv = 1.0 / len;
    [q[0] * inv, q[1] * inv, q[2] * inv, q[3] * inv]
}

pub fn quat_nlerp(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    let sign = if dot < 0.0 { -1.0 } else { 1.0 };
    quat_normalize([
        a[0] + (b[0] * sign - a[0]) * t,
        a[1] + (b[1] * sign - a[1]) * t,
        a[2] + (b[2] * sign - a[2]) * t,
        a[3] + (b[3] * sign - a[3]) * t,
    ])
}

pub fn quat_rotate_vec3(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let tx = 2.0 * (q[1] * v[2] - q[2] * v[1]);
    let ty = 2.0 * (q[2] * v[0] - q[0] * v[2]);
    let tz = 2.0 * (q[0] * v[1] - q[1] * v[0]);
    [
        v[0] + q[3] * tx + (q[1] * tz - q[2] * ty),
        v[1] + q[3] * ty + (q[2] * tx - q[0] * tz),
        v[2] + q[3] * tz + (q[0] * ty - q[1] * tx),
    ]
}

pub fn sample_clip_time(clip: &ParsedAnimationClip, time_seconds: f32) -> f32 {
    if clip.duration <= 1e-5 {
        return 0.0;
    }
    match clip.loop_mode {
        AnimationLoopMode::Loop => time_seconds.rem_euclid(clip.duration),
        AnimationLoopMode::Once | AnimationLoopMode::Hold => {
            time_seconds.clamp(0.0, clip.duration)
        }
    }
}

pub fn sample_vec3_keyframes(keys: &[BoneKeyframe], t: f32, default_value: [f32; 3]) -> [f32; 3] {
    if keys.is_empty() {
        return default_value;
    }
    if t <= keys[0].time {
        return keys[0].value;
    }
    for pair in keys.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if t <= b.time {
            let span = (b.time - a.time).max(1e-6);
            let alpha = ((t - a.time) / span).clamp(0.0, 1.0);
            return [
                a.value[0] + (b.value[0] - a.value[0]) * alpha,
                a.value[1] + (b.value[1] - a.value[1]) * alpha,
                a.value[2] + (b.value[2] - a.value[2]) * alpha,
            ];
        }
    }
    keys[keys.len() - 1].value
}

pub fn sample_stop_motion_frame(track: &StopMotionTrack, t: f32) -> u8 {
    let mut active = 0u8;
    for key in &track.keyframes {
        if key.time <= t {
            active = key.frame_index;
        } else {
            break;
        }
    }
    active
}

pub fn evaluate_clip_pose(
    doc: &ParsedRigDocument,
    clip: Option<&ParsedAnimationClip>,
    time_seconds: f32,
) -> (Vec<EvaluatedBonePose>, [u8; MAX_STOPMOTION_SLOTS]) {
    let bone_count = doc.bones.len();
    let mut local_poses = Vec::with_capacity(bone_count);
    for bone in &doc.bones {
        local_poses.push(EvaluatedBonePose {
            translation: bone.rest_translation,
            rotation_quat: quat_normalize(bone.rest_rotation_quat),
            scale: 1.0,
        });
    }

    let mut slot_frames = [0u8; MAX_STOPMOTION_SLOTS];
    if let Some(anim) = clip {
        let t = sample_clip_time(anim, time_seconds);
        for track in &anim.bone_tracks {
            if let Some(local) = local_poses.get_mut(track.bone_index) {
                let anim_pos = sample_vec3_keyframes(&track.positions, t, [0.0, 0.0, 0.0]);
                let anim_rot_deg = sample_vec3_keyframes(&track.rotations_deg, t, [0.0, 0.0, 0.0]);
                let anim_scale = sample_vec3_keyframes(&track.scales, t, [1.0, 1.0, 1.0]);
                local.translation = [
                    local.translation[0] + anim_pos[0],
                    local.translation[1] + anim_pos[1],
                    local.translation[2] + anim_pos[2],
                ];
                let anim_quat = quat_from_euler_deg_xyz(anim_rot_deg);
                local.rotation_quat = quat_normalize(quat_mul(local.rotation_quat, anim_quat));
                local.scale = (anim_scale[0] + anim_scale[1] + anim_scale[2]) / 3.0;
            }
        }
        for sm_track in &anim.stop_motion_tracks {
            if sm_track.slot_index < MAX_STOPMOTION_SLOTS {
                slot_frames[sm_track.slot_index] = sample_stop_motion_frame(sm_track, t);
            }
        }
    }

    let mut world_poses = local_poses.clone();
    for idx in 0..bone_count {
        let parent_index = doc.bones[idx].parent_index;
        if parent_index >= 0 && (parent_index as usize) < idx {
            let parent = world_poses[parent_index as usize];
            let local = local_poses[idx];
            let rotated = quat_rotate_vec3(
                parent.rotation_quat,
                [
                    local.translation[0] * parent.scale,
                    local.translation[1] * parent.scale,
                    local.translation[2] * parent.scale,
                ],
            );
            world_poses[idx] = EvaluatedBonePose {
                translation: [
                    parent.translation[0] + rotated[0],
                    parent.translation[1] + rotated[1],
                    parent.translation[2] + rotated[2],
                ],
                rotation_quat: quat_normalize(quat_mul(parent.rotation_quat, local.rotation_quat)),
                scale: parent.scale * local.scale,
            };
        }
    }

    (world_poses, slot_frames)
}

pub fn rig_animated_skeleton_lines(
    doc: &ParsedRigDocument,
    poses: &[EvaluatedBonePose],
) -> Vec<([f32; 3], [f32; 3])> {
    let mut lines = Vec::new();
    for (idx, bone) in doc.bones.iter().enumerate() {
        if bone.parent_index >= 0
            && let (Some(parent), Some(child)) =
                (poses.get(bone.parent_index as usize), poses.get(idx))
        {
            lines.push((parent.translation, child.translation));
        }
    }
    lines
}

pub fn rig_animated_preview_vertices(
    doc: &ParsedRigDocument,
    poses: &[EvaluatedBonePose],
    slot_frames: &[u8; MAX_STOPMOTION_SLOTS],
) -> Vec<PreviewVertex> {
    let mut out = Vec::with_capacity(doc.cuboids.len() * 36);
    for cuboid in &doc.cuboids {
        let pose = poses
            .get(cuboid.bone_index)
            .copied()
            .unwrap_or_default();
        let has_tex = cuboid
            .texture_index
            .and_then(|idx| doc.textures.get(idx))
            .is_some_and(|t| !t.png_bytes.is_empty())
            && cuboid.face_uvs.is_some();
        append_posed_cuboid_preview_vertices(&mut out, cuboid, pose, has_tex);
    }
    for (slot_idx, slot) in doc.stop_motion_slots.iter().enumerate() {
        if slot.frames.is_empty() {
            continue;
        }
        let frame_idx = (slot_frames.get(slot_idx).copied().unwrap_or(0) as usize)
            .min(slot.frames.len() - 1);
        let pose = poses.get(slot.bone_index).copied().unwrap_or_default();
        for cuboid in &slot.frames[frame_idx].cuboids {
            append_posed_cuboid_preview_vertices(&mut out, cuboid, pose, false);
        }
    }
    out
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
    let (poses, _) = evaluate_clip_pose(doc, None, 0.0);
    rig_animated_skeleton_lines(doc, &poses)
}

pub fn rig_preview_vertices(doc: &ParsedRigDocument) -> Vec<PreviewVertex> {
    let (poses, slot_frames) = evaluate_clip_pose(doc, None, 0.0);
    rig_animated_preview_vertices(doc, &poses, &slot_frames)
}

fn collect_bbmodel_outliner_node(
    node: &Value,
    parent_index: i32,
    parent_origin: [f32; 3],
    group_defs: &std::collections::HashMap<String, (String, [f32; 3], [f32; 3])>,
    bones: &mut Vec<ParsedBone>,
    cuboids: &mut Vec<ParsedCuboid>,
    elements_by_uuid: &std::collections::HashMap<
        String,
        (
            [f32; 3],
            [f32; 3],
            u32,
            Option<[[f32; 4]; 6]>,
            Option<usize>,
            [Option<usize>; 6],
            [u8; 6],
        ),
    >,
    assigned: &mut std::collections::HashSet<String>,
    group_uuid_to_bone: &mut std::collections::HashMap<String, usize>,
) {
    if let Some(uuid) = node.as_str() {
        if let Some(&(from, to, color_rgba, face_uvs, texture_index, face_textures, face_uv_rotations)) =
            elements_by_uuid.get(uuid)
        {
            let bone_index = if parent_index >= 0 {
                parent_index as usize
            } else {
                0
            };
            cuboids.push(ParsedCuboid {
                bone_index,
                from: [
                    from[0] - parent_origin[0],
                    from[1] - parent_origin[1],
                    from[2] - parent_origin[2],
                ],
                to: [
                    to[0] - parent_origin[0],
                    to[1] - parent_origin[1],
                    to[2] - parent_origin[2],
                ],
                color_rgba,
                face_uvs,
                texture_index,
                face_textures,
                face_uv_rotations,
            });
            assigned.insert(uuid.to_owned());
        }
        return;
    }

    let Some(obj) = node.as_object() else {
        return;
    };
    let group_uuid = obj.get("uuid").and_then(Value::as_str);
    let (bone_name, origin, rot_deg) = if let Some(uuid) = group_uuid
        && let Some((gname, gorigin, grot)) = group_defs.get(uuid)
    {
        (gname.clone(), *gorigin, *grot)
    } else {
        let gname = obj
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("group")
            .to_owned();
        let gorigin = scale_bb_vec3(read_vec3(obj.get("origin"), [0.0, 0.0, 0.0]));
        let grot = read_vec3(obj.get("rotation"), [0.0, 0.0, 0.0]);
        (gname, gorigin, grot)
    };
    let bone_index = bones.len();
    if let Some(uuid) = group_uuid {
        group_uuid_to_bone.insert(uuid.to_owned(), bone_index);
    }
    bones.push(ParsedBone {
        name: bone_name,
        parent_index,
        rest_translation: [
            origin[0] - parent_origin[0],
            origin[1] - parent_origin[1],
            origin[2] - parent_origin[2],
        ],
        rest_rotation_quat: quat_from_euler_deg_xyz(rot_deg),
        pivot: origin,
    });
    if let Some(children) = obj.get("children").and_then(Value::as_array) {
        for child in children {
            collect_bbmodel_outliner_node(
                child,
                bone_index as i32,
                origin,
                group_defs,
                bones,
                cuboids,
                elements_by_uuid,
                assigned,
                group_uuid_to_bone,
            );
        }
    }
}

fn decode_data_uri_base64(source: &str) -> Vec<u8> {
    let Some(pos) = source.find("base64,") else {
        return Vec::new();
    };
    let b64 = &source[pos + 7..];
    let mut out = Vec::with_capacity((b64.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for byte in b64.bytes() {
        let val = match byte {
            b'A'..=b'Z' => (byte - b'A') as u32,
            b'a'..=b'z' => (byte - b'a' + 26) as u32,
            b'0'..=b'9' => (byte - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => continue,
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    out
}

fn parse_loop_mode(value: Option<&str>) -> AnimationLoopMode {
    match value.unwrap_or("loop").to_ascii_lowercase().as_str() {
        "once" => AnimationLoopMode::Once,
        "hold" => AnimationLoopMode::Hold,
        _ => AnimationLoopMode::Loop,
    }
}

fn read_json_f32(value: Option<&Value>, default: f32) -> f32 {
    let Some(v) = value else {
        return default;
    };
    if let Some(n) = v.as_f64() {
        return n as f32;
    }
    if let Some(s) = v.as_str() {
        return s.trim().parse::<f32>().unwrap_or(default);
    }
    default
}

fn parse_bbmodel_animations(
    animations: Option<&Vec<Value>>,
    bones: &[ParsedBone],
    group_uuid_to_bone: &std::collections::HashMap<String, usize>,
) -> Vec<ParsedAnimationClip> {
    let Some(arr) = animations else {
        return Vec::new();
    };
    let mut name_to_bone = std::collections::HashMap::<&str, usize>::new();
    for (idx, bone) in bones.iter().enumerate() {
        name_to_bone.insert(bone.name.as_str(), idx);
    }
    let mut clips = Vec::new();
    for anim in arr {
        let name = anim
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("anim")
            .to_owned();
        let mut duration = anim
            .get("length")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32;
        let loop_mode = parse_loop_mode(anim.get("loop").and_then(Value::as_str));
        let mut bone_tracks = Vec::new();

        if let Some(animators) = anim.get("animators").and_then(Value::as_object) {
            for (uuid_key, animator) in animators {
                let anim_name = animator
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(uuid_key.as_str());
                let Some(&bone_index) = group_uuid_to_bone
                    .get(uuid_key)
                    .or_else(|| name_to_bone.get(anim_name))
                else {
                    continue;
                };
                let mut rotations_deg = Vec::new();
                let mut positions = Vec::new();
                let mut scales = Vec::new();
                if let Some(keyframes) = animator.get("keyframes").and_then(Value::as_array) {
                    for kf in keyframes {
                        let time = kf.get("time").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                        duration = duration.max(time);
                        let channel = kf.get("channel").and_then(Value::as_str).unwrap_or("");
                        let Some(dp) = kf
                            .get("data_points")
                            .and_then(Value::as_array)
                            .and_then(|d| d.first())
                            .and_then(Value::as_object)
                        else {
                            continue;
                        };
                        let default_val = if channel == "scale" { 1.0 } else { 0.0 };
                        let val = [
                            read_json_f32(dp.get("x"), default_val),
                            read_json_f32(dp.get("y"), default_val),
                            read_json_f32(dp.get("z"), default_val),
                        ];
                        match channel {
                            "rotation" => rotations_deg.push(BoneKeyframe { time, value: val }),
                            "position" => positions.push(BoneKeyframe {
                                time,
                                value: scale_bb_vec3(val),
                            }),
                            "scale" => scales.push(BoneKeyframe { time, value: val }),
                            _ => {}
                        }
                    }
                }
                rotations_deg.sort_by(|a, b| a.time.total_cmp(&b.time));
                positions.sort_by(|a, b| a.time.total_cmp(&b.time));
                scales.sort_by(|a, b| a.time.total_cmp(&b.time));
                if !rotations_deg.is_empty() || !positions.is_empty() || !scales.is_empty() {
                    bone_tracks.push(BoneAnimTrack {
                        bone_index,
                        bone_name: bones[bone_index].name.clone(),
                        rotations_deg,
                        positions,
                        scales,
                    });
                }
            }
        }
        clips.push(ParsedAnimationClip {
            name,
            duration,
            loop_mode,
            bone_tracks,
            stop_motion_tracks: Vec::new(),
            audio_markers: parse_effect_markers(anim.get("animators")),
        });
    }
    clips
}

fn parse_effect_markers(animators: Option<&Value>) -> Vec<MobAnimAudioMarker> {
    let keyframes = animators
        .and_then(|animators| animators.get("effects"))
        .and_then(|effects| effects.get("keyframes"))
        .and_then(Value::as_array);
    let markers = keyframes
        .into_iter()
        .flatten()
        .filter(|keyframe| keyframe.get("channel").and_then(Value::as_str) == Some("sound"))
        .flat_map(|keyframe| {
            let points = keyframe.get("data_points").and_then(Value::as_array);
            points
                .into_iter()
                .flatten()
                .filter_map(move |point| audio_marker(keyframe, point.get("effect"), None))
        })
        .collect();
    sorted_markers(markers)
}

fn parse_sound_markers(sounds: Option<&Value>) -> Vec<MobAnimAudioMarker> {
    let markers = sounds
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|sound| audio_marker(sound, sound.get("event"), sound.get("intensity")))
        .collect();
    sorted_markers(markers)
}

fn audio_marker(
    timed: &Value,
    event: Option<&Value>,
    intensity: Option<&Value>,
) -> Option<MobAnimAudioMarker> {
    let event = event.and_then(Value::as_str).unwrap_or_default().trim();
    let time_seconds = timed.get("time").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let intensity = intensity.and_then(Value::as_f64).unwrap_or(1.0) as f32;
    (!event.is_empty() && time_seconds.is_finite() && time_seconds >= 0.0).then(|| {
        MobAnimAudioMarker {
            time_seconds,
            event: event.to_owned(),
            intensity: intensity.clamp(0.0, 1.0),
        }
    })
}

fn sorted_markers(mut markers: Vec<MobAnimAudioMarker>) -> Vec<MobAnimAudioMarker> {
    markers.sort_by(|first, second| first.time_seconds.total_cmp(&second.time_seconds));
    markers
}

fn parse_rig_animations(
    animations: Option<&Vec<Value>>,
    bone_map: &std::collections::HashMap<String, usize>,
    stop_motion_slots: &[ParsedStopMotionSlot],
) -> Vec<ParsedAnimationClip> {
    let Some(arr) = animations else {
        return Vec::new();
    };
    let mut clips = Vec::new();
    for anim in arr {
        let name = anim
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("anim")
            .to_owned();
        let mut duration = anim
            .get("duration")
            .or_else(|| anim.get("length"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32;
        let loop_mode = parse_loop_mode(anim.get("loop").and_then(Value::as_str));
        let mut bone_tracks = Vec::new();
        if let Some(tracks) = anim.get("tracks").and_then(Value::as_array) {
            for track in tracks {
                let bone_name = track
                    .get("bone")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let Some(&bone_index) = bone_map.get(bone_name) else {
                    continue;
                };
                let mut rotations_deg = Vec::new();
                if let Some(rots) = track.get("rotations").and_then(Value::as_array) {
                    for key in rots {
                        let time = key.get("time").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                        duration = duration.max(time);
                        let value = read_vec3(key.get("deg"), [0.0, 0.0, 0.0]);
                        rotations_deg.push(BoneKeyframe { time, value });
                    }
                }
                let mut positions = Vec::new();
                if let Some(poss) = track.get("positions").and_then(Value::as_array) {
                    for key in poss {
                        let time = key.get("time").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                        duration = duration.max(time);
                        let value = read_vec3(key.get("value"), [0.0, 0.0, 0.0]);
                        positions.push(BoneKeyframe { time, value });
                    }
                }
                let mut scales = Vec::new();
                if let Some(scls) = track.get("scales").and_then(Value::as_array) {
                    for key in scls {
                        let time = key.get("time").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                        duration = duration.max(time);
                        let value = read_vec3(key.get("value"), [1.0, 1.0, 1.0]);
                        scales.push(BoneKeyframe { time, value });
                    }
                }
                rotations_deg.sort_by(|a, b| a.time.total_cmp(&b.time));
                positions.sort_by(|a, b| a.time.total_cmp(&b.time));
                scales.sort_by(|a, b| a.time.total_cmp(&b.time));
                bone_tracks.push(BoneAnimTrack {
                    bone_index,
                    bone_name: bone_name.to_owned(),
                    rotations_deg,
                    positions,
                    scales,
                });
            }
        }
        let mut stop_motion_tracks = Vec::new();
        if let Some(sms) = anim.get("stop_motion").and_then(Value::as_array) {
            for sm in sms {
                let slot_name = sm.get("slot").and_then(Value::as_str).unwrap_or("");
                let Some(slot_index) = stop_motion_slots.iter().position(|s| s.name == slot_name)
                else {
                    continue;
                };
                let fps = sm.get("fps").and_then(Value::as_f64).unwrap_or(8.0) as f32;
                let mut keyframes = Vec::new();
                if let Some(frames) = sm.get("frames").and_then(Value::as_array) {
                    for key in frames {
                        let time = key.get("time").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                        duration = duration.max(time);
                        let frame_index =
                            key.get("frame").and_then(Value::as_u64).unwrap_or(0) as u8;
                        keyframes.push(StopMotionKeyframe { time, frame_index });
                    }
                }
                keyframes.sort_by(|a, b| a.time.total_cmp(&b.time));
                stop_motion_tracks.push(StopMotionTrack {
                    slot_index,
                    slot_name: slot_name.to_owned(),
                    fps,
                    keyframes,
                });
            }
        }
        clips.push(ParsedAnimationClip {
            name,
            duration,
            loop_mode,
            bone_tracks,
            stop_motion_tracks,
            audio_markers: parse_sound_markers(anim.get("sounds")),
        });
    }
    clips
}

pub fn cuboid_face_uv_corners(
    face_idx: usize,
    uv_rect: [f32; 4],
    rotation_steps: u8,
) -> [[f32; 2]; 4] {
    let [u0, v0, u1, v1] = uv_rect;
    let corners = if face_idx <= 1 {
        [[u1, v1], [u0, v1], [u0, v0], [u1, v0]]
    } else {
        [[u0, v1], [u1, v1], [u1, v0], [u0, v0]]
    };
    let rot = (rotation_steps % 4) as usize;
    if rot == 0 {
        return corners;
    }
    [
        corners[rot % 4],
        corners[(rot + 1) % 4],
        corners[(rot + 2) % 4],
        corners[(rot + 3) % 4],
    ]
}

fn append_posed_cuboid_preview_vertices(
    out: &mut Vec<PreviewVertex>,
    cuboid: &ParsedCuboid,
    pose: EvaluatedBonePose,
    has_texture: bool,
) {
    let min = [
        cuboid.from[0].min(cuboid.to[0]),
        cuboid.from[1].min(cuboid.to[1]),
        cuboid.from[2].min(cuboid.to[2]),
    ];
    let max = [
        cuboid.from[0].max(cuboid.to[0]),
        cuboid.from[1].max(cuboid.to[1]),
        cuboid.from[2].max(cuboid.to[2]),
    ];
    let color = if has_texture {
        [1.0, 1.0, 1.0, 1.0]
    } else {
        [
            (cuboid.color_rgba & 0xFF) as f32 / 255.0,
            ((cuboid.color_rgba >> 8) & 0xFF) as f32 / 255.0,
            ((cuboid.color_rgba >> 16) & 0xFF) as f32 / 255.0,
            ((cuboid.color_rgba >> 24) & 0xFF) as f32 / 255.0,
        ]
    };
    let tex_tag = if has_texture {
        cuboid.texture_index.unwrap_or(0) as u32
    } else {
        u32::MAX
    };
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [1.0, 0.0, 0.0],
            [
                [max[0], min[1], min[2]],
                [max[0], min[1], max[2]],
                [max[0], max[1], max[2]],
                [max[0], max[1], min[2]],
            ],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [min[0], min[1], max[2]],
                [min[0], min[1], min[2]],
                [min[0], max[1], min[2]],
                [min[0], max[1], max[2]],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [
                [min[0], max[1], max[2]],
                [max[0], max[1], max[2]],
                [max[0], max[1], min[2]],
                [min[0], max[1], min[2]],
            ],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [min[0], min[1], min[2]],
                [max[0], min[1], min[2]],
                [max[0], min[1], max[2]],
                [min[0], min[1], max[2]],
            ],
        ),
        (
            [0.0, 0.0, 1.0],
            [
                [min[0], min[1], max[2]],
                [max[0], min[1], max[2]],
                [max[0], max[1], max[2]],
                [min[0], max[1], max[2]],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [max[0], min[1], min[2]],
                [min[0], min[1], min[2]],
                [min[0], max[1], min[2]],
                [max[0], max[1], min[2]],
            ],
        ),
    ];
    for (face_idx, (normal, corners)) in faces.iter().enumerate() {
        let uv_corners = if let Some(uvs) = cuboid.face_uvs {
            cuboid_face_uv_corners(face_idx, uvs[face_idx], cuboid.face_uv_rotations[face_idx])
        } else {
            [[0.0, 0.0]; 4]
        };
        let rot_normal = quat_rotate_vec3(pose.rotation_quat, *normal);
        for index in [0usize, 1, 2, 0, 2, 3] {
            let scaled = [
                corners[index][0] * pose.scale,
                corners[index][1] * pose.scale,
                corners[index][2] * pose.scale,
            ];
            let rotated = quat_rotate_vec3(pose.rotation_quat, scaled);
            out.push(PreviewVertex {
                position: [
                    pose.translation[0] + rotated[0],
                    pose.translation[1] + rotated[1],
                    pose.translation[2] + rotated[2],
                ],
                normal: rot_normal,
                uv: uv_corners[index],
                color,
                face_index: tex_tag,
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
        assert!((doc.bones[0].rest_translation[1] - 0.5).abs() < 1e-5);
        assert!((doc.cuboids[0].to[1] - 0.5).abs() < 1e-5);
        let preview = rig_preview_vertices(&doc);
        assert_eq!(preview.len(), 36);
        let max_y = preview
            .iter()
            .map(|vertex| vertex.position[1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((max_y - 1.0).abs() < 1e-5);
    }

    #[test]
    fn parses_bbmodel_v5_groups_textures_uvs_and_animations() {
        let sample = r#"{
            "name": "",
            "model_identifier": "bison",
            "resolution": { "width": 16, "height": 16 },
            "elements": [
                {
                    "uuid": "e1",
                    "from": [-4, 0, -4],
                    "to": [4, 8, 4],
                    "color": 0,
                    "faces": {
                        "north": { "uv": [0, 0, 8, 8], "texture": 0 },
                        "south": { "uv": [8, 0, 16, 8], "texture": 0 },
                        "east": { "uv": [0, 8, 8, 16], "texture": 0 },
                        "west": { "uv": [8, 8, 16, 16], "texture": 0 },
                        "up": { "uv": [0, 0, 8, 8], "texture": 0 },
                        "down": { "uv": [0, 0, 8, 8], "texture": 0 }
                    }
                }
            ],
            "groups": [
                { "uuid": "g1", "name": "Body", "origin": [0, 8, 0], "rotation": [0, 0, 0] }
            ],
            "outliner": [
                { "uuid": "g1", "children": ["e1"] }
            ],
            "textures": [
                {
                    "name": "bison.png",
                    "width": 16,
                    "height": 16,
                    "uv_width": 16,
                    "uv_height": 16,
                    "source": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+X2ZkAAAAASUVORK5CYII="
                }
            ],
            "animations": [
                {
                    "name": "walk",
                    "length": 1.0,
                    "loop": "loop",
                    "animators": {
                        "g1": {
                            "name": "Body",
                            "keyframes": [
                                { "channel": "rotation", "time": 0.0, "data_points": [{ "x": "0", "y": "0", "z": "0" }] },
                                { "channel": "rotation", "time": 0.5, "data_points": [{ "x": "10", "y": "0", "z": "0" }] }
                            ]
                        }
                    }
                }
            ]
        }"#;
        let doc = parse_bbmodel_json(sample).unwrap();
        assert_eq!(doc.name, "bison");
        assert_eq!(doc.bones[0].name, "Body");
        assert_eq!(doc.textures.len(), 1);
        assert!(doc.textures[0].has_embedded_data);
        assert!(!doc.textures[0].png_bytes.is_empty());
        assert_eq!(doc.cuboids[0].texture_index, Some(0));
        assert!(doc.cuboids[0].face_uvs.is_some());
        assert_eq!(doc.animations.len(), 1);
        let (poses, slots) = evaluate_clip_pose(&doc, doc.animations.first(), 0.25);
        let verts = rig_animated_preview_vertices(&doc, &poses, &slots);
        assert_eq!(verts.len(), 36);
        assert_eq!(verts[0].face_index, 0);
        assert_eq!(verts[0].color, [1.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn reads_audio_markers_from_effects_and_sounds() {
        let animators = serde_json::json!({
            "effects": {
                "keyframes": [
                    {"channel": "sound", "time": 0.5, "data_points": [{"effect": "core:step"}]},
                    {"channel": "particle", "time": 0.1, "data_points": [{"effect": "core:dust"}]},
                    {"channel": "sound", "time": 0.1, "data_points": [{"effect": ""}]}
                ]
            }
        });
        let markers = parse_effect_markers(Some(&animators));
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].event, "core:step");
        assert_eq!(markers[0].time_seconds, 0.5);

        let sounds = serde_json::json!([
            {"time": 0.75, "event": "core:step", "intensity": 0.5},
            {"time": 0.25, "event": "core:step"}
        ]);
        let markers = parse_sound_markers(Some(&sounds));
        assert_eq!(markers[0].time_seconds, 0.25);
        assert_eq!(markers[0].intensity, 1.0);
        assert_eq!(markers[1].intensity, 0.5);
    }

    #[test]
    fn parses_rig_json_animations_and_evaluates_stop_motion() {
        let sample = r##"{
            "name": "pilot",
            "bones": [
                { "name": "root", "parent": null, "rest_translation": [0, 0, 0], "rest_rotation": [0, 0, 0, 1], "pivot": [0, 0, 0] }
            ],
            "parts": [
                { "bone": "root", "from": [-0.5, 0, -0.5], "to": [0.5, 1, 0.5], "color": "#FFFFFF" }
            ],
            "stop_motion_slots": [
                {
                    "name": "face",
                    "bone": "root",
                    "frames": [
                        { "parts": [{ "from": [-0.1, 0.5, 0.5], "to": [0.1, 0.6, 0.6], "color": "#000000" }] },
                        { "parts": [{ "from": [-0.1, 0.55, 0.5], "to": [0.1, 0.57, 0.6], "color": "#000000" }] }
                    ]
                }
            ],
            "animations": [
                {
                    "name": "idle",
                    "duration": 2.0,
                    "loop": "loop",
                    "tracks": [
                        {
                            "bone": "root",
                            "rotations": [
                                { "time": 0.0, "deg": [0, 0, 0] },
                                { "time": 1.0, "deg": [0, 90, 0] }
                            ]
                        }
                    ],
                    "stop_motion": [
                        {
                            "slot": "face",
                            "fps": 4.0,
                            "frames": [
                                { "time": 0.0, "frame": 0 },
                                { "time": 0.8, "frame": 1 }
                            ]
                        }
                    ]
                }
            ]
        }"##;
        let doc = parse_rig_json(sample).unwrap();
        let (poses, slots) = evaluate_clip_pose(&doc, doc.animations.first(), 1.0);
        assert!(poses[0].rotation_quat[1].abs() > 0.5);
        assert_eq!(slots[0], 1);
    }
}
