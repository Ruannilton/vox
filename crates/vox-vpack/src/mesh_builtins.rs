use core::mem::size_of;

use bytemuck::{Pod, pod_read_unaligned};

use crate::types::{
    CULL_FACE_NEVER, HEAVY_MESHLET_MAX_TRIANGLES, HEAVY_MESHLET_MAX_VERTICES, HeavyTemplate,
    SPARSE_BITMASK_WORDS, SPARSE_CELL_COUNT, SPARSE_GRID_SIZE, SPARSE_PALETTE_MAX,
    SparseVoxelHeader, TEMPLATE_FLAG_SPARSE_PRESENT, TemplateMeshlet, VMESH_MAGIC, VMESH_VERSION,
    VmeshHeader,
};

#[derive(Clone, Debug, PartialEq)]
pub struct BuiltinMeshData {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[i64; 3]>,
    pub cull_tags: Vec<i64>,
    pub uvs: Vec<[f64; 2]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VmeshLod0 {
    pub file_flags: u32,
    pub meshlets: Vec<TemplateMeshlet>,
    pub vertices: Vec<[f32; 4]>,
    pub colors: Vec<u32>,
    pub triangles: Vec<u32>,
    pub sparse_present: bool,
    pub sparse_header: SparseVoxelHeader,
    pub sparse_bitmask: Vec<u32>,
    pub sparse_palette: Vec<u32>,
    pub sparse_color: Vec<u8>,
}

// bit [0..8) = v0 | bit [8..16) = v1 | bit [16..24) = v2 | bit [24..27) = cull_face
pub fn pack_template_triangle(vertex0: u32, vertex1: u32, vertex2: u32, cull_face: u32) -> u32 {
    (vertex0 & 0xFF) | ((vertex1 & 0xFF) << 8) | ((vertex2 & 0xFF) << 16) | ((cull_face & 7) << 24)
}

pub fn compute_worst_case_tris(packed_triangles: &[u32]) -> u32 {
    let mut never_culled_count: u32 = 0;
    let mut face_count = [0u32; 6];
    for &triangle in packed_triangles {
        let face = (triangle >> 24) & 7;
        if face == CULL_FACE_NEVER {
            never_culled_count += 1;
        } else {
            face_count[face as usize] += 1;
        }
    }
    never_culled_count
        + face_count[0].max(face_count[1])
        + face_count[2].max(face_count[3])
        + face_count[4].max(face_count[5])
}

pub fn mesh_is_unit_full_cube(
    mesh_vertices: &[[f64; 3]],
    mesh_triangles: &[[i64; 3]],
    cull_tags: &[i64],
) -> bool {
    if cull_tags.len() != mesh_triangles.len() {
        return false;
    }
    let mut face_areas = [0.0f64; 6];
    for (triangle_index, triangle) in mesh_triangles.iter().enumerate() {
        let raw_tag = cull_tags[triangle_index];
        if !(0..=5).contains(&raw_tag) {
            return false;
        }
        let axis = (raw_tag >> 1) as usize;
        let expected_plane = if (raw_tag & 1) == 0 { 1.0 } else { 0.0 };
        let vertex0 = mesh_vertices[triangle[0] as usize];
        let vertex1 = mesh_vertices[triangle[1] as usize];
        let vertex2 = mesh_vertices[triangle[2] as usize];
        if (vertex0[axis] - expected_plane).abs() > 1e-5
            || (vertex1[axis] - expected_plane).abs() > 1e-5
            || (vertex2[axis] - expected_plane).abs() > 1e-5
        {
            return false;
        }
        let edge1 = [
            vertex1[0] - vertex0[0],
            vertex1[1] - vertex0[1],
            vertex1[2] - vertex0[2],
        ];
        let edge2 = [
            vertex2[0] - vertex0[0],
            vertex2[1] - vertex0[1],
            vertex2[2] - vertex0[2],
        ];
        let cross_x = edge1[1] * edge2[2] - edge1[2] * edge2[1];
        let cross_y = edge1[2] * edge2[0] - edge1[0] * edge2[2];
        let cross_z = edge1[0] * edge2[1] - edge1[1] * edge2[0];
        face_areas[raw_tag as usize] +=
            0.5 * (cross_x * cross_x + cross_y * cross_y + cross_z * cross_z).sqrt();
    }
    face_areas.iter().all(|area| (area - 1.0).abs() <= 1e-4)
}

pub fn build_builtin_cube() -> BuiltinMeshData {
    build_builtin_inset_cube(0.0)
}

pub fn build_builtin_inset_cube(inset: f64) -> BuiltinMeshData {
    let low = inset;
    let high = 1.0 - inset;
    let is_full_cube = inset <= 1e-9;

    let vertices = vec![
        [low, 0.0, low],
        [low, 0.0, high],
        [low, 1.0, high],
        [low, 1.0, low],
        [high, 0.0, low],
        [high, 0.0, high],
        [high, 1.0, high],
        [high, 1.0, low],
        [low, 1.0, high],
        [high, 1.0, high],
        [high, 1.0, low],
        [low, 1.0, low],
        [low, 0.0, low],
        [high, 0.0, low],
        [high, 0.0, high],
        [low, 0.0, high],
        [low, 0.0, high],
        [high, 0.0, high],
        [high, 1.0, high],
        [low, 1.0, high],
        [low, 0.0, low],
        [low, 1.0, low],
        [high, 0.0, low],
        [high, 1.0, low],
    ];
    let triangles = vec![
        [0, 1, 2],
        [0, 2, 3],
        [4, 6, 5],
        [4, 7, 6],
        [8, 9, 10],
        [8, 10, 11],
        [12, 13, 14],
        [12, 14, 15],
        [16, 17, 18],
        [16, 18, 19],
        [20, 21, 23],
        [20, 23, 22],
    ];
    let cull_tags = if is_full_cube {
        vec![1, 1, 0, 0, 2, 2, 3, 3, 4, 4, 5, 5]
    } else {
        vec![i64::from(CULL_FACE_NEVER); 12]
    };
    let uvs = vec![
        [low, 0.0],
        [high, 0.0],
        [high, 1.0],
        [low, 1.0],
        [low, 0.0],
        [high, 0.0],
        [high, 1.0],
        [low, 1.0],
        [low, low],
        [high, low],
        [high, high],
        [low, high],
        [low, low],
        [high, low],
        [high, high],
        [low, high],
        [low, 0.0],
        [high, 0.0],
        [high, 1.0],
        [low, 1.0],
        [low, 0.0],
        [low, 1.0],
        [high, 0.0],
        [high, 1.0],
    ];

    BuiltinMeshData {
        vertices,
        triangles,
        cull_tags,
        uvs,
    }
}

pub fn build_builtin_cross() -> BuiltinMeshData {
    BuiltinMeshData {
        vertices: vec![
            [0.15, 0.0, 0.15],
            [0.85, 0.0, 0.85],
            [0.85, 1.0, 0.85],
            [0.15, 1.0, 0.15],
            [0.85, 0.0, 0.15],
            [0.15, 0.0, 0.85],
            [0.15, 1.0, 0.85],
            [0.85, 1.0, 0.15],
        ],
        triangles: vec![[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]],
        cull_tags: vec![i64::from(CULL_FACE_NEVER); 4],
        uvs: vec![
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
        ],
    }
}

pub fn vmesh_parse_bytes(context_label: &str, data: &[u8]) -> Result<VmeshLod0, String> {
    if data.len() < size_of::<VmeshHeader>() {
        return Err(format!(
            "{context_label}: arquivo .vmesh truncado (< 32 bytes)"
        ));
    }

    let header: VmeshHeader = pod_read_unaligned(&data[..size_of::<VmeshHeader>()]);
    if header.magic != VMESH_MAGIC || header.version < 2 || header.version > VMESH_VERSION {
        return Err(format!(
            "{context_label}: cabeçalho .vmesh inválido (magic='{}', version={})",
            String::from_utf8_lossy(&header.magic),
            header.version
        ));
    }
    if header.version == 3 && (header.flags & TEMPLATE_FLAG_SPARSE_PRESENT) == 0 {
        return Err(format!("{context_label}: .vmesh v3 sem flag SPARSE_PRESENT"));
    }
    if header.lod_count == 0 || header.meshlet_count == 0 || header.vertex_count == 0 {
        return Err(format!(
            "{context_label}: arquivo .vmesh vazio (lods={}, meshlets={}, verts={})",
            header.lod_count, header.meshlet_count, header.vertex_count
        ));
    }

    let lod_bytes = (header.lod_count as usize) * size_of::<HeavyTemplate>();
    let meshlet_bytes = (header.meshlet_count as usize) * size_of::<TemplateMeshlet>();
    let vertex_bytes = (header.vertex_count as usize) * size_of::<[f32; 4]>();
    let color_bytes = (header.vertex_count as usize) * size_of::<u32>();
    let triangle_bytes = (header.triangle_count as usize) * size_of::<u32>();
    let sparse_bytes = if header.version == 3 {
        size_of::<SparseVoxelHeader>()
            + SPARSE_BITMASK_WORDS * size_of::<u32>()
            + SPARSE_PALETTE_MAX * size_of::<u32>()
            + SPARSE_CELL_COUNT * size_of::<u8>()
    } else {
        0
    };
    let expected_bytes = size_of::<VmeshHeader>()
        + lod_bytes
        + meshlet_bytes
        + vertex_bytes
        + color_bytes
        + triangle_bytes
        + sparse_bytes;
    if data.len() != expected_bytes {
        return Err(format!(
            "{context_label}: tamanho de .vmesh divergente (lido {}, esperado {})",
            data.len(),
            expected_bytes
        ));
    }

    let mut offset = size_of::<VmeshHeader>();
    let file_lods = read_pod_vec::<HeavyTemplate>(data, &mut offset, header.lod_count as usize);
    let file_meshlets =
        read_pod_vec::<TemplateMeshlet>(data, &mut offset, header.meshlet_count as usize);
    let file_vertices =
        read_pod_vec::<[f32; 4]>(data, &mut offset, header.vertex_count as usize);
    let file_colors = read_pod_vec::<u32>(data, &mut offset, header.vertex_count as usize);
    let file_triangles = read_pod_vec::<u32>(data, &mut offset, header.triangle_count as usize);

    let mut parsed = VmeshLod0 {
        file_flags: header.flags,
        ..VmeshLod0::default()
    };

    if header.version == 3 {
        let sparse_header: SparseVoxelHeader =
            pod_read_unaligned(&data[offset..offset + size_of::<SparseVoxelHeader>()]);
        offset += size_of::<SparseVoxelHeader>();
        let sparse_bitmask = read_pod_vec::<u32>(data, &mut offset, SPARSE_BITMASK_WORDS);
        let sparse_palette = read_pod_vec::<u32>(data, &mut offset, SPARSE_PALETTE_MAX);
        let sparse_color = data[offset..offset + SPARSE_CELL_COUNT].to_vec();

        if sparse_header.grid_dimension != SPARSE_GRID_SIZE {
            return Err(format!(
                "{context_label}: sparse grid_dimension = {} (esperado {})",
                sparse_header.grid_dimension, SPARSE_GRID_SIZE
            ));
        }
        if sparse_header.palette_count < 1 || sparse_header.palette_count > SPARSE_PALETTE_MAX as u32
        {
            return Err(format!(
                "{context_label}: sparse palette_count = {} fora de 1..{}",
                sparse_header.palette_count, SPARSE_PALETTE_MAX
            ));
        }
        if sparse_header.occupied_count < 1
            || sparse_header.occupied_count > SPARSE_CELL_COUNT as u32
        {
            return Err(format!(
                "{context_label}: sparse occupied_count = {} fora de 1..{}",
                sparse_header.occupied_count, SPARSE_CELL_COUNT
            ));
        }
        let popcount: u32 = sparse_bitmask.iter().map(|word| word.count_ones()).sum();
        if popcount != sparse_header.occupied_count {
            return Err(format!(
                "{context_label}: sparse popcount(bitmask) = {} difere de occupied_count = {}",
                popcount, sparse_header.occupied_count
            ));
        }
        for linear_index in 0..SPARSE_CELL_COUNT {
            if ((sparse_bitmask[linear_index >> 5] >> (linear_index & 31)) & 1) == 0 {
                continue;
            }
            if u32::from(sparse_color[linear_index]) >= sparse_header.palette_count {
                return Err(format!(
                    "{context_label}: sparse célula {} com índice de cor {} >= palette_count {}",
                    linear_index, sparse_color[linear_index], sparse_header.palette_count
                ));
            }
        }

        parsed.sparse_present = true;
        parsed.sparse_header = sparse_header;
        parsed.sparse_bitmask = sparse_bitmask;
        parsed.sparse_palette = sparse_palette;
        parsed.sparse_color = sparse_color;
    }

    let lod0 = file_lods[0];
    if lod0.meshlet_count == 0
        || u64::from(lod0.meshlet_base) + u64::from(lod0.meshlet_count)
            > u64::from(header.meshlet_count)
    {
        return Err(format!("{context_label}: LOD 0 inválido no .vmesh"));
    }
    if lod0.meshlet_base != 0 {
        return Err(format!("{context_label}: LOD 0 não é o primeiro no .vmesh"));
    }
    let lod0_start = lod0.meshlet_base as usize;
    let lod0_end = lod0_start + lod0.meshlet_count as usize;
    let lod0_meshlets = file_meshlets[lod0_start..lod0_end].to_vec();

    let mut expected_vertex_count: u32 = 0;
    let mut expected_triangle_count: u32 = 0;
    for (meshlet_index, meshlet) in lod0_meshlets.iter().enumerate() {
        if meshlet.vertex_count == 0 || meshlet.vertex_count > HEAVY_MESHLET_MAX_VERTICES {
            return Err(format!(
                "{context_label}: meshlet {} com vertex_count inválido ({})",
                meshlet_index, meshlet.vertex_count
            ));
        }
        if meshlet.triangle_count == 0 || meshlet.triangle_count > HEAVY_MESHLET_MAX_TRIANGLES {
            return Err(format!(
                "{context_label}: meshlet {} com triangle_count inválido ({})",
                meshlet_index, meshlet.triangle_count
            ));
        }
        if meshlet.vertex_offset != expected_vertex_count
            || meshlet.triangle_offset != expected_triangle_count
        {
            return Err(format!(
                "{context_label}: meshlets do LOD 0 não são contíguos no .vmesh (meshlet {})",
                meshlet_index
            ));
        }
        if u64::from(meshlet.vertex_offset) + u64::from(meshlet.vertex_count)
            > u64::from(header.vertex_count)
            || u64::from(meshlet.triangle_offset) + u64::from(meshlet.triangle_count)
                > u64::from(header.triangle_count)
        {
            return Err(format!(
                "{context_label}: meshlet {} fora dos limites do arquivo .vmesh",
                meshlet_index
            ));
        }
        for triangle_index in 0..meshlet.triangle_count {
            let packed_triangle = file_triangles[(meshlet.triangle_offset + triangle_index) as usize];
            if (packed_triangle & 0xFF) >= meshlet.vertex_count
                || ((packed_triangle >> 8) & 0xFF) >= meshlet.vertex_count
                || ((packed_triangle >> 16) & 0xFF) >= meshlet.vertex_count
            {
                return Err(format!(
                    "{context_label}: meshlet {} com índice de triângulo fora do meshlet",
                    meshlet_index
                ));
            }
        }
        expected_vertex_count += meshlet.vertex_count;
        expected_triangle_count += meshlet.triangle_count;
    }

    parsed.meshlets = lod0_meshlets;
    parsed.vertices = file_vertices[..expected_vertex_count as usize].to_vec();
    parsed.colors = file_colors[..expected_vertex_count as usize].to_vec();
    parsed.triangles = file_triangles[..expected_triangle_count as usize].to_vec();
    Ok(parsed)
}

fn read_pod_vec<T: Pod>(data: &[u8], offset: &mut usize, count: usize) -> Vec<T> {
    let element_size = size_of::<T>();
    let mut output = Vec::with_capacity(count);
    for _ in 0..count {
        output.push(pod_read_unaligned(&data[*offset..*offset + element_size]));
        *offset += element_size;
    }
    output
}
