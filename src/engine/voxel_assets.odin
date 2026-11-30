package engine


import "core:c"
import "core:encoding/json"
import "core:fmt"
import "core:log"
import "core:math"
import "core:math/bits"
import "core:mem"
import "core:os"
import "core:strings"
import "core:time"
import tracy "../../vendor/tracy"
import "core:path/filepath"
import "core:slice"
import stbi "vendor:stb/image"

ASSETS_DEFAULT_PATH :: "assets/blocks.json"


VERTEX_POOL_CAPACITY           :: 65536
TRIANGLE_POOL_CAPACITY         :: 65536
UV_POOL_CAPACITY               :: 16384
HEAVY_TEMPLATE_POOL_CAPACITY   :: 256
TEMPLATE_MESHLET_POOL_CAPACITY :: 4096
MAX_ASSET_TEXTURE_DIM  :: 256


PHYSICS_FLAG_BLOCKING  :: 1
PHYSICS_FLAG_HITTABLE  :: 2
PHYSICS_FLAG_CLIMBABLE :: 4 
PHYSICS_FLAG_LIQUID    :: 8 

PHYSICS_DEFAULT_FRICTION     :: 0.6
PHYSICS_DEFAULT_RESTITUTION  :: 0.0

PhysicsDefinition :: struct {
	flags:       u32,
	friction:    f32,
	restitution: f32,
}

VoxelAssets :: struct {
	loaded:          bool,
	templates:       []MeshTemplate,
	heavy_templates: []HeavyTemplate,
	meshlets:        []TemplateMeshlet,
	vertices:        [][4]f32,
	colors:          []u32,
	triangles:       []u32, 
	uvs:             [][2]f32, 
	registry:        [BLOCK_REGISTRY_CAPACITY]BlockDefinition,
	block_names:     []string, 
	texture_pixels:    []u8,
	texture_width:     u32,
	texture_height:    u32,
	texture_layers:    u32,
	texture_mip_chain: Texture_Mip_Chain,
	layer_of:          map[string]int, 
	sparse_descriptors: [MESH_TEMPLATE_CAPACITY]SparseTemplateDescriptor,
	sparse_bitmasks:    []u32,
	sparse_palettes:    []u32,
	sparse_colors:      []u8,
	emitter_definitions: [LIGHT_EMITTER_CAPACITY]LightEmitterDefinition,
	emitter_count:      u32,
	stats_textures_decoded: u64,
	stats_texture_bytes:    u64,
	stats_decode_ms:        f64,
}

voxel_physics: [BLOCK_REGISTRY_CAPACITY]PhysicsDefinition

voxel_assets: VoxelAssets

assets_json_mesh :: struct {
	name:      string `json:"name"`,
	path:      string `json:"path"`,
	vertices:  [][3]f64 `json:"vertices"`,
	triangles: [][3]i64 `json:"triangles"`,
	cull_tags: []i64 `json:"cull_tags"`,
	uvs:       [][2]f64 `json:"uvs"`,
}

assets_json_texture :: struct {
	name: string `json:"name"`,
	path: string `json:"path"`,
}

assets_json_block :: struct {
	id:           i64 `json:"id"`,
	name:         string `json:"name"`,
	mesh:         string `json:"mesh"`,
	transparent:  bool `json:"transparent"`,
	cast_shadows: Maybe(bool) `json:"cast_shadows"`,
	solid:        Maybe(bool) `json:"solid"`,
	physics:      json.Value `json:"physics"`,
	texture:      json.Value `json:"texture"`,
	emission:     json.Value `json:"emission"`,
	light:        json.Value `json:"light"`,
}

asset_tex_dim :: struct {
	name:   string,
	width:  int,
	height: int,
}

assets_json_doc :: struct {
	meshes:   []assets_json_mesh `json:"meshes"`,
	textures: []assets_json_texture `json:"textures"`,
	emitters: []json.Value `json:"emitters"`,
	blocks:   []assets_json_block `json:"blocks"`,
}

Vmesh_Lod0 :: struct {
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


assets_load :: proc() {
	path := ASSETS_DEFAULT_PATH
	data, ferr := os.read_entire_file_from_path(path, context.temp_allocator)
	if ferr != nil {
		log.warnf(
			"{} não encontrado; usando built-ins (templates cubo/planta, registry ids 1..3, paleta procedural)",
			path,
		)
		physics_init_builtin()
		return
	}

	doc: assets_json_doc
	unmarshal_err := json.unmarshal(data, &doc, allocator = context.temp_allocator)
	if unmarshal_err != nil {
		assets_fatal("{}: JSON inválido: {}", path, unmarshal_err)
	}

	assets_build_meshes(&doc, path)
	assets_build_textures(&doc, path)
	assets_build_blocks(&doc)
	voxel_assets.layer_of = nil

	voxel_assets.loaded = true

	log.infof(
		"VS-12: assets carregados de {} — {} malhas, {} texturas ({}x{}x{}), {} blocos | VS-21: {} texturas decodificadas, {} bytes",
		path,
		len(voxel_assets.templates) - 1,
		voxel_assets.texture_layers,
		voxel_assets.texture_width,
		voxel_assets.texture_height,
		voxel_assets.texture_layers,
		len(doc.blocks),
		voxel_assets.stats_textures_decoded,
		voxel_assets.stats_texture_bytes,
	)
	log.infof("VS-21: decode/flip de texturas em {:.2f} ms (zone assets_texture_decode no upload)", voxel_assets.stats_decode_ms)
	biomes_load()
}

assets_destroy :: proc() {
	assets_release_upload_staging()
	delete(voxel_assets.templates)
	delete(voxel_assets.vertices)
	delete(voxel_assets.uvs)
	for name in voxel_assets.block_names {
		if name != "" do delete(name)
	}
	delete(voxel_assets.block_names)
	delete(voxel_assets.texture_pixels)
	texture_mip_chain_destroy(&voxel_assets.texture_mip_chain)
	voxel_assets = {}
}


block_is_solid :: proc "contextless" (block_id: u32) -> bool {
	if block_id == 0 do return false
	if voxel_assets.loaded {
		return voxel_assets.registry[block_id].flags & BLOCK_DEFINITION_FLAG_NON_SOLID == 0
	}
	return block_id != 4
}

block_is_blocking :: proc "contextless" (block_id: u32) -> bool {
	return voxel_physics[block_id].flags & PHYSICS_FLAG_BLOCKING != 0
}

block_is_hittable :: proc "contextless" (block_id: u32) -> bool {
	return voxel_physics[block_id].flags & PHYSICS_FLAG_HITTABLE != 0
}


flip_rows :: proc(pixels: []u8, width, height: int) {
	stride := width * 4
	row := make([]u8, stride, context.temp_allocator)
	for y in 0 ..< height / 2 {
		opposite := (height - 1 - y) * stride
		base := y * stride
		copy(row, pixels[base:base + stride])
		copy(pixels[base:base + stride], pixels[opposite:opposite + stride])
		copy(pixels[opposite:opposite + stride], row)
	}
}


physics_init_builtin :: proc "contextless" () {
	for id in 1 ..= 3 {
		voxel_physics[id] = PhysicsDefinition{
			flags = PHYSICS_FLAG_BLOCKING | PHYSICS_FLAG_HITTABLE,
			friction = PHYSICS_DEFAULT_FRICTION,
			restitution = PHYSICS_DEFAULT_RESTITUTION,
		}
	}
	voxel_physics[4] = PhysicsDefinition{
		flags = PHYSICS_FLAG_HITTABLE,
		friction = PHYSICS_DEFAULT_FRICTION,
		restitution = PHYSICS_DEFAULT_RESTITUTION,
	}
}

@(private)
vmesh_read :: proc(ctx: string, vmesh_path: string) -> Vmesh_Lod0 {
	data, file_error := os.read_entire_file_from_path(vmesh_path, context.temp_allocator)
	if file_error != nil {
		assets_fatal("{}: arquivo .vmesh não encontrado em '{}'", ctx, vmesh_path)
	}
	if len(data) < size_of(VmeshHeader) {
		assets_fatal("{}: arquivo .vmesh truncado (< 32 bytes)", ctx)
	}

	header := (^VmeshHeader)(raw_data(data))^
	if string(header.magic[:]) != VMESH_MAGIC || header.version < 2 || header.version > VMESH_VERSION {
		assets_fatal("{}: cabeçalho .vmesh inválido (magic='{}', version={})", ctx, string(header.magic[:]), header.version)
	}
	if header.version == 3 && (header.flags & TEMPLATE_FLAG_SPARSE_PRESENT) == 0 {
		assets_fatal("{}: .vmesh v3 sem flag SPARSE_PRESENT — regenere com o vox2vmesh v3", ctx)
	}
	if header.lod_count == 0 || header.meshlet_count == 0 || header.vertex_count == 0 {
		assets_fatal("{}: arquivo .vmesh vazio (lods={}, meshlets={}, verts={})", ctx, header.lod_count, header.meshlet_count, header.vertex_count)
	}

	lod_bytes      := int(header.lod_count)      * size_of(HeavyTemplate)
	meshlet_bytes  := int(header.meshlet_count)  * size_of(TemplateMeshlet)
	vertex_bytes   := int(header.vertex_count)   * size_of([4]f32)
	color_bytes    := int(header.vertex_count)   * size_of(u32)
	triangle_bytes := int(header.triangle_count) * size_of(u32)

	sparse_bytes := 0
	if header.version == 3 {
		sparse_bytes = size_of(SparseVoxelHeader) +
			SPARSE_BITMASK_WORDS * size_of(u32) +
			SPARSE_PALETTE_MAX * size_of(u32) +
			SPARSE_CELL_COUNT * size_of(u8)
	}

	expected := size_of(VmeshHeader) + lod_bytes + meshlet_bytes + vertex_bytes + color_bytes + triangle_bytes + sparse_bytes
	if len(data) != expected {
		assets_fatal("{}: tamanho de .vmesh divergente (lido {}, esperado {})", ctx, len(data), expected)
	}

	base := raw_data(data)
	offset := size_of(VmeshHeader)
	file_lods     := slice.from_ptr((^HeavyTemplate)(mem.ptr_offset(base, offset)), int(header.lod_count));       offset += lod_bytes
	file_meshlets := slice.from_ptr((^TemplateMeshlet)(mem.ptr_offset(base, offset)), int(header.meshlet_count)); offset += meshlet_bytes
	file_verts    := slice.from_ptr((^[4]f32)(mem.ptr_offset(base, offset)), int(header.vertex_count));            offset += vertex_bytes
	file_cols     := slice.from_ptr((^u32)(mem.ptr_offset(base, offset)), int(header.vertex_count));               offset += color_bytes
	file_tris     := slice.from_ptr((^u32)(mem.ptr_offset(base, offset)), int(header.triangle_count));             offset += triangle_bytes

	result := Vmesh_Lod0{
		file_flags = header.flags,
	}

	if header.version == 3 {
		sparse_header := (^SparseVoxelHeader)(mem.ptr_offset(base, offset))^
		offset += size_of(SparseVoxelHeader)
		sparse_bitmask := slice.from_ptr((^u32)(mem.ptr_offset(base, offset)), SPARSE_BITMASK_WORDS); offset += SPARSE_BITMASK_WORDS * size_of(u32)
		sparse_palette := slice.from_ptr((^u32)(mem.ptr_offset(base, offset)), SPARSE_PALETTE_MAX);   offset += SPARSE_PALETTE_MAX * size_of(u32)
		sparse_color   := slice.from_ptr((^u8)(mem.ptr_offset(base, offset)), SPARSE_CELL_COUNT)

		if sparse_header.grid_dimension != SPARSE_GRID_SIZE {
			assets_fatal("{}: sparse grid_dimension = {} (esperado {})", ctx, sparse_header.grid_dimension, SPARSE_GRID_SIZE)
		}
		if sparse_header.palette_count < 1 || sparse_header.palette_count > SPARSE_PALETTE_MAX {
			assets_fatal("{}: sparse palette_count = {} fora de 1..{}", ctx, sparse_header.palette_count, SPARSE_PALETTE_MAX)
		}
		if sparse_header.occupied_count < 1 || sparse_header.occupied_count > SPARSE_CELL_COUNT {
			assets_fatal("{}: sparse occupied_count = {} fora de 1..{}", ctx, sparse_header.occupied_count, SPARSE_CELL_COUNT)
		}
		popcount := 0
		for word in sparse_bitmask {
			popcount += int(bits.count_ones(word))
		}
		if popcount != int(sparse_header.occupied_count) {
			assets_fatal("{}: sparse popcount(bitmask) = {} difere de occupied_count = {}", ctx, popcount, sparse_header.occupied_count)
		}
		for linear in 0 ..< SPARSE_CELL_COUNT {
			if ((sparse_bitmask[linear >> 5] >> (uint(linear) & 31)) & 1) == 0 do continue
			if u32(sparse_color[linear]) >= sparse_header.palette_count {
				assets_fatal("{}: sparse célula {} com índice de cor {} >= palette_count {}", ctx, linear, sparse_color[linear], sparse_header.palette_count)
			}
		}

		result.sparse_present = true
		result.sparse_header  = sparse_header
		result.sparse_bitmask = sparse_bitmask
		result.sparse_palette = sparse_palette
		result.sparse_color   = sparse_color
	}

	lod0 := file_lods[0]
	if lod0.meshlet_count == 0 || u64(lod0.meshlet_base) + u64(lod0.meshlet_count) > u64(header.meshlet_count) {
		assets_fatal("{}: LOD 0 inválido no .vmesh", ctx)
	}
	lod0_meshlets := file_meshlets[lod0.meshlet_base : lod0.meshlet_base + lod0.meshlet_count]

	if lod0.meshlet_base != 0 {
		assets_fatal("{}: LOD 0 não é o primeiro no .vmesh", ctx)
	}
	expect_vertex_count:   u32 = 0
	expect_triangle_count: u32 = 0
	for meshlet, meshlet_index in lod0_meshlets {
		if meshlet.vertex_count == 0 || meshlet.vertex_count > HEAVY_MESHLET_MAX_VERTICES {
			assets_fatal("{}: meshlet {} com vertex_count inválido ({})", ctx, meshlet_index, meshlet.vertex_count)
		}
		if meshlet.triangle_count == 0 || meshlet.triangle_count > HEAVY_MESHLET_MAX_TRIANGLES {
			assets_fatal("{}: meshlet {} com triangle_count inválido ({})", ctx, meshlet_index, meshlet.triangle_count)
		}
		if meshlet.vertex_offset != expect_vertex_count || meshlet.triangle_offset != expect_triangle_count {
			assets_fatal("{}: meshlets do LOD 0 não são contíguos no .vmesh (meshlet {})", ctx, meshlet_index)
		}
		if u64(meshlet.vertex_offset) + u64(meshlet.vertex_count) > u64(header.vertex_count) ||
		   u64(meshlet.triangle_offset) + u64(meshlet.triangle_count) > u64(header.triangle_count) {
			assets_fatal("{}: meshlet {} fora dos limites do arquivo .vmesh", ctx, meshlet_index)
		}
		for t in 0 ..< meshlet.triangle_count {
			packed_tri := file_tris[meshlet.triangle_offset + t]
			if (packed_tri & 0xFF) >= meshlet.vertex_count ||
			   ((packed_tri >> 8) & 0xFF) >= meshlet.vertex_count ||
			   ((packed_tri >> 16) & 0xFF) >= meshlet.vertex_count {
				assets_fatal("{}: meshlet {} com índice de triângulo fora do meshlet", ctx, meshlet_index)
			}
		}
		expect_vertex_count += meshlet.vertex_count
		expect_triangle_count += meshlet.triangle_count
	}

	result.meshlets = lod0_meshlets
	result.verts    = file_verts[:expect_vertex_count]
	result.cols     = file_cols[:expect_vertex_count]
	result.tris     = file_tris[:expect_triangle_count]
	return result
}

@(private)
assets_load_vmesh :: proc(
	ctx: string,
	vmesh_path: string,
	templates: ^[dynamic]MeshTemplate,
	heavy_templates: ^[dynamic]HeavyTemplate,
	meshlets: ^[dynamic]TemplateMeshlet,
	vertices: ^[dynamic][4]f32,
	colors: ^[dynamic]u32,
	triangles: ^[dynamic]u32,
	sparse_bitmasks: ^[dynamic]u32,
	sparse_palettes: ^[dynamic]u32,
	sparse_colors: ^[dynamic]u8,
) {
	source := vmesh_read(ctx, vmesh_path)
	flags := (source.file_flags & ~u32(TEMPLATE_FLAG_HEAVY)) | TEMPLATE_FLAG_VMESH
	if !source.sparse_present {
		flags &= ~u32(TEMPLATE_FLAG_SPARSE_PRESENT)
	}

	if len(vertices^) + len(source.verts) > VERTEX_POOL_CAPACITY ||
	   len(triangles^) + len(source.tris) > TRIANGLE_POOL_CAPACITY {
		assets_fatal("{}: capacidade dos pools de geometria excedida", ctx)
	}

	if source.sparse_present {
		template_index := len(templates^)
		voxel_assets.sparse_descriptors[template_index] = SparseTemplateDescriptor{
			bitmask_word_offset = u32(len(sparse_bitmasks^)),
			palette_offset      = u32(len(sparse_palettes^)),
			color_offset        = u32(len(sparse_colors^)),
			palette_count       = source.sparse_header.palette_count,
			source_size_x       = source.sparse_header.source_size_x,
			source_size_y       = source.sparse_header.source_size_y,
			source_size_z       = source.sparse_header.source_size_z,
		}
		append(sparse_bitmasks, ..source.sparse_bitmask)
		append(sparse_palettes, ..source.sparse_palette)
		append(sparse_colors,   ..source.sparse_color)
	}

	vertex_base   := u32(len(vertices^))
	triangle_base := u32(len(triangles^))

	if len(source.meshlets) == 1 {
		meshlet := source.meshlets[0]
		worst := compute_worst_case_tris(source.tris)
		if meshlet.vertex_count <= MAX_TEMPLATE_VERTICES &&
		   meshlet.triangle_count <= MAX_TEMPLATE_TRIANGLES &&
		   worst <= MAX_TEMPLATE_TRIANGLES {
			append(vertices,  ..source.verts)
			append(colors,    ..source.cols)
			append(triangles, ..source.tris)
			append(templates, MeshTemplate{
				vertex_offset   = vertex_base,
				vertex_count    = meshlet.vertex_count,
				triangle_offset = triangle_base,
				triangle_count  = meshlet.triangle_count,
				worst_case_tris = worst,
				flags           = flags,
				uv_offset       = NO_TEMPLATE_UV_OFFSET,
				heavy_index     = 0,
			})
			return
		}
	}

	if len(heavy_templates^) + 1 > HEAVY_TEMPLATE_POOL_CAPACITY ||
	   len(meshlets^) + len(source.meshlets) > TEMPLATE_MESHLET_POOL_CAPACITY {
		assets_fatal("{}: capacidade dos pools heavy/meshlets excedida", ctx)
	}

	heavy_index  := u32(len(heavy_templates^))
	meshlet_base := u32(len(meshlets^))

	append(vertices,  ..source.verts)
	append(colors,    ..source.cols)
	append(triangles, ..source.tris)

	for meshlet in source.meshlets {
		emitted := meshlet
		emitted.vertex_offset   += vertex_base
		emitted.triangle_offset += triangle_base
		emitted.uv_offset        = NO_TEMPLATE_UV_OFFSET
		append(meshlets, emitted)
	}

	append(heavy_templates, HeavyTemplate{
		meshlet_base  = meshlet_base,
		meshlet_count = u32(len(source.meshlets)),
		lod_info      = 1 << 16,
		lod_error     = 0.0,
	})

	append(templates, MeshTemplate{
		vertex_offset   = 0,
		vertex_count    = 0,
		triangle_offset = 0,
		triangle_count  = 0,
		worst_case_tris = 0,
		flags           = flags | TEMPLATE_FLAG_HEAVY,
		uv_offset       = NO_TEMPLATE_UV_OFFSET,
		heavy_index     = heavy_index,
	})
}

@(private)
assets_build_meshes :: proc(doc: ^assets_json_doc, json_path: string) {
	if len(doc.meshes) > MESH_TEMPLATE_CAPACITY {
		assets_fatal("mais de {} malhas (templates)", MESH_TEMPLATE_CAPACITY)
	}

	base_dir := filepath.dir(json_path)

	templates       := make([dynamic]MeshTemplate, 0, len(doc.meshes) + 1, context.temp_allocator)
	append(&templates, MeshTemplate{uv_offset = NO_TEMPLATE_UV_OFFSET})
	heavy_templates := make([dynamic]HeavyTemplate, 0, HEAVY_TEMPLATE_POOL_CAPACITY, context.temp_allocator)
	meshlets        := make([dynamic]TemplateMeshlet, 0, TEMPLATE_MESHLET_POOL_CAPACITY, context.temp_allocator)
	vertices        := make([dynamic][4]f32, 0, 1024, context.temp_allocator)
	colors          := make([dynamic]u32, 0, 1024, context.temp_allocator)
	triangles       := make([dynamic]u32, 0, 1024, context.temp_allocator)
	uvs             := make([dynamic][2]f32, 0, 256, context.temp_allocator)
	sparse_bitmasks := make([dynamic]u32, 0, SPARSE_BITMASK_WORDS, context.temp_allocator)
	sparse_palettes := make([dynamic]u32, 0, SPARSE_PALETTE_MAX, context.temp_allocator)
	sparse_colors   := make([dynamic]u8, 0, SPARSE_CELL_COUNT, context.temp_allocator)

	mesh_names := make(map[string]int, len(doc.meshes), context.temp_allocator)

	for mesh, i in doc.meshes {
		ctx := fmt_mesh_where(mesh.name, i)
		if mesh.name == "" {
			assets_fatal("malha[{}]: campo 'name' ausente ou vazio", i)
		}
		if mesh.name in mesh_names {
			assets_fatal("{}: nome duplicado", ctx)
		}
		mesh_names[mesh.name] = i + 1

		if mesh.path != "" {
			if len(mesh.vertices) > 0 || len(mesh.triangles) > 0 || len(mesh.cull_tags) > 0 || len(mesh.uvs) > 0 {
				assets_fatal("{}: 'path' não pode ser combinado com 'vertices', 'triangles', 'cull_tags' ou 'uvs'", ctx)
			}
			if !strings.has_suffix(mesh.path, ".vmesh") {
				assets_fatal("{}: extensão não suportada em '{}' (esperado .vmesh)", ctx, mesh.path)
			}
			full, _ := filepath.join({base_dir, mesh.path}, context.temp_allocator)
			assets_load_vmesh(ctx, full, &templates, &heavy_templates, &meshlets, &vertices, &colors, &triangles, &sparse_bitmasks, &sparse_palettes, &sparse_colors)
			continue
		}

		if len(mesh.vertices) == 0 {
			assets_fatal("{}: campo 'vertices' ausente ou vazio", ctx)
		}
		if len(mesh.triangles) == 0 {
			assets_fatal("{}: campo 'triangles' ausente ou vazio", ctx)
		}

		if len(mesh.vertices) > MAX_TEMPLATE_VERTICES {
			assets_fatal("{}: {} vértices excede o máximo de {}", ctx, len(mesh.vertices), MAX_TEMPLATE_VERTICES)
		}
		if len(mesh.triangles) > MAX_TEMPLATE_TRIANGLES {
			assets_fatal("{}: {} triângulos excede o máximo de {}", ctx, len(mesh.triangles), MAX_TEMPLATE_TRIANGLES)
		}
		for v, j in mesh.vertices {
			if v.x < 0 || v.x > 1 || v.y < 0 || v.y > 1 || v.z < 0 || v.z > 1 {
				assets_fatal("{}: vértice {} fora de [0,1]³: ({}, {}, {})", ctx, j, v.x, v.y, v.z)
			}
		}
		has_uvs := mesh.uvs != nil
		if has_uvs && len(mesh.uvs) != len(mesh.vertices) {
			assets_fatal("{}: {} UVs para {} vértices", ctx, len(mesh.uvs), len(mesh.vertices))
		}
		packed: []u32 = make([]u32, len(mesh.triangles), context.temp_allocator)
		has_flush_faces := false
		for t, j in mesh.triangles {
			for idx in t {
				if idx < 0 || idx >= i64(len(mesh.vertices)) {
					assets_fatal("{}: triângulo {} índice {} fora do range 0..{}", ctx, j, idx, len(mesh.vertices) - 1)
				}
			}
			tag := u32(CULL_FACE_NEVER)
			if mesh.cull_tags != nil {
				if len(mesh.cull_tags) != len(mesh.triangles) {
					assets_fatal("{}: {} cull_tags para {} triângulos", ctx, len(mesh.cull_tags), len(mesh.triangles))
				}
				raw := mesh.cull_tags[j]
				if (raw >= 0 && raw <= 5) || raw == CULL_FACE_NEVER {
					tag = u32(raw)
				} else {
					assets_fatal("{}: cull_tag do triângulo {} inválido: {} (esperado 0..5 ou {})", ctx, j, raw, CULL_FACE_NEVER)
				}
			}
			if tag <= 5 do has_flush_faces = true
			packed[j] = pack_template_triangle(u32(t.x), u32(t.y), u32(t.z), tag)
		}
		worst := compute_worst_case_tris(packed)
		if worst > MAX_TEMPLATE_TRIANGLES {
			assets_fatal("{}: pior caso de {} triângulos excede o máximo de {} (culling direcional)", ctx, worst, MAX_TEMPLATE_TRIANGLES)
		}
		if has_uvs {
			for uv, j in mesh.uvs {
				if uv.x < 0 || uv.x > 1 || uv.y < 0 || uv.y > 1 {
					assets_fatal("{}: UV do vértice {} fora de [0,1]²: ({}, {})", ctx, j, uv.x, uv.y)
				}
			}
		}

		if len(vertices) + len(mesh.vertices) > VERTEX_POOL_CAPACITY {
			assets_fatal("pools de template excedem a capacidade de {} vértices ({} no total)", VERTEX_POOL_CAPACITY, len(vertices) + len(mesh.vertices))
		}
		if len(triangles) + len(packed) > TRIANGLE_POOL_CAPACITY {
			assets_fatal("pools de template excedem a capacidade de {} triângulos ({} no total)", TRIANGLE_POOL_CAPACITY, len(triangles) + len(packed))
		}
		uv_offset := u32(NO_TEMPLATE_UV_OFFSET)
		if has_uvs {
			if len(uvs) + len(mesh.uvs) > UV_POOL_CAPACITY {
				assets_fatal("pool de UVs excede a capacidade de {} entradas ({} no total)", UV_POOL_CAPACITY, len(uvs) + len(mesh.uvs))
			}
			uv_offset = u32(len(uvs))
			for uv in mesh.uvs do append(&uvs, [2]f32{f32(uv.x), f32(uv.y)})
		}
		flags := u32(0)
		if has_flush_faces do flags = TEMPLATE_FLAG_HAS_FLUSH_FACES
		if mesh_is_unit_full_cube(mesh.vertices, mesh.triangles, mesh.cull_tags) {
			flags |= TEMPLATE_FLAG_FULL_CUBE
		}
		append(
			&templates,
			MeshTemplate {
				vertex_offset = u32(len(vertices)),
				vertex_count = u32(len(mesh.vertices)),
				triangle_offset = u32(len(triangles)),
				triangle_count = u32(len(packed)),
				worst_case_tris = worst,
				flags = flags,
				uv_offset = uv_offset,
			},
		)
		for v in mesh.vertices do append(&vertices, [4]f32{f32(v.x), f32(v.y), f32(v.z), 0})
		for t in packed do append(&triangles, t)

		for len(colors) < len(vertices) {
			append(&colors, 0)
		}
	}

	assert(len(colors) == len(vertices), "colors deve estar alinhado a vertices")

	voxel_assets.templates       = slice.clone(templates[:], context.allocator)
	voxel_assets.heavy_templates = slice.clone(heavy_templates[:], context.allocator)
	voxel_assets.meshlets        = slice.clone(meshlets[:], context.allocator)
	voxel_assets.vertices        = slice.clone(vertices[:], context.allocator)
	voxel_assets.colors          = slice.clone(colors[:], context.allocator)
	voxel_assets.triangles       = slice.clone(triangles[:], context.allocator)
	voxel_assets.uvs             = slice.clone(uvs[:], context.allocator)
	voxel_assets.sparse_bitmasks = slice.clone(sparse_bitmasks[:], context.allocator)
	voxel_assets.sparse_palettes = slice.clone(sparse_palettes[:], context.allocator)
	voxel_assets.sparse_colors   = slice.clone(sparse_colors[:], context.allocator)
}

@(private)
assets_build_textures :: proc(doc: ^assets_json_doc, json_path: string) {
	decode_start := time.tick_now()
	if len(doc.textures) > ALBEDO_PALETTE_LAYERS {
		assets_fatal("mais de {} texturas", ALBEDO_PALETTE_LAYERS)
	}

	names := make(map[string]int, len(doc.textures), context.temp_allocator)
	layer_of := make(map[string]int, len(doc.textures), context.temp_allocator)
	dims := make([dynamic]asset_tex_dim, 0, len(doc.textures), context.temp_allocator)
	ref_width, ref_height := 0, 0
	pixels: []u8

	base_dir := "."
	if index := strings.last_index(json_path, "/"); index >= 0 {
		base_dir = json_path[:index]
	}

	for tex, i in doc.textures {
		if tex.name == "" {
			assets_fatal("textura[{}]: campo 'name' ausente ou vazio", i)
		}
		ctx := fmt.tprintf("textura '%v'", tex.name)
		if tex.name in names do assets_fatal("{}: nome duplicado", ctx)
		names[tex.name] = i
		if tex.path == "" {
			assets_fatal("{}: campo 'path' ausente ou vazio", ctx)
		}

		full := tex.path
		if base_dir != "." {
			full = strings.concatenate({base_dir, "/", tex.path}, context.temp_allocator)
		}
		data, ferr := os.read_entire_file_from_path(full, context.temp_allocator)
		if ferr != nil {
			assets_fatal("{}: PNG não encontrado: {}", ctx, tex.path)
		}

		w, h: c.int
		channels_in_file: c.int
		decoded := stbi.load_from_memory(raw_data(data), c.int(len(data)), &w, &h, &channels_in_file, 4)
		if decoded == nil {
			assets_fatal("{}: falha ao decodificar {}: {}", ctx, tex.path, stbi.failure_reason())
		}
		defer stbi.image_free(decoded)
		if w <= 0 || h <= 0 || w > c.int(MAX_ASSET_TEXTURE_DIM) || h > c.int(MAX_ASSET_TEXTURE_DIM) {
			assets_fatal("{}: dimensões inválidas em {} ({}x{})", ctx, tex.path, w, h)
		}
		voxel_assets.stats_textures_decoded += 1
		voxel_assets.stats_texture_bytes += u64(w * h * 4)
		layer_size := int(w) * int(h) * 4
		layer_pixels := make([]u8, layer_size, context.temp_allocator)
		mem.copy(raw_data(layer_pixels), decoded, layer_size)
		flip_rows(layer_pixels, int(w), int(h))
		if ref_width == 0 {
			ref_width, ref_height = int(w), int(h)
		}
		append(&dims, {name = tex.name, width = int(w), height = int(h)})

		if pixels == nil {
			pixels = make([]u8, layer_size * len(doc.textures), context.allocator)
		}
		dst := pixels[i * layer_size:]
		mem.copy(raw_data(dst), raw_data(layer_pixels), layer_size)
		layer_of[tex.name] = i
	}

	divergent := false
	for d in dims {
		if d.width != ref_width || d.height != ref_height do divergent = true
	}
	if divergent {
		parts := make([dynamic]string, 0, len(dims), context.temp_allocator)
		for d in dims {
			append(&parts, fmt.tprintf("{} {}x{}", d.name, d.width, d.height))
		}
		assets_fatal("texturas com dimensões divergentes: {}", strings.join(parts[:], ", ", context.temp_allocator))
	}

	voxel_assets.texture_pixels = pixels
	voxel_assets.stats_decode_ms = time.duration_milliseconds(time.tick_since(decode_start))
	voxel_assets.texture_width = u32(ref_width)
	voxel_assets.texture_height = u32(ref_height)
	voxel_assets.texture_layers = u32(len(doc.textures))
	voxel_assets.layer_of = layer_of
}

@(private)
assets_build_blocks :: proc(doc: ^assets_json_doc) {
	mesh_index := make(map[string]u32, len(doc.meshes), context.temp_allocator)
	for mesh, i in doc.meshes {
		mesh_index[mesh.name] = u32(i + 1)
	}

	voxel_assets.emitter_count = 1
	voxel_assets.emitter_definitions = {}
	emitter_names := make(map[string]u32, len(doc.emitters), context.temp_allocator)
	for emitter_value, emitter_idx in doc.emitters {
		emitter_object, is_object := emitter_value.(json.Object)
		if !is_object {
			assets_fatal("emitter[{}]: esperado objeto", emitter_idx)
		}
		name_value, has_name := emitter_object["name"]
		emitter_name, is_name_string := name_value.(string)
		if !has_name || !is_name_string || emitter_name == "" {
			assets_fatal("emitter[{}]: campo 'name' ausente ou vazio", emitter_idx)
		}
		if emitter_name in emitter_names {
			assets_fatal("emitter '{}': nome duplicado", emitter_name)
		}
		definition := assets_parse_light_object(fmt.tprintf("emitter '{}'", emitter_name), emitter_object)
		def_index := assets_append_emitter_definition(definition)
		emitter_names[emitter_name] = def_index
	}

	voxel_assets.block_names = make([]string, BLOCK_REGISTRY_CAPACITY, context.allocator)
	seen: map[i64]string
	defer delete(seen)
	for block, i in doc.blocks {
		ctx := fmt.tprintf("bloco[%v]", i)
		if block.name == "" {
			assets_fatal("{}: campo 'name' ausente ou vazio", ctx)
		}
		ctx = fmt.tprintf("bloco '%v'", block.name)
		if block.id == 0 {
			assets_fatal("{}: id 0 é reservado (AR) e não pode ser definido", ctx)
		}
		if block.id < 0 || block.id > 255 {
			assets_fatal("{}: id {} fora do intervalo 1..255", ctx, block.id)
		}
		if prev, ok := seen[block.id]; ok {
			assets_fatal("{}: id {} duplicado (já usado por '{}')", ctx, block.id, prev)
		}
		seen[block.id] = block.name
		if block.mesh == "" {
			assets_fatal("{}: campo 'mesh' ausente ou vazio", ctx)
		}
		mesh_index_value, ok := mesh_index[block.mesh]
		if !ok {
			assets_fatal("{}: malha '{}' não encontrada", ctx, block.mesh)
		}

		albedo_faces := assets_parse_texture_faces(ctx, block.texture, voxel_assets.layer_of)
		flags: u32 = block.transparent ? BLOCK_DEFINITION_FLAG_TRANSPARENT : 0
		if block.cast_shadows != nil && block.cast_shadows.? {
			flags |= BLOCK_DEFINITION_FLAG_CAST_SHADOWS
		}
		if block.solid != nil && block.solid.? == false {
			flags |= BLOCK_DEFINITION_FLAG_NON_SOLID
		}
		tmpl := voxel_assets.templates[mesh_index_value]
		is_vmesh     := (tmpl.flags & TEMPLATE_FLAG_VMESH) != 0
		is_full_cube := (tmpl.flags & TEMPLATE_FLAG_FULL_CUBE) != 0
		if is_vmesh && !is_full_cube && block.solid == nil {
			flags |= BLOCK_DEFINITION_FLAG_NON_SOLID
		}
		emission_color := assets_parse_emission_color(ctx, block.emission)
		emitter_def_index: u32 = 0
		if block.light != nil {
			if light_name, is_light_string := block.light.(string); is_light_string {
				resolved_index, found_emitter := emitter_names[light_name]
				if !found_emitter {
					assets_fatal("{}: emissor '{}' não encontrado", ctx, light_name)
				}
				emitter_def_index = resolved_index
			} else if light_object, is_light_object := block.light.(json.Object); is_light_object {
				definition := assets_parse_light_object(fmt.tprintf("{}.light", ctx), light_object)
				emitter_def_index = assets_append_emitter_definition(definition)
			} else {
				assets_fatal("{}: campo 'light' deve ser string ou objeto", ctx)
			}
		}
		voxel_assets.registry[block.id] = BlockDefinition {
			mesh_template_index = mesh_index_value,
			pbr_texture_index   = 0,
			flags               = flags,
			albedo_faces        = albedo_faces,
			emitter_def_index   = emitter_def_index,
			emission_color      = emission_color,
		}
		voxel_assets.block_names[block.id] = strings.clone(block.name, context.allocator)
		physics_default: u32 = PHYSICS_FLAG_HITTABLE
		if block.solid == nil || block.solid.? {
			physics_default |= PHYSICS_FLAG_BLOCKING
		}
		voxel_physics[block.id] = assets_parse_physics(ctx, block.physics, physics_default)
		if block.id == 1 {
			names := [6]string{face_names_face(voxel_assets.registry[1].albedo_faces[0]), face_names_face(voxel_assets.registry[1].albedo_faces[1]), face_names_face(voxel_assets.registry[1].albedo_faces[2]), face_names_face(voxel_assets.registry[1].albedo_faces[3]), face_names_face(voxel_assets.registry[1].albedo_faces[4]), face_names_face(voxel_assets.registry[1].albedo_faces[5])}
			log.infof("VS-21 grama albedo_faces FACE_NORMALS(+X,-X,+Y,-Y,+Z,-Z) = {} -> camadas {}", voxel_assets.registry[1].albedo_faces, names)
		}
	}

	missing := make([dynamic]string, 0, 4, context.temp_allocator)
	for id in 1 ..= 4 {
		if voxel_assets.block_names[id] == "" {
			append(&missing, fmt.tprintf("{}", id))
		}
	}
	if len(missing) > 0 {
		assets_fatal("blocos obrigatórios do worldgen ausentes: ids {}", strings.join(missing[:], ", ", context.temp_allocator))
	}


	log.assert(voxel_physics[0].flags == 0, "tabela física: id 0 (AR) deve ser não-bloqueante e não-atingível")
	if voxel_assets.registry[4].flags & BLOCK_DEFINITION_FLAG_NON_SOLID != 0 {
		log.assert(
			!block_is_blocking(4) && block_is_hittable(4),
			"tabela física: planta (id 4) deve ser não-bloqueante e atingível",
		)
	}
}


@(private)
TEXTURE_FACE_KEYS :: [6]string{"top", "bottom", "front", "back", "left", "right"}

@(private)
face_names_face :: proc(layer: u32) -> string {
	for name, index in voxel_assets.layer_of {
		if u32(index) == layer do return name
	}
	return "?"
}

TEXTURE_FACE_TO_SLOT :: [6]int{2, 3, 4, 5, 1, 0}

@(private)
assets_parse_texture_faces :: proc(ctx: string, value: json.Value, layer_of: map[string]int) -> [6]u32 {
	faces: [6]u32
	face_names: [6]string
	if string_value, is_string := value.(string); is_string {
		if string_value == "" {
			assets_fatal("{}: campo 'texture' ausente ou vazio", ctx)
		}
		for i in 0 ..< 6 do face_names[i] = string_value
	} else if object, is_object := value.(json.Object); is_object {
		if len(object) != 6 {
			assets_fatal("{}: objeto 'texture' deve ter exatamente as 6 faces top/bottom/front/back/left/right (recebido {} chaves)", ctx, len(object))
		}
		face_to_slot := TEXTURE_FACE_TO_SLOT
		for key, i in TEXTURE_FACE_KEYS {
			face_value, present := object[key]
			if !present {
				assets_fatal("{}: objeto 'texture' sem a face '{}'", ctx, key)
			}
			face_string, is_face_string := face_value.(string)
			if !is_face_string || face_string == "" {
				assets_fatal("{}: 'texture.{}' deve ser string não vazia", ctx, key)
			}
			face_names[face_to_slot[i]] = face_string
		}
	} else {
		assets_fatal("{}: campo 'texture' deve ser string ou objeto de 6 faces", ctx)
	}
	for i in 0 ..< 6 {
		layer, found := layer_of[face_names[i]]
		if !found {
			assets_fatal("{}: textura '{}' não encontrada (face {})", ctx, face_names[i], i)
		}
		faces[i] = u32(layer)
	}
	return faces
}

@(private)
assets_parse_physics :: proc(ctx: string, value: json.Value, default_flags: u32) -> PhysicsDefinition {
	definition := PhysicsDefinition {
		flags       = default_flags,
		friction    = PHYSICS_DEFAULT_FRICTION,
		restitution = PHYSICS_DEFAULT_RESTITUTION,
	}
	if value == nil do return definition
	object, is_object := value.(json.Object)
	if !is_object {
		assets_fatal("{}: campo 'physics' deve ser um objeto (recebido {})", ctx, variant_type_name(value))
	}
	for key, field in object {
		switch key {
		case "blocking":
			v, ok := field.(bool)
			if !ok do assets_fatal("{}: 'physics.blocking' deve ser booleano", ctx)
			if v do definition.flags |= PHYSICS_FLAG_BLOCKING
			else do definition.flags &= ~u32(PHYSICS_FLAG_BLOCKING)
		case "hittable":
			v, ok := field.(bool)
			if !ok do assets_fatal("{}: 'physics.hittable' deve ser booleano", ctx)
			if v do definition.flags |= PHYSICS_FLAG_HITTABLE
			else do definition.flags &= ~u32(PHYSICS_FLAG_HITTABLE)
		case "friction":
			v, ok := json_number(field)
			if !ok do assets_fatal("{}: 'physics.friction' deve ser número", ctx)
			if v < 0 do assets_fatal("{}: 'physics.friction' = {} fora do limite documentado (≥ 0)", ctx, v)
			definition.friction = f32(v)
		case "restitution":
			v, ok := json_number(field)
			if !ok do assets_fatal("{}: 'physics.restitution' deve ser número", ctx)
			if v < 0 || v > 1 do assets_fatal("{}: 'physics.restitution' = {} fora do limite documentado ([0,1])", ctx, v)
			definition.restitution = f32(v)
		case:
			assets_fatal("{}: flag física desconhecida 'physics.{}' (conhecidas: blocking, hittable, friction, restitution)", ctx, key)
		}
	}
	return definition
}

@(private)
json_number :: proc(value: json.Value) -> (f64, bool) {
	if f, ok := value.(f64); ok do return f, true
	if i, ok := value.(i64); ok do return f64(i), true
	return 0, false
}

@(private)
variant_type_name :: proc(value: json.Value) -> string {
	switch v in value {
	case json.Object:
		return "objeto"
	case json.Array:
		return "array"
	case string:
		return "string"
	case i64:
		return "inteiro"
	case f64:
		return "número"
	case bool:
		return "booleano"
	case json.Null:
		return "null"
	}
	return "?"
}

@(private)
fmt_mesh_where :: proc(name: string, i: int) -> string {
	if name == "" {
		return fmt.tprintf("malha[{}]", i)
	}
	return fmt.tprintf("malha '{}'", name)
}

@(private)
assets_release_upload_staging :: proc() {
	delete(voxel_assets.heavy_templates)
	voxel_assets.heavy_templates = nil
	delete(voxel_assets.meshlets)
	voxel_assets.meshlets = nil
	delete(voxel_assets.colors)
	voxel_assets.colors = nil
	delete(voxel_assets.triangles)
	voxel_assets.triangles = nil
	delete(voxel_assets.sparse_bitmasks)
	voxel_assets.sparse_bitmasks = nil
	delete(voxel_assets.sparse_palettes)
	voxel_assets.sparse_palettes = nil
	delete(voxel_assets.sparse_colors)
	voxel_assets.sparse_colors = nil
}

@(private="file")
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

@(private)
assets_fatal :: proc(format: string, args: ..any) -> ! {
	log.errorf(format, ..args)
	os.exit(1)
}

@(private="file")
assets_append_emitter_definition :: proc(definition: LightEmitterDefinition) -> u32 {
	if voxel_assets.emitter_count >= LIGHT_EMITTER_CAPACITY {
		assets_fatal("limite de {} definições de emissores de luz excedido", LIGHT_EMITTER_CAPACITY - 1)
	}
	index := voxel_assets.emitter_count
	voxel_assets.emitter_definitions[index] = definition
	voxel_assets.emitter_count += 1
	return index
}

@(private="file")
assets_parse_vec3 :: proc(ctx: string, field_name: string, value: json.Value) -> [3]f32 {
	array, is_array := value.(json.Array)
	if !is_array || len(array) != 3 {
		assets_fatal("{}: '{}' deve ser [x, y, z]", ctx, field_name)
	}
	result: [3]f32
	for component_index in 0 ..< 3 {
		parsed, ok := json_number(array[component_index])
		if !ok {
			assets_fatal("{}: '{}[{}]' deve ser número", ctx, field_name, component_index)
		}
		result[component_index] = f32(parsed)
	}
	return result
}

@(private="file")
assets_parse_emission_color :: proc(ctx: string, value: json.Value) -> [3]f32 {
	if value == nil do return {}
	color := assets_parse_vec3(ctx, "emission", value)
	for component_index in 0 ..< 3 {
		if color[component_index] < 0 {
			assets_fatal("{}: 'emission' deve ter componentes >= 0", ctx)
		}
	}
	return color
}

@(private="file")
assets_parse_light_object :: proc(ctx: string, object: json.Object) -> LightEmitterDefinition {
	type_value, has_type := object["type"]
	type_name, is_type_string := type_value.(string)
	if !has_type || !is_type_string {
		assets_fatal("{}: campo 'type' obrigatório (point|spot|directional|aura)", ctx)
	}

	light_type: u32
	switch type_name {
	case "point":
		light_type = LIGHT_TYPE_POINT
	case "spot":
		light_type = LIGHT_TYPE_SPOT
	case "directional":
		light_type = LIGHT_TYPE_DIRECTIONAL
	case "aura":
		light_type = LIGHT_TYPE_AURA
	case:
		assets_fatal("{}: tipo de luz inválido '{}'", ctx, type_name)
	}

	definition := LightEmitterDefinition {
		color        = {1.0, 1.0, 1.0},
		intensity    = 1.0,
		local_offset = {0.5, 0.5, 0.5},
		range        = 12.0,
		direction    = {0.0, -1.0, 0.0},
	}

	cast_shadows := true
	local_rotation := true
	aura_box := true
	source_radius: f32 = 0.08
	softness: f32 = 0.4
	inner_angle_deg: f32 = 20.0
	outer_angle_deg: f32 = 40.0
	half_width: f32 = 1.0
	half_height: f32 = 1.0
	angular_radius: f32 = 0.05
	extents := [3]f32{0.5, 0.5, 0.5}
	flicker_amplitude: f32 = 0.0
	flicker_hz: f32 = 8.0
	pulse_amplitude: f32 = 0.0
	pulse_hz: f32 = 2.0
	has_direction := false

	for key, field in object {
		switch key {
		case "name", "type":
		case "color":
			definition.color = assets_parse_vec3(ctx, "color", field)
			for c_idx in 0 ..< 3 {
				if definition.color[c_idx] < 0 {
					assets_fatal("{}: 'color' deve ser >= 0", ctx)
				}
			}
		case "intensity":
			v, ok := json_number(field)
			if !ok || v <= 0 do assets_fatal("{}: 'intensity' deve ser > 0", ctx)
			definition.intensity = f32(v)
		case "range":
			v, ok := json_number(field)
			if !ok || v <= 0 || v > 128.0 do assets_fatal("{}: 'range' deve estar em (0, 128]", ctx)
			definition.range = f32(v)
		case "offset":
			definition.local_offset = assets_parse_vec3(ctx, "offset", field)
			for c_idx in 0 ..< 3 {
				if definition.local_offset[c_idx] < -2.0 || definition.local_offset[c_idx] > 3.0 {
					assets_fatal("{}: 'offset' fora de [-2, 3]³", ctx)
				}
			}
		case "direction":
			raw_direction := assets_parse_vec3(ctx, "direction", field)
			length_sq := raw_direction.x * raw_direction.x + raw_direction.y * raw_direction.y + raw_direction.z * raw_direction.z
			if length_sq <= 1e-8 do assets_fatal("{}: 'direction' não pode ser nula", ctx)
			inv_len := 1.0 / math.sqrt(length_sq)
			definition.direction = raw_direction * inv_len
			has_direction = true
		case "inner_angle":
			v, ok := json_number(field)
			if !ok do assets_fatal("{}: 'inner_angle' deve ser número", ctx)
			inner_angle_deg = f32(v)
		case "outer_angle":
			v, ok := json_number(field)
			if !ok do assets_fatal("{}: 'outer_angle' deve ser número", ctx)
			outer_angle_deg = f32(v)
		case "source_radius":
			v, ok := json_number(field)
			if !ok || v < 0 || v > 16.0 do assets_fatal("{}: 'source_radius' fora de [0, 16]", ctx)
			source_radius = f32(v)
		case "softness":
			v, ok := json_number(field)
			if !ok || v < 0.05 || v > 8.0 do assets_fatal("{}: 'softness' fora de [0.05, 8]", ctx)
			softness = f32(v)
		case "half_width":
			v, ok := json_number(field)
			if !ok || v < 0.05 || v > 32.0 do assets_fatal("{}: 'half_width' fora de [0.05, 32]", ctx)
			half_width = f32(v)
		case "half_height":
			v, ok := json_number(field)
			if !ok || v < 0.05 || v > 32.0 do assets_fatal("{}: 'half_height' fora de [0.05, 32]", ctx)
			half_height = f32(v)
		case "extents":
			extents = assets_parse_vec3(ctx, "extents", field)
			if extents.x <= 0 || extents.y <= 0 || extents.z <= 0 {
				assets_fatal("{}: 'extents' deve ser > 0", ctx)
			}
		case "aura_shape":
			shape_str, ok := field.(string)
			if !ok do assets_fatal("{}: 'aura_shape' deve ser string", ctx)
			if shape_str == "box" {
				aura_box = true
			} else if shape_str == "ellipsoid" {
				aura_box = false
			} else {
				assets_fatal("{}: 'aura_shape' inválido '{}' (esperado box|ellipsoid)", ctx, shape_str)
			}
		case "cast_shadows":
			b, ok := field.(bool)
			if !ok do assets_fatal("{}: 'cast_shadows' deve ser booleano", ctx)
			cast_shadows = b
		case "local_rotation":
			b, ok := field.(bool)
			if !ok do assets_fatal("{}: 'local_rotation' deve ser booleano", ctx)
			local_rotation = b
		case "flicker":
			v, ok := json_number(field)
			if !ok || v < 0 || v > 1.0 do assets_fatal("{}: 'flicker' fora de [0, 1]", ctx)
			flicker_amplitude = f32(v)
		case "flicker_hz":
			v, ok := json_number(field)
			if !ok || v < 0 || v > 60.0 do assets_fatal("{}: 'flicker_hz' fora de [0, 60]", ctx)
			flicker_hz = f32(v)
		case "pulse":
			v, ok := json_number(field)
			if !ok || v < 0 || v > 1.0 do assets_fatal("{}: 'pulse' fora de [0, 1]", ctx)
			pulse_amplitude = f32(v)
		case "pulse_hz":
			v, ok := json_number(field)
			if !ok || v < 0 || v > 60.0 do assets_fatal("{}: 'pulse_hz' fora de [0, 60]", ctx)
			pulse_hz = f32(v)
		case:
			assets_fatal("{}: campo desconhecido '{}'", ctx, key)
		}
	}

	if (light_type == LIGHT_TYPE_SPOT || light_type == LIGHT_TYPE_DIRECTIONAL) && !has_direction {
		assets_fatal("{}: 'direction' obrigatória para tipo '{}'", ctx, type_name)
	}
	if light_type == LIGHT_TYPE_SPOT {
		if inner_angle_deg < 0 || inner_angle_deg >= outer_angle_deg || outer_angle_deg > 90.0 {
			assets_fatal("{}: ângulos de spot inválidos ({} / {})", ctx, inner_angle_deg, outer_angle_deg)
		}
	}

	flags: u32 = light_type
	if cast_shadows do flags |= LIGHT_FLAG_CAST_SHADOWS
	if local_rotation do flags |= LIGHT_FLAG_LOCAL_ROTATION
	if flicker_amplitude > 0 || pulse_amplitude > 0 do flags |= LIGHT_FLAG_FLICKER
	if light_type == LIGHT_TYPE_AURA && aura_box do flags |= LIGHT_FLAG_AURA_BOX
	definition.type_and_flags = flags

	switch light_type {
	case LIGHT_TYPE_POINT:
		definition.shape_params = {source_radius, softness, 0, 0}
	case LIGHT_TYPE_SPOT:
		cos_inner := math.cos(inner_angle_deg * (math.PI / 180.0))
		cos_outer := math.cos(outer_angle_deg * (math.PI / 180.0))
		definition.shape_params = {cos_inner, cos_outer, source_radius, softness}
	case LIGHT_TYPE_DIRECTIONAL:
		definition.shape_params = {half_width, half_height, angular_radius, softness}
	case LIGHT_TYPE_AURA:
		definition.shape_params = {extents.x, extents.y, extents.z, softness}
	}
	definition.anim_params = {flicker_amplitude, flicker_hz, pulse_amplitude, pulse_hz}
	return definition
}
