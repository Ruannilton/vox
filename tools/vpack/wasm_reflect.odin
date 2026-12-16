package vpack

import "core:mem"
import "core:strings"

VOX_REFLECT_SECTION_NAME :: "vox_reflect"
VXRF_MAGIC :: [4]u8{'V', 'X', 'R', 'F'}
VXRF_VERSION :: u32(1)

ReflectedFieldSchema :: struct {
	name:   string,
	kind:   u8,
	offset: u16,
	size:   u16,
}

ReflectedComponentSchema :: struct {
	name:   string,
	size:   u32,
	align:  u32,
	fields: []ReflectedFieldSchema,
}

parse_wasm_reflection :: proc(wasm_bytes: []u8, allocator := context.allocator) -> []ReflectedComponentSchema {
	if len(wasm_bytes) < 8 ||
	   wasm_bytes[0] != WASM_MAGIC[0] ||
	   wasm_bytes[1] != WASM_MAGIC[1] ||
	   wasm_bytes[2] != WASM_MAGIC[2] ||
	   wasm_bytes[3] != WASM_MAGIC[3] {
		return nil
	}

	schemas := make([dynamic]ReflectedComponentSchema, 0, 8, allocator)
	cursor := 8
	for cursor < len(wasm_bytes) {
		section_id := wasm_bytes[cursor]
		cursor += 1
		section_len, next, ok := read_leb128_u32(wasm_bytes, cursor)
		if !ok {
			break
		}
		cursor = next
		section_end := cursor + int(section_len)
		if section_end > len(wasm_bytes) {
			break
		}
		if section_id == 0 {
			section_data := wasm_bytes[cursor:section_end]
			name_len, name_start, name_ok := read_leb128_u32(section_data, 0)
			if name_ok {
				name_end := name_start + int(name_len)
				if name_end <= len(section_data) && string(section_data[name_start:name_end]) == VOX_REFLECT_SECTION_NAME {
					parse_vxrf_stream(section_data[name_end:], &schemas, allocator)
				}
			}
		}
		cursor = section_end
	}
	return schemas[:]
}

@(private="file")
parse_vxrf_stream :: proc(bytes: []u8, out: ^[dynamic]ReflectedComponentSchema, allocator := context.allocator) {
	cursor := 0
	for cursor + 12 <= len(bytes) {
		if bytes[cursor] != VXRF_MAGIC[0] ||
		   bytes[cursor+1] != VXRF_MAGIC[1] ||
		   bytes[cursor+2] != VXRF_MAGIC[2] ||
		   bytes[cursor+3] != VXRF_MAGIC[3] {
			break
		}
		version: u32
		count: u32
		mem.copy(&version, raw_data(bytes[cursor+4:]), 4)
		mem.copy(&count, raw_data(bytes[cursor+8:]), 4)
		cursor += 12
		if version != VXRF_VERSION {
			break
		}
		for _ in 0..<int(count) {
			if cursor + 2 > len(bytes) {
				return
			}
			name_len_u16: u16
			mem.copy(&name_len_u16, raw_data(bytes[cursor:]), 2)
			cursor += 2
			name_len := int(name_len_u16)
			if cursor + name_len + 10 > len(bytes) {
				return
			}
			comp_name := strings.clone(string(bytes[cursor:cursor+name_len]), allocator)
			cursor += name_len
			comp_size: u32
			comp_align: u32
			field_count_u16: u16
			mem.copy(&comp_size, raw_data(bytes[cursor:]), 4)
			mem.copy(&comp_align, raw_data(bytes[cursor+4:]), 4)
			mem.copy(&field_count_u16, raw_data(bytes[cursor+8:]), 2)
			cursor += 10
			fields := make([]ReflectedFieldSchema, int(field_count_u16), allocator)
			for i in 0..<int(field_count_u16) {
				if cursor + 2 > len(bytes) {
					return
				}
				flen_u16: u16
				mem.copy(&flen_u16, raw_data(bytes[cursor:]), 2)
				cursor += 2
				flen := int(flen_u16)
				if cursor + flen + 6 > len(bytes) {
					return
				}
				fname := strings.clone(string(bytes[cursor:cursor+flen]), allocator)
				cursor += flen
				kind := bytes[cursor]
				foffset: u16
				fsize: u16
				mem.copy(&foffset, raw_data(bytes[cursor+2:]), 2)
				mem.copy(&fsize, raw_data(bytes[cursor+4:]), 2)
				cursor += 6
				fields[i] = ReflectedFieldSchema {
					name   = fname,
					kind   = kind,
					offset = foffset,
					size   = fsize,
				}
			}
			append(out, ReflectedComponentSchema {
				name   = comp_name,
				size   = comp_size,
				align  = comp_align,
				fields = fields,
			})
		}
	}
}

@(private="file")
read_leb128_u32 :: proc(bytes: []u8, start: int) -> (value: u32, next: int, ok: bool) {
	cursor := start
	shift := u32(0)
	for _ in 0..<5 {
		if cursor >= len(bytes) {
			return 0, cursor, false
		}
		b := bytes[cursor]
		cursor += 1
		value |= u32(b & 0x7F) << shift
		if (b & 0x80) == 0 {
			return value, cursor, true
		}
		shift += 7
	}
	return 0, cursor, false
}
