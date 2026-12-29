package vpack

import "core:fmt"
import "core:hash"
import "core:mem"
import "core:slice"
import "core:strings"

VmodEntryKind :: enum u32 {
	MANIFEST       = 0,
	BLOCK_JSON     = 1,
	OVERRIDE_JSON  = 2,
	BIOME_JSON     = 3,
	EMITTER_JSON   = 4,
	MESH_JSON      = 5,
	MESH_VMESH     = 6,
	TEXTURE_PNG    = 7,
	STRUCTURE_JSON = 8,
	WASM_MODULE    = 9,
	SCRIPT_SOURCE  = 10,
	WORLDGEN_SLANG    = 11,
	WORLDGEN_GRAPH    = 12,
	ECS_WASM_MODULE   = 13,
	ECS_SCRIPT_SOURCE = 14,
	MOB_JSON           = 15,
	MOB_RIG_JSON       = 16,
	BLOCKBENCH_MODEL   = 17,
	ECS_COMPONENT_JSON = 18,
	ECS_SYSTEM_JSON    = 19,
	FLUID_JSON         = 20,
	VEGETATION_JSON    = 21,
	PARTICLE_JSON      = 22,
	UI_SCREEN_JSON     = 23,
	UI_STYLE_JSON      = 24,
	UI_PATCH_JSON      = 25,
	UI_TEXTURE_PNG     = 26,
	UI_FONT            = 27,
}

VmodHeader :: struct #packed {
	magic:              [4]u8,
	version:            u32,
	flags:              u32,
	payload_crc32:      u32,
	mod_id_offset:      u64,
	mod_id_length:      u64,
	mod_version_offset: u64,
	mod_version_length: u64,
	entry_count:        u64,
	toc_offset:         u64,
	data_offset:        u64,
	total_size:         u64,
}

VmodTocEntry :: struct #packed {
	kind:         u32,
	reserved:     u32,
	path_offset:  u64,
	path_length:  u64,
	data_offset:  u64,
	data_size:    u64,
	content_hash: u64,
}

VmodInputEntry :: struct {
	kind: VmodEntryKind,
	path: string,
	data: []u8,
}

VmodLoadedEntry :: struct {
	kind:         VmodEntryKind,
	path:         string,
	data:         []u8,
	content_hash: u64,
}

VmodArchive :: struct {
	mod_id:      string,
	mod_version: string,
	flags:       u32,
	entries:     []VmodLoadedEntry,
	raw_bytes:   []u8,
}

#assert(size_of(VmodHeader) == 80)
#assert(size_of(VmodTocEntry) == 48)

vmod_encode :: proc(
	mod_id: string,
	mod_version: string,
	entries: []VmodInputEntry,
	allocator := context.allocator,
) -> (bytes: []u8, error_message: string) {
	if mod_id == "" {
		return nil, "vmod_encode: mod_id vazio"
	}

	toc_offset := u64(size_of(VmodHeader))
	toc_size := u64(len(entries)) * u64(size_of(VmodTocEntry))
	data_offset := align_up_16(toc_offset + toc_size)

	cursor := data_offset
	mod_id_offset := cursor
	cursor = align_up_16(cursor + u64(len(mod_id)))
	mod_version_offset := cursor
	cursor = align_up_16(cursor + u64(len(mod_version)))

	toc_records := make([]VmodTocEntry, len(entries), context.temp_allocator)
	for entry, index in entries {
		path_offset := cursor
		cursor = align_up_16(cursor + u64(len(entry.path)))
		entry_data_offset := cursor
		cursor = align_up_16(cursor + u64(len(entry.data)))
		toc_records[index] = VmodTocEntry {
			kind         = u32(entry.kind),
			path_offset  = path_offset,
			path_length  = u64(len(entry.path)),
			data_offset  = entry_data_offset,
			data_size    = u64(len(entry.data)),
			content_hash = fnv1a_64(entry.data),
		}
	}

	total_size := cursor
	output := make([]u8, int(total_size), allocator)

	header := VmodHeader {
		magic              = VMOD_MAGIC,
		version            = VMOD_VERSION,
		flags              = 0,
		payload_crc32      = 0,
		mod_id_offset      = mod_id_offset,
		mod_id_length      = u64(len(mod_id)),
		mod_version_offset = mod_version_offset,
		mod_version_length = u64(len(mod_version)),
		entry_count        = u64(len(entries)),
		toc_offset         = toc_offset,
		data_offset        = data_offset,
		total_size         = total_size,
	}

	if len(toc_records) > 0 {
		mem.copy(raw_data(output[toc_offset:]), raw_data(toc_records), int(toc_size))
	}
	if len(mod_id) > 0 {
		mem.copy(raw_data(output[mod_id_offset:]), raw_data(mod_id), len(mod_id))
	}
	if len(mod_version) > 0 {
		mem.copy(raw_data(output[mod_version_offset:]), raw_data(mod_version), len(mod_version))
	}
	for entry, index in entries {
		record := toc_records[index]
		if len(entry.path) > 0 {
			mem.copy(raw_data(output[record.path_offset:]), raw_data(entry.path), len(entry.path))
		}
		if len(entry.data) > 0 {
			mem.copy(raw_data(output[record.data_offset:]), raw_data(entry.data), len(entry.data))
		}
	}

	payload_slice := output[size_of(VmodHeader):]
	header.payload_crc32 = hash.crc32(payload_slice)
	mem.copy(raw_data(output), &header, size_of(VmodHeader))

	return output, ""
}

vmod_decode :: proc(
	raw_data_bytes: []u8,
	allocator := context.allocator,
) -> (archive: VmodArchive, error_message: string) {
	if len(raw_data_bytes) < size_of(VmodHeader) {
		return {}, "arquivo .vmod truncado (menor que o header)"
	}

	vmod_header := (^VmodHeader)(raw_data(raw_data_bytes))^
	if vmod_header.magic != VMOD_MAGIC {
		return {}, fmt.tprintf("magic .vmod inválido: '{}'", string(vmod_header.magic[:]))
	}
	if vmod_header.version != VMOD_VERSION {
		return {}, fmt.tprintf("versão .vmod não suportada: {} (esperado {})", vmod_header.version, VMOD_VERSION)
	}
	if vmod_header.total_size != u64(len(raw_data_bytes)) {
		return {}, fmt.tprintf("tamanho .vmod divergente: arquivo={} header={}", len(raw_data_bytes), vmod_header.total_size)
	}

	computed_crc := hash.crc32(raw_data_bytes[size_of(VmodHeader):])
	if computed_crc != vmod_header.payload_crc32 {
		return {}, fmt.tprintf("CRC32 .vmod inválido: calculado=0x%08X esperado=0x%08X", computed_crc, vmod_header.payload_crc32)
	}

	if !range_within_bounds(vmod_header.mod_id_offset, vmod_header.mod_id_length, u64(len(raw_data_bytes))) {
		return {}, "mod_id fora dos limites do arquivo .vmod"
	}
	if !range_within_bounds(vmod_header.mod_version_offset, vmod_header.mod_version_length, u64(len(raw_data_bytes))) {
		return {}, "mod_version fora dos limites do arquivo .vmod"
	}

	toc_bytes := vmod_header.entry_count * u64(size_of(VmodTocEntry))
	if !range_within_bounds(vmod_header.toc_offset, toc_bytes, u64(len(raw_data_bytes))) {
		return {}, "TOC fora dos limites do arquivo .vmod"
	}

	owned_bytes := slice.clone(raw_data_bytes, allocator)
	mod_id_slice := owned_bytes[vmod_header.mod_id_offset : vmod_header.mod_id_offset + vmod_header.mod_id_length]
	mod_version_slice := owned_bytes[vmod_header.mod_version_offset : vmod_header.mod_version_offset + vmod_header.mod_version_length]

	loaded_entries := make([]VmodLoadedEntry, int(vmod_header.entry_count), allocator)
	if vmod_header.entry_count > 0 {
		toc_pointer := (^VmodTocEntry)(mem.ptr_offset(raw_data(owned_bytes), int(vmod_header.toc_offset)))
		toc_slice := slice.from_ptr(toc_pointer, int(vmod_header.entry_count))
		for record, index in toc_slice {
			if !range_within_bounds(record.path_offset, record.path_length, u64(len(owned_bytes))) {
				delete(loaded_entries, allocator)
				delete(owned_bytes, allocator)
				return {}, fmt.tprintf("entrada {}: path fora dos limites do .vmod", index)
			}
			if !range_within_bounds(record.data_offset, record.data_size, u64(len(owned_bytes))) {
				delete(loaded_entries, allocator)
				delete(owned_bytes, allocator)
				return {}, fmt.tprintf("entrada {}: payload fora dos limites do .vmod", index)
			}
			entry_path := string(owned_bytes[record.path_offset : record.path_offset + record.path_length])
			entry_data := owned_bytes[record.data_offset : record.data_offset + record.data_size]
			loaded_entries[index] = VmodLoadedEntry {
				kind         = VmodEntryKind(record.kind),
				path         = entry_path,
				data         = entry_data,
				content_hash = record.content_hash,
			}
		}
	}

	return VmodArchive {
		mod_id      = string(mod_id_slice),
		mod_version = string(mod_version_slice),
		flags       = vmod_header.flags,
		entries     = loaded_entries,
		raw_bytes   = owned_bytes,
	}, ""
}

vmod_archive_destroy :: proc(archive: ^VmodArchive, allocator := context.allocator) {
	if archive.entries != nil {
		delete(archive.entries, allocator)
	}
	if archive.raw_bytes != nil {
		delete(archive.raw_bytes, allocator)
	}
	archive^ = {}
}

is_valid_mod_id :: proc(mod_id: string) -> bool {
	if len(mod_id) == 0 || len(mod_id) > 64 {
		return false
	}
	if mod_id == "builtin" {
		return false
	}
	for character in mod_id {
		is_lower := character >= 'a' && character <= 'z'
		is_digit := character >= '0' && character <= '9'
		is_underscore := character == '_'
		if !is_lower && !is_digit && !is_underscore {
			return false
		}
	}
	return true
}

canonicalize_resource_id :: proc(default_namespace: string, raw_name: string, allocator := context.temp_allocator) -> string {
	if strings.contains_rune(raw_name, ':') {
		return strings.clone(raw_name, allocator)
	}
	return fmt.aprintf("{}:{}", default_namespace, raw_name, allocator = allocator)
}

@(private)
align_up_16 :: proc "contextless" (value: u64) -> u64 {
	return (value + 15) & ~u64(15)
}

@(private)
range_within_bounds :: proc "contextless" (offset: u64, size: u64, total_size: u64) -> bool {
	if offset > total_size {
		return false
	}
	return size <= total_size - offset
}
