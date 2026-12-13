use core::mem::size_of;

use bytemuck::{Pod, Zeroable};
use thiserror::Error;

use crate::types::{HeavyTemplate, TemplateMeshlet, VMESH_MAGIC};

pub const VMESH_HEADER_BYTES: usize = 32;
pub const VMESH_MIN_VERSION: u32 = 2;
pub const VMESH_MAX_VERSION: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct VmeshHeader {
    pub magic: [u8; 4],
    pub version: u32,
    pub lod_count: u32,
    pub meshlet_count: u32,
    pub vertex_count: u32,
    pub triangle_count: u32,
    pub flags: u32,
    pub reserved: u32,
}

#[derive(Clone, Debug)]
pub struct VmeshData {
    pub header: VmeshHeader,
    pub lods: Vec<HeavyTemplate>,
    pub meshlets: Vec<TemplateMeshlet>,
    pub vertices: Vec<[f32; 4]>,
    pub colors: Vec<u32>,
    pub triangles: Vec<u32>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct PreviewVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    pub face_index: u32,
}

#[derive(Debug, Error)]
pub enum VmeshError {
    #[error("arquivo .vmesh truncado")]
    Truncated,
    #[error("magic .vmesh invalido")]
    InvalidMagic,
    #[error("versao .vmesh nao suportada: {0}")]
    UnsupportedVersion(u32),
    #[error("tamanho insuficiente para secao {0}")]
    SectionOutOfBounds(&'static str),
}

pub fn parse_vmesh(bytes: &[u8]) -> Result<VmeshData, VmeshError> {
    if bytes.len() < VMESH_HEADER_BYTES {
        return Err(VmeshError::Truncated);
    }
    let header: VmeshHeader = bytemuck::pod_read_unaligned(&bytes[0..VMESH_HEADER_BYTES]);
    if header.magic != VMESH_MAGIC {
        return Err(VmeshError::InvalidMagic);
    }
    if header.version < VMESH_MIN_VERSION || header.version > VMESH_MAX_VERSION {
        return Err(VmeshError::UnsupportedVersion(header.version));
    }

    let mut cursor = VMESH_HEADER_BYTES;
    let lods =
        read_pod_vec::<HeavyTemplate>(bytes, &mut cursor, header.lod_count as usize, "lods")?;
    let meshlets = read_pod_vec::<TemplateMeshlet>(
        bytes,
        &mut cursor,
        header.meshlet_count as usize,
        "meshlets",
    )?;
    let vertices =
        read_pod_vec::<[f32; 4]>(bytes, &mut cursor, header.vertex_count as usize, "vertices")?;
    let colors = read_pod_vec::<u32>(bytes, &mut cursor, header.vertex_count as usize, "colors")?;
    let triangles = read_pod_vec::<u32>(
        bytes,
        &mut cursor,
        header.triangle_count as usize,
        "triangles",
    )?;

    Ok(VmeshData {
        header,
        lods,
        meshlets,
        vertices,
        colors,
        triangles,
    })
}

pub fn vmesh_lod0_preview_vertices(vmesh: &VmeshData) -> Vec<PreviewVertex> {
    let mut output = Vec::new();
    let meshlet_range = if let Some(lod0) = vmesh.lods.first() {
        let start = lod0.meshlet_base as usize;
        let end = start
            .saturating_add(lod0.meshlet_count as usize)
            .min(vmesh.meshlets.len());
        start..end
    } else {
        0..vmesh.meshlets.len()
    };

    for meshlet in &vmesh.meshlets[meshlet_range] {
        let vertex_base = meshlet.vertex_offset as usize;
        let triangle_base = meshlet.triangle_offset as usize;
        let triangle_count = meshlet.triangle_count as usize;
        for triangle_offset in 0..triangle_count {
            let Some(&packed) = vmesh.triangles.get(triangle_base + triangle_offset) else {
                continue;
            };
            let local_i0 = (packed & 0xFF) as usize;
            let local_i1 = ((packed >> 8) & 0xFF) as usize;
            let local_i2 = ((packed >> 16) & 0xFF) as usize;
            let idx0 = vertex_base + local_i0;
            let idx1 = vertex_base + local_i1;
            let idx2 = vertex_base + local_i2;
            let (Some(v0), Some(v1), Some(v2)) = (
                vmesh.vertices.get(idx0),
                vmesh.vertices.get(idx1),
                vmesh.vertices.get(idx2),
            ) else {
                continue;
            };
            let p0 = [v0[0], v0[1], v0[2]];
            let p1 = [v1[0], v1[1], v1[2]];
            let p2 = [v2[0], v2[1], v2[2]];
            let normal = compute_triangle_normal(p0, p1, p2);
            let c0 = unpack_rgba8(vmesh.colors.get(idx0).copied().unwrap_or(0xFFFF_FFFF));
            let c1 = unpack_rgba8(vmesh.colors.get(idx1).copied().unwrap_or(0xFFFF_FFFF));
            let c2 = unpack_rgba8(vmesh.colors.get(idx2).copied().unwrap_or(0xFFFF_FFFF));

            output.push(PreviewVertex {
                position: p0,
                normal,
                uv: [0.0, 0.0],
                color: c0,
                face_index: 6,
            });
            output.push(PreviewVertex {
                position: p1,
                normal,
                uv: [0.0, 0.0],
                color: c1,
                face_index: 6,
            });
            output.push(PreviewVertex {
                position: p2,
                normal,
                uv: [0.0, 0.0],
                color: c2,
                face_index: 6,
            });
        }
    }
    output
}

pub fn builtin_cube_preview_vertices() -> Vec<PreviewVertex> {
    builtin_box_preview_vertices([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])
}

pub fn builtin_inset_cube_preview_vertices(inset: f32) -> Vec<PreviewVertex> {
    let clamped = inset.clamp(0.0, 0.49);
    builtin_box_preview_vertices([clamped, 0.0, clamped], [1.0 - clamped, 1.0, 1.0 - clamped])
}

pub fn builtin_cross_preview_vertices() -> Vec<PreviewVertex> {
    let mut vertices = Vec::with_capacity(24);
    let white = [1.0, 1.0, 1.0, 1.0];
    let diag_normal_a = [0.707_106_77, 0.0, 0.707_106_77];
    let diag_normal_b = [0.707_106_77, 0.0, -0.707_106_77];

    push_quad(
        &mut vertices,
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 0.0],
        ],
        diag_normal_a,
        white,
        0,
    );
    push_quad(
        &mut vertices,
        [
            [1.0, 0.0, 1.0],
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 1.0],
        ],
        [-diag_normal_a[0], 0.0, -diag_normal_a[2]],
        white,
        0,
    );
    push_quad(
        &mut vertices,
        [
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 1.0],
        ],
        diag_normal_b,
        white,
        0,
    );
    push_quad(
        &mut vertices,
        [
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 1.0, 1.0],
            [1.0, 1.0, 0.0],
        ],
        [-diag_normal_b[0], 0.0, -diag_normal_b[2]],
        white,
        0,
    );
    vertices
}

fn builtin_box_preview_vertices(min_corner: [f32; 3], max_corner: [f32; 3]) -> Vec<PreviewVertex> {
    let [x0, y0, z0] = min_corner;
    let [x1, y1, z1] = max_corner;
    let white = [1.0, 1.0, 1.0, 1.0];
    let mut vertices = Vec::with_capacity(36);

    push_quad(
        &mut vertices,
        [[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]],
        [1.0, 0.0, 0.0],
        white,
        0,
    );
    push_quad(
        &mut vertices,
        [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
        [-1.0, 0.0, 0.0],
        white,
        1,
    );
    push_quad(
        &mut vertices,
        [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]],
        [0.0, 1.0, 0.0],
        white,
        2,
    );
    push_quad(
        &mut vertices,
        [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
        [0.0, -1.0, 0.0],
        white,
        3,
    );
    push_quad(
        &mut vertices,
        [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
        [0.0, 0.0, 1.0],
        white,
        4,
    );
    push_quad(
        &mut vertices,
        [[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]],
        [0.0, 0.0, -1.0],
        white,
        5,
    );

    vertices
}

fn push_quad(
    output: &mut Vec<PreviewVertex>,
    corners: [[f32; 3]; 4],
    normal: [f32; 3],
    color: [f32; 4],
    face_index: u32,
) {
    let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for &corner_index in &[0usize, 1, 2, 0, 2, 3] {
        output.push(PreviewVertex {
            position: corners[corner_index],
            normal,
            uv: uvs[corner_index],
            color,
            face_index,
        });
    }
}

fn read_pod_vec<T: Pod>(
    bytes: &[u8],
    cursor: &mut usize,
    count: usize,
    section: &'static str,
) -> Result<Vec<T>, VmeshError> {
    let byte_length = count
        .checked_mul(size_of::<T>())
        .ok_or(VmeshError::SectionOutOfBounds(section))?;
    let end = cursor
        .checked_add(byte_length)
        .ok_or(VmeshError::SectionOutOfBounds(section))?;
    if end > bytes.len() {
        return Err(VmeshError::SectionOutOfBounds(section));
    }
    let slice = &bytes[*cursor..end];
    let mut output = Vec::with_capacity(count);
    for chunk in slice.chunks_exact(size_of::<T>()) {
        output.push(bytemuck::pod_read_unaligned(chunk));
    }
    *cursor = end;
    Ok(output)
}

fn compute_triangle_normal(p0: [f32; 3], p1: [f32; 3], p2: [f32; 3]) -> [f32; 3] {
    let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
    let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
    let cross = [
        e1[1] * e2[2] - e1[2] * e2[1],
        e1[2] * e2[0] - e1[0] * e2[2],
        e1[0] * e2[1] - e1[1] * e2[0],
    ];
    let length = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
    if length > 1e-6 {
        [cross[0] / length, cross[1] / length, cross[2] / length]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn unpack_rgba8(packed: u32) -> [f32; 4] {
    let red = (packed & 0xFF) as f32 / 255.0;
    let green = ((packed >> 8) & 0xFF) as f32 / 255.0;
    let blue = ((packed >> 16) & 0xFF) as f32 / 255.0;
    let alpha = ((packed >> 24) & 0xFF) as f32 / 255.0;
    [red, green, blue, alpha]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parse_real_core_vmeshes_and_build_preview_vertices() {
        let meshes_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core/meshes");
        for filename in ["torch.vmesh", "grass.vmesh", "castle.vmesh"] {
            let path = meshes_dir.join(filename);
            let bytes = std::fs::read(&path).expect("arquivo .vmesh deve existir");
            let parsed = parse_vmesh(&bytes).expect("parse_vmesh deve decodificar");
            assert!(parsed.header.lod_count >= 1);
            assert!(parsed.header.meshlet_count >= 1);
            let preview = vmesh_lod0_preview_vertices(&parsed);
            assert!(!preview.is_empty());
            assert_eq!(preview.len() % 3, 0);
        }

        assert_eq!(builtin_cube_preview_vertices().len(), 36);
        assert_eq!(builtin_inset_cube_preview_vertices(0.0625).len(), 36);
        assert_eq!(builtin_cross_preview_vertices().len(), 24);
    }
}
