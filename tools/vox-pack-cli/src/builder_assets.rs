use std::borrow::Cow;
use std::collections::HashMap;

use image::ImageFormat;
use serde::Deserialize;
use serde_json::{Map, Value};
use vox_vpack::mesh_builtins::{
    build_builtin_cross, build_builtin_cube, build_builtin_inset_cube, compute_worst_case_tris,
    mesh_is_unit_full_cube, pack_template_triangle, vmesh_parse_bytes,
};
use vox_vpack::texture_animation::{
    TEXTURE_FACE_LAYER_MASK, TextureReference, TextureSheetLayout, is_texture_sheet,
};
use vox_vpack::texture_mips::{flip_rows_rgba, texture_mip_chain_generate};
use vox_vpack::{
    CULL_FACE_NEVER, HeavyTemplate, LightEmitterDefinition, MAX_ASSET_TEXTURE_DIM,
    MAX_TEMPLATE_TRIANGLES, MAX_TEMPLATE_VERTICES, MeshTemplate, NO_TEMPLATE_UV_OFFSET,
    SparseTemplateDescriptor, TEMPLATE_FLAG_FULL_CUBE, TEMPLATE_FLAG_HAS_FLUSH_FACES,
    TEMPLATE_FLAG_HEAVY, TEMPLATE_FLAG_SPARSE_PRESENT, TEMPLATE_FLAG_VMESH, TemplateMeshlet,
    TextureMipChain,
};

use crate::resolver::{ResolvedPack, ResolvedTextureEntry};

pub(crate) const TEXTURE_FACE_TO_SLOT: [usize; 6] = [2, 3, 4, 5, 1, 0];

const TEXTURE_FACE_KEYS: [&str; 6] = ["top", "bottom", "front", "back", "left", "right"];

const FOLIAGE_MESH_RADIUS: f64 = 0.88;
const FOLIAGE_MESH_BOTTOM: f64 = -0.25;
const FOLIAGE_MESH_TOP: f64 = 1.4;
const FOLIAGE_MESH_TOLERANCE: f64 = 1e-6;

pub(crate) struct DecodedTextureLayer {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) rgba_pixels: Vec<u8>,
}

pub(crate) struct BuilderState {
    pub(crate) templates: Vec<MeshTemplate>,
    pub(crate) sparse_descriptors: Vec<SparseTemplateDescriptor>,
    pub(crate) heavy_templates: Vec<HeavyTemplate>,
    pub(crate) meshlets: Vec<TemplateMeshlet>,
    pub(crate) vertices: Vec<[f32; 4]>,
    pub(crate) colors: Vec<u32>,
    pub(crate) triangles: Vec<u32>,
    pub(crate) uvs: Vec<[f32; 2]>,
    pub(crate) sparse_bitmasks: Vec<u32>,
    pub(crate) sparse_palettes: Vec<u32>,
    pub(crate) sparse_colors: Vec<u8>,
    pub(crate) mesh_cache: HashMap<String, u32>,
    pub(crate) mesh_hash_cache: HashMap<u64, u32>,
    pub(crate) emitters: Vec<LightEmitterDefinition>,
    pub(crate) emitter_cache: HashMap<String, u32>,
    pub(crate) texture_layers: Vec<DecodedTextureLayer>,
    pub(crate) texture_hash_cache: HashMap<u64, u32>,
    pub(crate) texture_sheet_cache: HashMap<(u64, TextureSheetLayout), u32>,
    pub(crate) texture_width: usize,
    pub(crate) texture_height: usize,
}

#[derive(Deserialize)]
struct JsonCustomMesh {
    vertices: Vec<[f64; 3]>,
    triangles: Vec<[i64; 3]>,
    #[serde(default)]
    cull_tags: Option<Vec<i64>>,
    #[serde(default)]
    uvs: Option<Vec<[f64; 2]>>,
}

impl BuilderState {
    pub(crate) fn new() -> Self {
        Self {
            templates: vec![MeshTemplate {
                uv_offset: NO_TEMPLATE_UV_OFFSET,
                ..MeshTemplate::default()
            }],
            sparse_descriptors: vec![SparseTemplateDescriptor::default()],
            heavy_templates: Vec::new(),
            meshlets: Vec::new(),
            vertices: Vec::new(),
            colors: Vec::new(),
            triangles: Vec::new(),
            uvs: Vec::new(),
            sparse_bitmasks: Vec::new(),
            sparse_palettes: Vec::new(),
            sparse_colors: Vec::new(),
            mesh_cache: HashMap::new(),
            mesh_hash_cache: HashMap::new(),
            emitters: vec![LightEmitterDefinition::default()],
            emitter_cache: HashMap::new(),
            texture_layers: Vec::new(),
            texture_hash_cache: HashMap::new(),
            texture_sheet_cache: HashMap::new(),
            texture_width: 0,
            texture_height: 0,
        }
    }
}

pub(crate) fn resolve_and_append_mesh(
    state: &mut BuilderState,
    resolved: &ResolvedPack,
    context_label: &str,
    mesh_value: &Value,
) -> Result<u32, String> {
    if let Some(mesh_string) = mesh_value.as_str() {
        if let Some(&cached) = state.mesh_cache.get(mesh_string) {
            return Ok(cached);
        }
        if mesh_string == "builtin:cube" {
            let data = build_builtin_cube();
            let index = append_inline_mesh_data(
                state,
                context_label,
                &data.vertices,
                &data.triangles,
                Some(&data.cull_tags),
                Some(&data.uvs),
            )?;
            state.mesh_cache.insert(mesh_string.to_string(), index);
            return Ok(index);
        }
        if mesh_string == "builtin:cross" {
            let data = build_builtin_cross();
            let index = append_inline_mesh_data(
                state,
                context_label,
                &data.vertices,
                &data.triangles,
                Some(&data.cull_tags),
                Some(&data.uvs),
            )?;
            state.mesh_cache.insert(mesh_string.to_string(), index);
            return Ok(index);
        }

        let mesh_entry = resolved
            .meshes
            .get(mesh_string)
            .ok_or_else(|| format!("{context_label}: malha '{mesh_string}' não encontrada"))?;
        if let Some(&cached_by_hash) = state.mesh_hash_cache.get(&mesh_entry.content_hash) {
            state
                .mesh_cache
                .insert(mesh_string.to_string(), cached_by_hash);
            return Ok(cached_by_hash);
        }

        let index = if mesh_entry.is_vmesh {
            append_vmesh_bytes(state, context_label, &mesh_entry.raw_bytes)?
        } else {
            append_json_mesh_bytes(state, context_label, &mesh_entry.raw_bytes)?
        };
        state.mesh_cache.insert(mesh_string.to_string(), index);
        state
            .mesh_hash_cache
            .insert(mesh_entry.content_hash, index);
        return Ok(index);
    }

    if let Some(mesh_object) = mesh_value.as_object() {
        let builtin_name = mesh_object
            .get("builtin")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{context_label}: objeto 'mesh' deve declarar 'builtin'"))?;
        if builtin_name == "inset_cube" {
            let inset = if let Some(inset_val) = mesh_object.get("inset") {
                let parsed = inset_val.as_f64().ok_or_else(|| {
                    format!("{context_label}: 'mesh.inset' deve estar em [0, 0.5)")
                })?;
                if !(0.0..0.5).contains(&parsed) {
                    return Err(format!("{context_label}: 'mesh.inset' deve estar em [0, 0.5)"));
                }
                parsed
            } else {
                0.0625
            };
            let cache_key = format!("builtin:inset_cube:{inset:.6}");
            if let Some(&cached) = state.mesh_cache.get(&cache_key) {
                return Ok(cached);
            }
            let data = build_builtin_inset_cube(inset);
            let index = append_inline_mesh_data(
                state,
                context_label,
                &data.vertices,
                &data.triangles,
                Some(&data.cull_tags),
                Some(&data.uvs),
            )?;
            state.mesh_cache.insert(cache_key, index);
            return Ok(index);
        }
        return Err(format!(
            "{context_label}: malha builtin desconhecida '{builtin_name}'"
        ));
    }

    Err(format!(
        "{context_label}: campo 'mesh' deve ser string ou objeto builtin"
    ))
}

pub(crate) fn resolve_texture_faces(
    state: &mut BuilderState,
    resolved: &ResolvedPack,
    context_label: &str,
    texture_value: &Value,
) -> Result<[u32; 6], String> {
    let mut faces: [Option<TextureReference>; 6] = Default::default();
    match texture_value.as_object() {
        Some(object) if !is_texture_sheet(object) => {
            validate_texture_object_keys(context_label, object)?;
            let read_face = |key: &str| -> Result<Option<TextureReference>, String> {
                object
                    .get(key)
                    .map(|value| {
                        read_texture_reference(&format!("{context_label}: 'texture.{key}'"), value)
                    })
                    .transpose()
            };
            if let Some(reference) = read_face("all")? {
                faces.fill(Some(reference));
            }
            if let Some(reference) = read_face("sides")? {
                for slot in [0, 1, 4, 5] {
                    faces[slot] = Some(reference.clone());
                }
            }
            for (key, slot) in TEXTURE_FACE_KEYS.into_iter().zip(TEXTURE_FACE_TO_SLOT) {
                if let Some(reference) = read_face(key)? {
                    faces[slot] = Some(reference);
                }
                if faces[slot].is_none() {
                    return Err(format!(
                        "{context_label}: face '{key}' sem textura definida (use 'all', 'sides' ou especifique a face)"
                    ));
                }
            }
        }
        _ => faces.fill(Some(read_texture_reference(
            &format!("{context_label}: 'texture'"),
            texture_value,
        )?)),
    }

    let mut packed_faces = [0u32; 6];
    for (packed_face, reference) in packed_faces.iter_mut().zip(faces.iter().flatten()) {
        *packed_face = resolve_texture_face(state, resolved, context_label, reference)?;
    }
    Ok(packed_faces)
}

pub(crate) fn resolve_and_decode_texture_layer(
    state: &mut BuilderState,
    resolved: &ResolvedPack,
    context_label: &str,
    texture_name: &str,
) -> Result<u32, String> {
    let entry = find_texture(resolved, context_label, texture_name)?;
    if let Some(&cached_layer) = state.texture_hash_cache.get(&entry.content_hash) {
        return Ok(cached_layer);
    }

    let (width, height, rgba_pixels) =
        decode_texture(context_label, texture_name, &entry.png_bytes)?;
    let layer_index = append_texture_layer(
        state,
        context_label,
        texture_name,
        width,
        height,
        rgba_pixels,
    )?;
    state
        .texture_hash_cache
        .insert(entry.content_hash, layer_index);
    Ok(layer_index)
}

pub(crate) fn build_texture_mip_chain(
    state: &BuilderState,
    max_mip_levels: u32,
) -> Result<TextureMipChain, String> {
    let layer_count = state.texture_layers.len() as u32;
    if layer_count == 0 {
        return Err("nenhuma textura referenciada pelos blocos do pack".to_string());
    }
    let width = state.texture_width as u32;
    let height = state.texture_height as u32;
    let layer_bytes = (width as usize) * (height as usize) * 4;
    let mut mip0 = Vec::with_capacity(layer_bytes * (layer_count as usize));
    for layer in &state.texture_layers {
        mip0.extend_from_slice(&enlarged_layer_pixels(layer, state.texture_width));
    }
    Ok(texture_mip_chain_generate(
        &mip0,
        width,
        height,
        layer_count,
        max_mip_levels,
        true,
    ))
}

fn read_texture_reference(field_label: &str, value: &Value) -> Result<TextureReference, String> {
    let reference = TextureReference::from_json(value)
        .map_err(|error| format!("{field_label} inválida: {error}"))?;
    if reference.name.is_empty() {
        return Err(format!("{field_label} vazia"));
    }
    Ok(reference)
}

fn find_texture<'pack>(
    resolved: &'pack ResolvedPack,
    context_label: &str,
    texture_name: &str,
) -> Result<&'pack ResolvedTextureEntry, String> {
    resolved
        .textures
        .get(texture_name)
        .ok_or_else(|| format!("{context_label}: textura '{texture_name}' não encontrada"))
}

fn resolve_texture_face(
    state: &mut BuilderState,
    resolved: &ResolvedPack,
    context_label: &str,
    reference: &TextureReference,
) -> Result<u32, String> {
    let Some(animation) = &reference.animation else {
        return resolve_and_decode_texture_layer(state, resolved, context_label, &reference.name);
    };
    let entry = find_texture(resolved, context_label, &reference.name)?;
    let (width, height, rgba_pixels) =
        decode_texture(context_label, &reference.name, &entry.png_bytes)?;
    let layout = animation
        .layout(width, height)
        .map_err(|error| format!("{context_label}: textura '{}': {error}", reference.name))?;
    let cache_key = (entry.content_hash, layout);
    if let Some(&base_layer) = state.texture_sheet_cache.get(&cache_key) {
        return Ok(animation.pack_face(base_layer, layout.frames));
    }

    let base_layer = state.texture_layers.len() as u32;
    for frame in 0..layout.frames {
        append_texture_layer(
            state,
            context_label,
            &reference.name,
            layout.frame_width,
            layout.frame_height,
            layout.frame_pixels(&rgba_pixels, frame),
        )?;
    }
    state.texture_sheet_cache.insert(cache_key, base_layer);
    Ok(animation.pack_face(base_layer, layout.frames))
}

fn decode_texture(
    context_label: &str,
    texture_name: &str,
    png_bytes: &[u8],
) -> Result<(u32, u32, Vec<u8>), String> {
    let decoded = image::load_from_memory_with_format(png_bytes, ImageFormat::Png)
        .map_err(|error| {
            format!("{context_label}: falha ao decodificar textura '{texture_name}': {error}")
        })?
        .to_rgba8();
    let (width, height) = decoded.dimensions();
    if width == 0 || height == 0 || width > MAX_ASSET_TEXTURE_DIM || height > MAX_ASSET_TEXTURE_DIM
    {
        return Err(format!(
            "{context_label}: dimensões inválidas em '{texture_name}' ({width}x{height})"
        ));
    }
    Ok((width, height, decoded.into_raw()))
}

fn append_texture_layer(
    state: &mut BuilderState,
    context_label: &str,
    texture_name: &str,
    width: u32,
    height: u32,
    mut rgba_pixels: Vec<u8>,
) -> Result<u32, String> {
    let (layer_width, layer_height) = (width as usize, height as usize);
    if state.texture_width == 0 {
        state.texture_width = layer_width;
        state.texture_height = layer_height;
    }
    let same_proportion = state.texture_height * layer_width == layer_height * state.texture_width;
    let fits_current = same_proportion
        && layer_width <= state.texture_width
        && state.texture_width.is_multiple_of(layer_width);
    let extends_current = same_proportion
        && layer_width > state.texture_width
        && layer_width.is_multiple_of(state.texture_width);
    if extends_current {
        state.texture_width = layer_width;
        state.texture_height = layer_height;
    } else if !fits_current {
        return Err(format!(
            "{context_label}: textura '{texture_name}' tem dimensões {width}x{height}, que não são múltiplo inteiro de {}x{}",
            state.texture_width, state.texture_height
        ));
    }

    let layer_index = state.texture_layers.len() as u32;
    if layer_index > TEXTURE_FACE_LAYER_MASK {
        return Err(format!(
            "{context_label}: o pacote passou de {} camadas de textura",
            TEXTURE_FACE_LAYER_MASK + 1
        ));
    }
    flip_rows_rgba(&mut rgba_pixels, layer_width, layer_height);
    state.texture_layers.push(DecodedTextureLayer {
        width: layer_width,
        height: layer_height,
        rgba_pixels,
    });
    Ok(layer_index)
}

fn enlarged_layer_pixels(layer: &DecodedTextureLayer, target_width: usize) -> Cow<'_, [u8]> {
    let factor = target_width / layer.width;
    if factor <= 1 {
        return Cow::Borrowed(&layer.rgba_pixels);
    }
    let mut enlarged = Vec::with_capacity(layer.rgba_pixels.len() * factor * factor);
    for row in 0..layer.height * factor {
        let source_row = row / factor;
        for column in 0..target_width {
            let source = (source_row * layer.width + column / factor) * 4;
            enlarged.extend_from_slice(&layer.rgba_pixels[source..source + 4]);
        }
    }
    Cow::Owned(enlarged)
}

fn vertex_fits_block_or_foliage(vertex: &[f64; 3]) -> bool {
    let inside_block = vertex.iter().all(|value| (0.0..=1.0).contains(value));
    let radius = (vertex[0] - 0.5).hypot(vertex[2] - 0.5);
    inside_block
        || (radius <= FOLIAGE_MESH_RADIUS + FOLIAGE_MESH_TOLERANCE
            && (FOLIAGE_MESH_BOTTOM..=FOLIAGE_MESH_TOP).contains(&vertex[1]))
}

fn validate_texture_object_keys(
    context_label: &str,
    object: &Map<String, Value>,
) -> Result<(), String> {
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "all" | "sides" | "top" | "bottom" | "front" | "back" | "left" | "right"
        ) {
            return Err(format!(
                "{context_label}: chave de textura desconhecida 'texture.{key}'"
            ));
        }
    }
    Ok(())
}

fn append_vmesh_bytes(
    state: &mut BuilderState,
    context_label: &str,
    raw_bytes: &[u8],
) -> Result<u32, String> {
    let source = vmesh_parse_bytes(context_label, raw_bytes)?;
    let mut flags = (source.file_flags & !TEMPLATE_FLAG_HEAVY) | TEMPLATE_FLAG_VMESH;
    if !source.sparse_present {
        flags &= !TEMPLATE_FLAG_SPARSE_PRESENT;
    }

    let template_index = state.templates.len() as u32;
    let sparse_descriptor = if source.sparse_present {
        let descriptor = SparseTemplateDescriptor {
            bitmask_word_offset: state.sparse_bitmasks.len() as u32,
            palette_offset: state.sparse_palettes.len() as u32,
            color_offset: state.sparse_colors.len() as u32,
            palette_count: source.sparse_header.palette_count,
            source_size_x: source.sparse_header.source_size_x,
            source_size_y: source.sparse_header.source_size_y,
            source_size_z: source.sparse_header.source_size_z,
            ..SparseTemplateDescriptor::default()
        };
        state.sparse_bitmasks.extend_from_slice(&source.sparse_bitmask);
        state.sparse_palettes.extend_from_slice(&source.sparse_palette);
        state.sparse_colors.extend_from_slice(&source.sparse_color);
        descriptor
    } else {
        SparseTemplateDescriptor::default()
    };
    state.sparse_descriptors.push(sparse_descriptor);

    let vertex_base = state.vertices.len() as u32;
    let triangle_base = state.triangles.len() as u32;

    if source.meshlets.len() == 1 {
        let meshlet = source.meshlets[0];
        let worst = compute_worst_case_tris(&source.triangles);
        if meshlet.vertex_count <= MAX_TEMPLATE_VERTICES
            && meshlet.triangle_count <= MAX_TEMPLATE_TRIANGLES
            && worst <= MAX_TEMPLATE_TRIANGLES
        {
            state.vertices.extend_from_slice(&source.vertices);
            state.colors.extend_from_slice(&source.colors);
            state.triangles.extend_from_slice(&source.triangles);
            state.templates.push(MeshTemplate {
                vertex_offset: vertex_base,
                vertex_count: meshlet.vertex_count,
                triangle_offset: triangle_base,
                triangle_count: meshlet.triangle_count,
                worst_case_tris: worst,
                flags,
                uv_offset: NO_TEMPLATE_UV_OFFSET,
                heavy_index: 0,
            });
            return Ok(template_index);
        }
    }

    let heavy_index = state.heavy_templates.len() as u32;
    let meshlet_base = state.meshlets.len() as u32;
    state.vertices.extend_from_slice(&source.vertices);
    state.colors.extend_from_slice(&source.colors);
    state.triangles.extend_from_slice(&source.triangles);

    for mut meshlet in source.meshlets {
        meshlet.vertex_offset += vertex_base;
        meshlet.triangle_offset += triangle_base;
        meshlet.uv_offset = NO_TEMPLATE_UV_OFFSET;
        state.meshlets.push(meshlet);
    }

    state.heavy_templates.push(HeavyTemplate {
        meshlet_base,
        meshlet_count: (state.meshlets.len() as u32) - meshlet_base,
        lod_info: 1 << 16,
        lod_error: 0.0,
    });
    state.templates.push(MeshTemplate {
        flags: flags | TEMPLATE_FLAG_HEAVY,
        uv_offset: NO_TEMPLATE_UV_OFFSET,
        heavy_index,
        ..MeshTemplate::default()
    });
    Ok(template_index)
}

fn append_json_mesh_bytes(
    state: &mut BuilderState,
    context_label: &str,
    raw_bytes: &[u8],
) -> Result<u32, String> {
    let mesh: JsonCustomMesh = serde_json::from_slice(raw_bytes)
        .map_err(|error| format!("{context_label}: malha JSON inválida: {error}"))?;
    append_inline_mesh_data(
        state,
        context_label,
        &mesh.vertices,
        &mesh.triangles,
        mesh.cull_tags.as_deref(),
        mesh.uvs.as_deref(),
    )
}

fn append_inline_mesh_data(
    state: &mut BuilderState,
    context_label: &str,
    mesh_vertices: &[[f64; 3]],
    mesh_triangles: &[[i64; 3]],
    cull_tags: Option<&[i64]>,
    mesh_uvs: Option<&[[f64; 2]]>,
) -> Result<u32, String> {
    if mesh_vertices.is_empty() || mesh_vertices.len() > MAX_TEMPLATE_VERTICES as usize {
        return Err(format!(
            "{context_label}: quantidade de vértices inválida ({}, máximo {MAX_TEMPLATE_VERTICES})",
            mesh_vertices.len()
        ));
    }
    if mesh_triangles.is_empty() || mesh_triangles.len() > MAX_TEMPLATE_TRIANGLES as usize {
        return Err(format!(
            "{context_label}: quantidade de triângulos inválida ({}, máximo {MAX_TEMPLATE_TRIANGLES})",
            mesh_triangles.len()
        ));
    }
    for (vertex_index, vertex) in mesh_vertices.iter().enumerate() {
        if !vertex_fits_block_or_foliage(vertex) {
            return Err(format!(
                "{context_label}: vértice {vertex_index} fora de [0,1]³ e da sobra de folhagem (raio {FOLIAGE_MESH_RADIUS}, altura de {FOLIAGE_MESH_BOTTOM} a {FOLIAGE_MESH_TOP})"
            ));
        }
    }
    if let Some(uvs) = mesh_uvs
        && uvs.len() != mesh_vertices.len()
    {
        return Err(format!(
            "{context_label}: {} UVs para {} vértices",
            uvs.len(),
            mesh_vertices.len()
        ));
    }

    let mut packed_triangles = Vec::with_capacity(mesh_triangles.len());
    let mut has_flush_faces = false;
    for (triangle_index, triangle) in mesh_triangles.iter().enumerate() {
        for &index in triangle {
            if index < 0 || index >= mesh_vertices.len() as i64 {
                return Err(format!(
                    "{context_label}: triângulo {triangle_index} índice {index} fora do range"
                ));
            }
        }
        let mut tag = CULL_FACE_NEVER;
        if let Some(tags) = cull_tags {
            if tags.len() != mesh_triangles.len() {
                return Err(format!(
                    "{context_label}: {} cull_tags para {} triângulos",
                    tags.len(),
                    mesh_triangles.len()
                ));
            }
            let raw_tag = tags[triangle_index];
            if (0..=5).contains(&raw_tag) || raw_tag == i64::from(CULL_FACE_NEVER) {
                tag = raw_tag as u32;
            } else {
                return Err(format!("{context_label}: cull_tag inválido {raw_tag}"));
            }
        }
        if tag <= 5 {
            has_flush_faces = true;
        }
        packed_triangles.push(pack_template_triangle(
            triangle[0] as u32,
            triangle[1] as u32,
            triangle[2] as u32,
            tag,
        ));
    }

    let worst = compute_worst_case_tris(&packed_triangles);
    if worst > MAX_TEMPLATE_TRIANGLES {
        return Err(format!(
            "{context_label}: pior caso de {worst} triângulos excede {MAX_TEMPLATE_TRIANGLES}"
        ));
    }

    let uv_offset = if let Some(uvs) = mesh_uvs {
        let base = state.uvs.len() as u32;
        for (uv_index, uv) in uvs.iter().enumerate() {
            if !(0.0..=1.0).contains(&uv[0]) || !(0.0..=1.0).contains(&uv[1]) {
                return Err(format!("{context_label}: UV {uv_index} fora de [0,1]²"));
            }
            state.uvs.push([uv[0] as f32, uv[1] as f32]);
        }
        base
    } else {
        NO_TEMPLATE_UV_OFFSET
    };

    let mut flags = 0u32;
    if has_flush_faces {
        flags |= TEMPLATE_FLAG_HAS_FLUSH_FACES;
    }
    if let Some(tags) = cull_tags
        && mesh_is_unit_full_cube(mesh_vertices, mesh_triangles, tags)
    {
        flags |= TEMPLATE_FLAG_FULL_CUBE;
    }

    let template_index = state.templates.len() as u32;
    state.templates.push(MeshTemplate {
        vertex_offset: state.vertices.len() as u32,
        vertex_count: mesh_vertices.len() as u32,
        triangle_offset: state.triangles.len() as u32,
        triangle_count: packed_triangles.len() as u32,
        worst_case_tris: worst,
        flags,
        uv_offset,
        heavy_index: 0,
    });
    state
        .sparse_descriptors
        .push(SparseTemplateDescriptor::default());

    for vertex in mesh_vertices {
        state
            .vertices
            .push([vertex[0] as f32, vertex[1] as f32, vertex[2] as f32, 0.0]);
        state.colors.push(0);
    }
    state.triangles.extend_from_slice(&packed_triangles);
    Ok(template_index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smaller_textures_grow_by_repeating_pixels() {
        let layer = DecodedTextureLayer {
            width: 2,
            height: 1,
            rgba_pixels: vec![1, 2, 3, 4, 5, 6, 7, 8],
        };
        let row = [1, 2, 3, 4, 1, 2, 3, 4, 5, 6, 7, 8, 5, 6, 7, 8];
        assert_eq!(
            enlarged_layer_pixels(&layer, 4).as_ref(),
            [row, row].concat()
        );
        assert_eq!(enlarged_layer_pixels(&layer, 2).as_ref(), layer.rgba_pixels);
    }

    #[test]
    fn foliage_vertices_may_leave_the_block_only_inside_the_margin() {
        assert!(vertex_fits_block_or_foliage(&[1.0, 1.0, 1.0]));
        assert!(vertex_fits_block_or_foliage(&[1.3, 1.2, 0.5]));
        assert!(!vertex_fits_block_or_foliage(&[1.5, 0.5, 0.5]));
        assert!(!vertex_fits_block_or_foliage(&[0.5, 1.5, 0.5]));
    }
}
