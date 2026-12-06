package vpack

import "core:fmt"
import "core:math"
import "core:math/bits"
import "core:mem"
import "core:slice"

BuiltinMeshData :: struct {
	vertices:  [][3]f64,
	triangles: [][3]i64,
	cull_tags: []i64,
	uvs:       [][2]f64,
}

VmeshLod0 :: struct {
	file_flags:     u32,
	meshlets:       []TemplateMeshlet,
	verts:          [][4]f32,
	cols:           []u32,
	tris:           []u32,
	sparse_present: bool,
	sparse_header:  SparseVoxelHeader,
	sparse_bitmask: []u32,
	sparse_palette: []u32,
	sparse_color:   []u8,
}

// Packed em u32: bits [0..8) v0 | bits [8..16) v1 | bits [16..24) v2 | bits [24..27) cull_face
pack_template_triangle :: proc "contextless" (vertex0: u32, vertex1: u32, vertex2: u32, cull_face: u32) -> u32 {
	return (vertex0 & 0xFF) | ((vertex1 & 0xFF) << 8) | ((vertex2 & 0xFF) << 16) | ((cull_face & 7) << 24)
}

compute_worst_case_tris :: proc "contextless" (packed_triangles: []u32) -> u32 {
	never_culled_count: u32
	face_count: [6]u32
	for triangle in packed_triangles {
		face := (triangle >> 24) & 7
		if face == CULL_FACE_NEVER {
			never_culled_count += 1
		} else {
			face_count[face] += 1
		}
	}
	return never_culled_count +
		max(face_count[0], face_count[1]) +
		max(face_count[2], face_count[3]) +
		max(face_count[4], face_count[5])
}

mesh_is_unit_full_cube :: proc(mesh_vertices: [][3]f64, mesh_triangles: [][3]i64, cull_tags: []i64) -> bool {
	if cull_tags == nil || len(cull_tags) != len(mesh_triangles) {
		return false
	}
	face_areas: [6]f64
	for triangle, triangle_index in mesh_triangles {
		raw_tag := cull_tags[triangle_index]
		if raw_tag < 0 || raw_tag > 5 {
			return false
		}
		axis := int(raw_tag >> 1)
		expected_plane := 1.0 if (raw_tag & 1) == 0 else 0.0
		vertex0 := mesh_vertices[triangle.x]
		vertex1 := mesh_vertices[triangle.y]
		vertex2 := mesh_vertices[triangle.z]
		if abs(vertex0[axis] - expected_plane) > 1e-5 ||
		   abs(vertex1[axis] - expected_plane) > 1e-5 ||
		   abs(vertex2[axis] - expected_plane) > 1e-5 {
			return false
		}
		edge1 := vertex1 - vertex0
		edge2 := vertex2 - vertex0
		cross_x := edge1.y * edge2.z - edge1.z * edge2.y
		cross_y := edge1.z * edge2.x - edge1.x * edge2.z
		cross_z := edge1.x * edge2.y - edge1.y * edge2.x
		face_areas[raw_tag] += 0.5 * math.sqrt(cross_x * cross_x + cross_y * cross_y + cross_z * cross_z)
	}
	for area in face_areas {
		if abs(area - 1.0) > 1e-4 {
			return false
		}
	}
	return true
}

build_builtin_cube :: proc(allocator := context.allocator) -> BuiltinMeshData {
	return build_builtin_inset_cube(0.0, allocator)
}

build_builtin_inset_cube :: proc(inset: f64, allocator := context.allocator) -> BuiltinMeshData {
	low := inset
	high := 1.0 - inset
	is_full_cube := inset <= 1e-9

	vertices := make([][3]f64, 24, allocator)
	vertices[0] = {low, 0, low}
	vertices[1] = {low, 0, high}
	vertices[2] = {low, 1, high}
	vertices[3] = {low, 1, low}
	vertices[4] = {high, 0, low}
	vertices[5] = {high, 0, high}
	vertices[6] = {high, 1, high}
	vertices[7] = {high, 1, low}
	vertices[8] = {low, 1, high}
	vertices[9] = {high, 1, high}
	vertices[10] = {high, 1, low}
	vertices[11] = {low, 1, low}
	vertices[12] = {low, 0, low}
	vertices[13] = {high, 0, low}
	vertices[14] = {high, 0, high}
	vertices[15] = {low, 0, high}
	vertices[16] = {low, 0, high}
	vertices[17] = {high, 0, high}
	vertices[18] = {high, 1, high}
	vertices[19] = {low, 1, high}
	vertices[20] = {low, 0, low}
	vertices[21] = {low, 1, low}
	vertices[22] = {high, 0, low}
	vertices[23] = {high, 1, low}

	triangles := make([][3]i64, 12, allocator)
	triangles[0] = {0, 1, 2}
	triangles[1] = {0, 2, 3}
	triangles[2] = {4, 6, 5}
	triangles[3] = {4, 7, 6}
	triangles[4] = {8, 9, 10}
	triangles[5] = {8, 10, 11}
	triangles[6] = {12, 13, 14}
	triangles[7] = {12, 14, 15}
	triangles[8] = {16, 17, 18}
	triangles[9] = {16, 18, 19}
	triangles[10] = {20, 21, 23}
	triangles[11] = {20, 23, 22}

	cull_tags := make([]i64, 12, allocator)
	if is_full_cube {
		cull_tags[0] = 1
		cull_tags[1] = 1
		cull_tags[2] = 0
		cull_tags[3] = 0
		cull_tags[4] = 2
		cull_tags[5] = 2
		cull_tags[6] = 3
		cull_tags[7] = 3
		cull_tags[8] = 4
		cull_tags[9] = 4
		cull_tags[10] = 5
		cull_tags[11] = 5
	} else {
		for index in 0 ..< 12 {
			cull_tags[index] = i64(CULL_FACE_NEVER)
		}
	}

	uvs := make([][2]f64, 24, allocator)
	uvs[0] = {low, 0}
	uvs[1] = {high, 0}
	uvs[2] = {high, 1}
	uvs[3] = {low, 1}
	uvs[4] = {low, 0}
	uvs[5] = {high, 0}
	uvs[6] = {high, 1}
	uvs[7] = {low, 1}
	uvs[8] = {low, low}
	uvs[9] = {high, low}
	uvs[10] = {high, high}
	uvs[11] = {low, high}
	uvs[12] = {low, low}
	uvs[13] = {high, low}
	uvs[14] = {high, high}
	uvs[15] = {low, high}
	uvs[16] = {low, 0}
	uvs[17] = {high, 0}
	uvs[18] = {high, 1}
	uvs[19] = {low, 1}
	uvs[20] = {low, 0}
	uvs[21] = {low, 1}
	uvs[22] = {high, 0}
	uvs[23] = {high, 1}

	return BuiltinMeshData {
		vertices  = vertices,
		triangles = triangles,
		cull_tags = cull_tags,
		uvs       = uvs,
	}
}

build_builtin_cross :: proc(allocator := context.allocator) -> BuiltinMeshData {
	vertices := make([][3]f64, 8, allocator)
	vertices[0] = {0.15, 0.0, 0.15}
	vertices[1] = {0.85, 0.0, 0.85}
	vertices[2] = {0.85, 1.0, 0.85}
	vertices[3] = {0.15, 1.0, 0.15}
	vertices[4] = {0.85, 0.0, 0.15}
	vertices[5] = {0.15, 0.0, 0.85}
	vertices[6] = {0.15, 1.0, 0.85}
	vertices[7] = {0.85, 1.0, 0.15}

	triangles := make([][3]i64, 4, allocator)
	triangles[0] = {0, 1, 2}
	triangles[1] = {0, 2, 3}
	triangles[2] = {4, 5, 6}
	triangles[3] = {4, 6, 7}

	cull_tags := make([]i64, 4, allocator)
	for index in 0 ..< 4 {
		cull_tags[index] = i64(CULL_FACE_NEVER)
	}

	uvs := make([][2]f64, 8, allocator)
	uvs[0] = {0, 0}
	uvs[1] = {1, 0}
	uvs[2] = {1, 1}
	uvs[3] = {0, 1}
	uvs[4] = {0, 0}
	uvs[5] = {1, 0}
	uvs[6] = {1, 1}
	uvs[7] = {0, 1}

	return BuiltinMeshData {
		vertices  = vertices,
		triangles = triangles,
		cull_tags = cull_tags,
		uvs       = uvs,
	}
}

vmesh_parse_bytes :: proc(context_label: string, data: []u8) -> (result: VmeshLod0, error_message: string) {
	if len(data) < size_of(VmeshHeader) {
		return {}, fmt.tprintf("{}: arquivo .vmesh truncado (< 32 bytes)", context_label)
	}

	header := (^VmeshHeader)(raw_data(data))^
	if string(header.magic[:]) != VMESH_MAGIC || header.version < 2 || header.version > VMESH_VERSION {
		return {}, fmt.tprintf("{}: cabeçalho .vmesh inválido (magic='{}', version={})", context_label, string(header.magic[:]), header.version)
	}
	if header.version == 3 && (header.flags & TEMPLATE_FLAG_SPARSE_PRESENT) == 0 {
		return {}, fmt.tprintf("{}: .vmesh v3 sem flag SPARSE_PRESENT", context_label)
	}
	if header.lod_count == 0 || header.meshlet_count == 0 || header.vertex_count == 0 {
		return {}, fmt.tprintf("{}: arquivo .vmesh vazio (lods={}, meshlets={}, verts={})", context_label, header.lod_count, header.meshlet_count, header.vertex_count)
	}

	lod_bytes := int(header.lod_count) * size_of(HeavyTemplate)
	meshlet_bytes := int(header.meshlet_count) * size_of(TemplateMeshlet)
	vertex_bytes := int(header.vertex_count) * size_of([4]f32)
	color_bytes := int(header.vertex_count) * size_of(u32)
	triangle_bytes := int(header.triangle_count) * size_of(u32)

	sparse_bytes := 0
	if header.version == 3 {
		sparse_bytes = size_of(SparseVoxelHeader) +
			SPARSE_BITMASK_WORDS * size_of(u32) +
			SPARSE_PALETTE_MAX * size_of(u32) +
			SPARSE_CELL_COUNT * size_of(u8)
	}

	expected_bytes := size_of(VmeshHeader) + lod_bytes + meshlet_bytes + vertex_bytes + color_bytes + triangle_bytes + sparse_bytes
	if len(data) != expected_bytes {
		return {}, fmt.tprintf("{}: tamanho de .vmesh divergente (lido {}, esperado {})", context_label, len(data), expected_bytes)
	}

	base_pointer := raw_data(data)
	byte_offset := size_of(VmeshHeader)
	file_lods := slice.from_ptr((^HeavyTemplate)(mem.ptr_offset(base_pointer, byte_offset)), int(header.lod_count))
	byte_offset += lod_bytes
	file_meshlets := slice.from_ptr((^TemplateMeshlet)(mem.ptr_offset(base_pointer, byte_offset)), int(header.meshlet_count))
	byte_offset += meshlet_bytes
	file_vertices := slice.from_ptr((^[4]f32)(mem.ptr_offset(base_pointer, byte_offset)), int(header.vertex_count))
	byte_offset += vertex_bytes
	file_colors := slice.from_ptr((^u32)(mem.ptr_offset(base_pointer, byte_offset)), int(header.vertex_count))
	byte_offset += color_bytes
	file_triangles := slice.from_ptr((^u32)(mem.ptr_offset(base_pointer, byte_offset)), int(header.triangle_count))
	byte_offset += triangle_bytes

	parsed := VmeshLod0 {
		file_flags = header.flags,
	}

	if header.version == 3 {
		sparse_header := (^SparseVoxelHeader)(mem.ptr_offset(base_pointer, byte_offset))^
		byte_offset += size_of(SparseVoxelHeader)
		sparse_bitmask := slice.from_ptr((^u32)(mem.ptr_offset(base_pointer, byte_offset)), SPARSE_BITMASK_WORDS)
		byte_offset += SPARSE_BITMASK_WORDS * size_of(u32)
		sparse_palette := slice.from_ptr((^u32)(mem.ptr_offset(base_pointer, byte_offset)), SPARSE_PALETTE_MAX)
		byte_offset += SPARSE_PALETTE_MAX * size_of(u32)
		sparse_color := slice.from_ptr((^u8)(mem.ptr_offset(base_pointer, byte_offset)), SPARSE_CELL_COUNT)

		if sparse_header.grid_dimension != SPARSE_GRID_SIZE {
			return {}, fmt.tprintf("{}: sparse grid_dimension = {} (esperado {})", context_label, sparse_header.grid_dimension, SPARSE_GRID_SIZE)
		}
		if sparse_header.palette_count < 1 || sparse_header.palette_count > SPARSE_PALETTE_MAX {
			return {}, fmt.tprintf("{}: sparse palette_count = {} fora de 1..{}", context_label, sparse_header.palette_count, SPARSE_PALETTE_MAX)
		}
		if sparse_header.occupied_count < 1 || sparse_header.occupied_count > SPARSE_CELL_COUNT {
			return {}, fmt.tprintf("{}: sparse occupied_count = {} fora de 1..{}", context_label, sparse_header.occupied_count, SPARSE_CELL_COUNT)
		}
		popcount := 0
		for word in sparse_bitmask {
			popcount += int(bits.count_ones(word))
		}
		if popcount != int(sparse_header.occupied_count) {
			return {}, fmt.tprintf("{}: sparse popcount(bitmask) = {} difere de occupied_count = {}", context_label, popcount, sparse_header.occupied_count)
		}
		for linear_index in 0 ..< SPARSE_CELL_COUNT {
			if ((sparse_bitmask[linear_index >> 5] >> (uint(linear_index) & 31)) & 1) == 0 {
				continue
			}
			if u32(sparse_color[linear_index]) >= sparse_header.palette_count {
				return {}, fmt.tprintf("{}: sparse célula {} com índice de cor {} >= palette_count {}", context_label, linear_index, sparse_color[linear_index], sparse_header.palette_count)
			}
		}

		parsed.sparse_present = true
		parsed.sparse_header = sparse_header
		parsed.sparse_bitmask = sparse_bitmask
		parsed.sparse_palette = sparse_palette
		parsed.sparse_color = sparse_color
	}

	lod0 := file_lods[0]
	if lod0.meshlet_count == 0 || u64(lod0.meshlet_base) + u64(lod0.meshlet_count) > u64(header.meshlet_count) {
		return {}, fmt.tprintf("{}: LOD 0 inválido no .vmesh", context_label)
	}
	if lod0.meshlet_base != 0 {
		return {}, fmt.tprintf("{}: LOD 0 não é o primeiro no .vmesh", context_label)
	}
	lod0_meshlets := file_meshlets[lod0.meshlet_base : lod0.meshlet_base + lod0.meshlet_count]

	expected_vertex_count: u32 = 0
	expected_triangle_count: u32 = 0
	for meshlet, meshlet_index in lod0_meshlets {
		if meshlet.vertex_count == 0 || meshlet.vertex_count > HEAVY_MESHLET_MAX_VERTICES {
			return {}, fmt.tprintf("{}: meshlet {} com vertex_count inválido ({})", context_label, meshlet_index, meshlet.vertex_count)
		}
		if meshlet.triangle_count == 0 || meshlet.triangle_count > HEAVY_MESHLET_MAX_TRIANGLES {
			return {}, fmt.tprintf("{}: meshlet {} com triangle_count inválido ({})", context_label, meshlet_index, meshlet.triangle_count)
		}
		if meshlet.vertex_offset != expected_vertex_count || meshlet.triangle_offset != expected_triangle_count {
			return {}, fmt.tprintf("{}: meshlets do LOD 0 não são contíguos no .vmesh (meshlet {})", context_label, meshlet_index)
		}
		if u64(meshlet.vertex_offset) + u64(meshlet.vertex_count) > u64(header.vertex_count) ||
		   u64(meshlet.triangle_offset) + u64(meshlet.triangle_count) > u64(header.triangle_count) {
			return {}, fmt.tprintf("{}: meshlet {} fora dos limites do arquivo .vmesh", context_label, meshlet_index)
		}
		for triangle_index in 0 ..< meshlet.triangle_count {
			packed_triangle := file_triangles[meshlet.triangle_offset + triangle_index]
			if (packed_triangle & 0xFF) >= meshlet.vertex_count ||
			   ((packed_triangle >> 8) & 0xFF) >= meshlet.vertex_count ||
			   ((packed_triangle >> 16) & 0xFF) >= meshlet.vertex_count {
				return {}, fmt.tprintf("{}: meshlet {} com índice de triângulo fora do meshlet", context_label, meshlet_index)
			}
		}
		expected_vertex_count += meshlet.vertex_count
		expected_triangle_count += meshlet.triangle_count
	}

	parsed.meshlets = lod0_meshlets
	parsed.verts = file_vertices[:expected_vertex_count]
	parsed.cols = file_colors[:expected_vertex_count]
	parsed.tris = file_triangles[:expected_triangle_count]
	return parsed, ""
}
