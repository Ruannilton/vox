use std::collections::HashMap;
use std::fs;
use std::path::Path;

use bytemuck::{cast_slice, pod_read_unaligned};
use glam::Vec3;
use tracing::warn;
use vox_vpack::bbmodel::{
    AnimationLoopMode, BoneAnimTrack, BoneKeyframe, MAX_RIG_BONES, MAX_STOPMOTION_SLOTS,
    MobAnimAudioMarker, ParsedAnimationClip, ParsedCuboid, ParsedRigDocument, StopMotionKeyframe, StopMotionTrack,
    cuboid_face_uv_corners, parse_bbmodel_json, parse_rig_json,
};

use crate::voxel_assets::VoxelAssets;
use crate::voxel_types::{
    MOB_MESHLET_MAX_TRIANGLES, MOB_MESHLET_MAX_VERTICES, MOB_MULTI_BONE_ID,
    MOB_TEXTURE_INDEX_NONE, MobArchetypeGpu, MobMeshletHeader, MobPartFrameDesc, MobTextureDesc,
    MobVertex,
};

pub const MOB_BAKER_CACHE_MAGIC: [u8; 4] = *b"MBKE";
pub const MOB_BAKER_CACHE_VERSION: u32 = 5;

#[derive(Clone, Debug)]
pub struct BakedBoneRest {
    pub parent_index: i32,
    pub rest_translation: [f32; 3],
    pub rest_rotation_quat: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct BakedMobArchetype {
    pub name: String,
    pub gpu: MobArchetypeGpu,
    pub bones: Vec<BakedBoneRest>,
    pub bone_names: Vec<String>,
    pub clips: Vec<vox_vpack::bbmodel::ParsedAnimationClip>,
    pub bounds_radius: f32,
}

impl BakedMobArchetype {
    pub fn find_clip_index(&self, name: &str) -> Option<u16> {
        self.clips
            .iter()
            .position(|clip| clip.name == name)
            .map(|idx| idx as u16)
    }

    pub fn find_bone_index(&self, name: &str) -> Option<usize> {
        self.bone_names.iter().position(|n| n == name)
    }
}

#[derive(Clone, Debug, Default)]
pub struct BakedMobAtlas {
    pub archetypes: Vec<BakedMobArchetype>,
    pub archetype_by_name: HashMap<String, u32>,
    pub vertices: Vec<MobVertex>,
    pub triangles: Vec<u32>,
    pub meshlets: Vec<MobMeshletHeader>,
    pub part_frames: Vec<MobPartFrameDesc>,
    pub texture_descs: Vec<MobTextureDesc>,
    pub texture_pixels: Vec<u32>,
    pub content_hash: u64,
}

impl BakedMobAtlas {
    pub fn build_from_assets(assets: &VoxelAssets) -> Self {
        let _zone = vox_tracy::zone_span("mob_baker_load");
        let content_hash = compute_assets_hash(assets);
        let cache_dir = Path::new("cache/mobs");
        if let Some(cached) = Self::try_load_cache(cache_dir, content_hash) {
            return cached;
        }

        let mut atlas = Self {
            content_hash,
            ..Self::default()
        };
        for rig in &assets.mob_rigs {
            match parse_rig_json(&rig.json_source) {
                Ok(doc) => atlas.append_document(&rig.rig_name, &doc),
                Err(error) => warn!("mob_baker: rig '{}' invalido: {}", rig.rig_name, error),
            }
        }
        for model in &assets.blockbench_models {
            match parse_bbmodel_json(&model.json_source) {
                Ok(doc) => atlas.append_document(&model.model_name, &doc),
                Err(error) => warn!("mob_baker: bbmodel '{}' invalido: {}", model.model_name, error),
            }
        }
        atlas.try_save_cache(cache_dir);
        atlas
    }

    pub fn archetype_id(&self, name: &str) -> Option<u32> {
        self.archetype_by_name.get(name).copied()
    }

    pub fn to_cache_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(64);
        bytes.extend_from_slice(&MOB_BAKER_CACHE_MAGIC);
        bytes.extend_from_slice(&MOB_BAKER_CACHE_VERSION.to_le_bytes());
        bytes.extend_from_slice(&self.content_hash.to_le_bytes());
        bytes.extend_from_slice(&(self.archetypes.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(self.vertices.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(self.triangles.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(self.meshlets.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(self.part_frames.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(self.texture_descs.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(self.texture_pixels.len() as u32).to_le_bytes());
        for arch in &self.archetypes {
            let name_bytes = arch.name.as_bytes();
            bytes.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
            bytes.extend_from_slice(name_bytes);
            bytes.extend_from_slice(bytemuck::bytes_of(&arch.gpu));
            bytes.extend_from_slice(&arch.bounds_radius.to_le_bytes());
            bytes.extend_from_slice(&(arch.bones.len() as u32).to_le_bytes());
            for bone in &arch.bones {
                bytes.extend_from_slice(&bone.parent_index.to_le_bytes());
                for v in bone.rest_translation {
                    bytes.extend_from_slice(&v.to_le_bytes());
                }
                for v in bone.rest_rotation_quat {
                    bytes.extend_from_slice(&v.to_le_bytes());
                }
            }
            bytes.extend_from_slice(&(arch.bone_names.len() as u32).to_le_bytes());
            for bone_name in &arch.bone_names {
                write_string(&mut bytes, bone_name);
            }
            bytes.extend_from_slice(&(arch.clips.len() as u32).to_le_bytes());
            for clip in &arch.clips {
                write_string(&mut bytes, &clip.name);
                bytes.extend_from_slice(&clip.duration.to_le_bytes());
                let loop_byte = match clip.loop_mode {
                    AnimationLoopMode::Loop => 0u8,
                    AnimationLoopMode::Once => 1u8,
                    AnimationLoopMode::Hold => 2u8,
                };
                bytes.push(loop_byte);
                bytes.extend_from_slice(&(clip.bone_tracks.len() as u32).to_le_bytes());
                for track in &clip.bone_tracks {
                    bytes.extend_from_slice(&(track.bone_index as u32).to_le_bytes());
                    write_string(&mut bytes, &track.bone_name);
                    write_keyframes(&mut bytes, &track.rotations_deg);
                    write_keyframes(&mut bytes, &track.positions);
                    write_keyframes(&mut bytes, &track.scales);
                }
                bytes.extend_from_slice(&(clip.stop_motion_tracks.len() as u32).to_le_bytes());
                for track in &clip.stop_motion_tracks {
                    bytes.extend_from_slice(&(track.slot_index as u32).to_le_bytes());
                    write_string(&mut bytes, &track.slot_name);
                    bytes.extend_from_slice(&track.fps.to_le_bytes());
                    bytes.extend_from_slice(&(track.keyframes.len() as u32).to_le_bytes());
                    for key in &track.keyframes {
                        bytes.extend_from_slice(&key.time.to_le_bytes());
                        bytes.push(key.frame_index);
                    }
                }
                bytes.extend_from_slice(&(clip.audio_markers.len() as u32).to_le_bytes());
                for marker in &clip.audio_markers {
                    bytes.extend_from_slice(&marker.time_seconds.to_le_bytes());
                    write_string(&mut bytes, &marker.event);
                    bytes.extend_from_slice(&marker.intensity.to_le_bytes());
                }
            }
        }
        bytes.extend_from_slice(cast_slice(&self.vertices));
        bytes.extend_from_slice(cast_slice(&self.triangles));
        bytes.extend_from_slice(cast_slice(&self.meshlets));
        bytes.extend_from_slice(cast_slice(&self.part_frames));
        bytes.extend_from_slice(cast_slice(&self.texture_descs));
        bytes.extend_from_slice(cast_slice(&self.texture_pixels));
        bytes
    }

    pub fn from_cache_bytes(bytes: &[u8], expected_hash: u64) -> Option<Self> {
        let mut cursor = 0usize;
        if bytes.len() < 44 {
            return None;
        }
        if bytes[0..4] != MOB_BAKER_CACHE_MAGIC {
            return None;
        }
        cursor += 4;
        let version = read_u32(bytes, &mut cursor)?;
        if version != MOB_BAKER_CACHE_VERSION {
            return None;
        }
        let content_hash = read_u64(bytes, &mut cursor)?;
        if content_hash != expected_hash {
            return None;
        }
        let arch_count = read_u32(bytes, &mut cursor)? as usize;
        let vertex_count = read_u32(bytes, &mut cursor)? as usize;
        let triangle_count = read_u32(bytes, &mut cursor)? as usize;
        let meshlet_count = read_u32(bytes, &mut cursor)? as usize;
        let part_frame_count = read_u32(bytes, &mut cursor)? as usize;
        let texture_desc_count = read_u32(bytes, &mut cursor)? as usize;
        let texture_pixel_count = read_u32(bytes, &mut cursor)? as usize;

        let mut archetypes = Vec::with_capacity(arch_count);
        let mut archetype_by_name = HashMap::with_capacity(arch_count);
        for index in 0..arch_count {
            let name_len = read_u32(bytes, &mut cursor)? as usize;
            let name_slice = read_slice(bytes, &mut cursor, name_len)?;
            let name = std::str::from_utf8(name_slice).ok()?.to_owned();
            let gpu_bytes = read_slice(bytes, &mut cursor, std::mem::size_of::<MobArchetypeGpu>())?;
            let gpu: MobArchetypeGpu = pod_read_unaligned(gpu_bytes);
            let bounds_radius = f32::from_le_bytes(read_slice(bytes, &mut cursor, 4)?.try_into().ok()?);
            let bone_count = read_u32(bytes, &mut cursor)? as usize;
            let mut bones = Vec::with_capacity(bone_count);
            for _ in 0..bone_count {
                let parent_index = i32::from_le_bytes(read_slice(bytes, &mut cursor, 4)?.try_into().ok()?);
                let rest_translation = [
                    read_f32(bytes, &mut cursor)?,
                    read_f32(bytes, &mut cursor)?,
                    read_f32(bytes, &mut cursor)?,
                ];
                let rest_rotation_quat = [
                    read_f32(bytes, &mut cursor)?,
                    read_f32(bytes, &mut cursor)?,
                    read_f32(bytes, &mut cursor)?,
                    read_f32(bytes, &mut cursor)?,
                ];
                bones.push(BakedBoneRest {
                    parent_index,
                    rest_translation,
                    rest_rotation_quat,
                });
            }
            let bone_name_count = read_u32(bytes, &mut cursor)? as usize;
            let mut bone_names = Vec::with_capacity(bone_name_count);
            for _ in 0..bone_name_count {
                bone_names.push(read_string(bytes, &mut cursor)?);
            }
            let clip_count = read_u32(bytes, &mut cursor)? as usize;
            let mut clips = Vec::with_capacity(clip_count);
            for _ in 0..clip_count {
                let clip_name = read_string(bytes, &mut cursor)?;
                let duration = read_f32(bytes, &mut cursor)?;
                let loop_mode = match read_slice(bytes, &mut cursor, 1)?[0] {
                    1 => AnimationLoopMode::Once,
                    2 => AnimationLoopMode::Hold,
                    _ => AnimationLoopMode::Loop,
                };
                let bone_track_count = read_u32(bytes, &mut cursor)? as usize;
                let mut bone_tracks = Vec::with_capacity(bone_track_count);
                for _ in 0..bone_track_count {
                    let bone_index = read_u32(bytes, &mut cursor)? as usize;
                    let bone_name = read_string(bytes, &mut cursor)?;
                    let rotations_deg = read_keyframes(bytes, &mut cursor)?;
                    let positions = read_keyframes(bytes, &mut cursor)?;
                    let scales = read_keyframes(bytes, &mut cursor)?;
                    bone_tracks.push(BoneAnimTrack {
                        bone_index,
                        bone_name,
                        rotations_deg,
                        positions,
                        scales,
                    });
                }
                let sm_track_count = read_u32(bytes, &mut cursor)? as usize;
                let mut stop_motion_tracks = Vec::with_capacity(sm_track_count);
                for _ in 0..sm_track_count {
                    let slot_index = read_u32(bytes, &mut cursor)? as usize;
                    let slot_name = read_string(bytes, &mut cursor)?;
                    let fps = read_f32(bytes, &mut cursor)?;
                    let kf_count = read_u32(bytes, &mut cursor)? as usize;
                    let mut keyframes = Vec::with_capacity(kf_count);
                    for _ in 0..kf_count {
                        let time = read_f32(bytes, &mut cursor)?;
                        let frame_index = read_slice(bytes, &mut cursor, 1)?[0];
                        keyframes.push(StopMotionKeyframe { time, frame_index });
                    }
                    stop_motion_tracks.push(StopMotionTrack {
                        slot_index,
                        slot_name,
                        fps,
                        keyframes,
                    });
                }
                let audio_marker_count = read_u32(bytes, &mut cursor)?;
                let mut audio_markers = Vec::new();
                for _ in 0..audio_marker_count {
                    audio_markers.push(MobAnimAudioMarker {
                        time_seconds: read_f32(bytes, &mut cursor)?,
                        event: read_string(bytes, &mut cursor)?,
                        intensity: read_f32(bytes, &mut cursor)?,
                    });
                }
                clips.push(ParsedAnimationClip {
                    name: clip_name,
                    duration,
                    loop_mode,
                    bone_tracks,
                    stop_motion_tracks,
                    audio_markers,
                });
            }
            archetype_by_name.insert(name.clone(), index as u32);
            archetypes.push(BakedMobArchetype {
                name,
                gpu,
                bones,
                bone_names,
                clips,
                bounds_radius,
            });
        }

        let vertices = read_pod_vec::<MobVertex>(bytes, &mut cursor, vertex_count)?;
        let triangles = read_pod_vec::<u32>(bytes, &mut cursor, triangle_count)?;
        let meshlets = read_pod_vec::<MobMeshletHeader>(bytes, &mut cursor, meshlet_count)?;
        let part_frames = read_pod_vec::<MobPartFrameDesc>(bytes, &mut cursor, part_frame_count)?;
        let texture_descs = read_pod_vec::<MobTextureDesc>(bytes, &mut cursor, texture_desc_count)?;
        let texture_pixels = read_pod_vec::<u32>(bytes, &mut cursor, texture_pixel_count)?;

        Some(Self {
            archetypes,
            archetype_by_name,
            vertices,
            triangles,
            meshlets,
            part_frames,
            texture_descs,
            texture_pixels,
            content_hash,
        })
    }

    fn append_document(&mut self, name: &str, doc: &ParsedRigDocument) {
        if doc.bones.len() > MAX_RIG_BONES {
            warn!("mob_baker: '{}' excede limite de ossos ({})", name, doc.bones.len());
            return;
        }
        if doc.stop_motion_slots.len() > MAX_STOPMOTION_SLOTS {
            warn!("mob_baker: '{}' excede limite de slots stop-motion ({})", name, doc.stop_motion_slots.len());
            return;
        }
        let Some((sorted_bones, old_to_new)) = topological_sort_bones(doc) else {
            warn!("mob_baker: '{}' possui ciclo na hierarquia de ossos", name);
            return;
        };

        let arch_id = self.archetypes.len() as u32;
        let rigid_meshlet_offset = self.meshlets.len() as u32;

        let mut sorted_cuboids: Vec<(usize, &ParsedCuboid)> = doc
            .cuboids
            .iter()
            .map(|cuboid| {
                let remapped = old_to_new.get(cuboid.bone_index).copied().unwrap_or(0);
                (remapped, cuboid)
            })
            .collect();
        sorted_cuboids.sort_by_key(|(bone_index, _)| *bone_index);

        let mut local_to_global_textures = Vec::with_capacity(doc.textures.len());
        for tex in &doc.textures {
            if tex.png_bytes.is_empty() {
                local_to_global_textures.push(None);
                continue;
            }
            match image::load_from_memory(&tex.png_bytes) {
                Ok(decoded) => {
                    let rgba = decoded.to_rgba8();
                    let (width, height) = rgba.dimensions();
                    if width == 0 || height == 0 {
                        local_to_global_textures.push(None);
                        continue;
                    }
                    let pixel_offset = self.texture_pixels.len() as u32;
                    for chunk in rgba.as_raw().chunks_exact(4) {
                        self.texture_pixels.push(u32::from_le_bytes([
                            chunk[0], chunk[1], chunk[2], chunk[3],
                        ]));
                    }
                    let global_index = self.texture_descs.len() as u32;
                    self.texture_descs.push(MobTextureDesc {
                        width,
                        height,
                        pixel_offset,
                        flags: 0,
                    });
                    local_to_global_textures.push(Some(global_index));
                }
                Err(error) => {
                    warn!(
                        "mob_baker: '{}' falha ao decodificar textura '{}': {}",
                        name, tex.name, error
                    );
                    local_to_global_textures.push(None);
                }
            }
        }

        let mut max_radius = 0.5f32;
        for (bone_index, cuboid) in sorted_cuboids {
            let radius = append_cuboid_meshlet(
                &mut self.vertices,
                &mut self.triangles,
                &mut self.meshlets,
                bone_index,
                cuboid,
                &local_to_global_textures,
            );
            max_radius = max_radius.max(radius);
        }
        let rigid_meshlet_count = (self.meshlets.len() as u32).saturating_sub(rigid_meshlet_offset);

        let mut bone_names = vec![String::new(); doc.bones.len()];
        for (old_idx, bone) in doc.bones.iter().enumerate() {
            if let Some(&new_idx) = old_to_new.get(old_idx) {
                bone_names[new_idx] = bone.name.clone();
            }
        }
        let mut clips = doc.animations.clone();
        for clip in &mut clips {
            for track in &mut clip.bone_tracks {
                if let Some(&new_idx) = old_to_new.get(track.bone_index) {
                    track.bone_index = new_idx;
                }
            }
        }

        let stopmotion_slot_offset = self.part_frames.len() as u32;
        let stopmotion_slot_count = doc.stop_motion_slots.len() as u32;
        for _ in 0..stopmotion_slot_count {
            self.part_frames.push(MobPartFrameDesc::default());
        }
        for (slot_i, slot) in doc.stop_motion_slots.iter().enumerate() {
            let slot_bone_index = old_to_new.get(slot.bone_index).copied().unwrap_or(0);
            let frame_table_offset = self.part_frames.len() as u32;
            for frame in &slot.frames {
                let first_meshlet = self.meshlets.len() as u32;
                let mut frame_radius = 0.1f32;
                for cuboid in &frame.cuboids {
                    let r = append_cuboid_meshlet(
                        &mut self.vertices,
                        &mut self.triangles,
                        &mut self.meshlets,
                        slot_bone_index,
                        cuboid,
                        &local_to_global_textures,
                    );
                    frame_radius = frame_radius.max(r);
                }
                let meshlet_count = (self.meshlets.len() as u32).saturating_sub(first_meshlet);
                self.part_frames.push(MobPartFrameDesc {
                    first_meshlet,
                    meshlet_count,
                    bone_id: slot_bone_index as u32,
                    flags: 0,
                    bounds_center: [0.0; 3],
                    bounds_radius: frame_radius,
                });
            }
            self.part_frames[stopmotion_slot_offset as usize + slot_i] = MobPartFrameDesc {
                first_meshlet: frame_table_offset,
                meshlet_count: slot.frames.len() as u32,
                bone_id: slot_bone_index as u32,
                flags: 1,
                bounds_center: [0.0; 3],
                bounds_radius: 0.0,
            };
        }

        let gpu = MobArchetypeGpu {
            rigid_meshlet_offset,
            rigid_meshlet_count,
            stopmotion_slot_offset,
            stopmotion_slot_count,
            bone_count: sorted_bones.len() as u32,
            flags: 0,
            reserved: [0; 2],
        };
        self.archetype_by_name.insert(name.to_owned(), arch_id);
        self.archetypes.push(BakedMobArchetype {
            name: name.to_owned(),
            gpu,
            bones: sorted_bones,
            bone_names,
            clips,
            bounds_radius: max_radius,
        });
    }

    fn try_load_cache(dir: &Path, expected_hash: u64) -> Option<Self> {
        let path = dir.join(format!("mobs_{expected_hash:016x}.mbake"));
        let bytes = fs::read(path).ok()?;
        Self::from_cache_bytes(&bytes, expected_hash)
    }

    fn try_save_cache(&self, dir: &Path) {
        if fs::create_dir_all(dir).is_ok() {
            let final_path = dir.join(format!("mobs_{:016x}.mbake", self.content_hash));
            let temp_path = dir.join(format!("mobs_{:016x}.mbake.tmp", self.content_hash));
            let bytes = self.to_cache_bytes();
            if fs::write(&temp_path, bytes).is_ok() {
                let _ = fs::rename(&temp_path, &final_path);
            }
        }
    }
}

fn compute_assets_hash(assets: &VoxelAssets) -> u64 {
    let mut hasher = 0xCBF2_9CE4_8422_2325u64;
    for rig in &assets.mob_rigs {
        hasher = fnv1a_update(hasher, rig.rig_name.as_bytes());
        hasher = fnv1a_update(hasher, rig.json_source.as_bytes());
    }
    for model in &assets.blockbench_models {
        hasher = fnv1a_update(hasher, model.model_name.as_bytes());
        hasher = fnv1a_update(hasher, model.json_source.as_bytes());
    }
    hasher
}

fn topological_sort_bones(doc: &ParsedRigDocument) -> Option<(Vec<BakedBoneRest>, Vec<usize>)> {
    let count = doc.bones.len();
    let mut visited = vec![0u8; count];
    let mut order = Vec::with_capacity(count);

    fn visit(
        idx: usize,
        doc: &ParsedRigDocument,
        visited: &mut [u8],
        order: &mut Vec<usize>,
    ) -> bool {
        if visited[idx] == 2 {
            return true;
        }
        if visited[idx] == 1 {
            return false;
        }
        visited[idx] = 1;
        let parent = doc.bones[idx].parent_index;
        if parent >= 0 && (parent as usize) < doc.bones.len() && !visit(parent as usize, doc, visited, order) {
            return false;
        }
        visited[idx] = 2;
        order.push(idx);
        true
    }

    for idx in 0..count {
        if !visit(idx, doc, &mut visited, &mut order) {
            return None;
        }
    }

    let mut old_to_new = vec![0usize; count];
    for (new_idx, &old_idx) in order.iter().enumerate() {
        old_to_new[old_idx] = new_idx;
    }

    let mut sorted = Vec::with_capacity(count);
    for &old_idx in &order {
        let bone = &doc.bones[old_idx];
        let parent_index = if bone.parent_index >= 0 && (bone.parent_index as usize) < count {
            old_to_new[bone.parent_index as usize] as i32
        } else {
            -1
        };
        sorted.push(BakedBoneRest {
            parent_index,
            rest_translation: bone.rest_translation,
            rest_rotation_quat: bone.rest_rotation_quat,
        });
    }
    Some((sorted, old_to_new))
}

fn read_slice<'a>(bytes: &'a [u8], cursor: &mut usize, len: usize) -> Option<&'a [u8]> {
    let end = cursor.checked_add(len)?;
    if end > bytes.len() {
        return None;
    }
    let slice = &bytes[*cursor..end];
    *cursor = end;
    Some(slice)
}

fn read_u32(bytes: &[u8], cursor: &mut usize) -> Option<u32> {
    Some(u32::from_le_bytes(read_slice(bytes, cursor, 4)?.try_into().ok()?))
}

fn read_u64(bytes: &[u8], cursor: &mut usize) -> Option<u64> {
    Some(u64::from_le_bytes(read_slice(bytes, cursor, 8)?.try_into().ok()?))
}

fn read_f32(bytes: &[u8], cursor: &mut usize) -> Option<f32> {
    Some(f32::from_le_bytes(read_slice(bytes, cursor, 4)?.try_into().ok()?))
}

fn write_string(bytes: &mut Vec<u8>, value: &str) {
    let raw = value.as_bytes();
    bytes.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    bytes.extend_from_slice(raw);
}

fn read_string(bytes: &[u8], cursor: &mut usize) -> Option<String> {
    let len = read_u32(bytes, cursor)? as usize;
    let slice = read_slice(bytes, cursor, len)?;
    std::str::from_utf8(slice).ok().map(str::to_owned)
}

fn write_keyframes(bytes: &mut Vec<u8>, keys: &[BoneKeyframe]) {
    bytes.extend_from_slice(&(keys.len() as u32).to_le_bytes());
    for key in keys {
        bytes.extend_from_slice(&key.time.to_le_bytes());
        for component in key.value {
            bytes.extend_from_slice(&component.to_le_bytes());
        }
    }
}

fn read_keyframes(bytes: &[u8], cursor: &mut usize) -> Option<Vec<BoneKeyframe>> {
    let count = read_u32(bytes, cursor)? as usize;
    let mut keys = Vec::with_capacity(count);
    for _ in 0..count {
        let time = read_f32(bytes, cursor)?;
        let value = [
            read_f32(bytes, cursor)?,
            read_f32(bytes, cursor)?,
            read_f32(bytes, cursor)?,
        ];
        keys.push(BoneKeyframe { time, value });
    }
    Some(keys)
}

fn read_pod_vec<T: bytemuck::Pod>(bytes: &[u8], cursor: &mut usize, count: usize) -> Option<Vec<T>> {
    let byte_len = count.checked_mul(std::mem::size_of::<T>())?;
    let slice = read_slice(bytes, cursor, byte_len)?;
    let mut out = vec![T::zeroed(); count];
    if byte_len > 0 {
        bytemuck::cast_slice_mut::<T, u8>(&mut out).copy_from_slice(slice);
    }
    Some(out)
}

fn append_cuboid_meshlet(
    vertices: &mut Vec<MobVertex>,
    triangles: &mut Vec<u32>,
    meshlets: &mut Vec<MobMeshletHeader>,
    bone_index: usize,
    cuboid: &ParsedCuboid,
    local_to_global_textures: &[Option<u32>],
) -> f32 {
    let vertex_offset = vertices.len() as u32;
    let triangle_offset = triangles.len() as u32;

    let min = Vec3::new(
        cuboid.from[0].min(cuboid.to[0]),
        cuboid.from[1].min(cuboid.to[1]),
        cuboid.from[2].min(cuboid.to[2]),
    );
    let max = Vec3::new(
        cuboid.from[0].max(cuboid.to[0]),
        cuboid.from[1].max(cuboid.to[1]),
        cuboid.from[2].max(cuboid.to[2]),
    );
    let center = (min + max) * 0.5;
    let radius = (max - center).length();

    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [1.0, 0.0, 0.0],
            [
                [max.x, min.y, min.z],
                [max.x, min.y, max.z],
                [max.x, max.y, max.z],
                [max.x, max.y, min.z],
            ],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [min.x, min.y, max.z],
                [min.x, min.y, min.z],
                [min.x, max.y, min.z],
                [min.x, max.y, max.z],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [
                [min.x, max.y, max.z],
                [max.x, max.y, max.z],
                [max.x, max.y, min.z],
                [min.x, max.y, min.z],
            ],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [min.x, min.y, min.z],
                [max.x, min.y, min.z],
                [max.x, min.y, max.z],
                [min.x, min.y, max.z],
            ],
        ),
        (
            [0.0, 0.0, 1.0],
            [
                [min.x, min.y, max.z],
                [max.x, min.y, max.z],
                [max.x, max.y, max.z],
                [min.x, max.y, max.z],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [max.x, min.y, min.z],
                [min.x, min.y, min.z],
                [min.x, max.y, min.z],
                [max.x, max.y, min.z],
            ],
        ),
    ];

    for (face_idx, (normal, corners)) in faces.iter().enumerate() {
        let base = (face_idx * 4) as u32;
        let resolved_texture = if cuboid.face_uvs.is_some() {
            cuboid.face_textures[face_idx]
                .or(cuboid.texture_index)
                .and_then(|local_idx| local_to_global_textures.get(local_idx).copied().flatten())
        } else {
            None
        };
        let (texture_index, uv_corners, color_rgba) = match (resolved_texture, cuboid.face_uvs) {
            (Some(global_idx), Some(uvs)) => (
                global_idx,
                cuboid_face_uv_corners(face_idx, uvs[face_idx], cuboid.face_uv_rotations[face_idx]),
                0xFFFF_FFFF,
            ),
            _ => (MOB_TEXTURE_INDEX_NONE, [[0.0, 0.0]; 4], cuboid.color_rgba),
        };
        for (corner_idx, &pos) in corners.iter().enumerate() {
            vertices.push(MobVertex {
                position: pos,
                bone_id: bone_index as u32,
                normal: *normal,
                color_rgba,
                uv: uv_corners[corner_idx],
                texture_index,
                reserved: 0,
            });
        }
        triangles.push(base | ((base + 1) << 8) | ((base + 2) << 16));
        triangles.push(base | ((base + 2) << 8) | ((base + 3) << 16));
    }

    let vertex_count = 24u16.min(MOB_MESHLET_MAX_VERTICES as u16);
    let triangle_count = 12u16.min(MOB_MESHLET_MAX_TRIANGLES as u16);
    let single_bone_id = if bone_index < MOB_MULTI_BONE_ID as usize {
        bone_index as u32
    } else {
        MOB_MULTI_BONE_ID
    };

    meshlets.push(MobMeshletHeader {
        vertex_offset,
        triangle_offset,
        vertex_count,
        triangle_count,
        single_bone_id,
        bounds_center: center.to_array(),
        bounds_radius: radius,
    });
    radius
}

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bakes_rig_json_into_single_bone_meshlets_within_budget() {
        let sample = r##"{
            "name": "pilot",
            "bones": [
                { "name": "body", "parent": null, "rest_translation": [0, 0.5, 0], "rest_rotation": [0,0,0,1], "pivot": [0,0,0] },
                { "name": "head", "parent": "body", "rest_translation": [0, 0.3, 0.4], "rest_rotation": [0,0,0,1], "pivot": [0,0,0] }
            ],
            "parts": [
                { "bone": "body", "from": [-0.3, -0.2, -0.4], "to": [0.3, 0.2, 0.4], "color": "#FFFFFF" },
                { "bone": "head", "from": [-0.2, -0.2, -0.2], "to": [0.2, 0.2, 0.2], "color": "#CCCCCC" }
            ]
        }"##;
        let doc = parse_rig_json(sample).unwrap();
        let mut atlas = BakedMobAtlas::default();
        atlas.append_document("core:pilot", &doc);
        assert_eq!(atlas.archetypes.len(), 1);
        assert_eq!(atlas.meshlets.len(), 2);
        assert!(atlas.meshlets[0].vertex_count <= MOB_MESHLET_MAX_VERTICES as u16);
        assert!(atlas.meshlets[0].triangle_count <= MOB_MESHLET_MAX_TRIANGLES as u16);
        assert_eq!(atlas.meshlets[0].single_bone_id, 0);
        assert_eq!(atlas.meshlets[1].single_bone_id, 1);
    }

    #[test]
    fn cache_v3_roundtrip_preserves_clips_bone_names_and_stopmotion_slots() {
        let sample = r##"{
            "name": "pilot",
            "bones": [
                { "name": "body", "parent": null, "rest_translation": [0, 0.5, 0], "rest_rotation": [0,0,0,1], "pivot": [0,0,0] },
                { "name": "head", "parent": "body", "rest_translation": [0, 0.3, 0.4], "rest_rotation": [0,0,0,1], "pivot": [0,0,0] }
            ],
            "parts": [
                { "bone": "body", "from": [-0.3, -0.2, -0.4], "to": [0.3, 0.2, 0.4], "color": "#FFFFFF" }
            ],
            "stop_motion_slots": [
                {
                    "name": "face_expr",
                    "bone": "head",
                    "frames": [
                        { "parts": [{ "from": [-0.1, 0.0, 0.2], "to": [0.1, 0.1, 0.25], "color": "#222222" }] },
                        { "parts": [{ "from": [-0.1, 0.04, 0.2], "to": [0.1, 0.06, 0.25], "color": "#222222" }] }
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
                            "bone": "head",
                            "rotations": [
                                { "time": 0.0, "deg": [0, 0, 0] },
                                { "time": 1.0, "deg": [5, 0, 0] }
                            ]
                        }
                    ],
                    "stop_motion": [
                        {
                            "slot": "face_expr",
                            "fps": 8.0,
                            "frames": [
                                { "time": 0.0, "frame": 0 },
                                { "time": 1.0, "frame": 1 }
                            ]
                        }
                    ]
                }
            ]
        }"##;
        let doc = parse_rig_json(sample).unwrap();
        let mut atlas = BakedMobAtlas {
            content_hash: 0x1234_5678_9ABC_DEF0,
            ..BakedMobAtlas::default()
        };
        atlas.append_document("core:pilot", &doc);
        let bytes = atlas.to_cache_bytes();
        let loaded = BakedMobAtlas::from_cache_bytes(&bytes, atlas.content_hash).unwrap();
        assert_eq!(loaded.archetypes.len(), 1);
        assert_eq!(loaded.archetypes[0].bone_names, vec!["body", "head"]);
        assert_eq!(loaded.archetypes[0].clips.len(), 1);
        assert_eq!(loaded.archetypes[0].clips[0].name, "idle");
        assert_eq!(loaded.archetypes[0].clips[0].bone_tracks.len(), 1);
        assert_eq!(loaded.archetypes[0].clips[0].stop_motion_tracks.len(), 1);
        assert_eq!(loaded.part_frames.len(), 3);
        assert_eq!(loaded.part_frames[0].flags, 1);
        assert_eq!(loaded.part_frames[0].meshlet_count, 2);
        assert!(loaded.vertices.iter().all(|v| v.texture_index == MOB_TEXTURE_INDEX_NONE));
    }

    #[test]
    fn bakes_real_bison_bbmodel_with_embedded_texture_and_cache_v4_roundtrip() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../mods/core/mobs/models/bison.bbmodel");
        let json = fs::read_to_string(&path).expect("bison.bbmodel ausente");
        let doc = parse_bbmodel_json(&json).expect("bison.bbmodel invalido");
        let mut atlas = BakedMobAtlas {
            content_hash: 0xB150_4000_0000_0004,
            ..BakedMobAtlas::default()
        };
        atlas.append_document("core:bison", &doc);
        assert_eq!(atlas.texture_descs.len(), 1);
        assert_eq!(atlas.texture_descs[0].width, 128);
        assert_eq!(atlas.texture_descs[0].height, 128);
        assert_eq!(atlas.texture_pixels.len(), 128 * 128);
        assert!(atlas.vertices.iter().any(|v| v.texture_index == 0));
        assert!(
            atlas
                .vertices
                .iter()
                .filter(|v| v.texture_index == 0)
                .all(|v| (0.0..=1.0).contains(&v.uv[0]) && (0.0..=1.0).contains(&v.uv[1]))
        );
        let bytes = atlas.to_cache_bytes();
        let loaded = BakedMobAtlas::from_cache_bytes(&bytes, atlas.content_hash).unwrap();
        assert_eq!(loaded.texture_descs.len(), 1);
        assert_eq!(loaded.texture_pixels.len(), 128 * 128);
        assert_eq!(loaded.vertices.len(), atlas.vertices.len());
    }
}
