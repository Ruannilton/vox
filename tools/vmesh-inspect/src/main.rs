use core::mem::size_of;
use std::env;
use std::fs;
use std::process;

use bytemuck::{Pod, pod_read_unaligned};
use serde::Serialize;
use vox_vpack::types::{
    HeavyTemplate, SPARSE_BITMASK_WORDS, SPARSE_CELL_COUNT, SPARSE_GRID_SIZE, SPARSE_PALETTE_MAX,
    SparseVoxelHeader, TEMPLATE_FLAG_FULL_CUBE, TEMPLATE_FLAG_HAS_FLUSH_FACES, TEMPLATE_FLAG_HEAVY,
    TEMPLATE_FLAG_SPARSE_PRESENT, TemplateMeshlet, VMESH_MAGIC, VMESH_VERSION, VmeshHeader,
};

#[derive(Serialize)]
struct JsonVertex {
    pos: [f32; 3],
    color: [u8; 4],
}

#[derive(Serialize)]
struct JsonTriangle {
    indices: [u8; 3],
    cull_face: u8,
}

#[derive(Serialize)]
struct JsonMeshlet {
    index: u32,
    vertex_offset: u32,
    vertex_count: u32,
    triangle_offset: u32,
    triangle_count: u32,
    uv_offset: u32,
    cull_mask: u32,
    cull_faces: Vec<&'static str>,
    bounds_center: [f32; 3],
    bounds_radius: f32,
    cone_axis: [f32; 3],
    cone_cutoff: f32,
    vertices: Vec<JsonVertex>,
    triangles: Vec<JsonTriangle>,
}

#[derive(Serialize)]
struct JsonLod {
    lod_index: u16,
    lod_total: u16,
    lod_error: f32,
    meshlet_base: u32,
    meshlet_count: u32,
    meshlets: Vec<JsonMeshlet>,
}

#[derive(Serialize)]
struct JsonSparsePaletteEntry {
    index: u32,
    rgba: [u8; 4],
    cell_count: u32,
}

#[derive(Default, Serialize)]
struct JsonSparse {
    present: bool,
    source_size: [u32; 3],
    grid_dimension: u32,
    occupied_count: u32,
    palette_count: u32,
    bitmask_offset: usize,
    palette_offset: usize,
    color_offset: usize,
    section_bytes: usize,
    bbox_min: [u32; 3],
    bbox_max: [u32; 3],
    palette: Vec<JsonSparsePaletteEntry>,
}

#[derive(Serialize)]
struct JsonVmeshReport {
    file: String,
    file_size: usize,
    version: u32,
    flags_raw: u32,
    flags: Vec<&'static str>,
    lod_count: u32,
    meshlet_count: u32,
    vertex_count: u32,
    triangle_count: u32,
    lods: Vec<JsonLod>,
    sparse: JsonSparse,
}

fn main() {
    let mut as_json = false;
    let mut verbose = false;
    let mut file_path = String::new();

    for argument in env::args().skip(1) {
        if argument == "--json" {
            as_json = true;
        } else if argument == "--verbose" || argument == "-v" {
            verbose = true;
        } else if !argument.starts_with('-') {
            file_path = argument;
        }
    }

    if file_path.is_empty() {
        eprintln!("Uso: vmesh_inspect <arquivo.vmesh> [--json] [--verbose]");
        process::exit(1);
    }

    let data = match fs::read(&file_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("[ERRO] Falha ao ler '{file_path}': {error}");
            process::exit(1);
        }
    };

    let (report, bytes_read) = match inspect_vmesh_bytes(&file_path, &data) {
        Ok(result) => result,
        Err(message) => {
            eprintln!("[ERRO] {message}");
            process::exit(1);
        }
    };

    if as_json {
        match serde_json::to_string_pretty(&report) {
            Ok(json_text) => println!("{json_text}"),
            Err(error) => {
                eprintln!("[ERRO] Falha ao serializar JSON: {error}");
                process::exit(1);
            }
        }
        return;
    }

    print_text_report(&report, bytes_read, verbose);
}

fn inspect_vmesh_bytes(file_path: &str, data: &[u8]) -> Result<(JsonVmeshReport, usize), String> {
    if data.len() < size_of::<VmeshHeader>() {
        return Err("Arquivo menor que o cabeçalho VmeshHeader (32 bytes)".to_string());
    }

    let header: VmeshHeader = pod_read_unaligned(&data[..size_of::<VmeshHeader>()]);
    if header.magic != VMESH_MAGIC {
        return Err(format!(
            "Magic inválido: '{}' (esperado 'VMSH')",
            String::from_utf8_lossy(&header.magic)
        ));
    }
    if header.version < 2 || header.version > VMESH_VERSION {
        return Err(format!(
            "Versão não suportada: {} (esperado 2..{VMESH_VERSION})",
            header.version
        ));
    }

    let mut offset = size_of::<VmeshHeader>();
    let raw_lods = read_pod_vec::<HeavyTemplate>(data, &mut offset, header.lod_count as usize)
        .ok_or_else(|| "Arquivo .vmesh truncado ou corrompido".to_string())?;
    let raw_meshlets =
        read_pod_vec::<TemplateMeshlet>(data, &mut offset, header.meshlet_count as usize)
            .ok_or_else(|| "Arquivo .vmesh truncado ou corrompido".to_string())?;
    let raw_positions = read_pod_vec::<[f32; 4]>(data, &mut offset, header.vertex_count as usize)
        .ok_or_else(|| "Arquivo .vmesh truncado ou corrompido".to_string())?;
    let raw_colors = read_pod_vec::<u32>(data, &mut offset, header.vertex_count as usize)
        .ok_or_else(|| "Arquivo .vmesh truncado ou corrompido".to_string())?;
    let raw_triangles = read_pod_vec::<u32>(data, &mut offset, header.triangle_count as usize)
        .ok_or_else(|| "Arquivo .vmesh truncado ou corrompido".to_string())?;

    let mut sparse = JsonSparse::default();
    if header.version == 3 {
        if (header.flags & TEMPLATE_FLAG_SPARSE_PRESENT) == 0 {
            return Err("v3 sem flag SPARSE_PRESENT".to_string());
        }
        let sparse_section_offset = offset;
        let sparse_headers = read_pod_vec::<SparseVoxelHeader>(data, &mut offset, 1)
            .ok_or_else(|| "Seção sparse truncada ou corrompida".to_string())?;
        let raw_bitmask = read_pod_vec::<u32>(data, &mut offset, SPARSE_BITMASK_WORDS)
            .ok_or_else(|| "Seção sparse truncada ou corrompida".to_string())?;
        let raw_palette = read_pod_vec::<u32>(data, &mut offset, SPARSE_PALETTE_MAX)
            .ok_or_else(|| "Seção sparse truncada ou corrompida".to_string())?;
        if offset + SPARSE_CELL_COUNT > data.len() {
            return Err("Seção sparse truncada ou corrompida".to_string());
        }
        let raw_color = &data[offset..offset + SPARSE_CELL_COUNT];
        offset += SPARSE_CELL_COUNT;

        let sparse_header = sparse_headers[0];
        if sparse_header.grid_dimension != SPARSE_GRID_SIZE {
            return Err(format!(
                "grid_dimension = {} (esperado {SPARSE_GRID_SIZE})",
                sparse_header.grid_dimension
            ));
        }
        if sparse_header.palette_count < 1 || sparse_header.palette_count > SPARSE_PALETTE_MAX as u32
        {
            return Err(format!(
                "palette_count = {} fora de 1..{SPARSE_PALETTE_MAX}",
                sparse_header.palette_count
            ));
        }
        if sparse_header.occupied_count < 1
            || sparse_header.occupied_count > SPARSE_CELL_COUNT as u32
        {
            return Err(format!(
                "occupied_count = {} fora de 1..{SPARSE_CELL_COUNT}",
                sparse_header.occupied_count
            ));
        }
        let popcount: u32 = raw_bitmask.iter().map(|word| word.count_ones()).sum();
        if popcount != sparse_header.occupied_count {
            return Err(format!(
                "popcount(bitmask) = {popcount} difere de occupied_count = {}",
                sparse_header.occupied_count
            ));
        }

        let mut bbox_min = [SPARSE_GRID_SIZE; 3];
        let mut bbox_max = [0u32; 3];
        let mut color_counts = vec![0u32; SPARSE_PALETTE_MAX];
        for linear_index in 0..SPARSE_CELL_COUNT {
            if ((raw_bitmask[linear_index >> 5] >> (linear_index & 31)) & 1) == 0 {
                continue;
            }
            let color_index = raw_color[linear_index];
            if u32::from(color_index) >= sparse_header.palette_count {
                return Err(format!(
                    "célula {linear_index} com índice de cor {color_index} >= palette_count {}",
                    sparse_header.palette_count
                ));
            }
            color_counts[usize::from(color_index)] += 1;
            let gx = (linear_index % 32) as u32;
            let gy = (linear_index / 1024) as u32;
            let gz = ((linear_index / 32) % 32) as u32;
            bbox_min[0] = bbox_min[0].min(gx);
            bbox_max[0] = bbox_max[0].max(gx);
            bbox_min[1] = bbox_min[1].min(gy);
            bbox_max[1] = bbox_max[1].max(gy);
            bbox_min[2] = bbox_min[2].min(gz);
            bbox_max[2] = bbox_max[2].max(gz);
        }

        let mut palette = Vec::new();
        for palette_index in 0..sparse_header.palette_count {
            let count = color_counts[palette_index as usize];
            if count == 0 {
                continue;
            }
            palette.push(JsonSparsePaletteEntry {
                index: palette_index,
                rgba: unpack_rgba(raw_palette[palette_index as usize]),
                cell_count: count,
            });
        }

        sparse = JsonSparse {
            present: true,
            source_size: [
                sparse_header.source_size_x,
                sparse_header.source_size_y,
                sparse_header.source_size_z,
            ],
            grid_dimension: sparse_header.grid_dimension,
            occupied_count: sparse_header.occupied_count,
            palette_count: sparse_header.palette_count,
            bitmask_offset: sparse_section_offset + size_of::<SparseVoxelHeader>(),
            palette_offset: sparse_section_offset
                + size_of::<SparseVoxelHeader>()
                + SPARSE_BITMASK_WORDS * 4,
            color_offset: sparse_section_offset
                + size_of::<SparseVoxelHeader>()
                + SPARSE_BITMASK_WORDS * 4
                + SPARSE_PALETTE_MAX * 4,
            section_bytes: offset - sparse_section_offset,
            bbox_min,
            bbox_max,
            palette,
        };
    }

    if offset != data.len() {
        return Err(format!(
            "Tamanho divergente: {offset} bytes lidos de {} (trailing ou truncamento)",
            data.len()
        ));
    }

    let mut lods = Vec::with_capacity(header.lod_count as usize);
    for lod in &raw_lods {
        let lod_index = (lod.lod_info & 0xFFFF) as u16;
        let lod_total = ((lod.lod_info >> 16) & 0xFFFF) as u16;
        let mut meshlets = Vec::with_capacity(lod.meshlet_count as usize);
        for local_index in 0..lod.meshlet_count {
            let global_meshlet_index = lod.meshlet_base + local_index;
            let meshlet = raw_meshlets[global_meshlet_index as usize];
            let mut vertices = Vec::with_capacity(meshlet.vertex_count as usize);
            for vertex_offset in 0..meshlet.vertex_count {
                let position = raw_positions[(meshlet.vertex_offset + vertex_offset) as usize];
                let color = raw_colors[(meshlet.vertex_offset + vertex_offset) as usize];
                vertices.push(JsonVertex {
                    pos: [position[0], position[1], position[2]],
                    color: unpack_rgba(color),
                });
            }
            let mut triangles = Vec::with_capacity(meshlet.triangle_count as usize);
            for triangle_offset in 0..meshlet.triangle_count {
                let packed_triangle =
                    raw_triangles[(meshlet.triangle_offset + triangle_offset) as usize];
                triangles.push(JsonTriangle {
                    indices: [
                        (packed_triangle & 0xFF) as u8,
                        ((packed_triangle >> 8) & 0xFF) as u8,
                        ((packed_triangle >> 16) & 0xFF) as u8,
                    ],
                    cull_face: ((packed_triangle >> 24) & 0x7) as u8,
                });
            }
            meshlets.push(JsonMeshlet {
                index: global_meshlet_index,
                vertex_offset: meshlet.vertex_offset,
                vertex_count: meshlet.vertex_count,
                triangle_offset: meshlet.triangle_offset,
                triangle_count: meshlet.triangle_count,
                uv_offset: meshlet.uv_offset,
                cull_mask: meshlet.cull_mask,
                cull_faces: decode_cull_mask(meshlet.cull_mask),
                bounds_center: meshlet.center,
                bounds_radius: meshlet.radius,
                cone_axis: unpack_s8x3(meshlet.cone_axis_s8),
                cone_cutoff: meshlet.cone_cutoff,
                vertices,
                triangles,
            });
        }
        lods.push(JsonLod {
            lod_index,
            lod_total,
            lod_error: lod.lod_error,
            meshlet_base: lod.meshlet_base,
            meshlet_count: lod.meshlet_count,
            meshlets,
        });
    }

    Ok((
        JsonVmeshReport {
            file: file_path.to_string(),
            file_size: data.len(),
            version: header.version,
            flags_raw: header.flags,
            flags: decode_flags(header.flags),
            lod_count: header.lod_count,
            meshlet_count: header.meshlet_count,
            vertex_count: header.vertex_count,
            triangle_count: header.triangle_count,
            lods,
            sparse,
        },
        offset,
    ))
}

fn print_text_report(report: &JsonVmeshReport, bytes_read: usize, verbose: bool) {
    println!(
        "=== VMESH INSPECTOR: {} ({} bytes) ===",
        report.file, report.file_size
    );
    println!("Versão:     {}", report.version);
    println!("Flags:      0x{:02X} {:?}", report.flags_raw, report.flags);
    println!(
        "Totais:     {} LODs | {} Meshlets | {} Vértices | {} Triângulos",
        report.lod_count, report.meshlet_count, report.vertex_count, report.triangle_count
    );
    println!("Bytes lidos: {bytes_read} / {}\n", report.file_size);

    if report.sparse.present {
        let sparse = &report.sparse;
        let occupancy_percent = 100.0 * (sparse.occupied_count as f64) / (SPARSE_CELL_COUNT as f64);
        println!("--- Seção sparse 32³ (VS-26) ---");
        println!(
            "Fonte:      {} x {} x {} (Y-up) | grade: {}³",
            sparse.source_size[0],
            sparse.source_size[1],
            sparse.source_size[2],
            sparse.grid_dimension
        );
        println!(
            "Ocupados:   {} células ({occupancy_percent:.1}%) | cores usadas: {}",
            sparse.occupied_count,
            sparse.palette.len()
        );
        println!(
            "BBox:       ({}, {}, {}) .. ({}, {}, {})",
            sparse.bbox_min[0],
            sparse.bbox_min[1],
            sparse.bbox_min[2],
            sparse.bbox_max[0],
            sparse.bbox_max[1],
            sparse.bbox_max[2]
        );
        println!(
            "Offsets:    bitmask {} | paleta {} | índices {} | seção {} B",
            sparse.bitmask_offset, sparse.palette_offset, sparse.color_offset, sparse.section_bytes
        );
        for entry in &sparse.palette {
            println!(
                "  cor[{:3}]: rgba=({:3}, {:3}, {:3}, {:3}) | {} células",
                entry.index,
                entry.rgba[0],
                entry.rgba[1],
                entry.rgba[2],
                entry.rgba[3],
                entry.cell_count
            );
        }
        println!();
    }

    for lod in &report.lods {
        println!(
            "--- LOD {}/{} (erro: {:.6} | meshlets: {}..{}) ---",
            lod.lod_index,
            lod.lod_total.saturating_sub(1),
            lod.lod_error,
            lod.meshlet_base,
            lod.meshlet_base + lod.meshlet_count.saturating_sub(1)
        );
        for meshlet in &lod.meshlets {
            println!(
                "  [Meshlet #{}] verts: {} (off {}) | tris: {} (off {}) | cull: {:?}",
                meshlet.index,
                meshlet.vertex_count,
                meshlet.vertex_offset,
                meshlet.triangle_count,
                meshlet.triangle_offset,
                meshlet.cull_faces
            );
            println!(
                "    Bounds: center=({:.3}, {:.3}, {:.3}) r={:.3} | cone_axis=({:.2}, {:.2}, {:.2}) cutoff={:.3}",
                meshlet.bounds_center[0],
                meshlet.bounds_center[1],
                meshlet.bounds_center[2],
                meshlet.bounds_radius,
                meshlet.cone_axis[0],
                meshlet.cone_axis[1],
                meshlet.cone_axis[2],
                meshlet.cone_cutoff
            );
            if verbose {
                for (vertex_index, vertex) in meshlet.vertices.iter().enumerate() {
                    println!(
                        "      v[{vertex_index:02}]: pos=({:.4}, {:.4}, {:.4}) rgba=({}, {}, {}, {})",
                        vertex.pos[0],
                        vertex.pos[1],
                        vertex.pos[2],
                        vertex.color[0],
                        vertex.color[1],
                        vertex.color[2],
                        vertex.color[3]
                    );
                }
                for (triangle_index, triangle) in meshlet.triangles.iter().enumerate() {
                    println!(
                        "      t[{triangle_index:03}]: ({}, {}, {}) cull_face={}",
                        triangle.indices[0],
                        triangle.indices[1],
                        triangle.indices[2],
                        triangle.cull_face
                    );
                }
            }
        }
        println!();
    }
}

fn decode_flags(flags: u32) -> Vec<&'static str> {
    let mut list = Vec::new();
    if (flags & TEMPLATE_FLAG_HAS_FLUSH_FACES) != 0 {
        list.push("HAS_FLUSH_FACES");
    }
    if (flags & TEMPLATE_FLAG_HEAVY) != 0 {
        list.push("HEAVY");
    }
    if (flags & TEMPLATE_FLAG_FULL_CUBE) != 0 {
        list.push("FULL_CUBE");
    }
    if (flags & TEMPLATE_FLAG_SPARSE_PRESENT) != 0 {
        list.push("SPARSE_PRESENT");
    }
    list
}

fn decode_cull_mask(mask: u32) -> Vec<&'static str> {
    const FACE_NAMES: [&str; 6] = ["+X", "-X", "+Y", "-Y", "+Z", "-Z"];
    let mut list = Vec::new();
    for (face_index, &face_name) in FACE_NAMES.iter().enumerate() {
        if (mask & (1u32 << face_index)) != 0 {
            list.push(face_name);
        }
    }
    if (mask & 0x40) != 0 {
        list.push("NEVER");
    }
    list
}

fn unpack_s8x3(packed: u32) -> [f32; 3] {
    let sx = (packed & 0xFF) as i8;
    let sy = ((packed >> 8) & 0xFF) as i8;
    let sz = ((packed >> 16) & 0xFF) as i8;
    [f32::from(sx) / 127.0, f32::from(sy) / 127.0, f32::from(sz) / 127.0]
}

fn unpack_rgba(rgba: u32) -> [u8; 4] {
    [
        (rgba & 0xFF) as u8,
        ((rgba >> 8) & 0xFF) as u8,
        ((rgba >> 16) & 0xFF) as u8,
        ((rgba >> 24) & 0xFF) as u8,
    ]
}

fn read_pod_vec<T: Pod>(data: &[u8], offset: &mut usize, count: usize) -> Option<Vec<T>> {
    let element_size = size_of::<T>();
    let total_bytes = count.checked_mul(element_size)?;
    let end = offset.checked_add(total_bytes)?;
    if end > data.len() {
        return None;
    }
    let mut output = Vec::with_capacity(count);
    for _ in 0..count {
        output.push(pod_read_unaligned(&data[*offset..*offset + element_size]));
        *offset += element_size;
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn vmesh_inspect_decodes_real_core_vmesh() {
        let meshes_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core/meshes");
        if !meshes_dir.is_dir() {
            return;
        }
        let sample = fs::read_dir(&meshes_dir)
            .expect("listar mods/core/meshes")
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|ext| ext == "vmesh"));
        let Some(sample_path) = sample else {
            return;
        };
        let bytes = fs::read(&sample_path).expect("ler vmesh");
        let (report, bytes_read) =
            inspect_vmesh_bytes(&sample_path.to_string_lossy(), &bytes).expect("inspecionar vmesh");
        assert_eq!(bytes_read, bytes.len());
        assert!(report.lod_count > 0);
        let json = serde_json::to_string_pretty(&report).expect("serializar JSON");
        assert!(json.contains("\"version\""));
    }
}
