package engine

import "core:log"
import "core:os"
import "core:time"
import vpack "../vpack"

ASSETS_DEFAULT_PACK_PATH :: "game.vpack"

PHYSICS_FLAG_BLOCKING :: vpack.PHYSICS_FLAG_BLOCKING
PHYSICS_FLAG_HITTABLE :: vpack.PHYSICS_FLAG_HITTABLE
PHYSICS_FLAG_CLIMBABLE :: vpack.PHYSICS_FLAG_CLIMBABLE
PHYSICS_FLAG_LIQUID :: vpack.PHYSICS_FLAG_LIQUID
PHYSICS_DEFAULT_FRICTION :: vpack.PHYSICS_DEFAULT_FRICTION
PHYSICS_DEFAULT_RESTITUTION :: vpack.PHYSICS_DEFAULT_RESTITUTION

VoxelAssets :: struct {
	loaded:              bool,
	pack_path:           string,
	mods:                []vpack.VpackModInfo,
	templates:           []MeshTemplate,
	heavy_templates:     []HeavyTemplate,
	meshlets:            []TemplateMeshlet,
	vertices:            [][4]f32,
	colors:              []u32,
	triangles:           []u32,
	uvs:                 [][2]f32,
	registry:            []BlockDefinition,
	block_names:         []string,
	texture_width:       u32,
	texture_height:      u32,
	texture_layers:      u32,
	texture_mip_chain:   Texture_Mip_Chain,
	sparse_descriptors:  []SparseTemplateDescriptor,
	sparse_bitmasks:     []u32,
	sparse_palettes:     []u32,
	sparse_colors:       []u8,
	emitter_definitions: []LightEmitterDefinition,
	emitter_count:       u32,
	stats_load_ms:       f64,
	stats_file_bytes:    u64,
}

voxel_physics: []PhysicsDefinition
voxel_assets: VoxelAssets
pack_path_override: string

assets_load :: proc() {
	ZoneN("vpack_load")
	load_start := time.tick_now()

	target_path := pack_path_override
	if target_path == "" {
		target_path = config.pack_path
	}
	if target_path == "" {
		target_path = ASSETS_DEFAULT_PACK_PATH
	}

	raw_bytes, read_error := os.read_entire_file_from_path(target_path, context.temp_allocator)
	if read_error != nil {
		assets_fatal("arquivo .vpack não encontrado em '{}' (execute vox-mod + vox-pack ou run.bat)", target_path)
	}

	decoded: vpack.VpackData
	decode_error: string
	{
		ZoneN("vpack_validate")
		decoded, decode_error = vpack.vpack_decode(raw_bytes, context.allocator)
	}
	if decode_error != "" {
		assets_fatal("{}: falha ao carregar .vpack: {}", target_path, decode_error)
	}

	{
		ZoneN("vpack_unpack")
		voxel_assets = VoxelAssets {
			loaded              = true,
			pack_path           = target_path,
			mods                = decoded.mods,
			templates           = decoded.mesh_templates,
			heavy_templates     = decoded.heavy_templates,
			meshlets            = decoded.template_meshlets,
			vertices            = decoded.template_vertices,
			colors              = decoded.template_colors,
			triangles           = decoded.template_triangles,
			uvs                 = decoded.template_uvs,
			registry            = decoded.block_registry,
			block_names         = decoded.block_names,
			texture_width       = decoded.texture_mip_chain.width,
			texture_height      = decoded.texture_mip_chain.height,
			texture_layers      = decoded.texture_mip_chain.layers,
			texture_mip_chain   = decoded.texture_mip_chain,
			sparse_descriptors  = decoded.sparse_descriptors,
			sparse_bitmasks     = decoded.sparse_bitmasks,
			sparse_palettes     = decoded.sparse_palettes,
			sparse_colors       = decoded.sparse_colors,
			emitter_definitions = decoded.emitter_definitions,
			emitter_count       = u32(len(decoded.emitter_definitions)),
			stats_load_ms       = time.duration_milliseconds(time.tick_since(load_start)),
			stats_file_bytes    = u64(len(raw_bytes)),
		}

		voxel_physics = decoded.block_physics

		voxel_biomes = VoxelBiomes {
			loaded  = true,
			globals = decoded.biome_globals,
			biomes  = decoded.biome_definitions,
			layers  = decoded.biome_noise_layers,
		}
	}

	if len(voxel_physics) > 0 {
		log.assert(voxel_physics[0].flags == 0, "tabela física: id 0 (AR) deve ser não-bloqueante e não-atingível")
	}

	log.infof(
		"VS-33: .vpack carregado de '{}' ({} bytes em {:.2f} ms) — {} mods, {} blocos, {} malhas, {} texturas ({}x{}x{}, {} mips pré-gerados), {} emissores, {} biomas ({} camadas)",
		target_path,
		voxel_assets.stats_file_bytes,
		voxel_assets.stats_load_ms,
		len(voxel_assets.mods),
		max(len(voxel_assets.registry) - 1, 0),
		max(len(voxel_assets.templates) - 1, 0),
		voxel_assets.texture_layers,
		voxel_assets.texture_width,
		voxel_assets.texture_height,
		voxel_assets.texture_layers,
		voxel_assets.texture_mip_chain.level_count,
		max(len(voxel_assets.emitter_definitions) - 1, 0),
		len(voxel_biomes.biomes),
		len(voxel_biomes.layers),
	)
}

assets_destroy :: proc() {
	assets_release_upload_staging()
	for mod_info in voxel_assets.mods {
		if mod_info.mod_id != "" do delete(mod_info.mod_id)
		if mod_info.mod_version != "" do delete(mod_info.mod_version)
	}
	delete(voxel_assets.mods)
	delete(voxel_assets.templates)
	delete(voxel_assets.vertices)
	delete(voxel_assets.uvs)
	delete(voxel_assets.registry)
	delete(voxel_assets.sparse_descriptors)
	delete(voxel_assets.emitter_definitions)
	for name in voxel_assets.block_names {
		if name != "" do delete(name)
	}
	delete(voxel_assets.block_names)
	texture_mip_chain_destroy(&voxel_assets.texture_mip_chain)
	delete(voxel_physics)
	voxel_physics = nil
	voxel_assets = {}
	biomes_destroy()
}

block_is_solid :: proc "contextless" (block_id: u32) -> bool {
	if block_id == 0 do return false
	if int(block_id) >= len(voxel_assets.registry) do return false
	return voxel_assets.registry[block_id].flags & BLOCK_DEFINITION_FLAG_NON_SOLID == 0
}

block_is_blocking :: proc "contextless" (block_id: u32) -> bool {
	if int(block_id) >= len(voxel_physics) do return false
	return voxel_physics[block_id].flags & PHYSICS_FLAG_BLOCKING != 0
}

block_is_hittable :: proc "contextless" (block_id: u32) -> bool {
	if int(block_id) >= len(voxel_physics) do return false
	return voxel_physics[block_id].flags & PHYSICS_FLAG_HITTABLE != 0
}

block_restitution :: proc "contextless" (block_id: u32) -> f32 {
	if int(block_id) >= len(voxel_physics) do return PHYSICS_DEFAULT_RESTITUTION
	return voxel_physics[block_id].restitution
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

@(private)
assets_fatal :: proc(format: string, args: ..any) -> ! {
	log.errorf(format, ..args)
	os.exit(1)
}
