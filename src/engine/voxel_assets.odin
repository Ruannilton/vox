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
	emitter_definitions:       []LightEmitterDefinition,
	emitter_count:             u32,
	structure_definitions:     []StructureDefinition,
	structure_names:           []string,
	structure_handlers:        []string,
	structure_voxels:          []u32,
	structure_palette_entries: []StructurePaletteEntry,
	structure_params:          []StructureParam,
	biome_structures:          []BiomeStructureEntry,
	stats_load_ms:             f64,
	stats_file_bytes:          u64,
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
	validate_vpack_structure_bounds(&decoded, target_path)

	{
		ZoneN("vpack_unpack")
		voxel_assets = VoxelAssets {
			loaded                    = true,
			pack_path                 = target_path,
			mods                      = decoded.mods,
			templates                 = decoded.mesh_templates,
			heavy_templates           = decoded.heavy_templates,
			meshlets                  = decoded.template_meshlets,
			vertices                  = decoded.template_vertices,
			colors                    = decoded.template_colors,
			triangles                 = decoded.template_triangles,
			uvs                       = decoded.template_uvs,
			registry                  = decoded.block_registry,
			block_names               = decoded.block_names,
			texture_width             = decoded.texture_mip_chain.width,
			texture_height            = decoded.texture_mip_chain.height,
			texture_layers            = decoded.texture_mip_chain.layers,
			texture_mip_chain         = decoded.texture_mip_chain,
			sparse_descriptors        = decoded.sparse_descriptors,
			sparse_bitmasks           = decoded.sparse_bitmasks,
			sparse_palettes           = decoded.sparse_palettes,
			sparse_colors             = decoded.sparse_colors,
			emitter_definitions       = decoded.emitter_definitions,
			emitter_count             = u32(len(decoded.emitter_definitions)),
			structure_definitions     = decoded.structure_definitions,
			structure_names           = decoded.structure_names,
			structure_handlers        = decoded.structure_handlers,
			structure_voxels          = decoded.structure_voxels,
			structure_palette_entries = decoded.structure_palette_entries,
			structure_params          = decoded.structure_params,
			biome_structures          = decoded.biome_structures,
			stats_load_ms             = time.duration_milliseconds(time.tick_since(load_start)),
			stats_file_bytes          = u64(len(raw_bytes)),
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
		"VS-34: .vpack carregado de '{}' ({} bytes em {:.2f} ms) — {} mods, {} blocos, {} malhas, {} texturas ({}x{}x{}, {} mips pré-gerados), {} emissores, {} biomas ({} camadas), {} estruturas ({} entradas de bioma)",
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
		len(voxel_assets.structure_definitions),
		len(voxel_assets.biome_structures),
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
	for structure_name in voxel_assets.structure_names {
		if structure_name != "" do delete(structure_name)
	}
	delete(voxel_assets.structure_names)
	for handler_name in voxel_assets.structure_handlers {
		if handler_name != "" do delete(handler_name)
	}
	delete(voxel_assets.structure_handlers)
	delete(voxel_assets.structure_definitions)
	delete(voxel_assets.structure_voxels)
	delete(voxel_assets.structure_palette_entries)
	delete(voxel_assets.structure_params)
	delete(voxel_assets.biome_structures)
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

@(private="file")
validate_vpack_structure_bounds :: proc(decoded: ^vpack.VpackData, target_path: string) {
	if len(decoded.structure_names) != len(decoded.structure_definitions) ||
	   len(decoded.structure_handlers) != len(decoded.structure_definitions) {
		vpack.vpack_data_destroy(decoded)
		assets_fatal("{}: tabelas de nomes/handlers de estruturas inconsistentes no .vpack", target_path)
	}

	block_count := u32(len(decoded.block_registry))
	for definition, structure_index in decoded.structure_definitions {
		if definition.kind != vpack.STRUCTURE_KIND_STATIC && definition.kind != vpack.STRUCTURE_KIND_PROCEDURAL {
			vpack.vpack_data_destroy(decoded)
			assets_fatal("{}: estrutura {} possui kind inválido ({})", target_path, structure_index, definition.kind)
		}

		palette_end := u64(definition.palette_offset) + u64(definition.palette_count)
		if palette_end > u64(len(decoded.structure_palette_entries)) {
			vpack.vpack_data_destroy(decoded)
			assets_fatal("{}: estrutura {} excede limites da paleta de estrutura", target_path, structure_index)
		}
		for entry in decoded.structure_palette_entries[definition.palette_offset : u32(palette_end)] {
			if entry.key_length > vpack.STRUCTURE_KEY_CAPACITY || entry.block_id >= block_count {
				vpack.vpack_data_destroy(decoded)
				assets_fatal("{}: estrutura {} possui entrada de paleta inválida", target_path, structure_index)
			}
		}

		param_end := u64(definition.param_offset) + u64(definition.param_count)
		if param_end > u64(len(decoded.structure_params)) {
			vpack.vpack_data_destroy(decoded)
			assets_fatal("{}: estrutura {} excede limites de parâmetros", target_path, structure_index)
		}
		for param in decoded.structure_params[definition.param_offset : u32(param_end)] {
			if param.key_length > vpack.STRUCTURE_KEY_CAPACITY {
				vpack.vpack_data_destroy(decoded)
				assets_fatal("{}: estrutura {} possui parâmetro com key_length inválido", target_path, structure_index)
			}
		}

		if definition.kind == vpack.STRUCTURE_KIND_STATIC {
			if definition.size[0] == 0 || definition.size[0] > vpack.MAX_STRUCTURE_EXTENT_XZ ||
			   definition.size[1] == 0 || definition.size[1] > vpack.MAX_STRUCTURE_EXTENT_Y ||
			   definition.size[2] == 0 || definition.size[2] > vpack.MAX_STRUCTURE_EXTENT_XZ {
				vpack.vpack_data_destroy(decoded)
				assets_fatal("{}: estrutura estática {} com dimensões inválidas", target_path, structure_index)
			}
			voxel_count := u64(definition.size[0]) * u64(definition.size[1]) * u64(definition.size[2])
			voxel_end := u64(definition.voxel_offset) + voxel_count
			if voxel_end > u64(len(decoded.structure_voxels)) {
				vpack.vpack_data_destroy(decoded)
				assets_fatal("{}: estrutura estática {} excede limites de structure_voxels", target_path, structure_index)
			}
			for block_id in decoded.structure_voxels[definition.voxel_offset : u32(voxel_end)] {
				if block_id >= block_count {
					vpack.vpack_data_destroy(decoded)
					assets_fatal("{}: estrutura estática {} referencia block_id inválido ({})", target_path, structure_index, block_id)
				}
			}
		} else {
			if decoded.structure_handlers[structure_index] == "" {
				vpack.vpack_data_destroy(decoded)
				assets_fatal("{}: estrutura procedural {} sem handler definido", target_path, structure_index)
			}
			if definition.size[0] > vpack.MAX_STRUCTURE_EXTENT_XZ ||
			   definition.size[1] > vpack.MAX_STRUCTURE_EXTENT_Y ||
			   definition.size[2] > vpack.MAX_STRUCTURE_EXTENT_XZ {
				vpack.vpack_data_destroy(decoded)
				assets_fatal("{}: estrutura procedural {} excede max_extents", target_path, structure_index)
			}
		}
	}

	for biome, biome_index in decoded.biome_definitions {
		if u64(biome.layer_start) + u64(biome.layer_count) > u64(len(decoded.biome_noise_layers)) {
			vpack.vpack_data_destroy(decoded)
			assets_fatal("{}: bioma {} excede limites de biome_noise_layers", target_path, biome_index)
		}
		first_structure := biome.packed_structures & 0xFFFF
		structure_entry_count := (biome.packed_structures >> 16) & 0xFFFF
		if u64(first_structure) + u64(structure_entry_count) > u64(len(decoded.biome_structures)) {
			vpack.vpack_data_destroy(decoded)
			assets_fatal("{}: bioma {} excede limites de biome_structures", target_path, biome_index)
		}
	}

	for biome_entry, entry_index in decoded.biome_structures {
		if biome_entry.structure_index >= u32(len(decoded.structure_definitions)) {
			vpack.vpack_data_destroy(decoded)
			assets_fatal("{}: entrada biome_structures[{}] referencia structure_index inválido", target_path, entry_index)
		}
		if biome_entry.min_terrain_y > biome_entry.max_terrain_y {
			vpack.vpack_data_destroy(decoded)
			assets_fatal("{}: entrada biome_structures[{}] possui min_terrain_y > max_terrain_y", target_path, entry_index)
		}
		if biome_entry.spawn_chance_per_mille > 1000 {
			vpack.vpack_data_destroy(decoded)
			assets_fatal("{}: entrada biome_structures[{}] possui spawn_chance_per_mille > 1000", target_path, entry_index)
		}
	}
}
