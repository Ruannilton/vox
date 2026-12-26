package vpack

import "core:encoding/json"
import "core:fmt"
import "core:math"
import "core:slice"

WFC_RULE_FIELDS :: [8]string{"piece_size", "grid", "pieces", "border", "passages", "oriented", "carve_air", "max_attempts"}
WFC_FACE_NAMES :: [6]string{"east", "west", "up", "down", "south", "north"}
WFC_TERRAIN_NAMES :: [3]string{"free", "buried", "surface"}
MAX_WFC_CELLS :: 4096
MAX_WFC_VARIANTS :: 256
MAX_WFC_PIECE_WEIGHT :: 10_000
MAX_WFC_ATTEMPTS :: 64

WfcLayout :: struct {
	piece_size: [3]u32,
	grid:       [3]u32,
	extents:    [3]u32,
}

wfc_validate :: proc(object: json.Object) -> (layout: WfcLayout, error_message: Maybe(string)) {
	layout.piece_size = wfc_dimensions(object, "piece_size") or_return
	layout.grid = wfc_dimensions(object, "grid") or_return

	piece_limit := [3]u32{MAX_STRUCTURE_EXTENT_XZ, MAX_STRUCTURE_EXTENT_Y, MAX_STRUCTURE_EXTENT_XZ}
	area_limit := [3]u32{MAX_WFC_EXTENT_XZ, MAX_WFC_EXTENT_Y, MAX_WFC_EXTENT_XZ}
	cell_count: u64 = 1
	for axis in 0 ..< 3 {
		if layout.piece_size[axis] > piece_limit[axis] {
			return layout, fmt.tprintf("'piece_size' {} excede o máximo {}", layout.piece_size, piece_limit)
		}
		if u64(layout.piece_size[axis]) * u64(layout.grid[axis]) > u64(area_limit[axis]) {
			return layout, fmt.tprintf("a área ('piece_size' x 'grid') excede o máximo {}", area_limit)
		}
		layout.extents[axis] = layout.piece_size[axis] * layout.grid[axis]
		cell_count *= u64(layout.grid[axis])
	}
	if cell_count > MAX_WFC_CELLS {
		return layout, fmt.tprintf("'grid' tem {} posições; o máximo é {}", cell_count, MAX_WFC_CELLS)
	}

	if attempts_value, has_attempts := object["max_attempts"]; has_attempts {
		attempts, is_integer := wfc_integer(attempts_value)
		if !is_integer || attempts < 1 || attempts > MAX_WFC_ATTEMPTS {
			return layout, fmt.tprintf("'max_attempts' deve ser inteiro entre 1 e {}", MAX_WFC_ATTEMPTS)
		}
	}
	if carve_value, has_carve := object["carve_air"]; has_carve {
		if _, is_bool := carve_value.(json.Boolean); !is_bool {
			return layout, "'carve_air' deve ser booleano"
		}
	}
	wfc_validate_labels(object, "", "passages") or_return
	wfc_validate_labels(object, "", "oriented") or_return
	if border_value, has_border := object["border"]; has_border {
		border, is_object := border_value.(json.Object)
		if !is_object {
			return layout, "'border' deve ser objeto com os rótulos aceitos em cada lado"
		}
		for face_name in WFC_FACE_NAMES {
			wfc_validate_labels(border, "border.", face_name) or_return
		}
	}

	pieces, is_pieces_array := object["pieces"].(json.Array)
	if !is_pieces_array || len(pieces) == 0 {
		return layout, "'pieces' deve ter ao menos uma peça"
	}
	variant_count := 0
	minimum_total: i64 = 0
	for piece_value, piece_index in pieces {
		label := fmt.tprintf("pieces[{}]", piece_index)
		piece, is_object := piece_value.(json.Object)
		if !is_object {
			return layout, fmt.tprintf("{} deve ser objeto", label)
		}
		if structure_value, has_structure := piece["structure"]; has_structure {
			if structure, is_string := structure_value.(json.String); !is_string || structure == "" {
				return layout, fmt.tprintf("{}: 'structure' deve ser o nome de uma estrutura estática", label)
			}
		}
		if terrain_value, has_terrain := piece["terrain"]; has_terrain {
			terrain, is_string := terrain_value.(json.String)
			terrain_names := WFC_TERRAIN_NAMES
			if !is_string || !slice.contains(terrain_names[:], terrain) {
				return layout, fmt.tprintf("{}: 'terrain' deve ser \"free\", \"buried\" ou \"surface\"", label)
			}
		}
		faces, has_faces := piece["faces"].(json.Object)
		if !has_faces {
			return layout, fmt.tprintf("{} exige 'faces'", label)
		}
		wfc_validate_faces(fmt.tprintf("{}.faces", label), faces) or_return

		allow_rotation := false
		if rotation_value, has_rotation := piece["allow_rotation"]; has_rotation {
			is_bool: bool
			allow_rotation, is_bool = rotation_value.(json.Boolean)
			if !is_bool {
				return layout, fmt.tprintf("{}: 'allow_rotation' deve ser booleano", label)
			}
		}
		if allow_rotation && layout.piece_size.x != layout.piece_size.z {
			return layout, fmt.tprintf("{} só pode girar com largura e profundidade iguais", label)
		}
		variant_count += 4 if allow_rotation else 1

		wfc_optional_integer(piece, label, "weight", 1, MAX_WFC_PIECE_WEIGHT, 1) or_return
		minimum := wfc_optional_integer(piece, label, "min_count", 0, MAX_WFC_CELLS, 0) or_return
		maximum := wfc_optional_integer(piece, label, "max_count", 0, i64(max(u32)), i64(max(u32))) or_return
		if minimum > maximum {
			return layout, fmt.tprintf("{}: 'min_count' maior que 'max_count'", label)
		}
		minimum_total += minimum
		if layers_value, has_layers := piece["layers"]; has_layers && layers_value != nil {
			layers, is_array := layers_value.(json.Array)
			if !is_array || len(layers) != 2 {
				return layout, fmt.tprintf("{}: 'layers' deve ser [primeiro, último]", label)
			}
			first_layer, is_first_integer := wfc_integer(layers[0])
			last_layer, is_last_integer := wfc_integer(layers[1])
			if !is_first_integer || !is_last_integer || first_layer < 0 || first_layer > last_layer || last_layer >= i64(layout.grid.y) {
				return layout, fmt.tprintf("{}: 'layers' fora dos andares da grade", label)
			}
		}
	}
	if variant_count > MAX_WFC_VARIANTS {
		return layout, fmt.tprintf("as peças e suas rotações somam {} opções; o máximo é {}", variant_count, MAX_WFC_VARIANTS)
	}
	if u64(minimum_total) > cell_count {
		return layout, fmt.tprintf("os mínimos das peças somam {}; a grade tem {} posições", minimum_total, cell_count)
	}
	return layout, nil
}

wfc_rules_json :: proc(object: json.Object, allocator := context.allocator) -> (source: string, error_message: Maybe(string)) {
	rules := make(json.Object, len(WFC_RULE_FIELDS), context.temp_allocator)
	for field in WFC_RULE_FIELDS {
		if value, has_value := object[field]; has_value {
			rules[field] = wfc_integral_numbers(value)
		}
	}
	encoded, marshal_error := json.marshal(rules, {sort_maps_by_key = true}, allocator)
	if marshal_error != nil {
		return "", fmt.tprintf("falha ao gravar as regras ({})", marshal_error)
	}
	return string(encoded), nil
}

@(private="file")
wfc_dimensions :: proc(object: json.Object, field: string) -> (dimensions: [3]u32, error_message: Maybe(string)) {
	array, is_array := object[field].(json.Array)
	if !is_array || len(array) != 3 {
		return dimensions, fmt.tprintf("'{}' deve ser array [x, y, z] de 3 inteiros", field)
	}
	for value, axis in array {
		integer, is_integer := wfc_integer(value)
		if !is_integer || integer < 1 || integer > MAX_WFC_CELLS {
			return dimensions, fmt.tprintf("'{}' deve ter inteiros maiores que zero", field)
		}
		dimensions[axis] = u32(integer)
	}
	return dimensions, nil
}

@(private="file")
wfc_validate_labels :: proc(object: json.Object, prefix: string, field: string) -> (error_message: Maybe(string)) {
	value, has_value := object[field]
	if !has_value {
		return nil
	}
	labels, is_array := value.(json.Array)
	if !is_array {
		return fmt.tprintf("'{}{}' deve ser array de rótulos", prefix, field)
	}
	for item in labels {
		if label, is_string := item.(json.String); !is_string || label == "" {
			return fmt.tprintf("'{}{}' deve ter apenas rótulos não vazios", prefix, field)
		}
	}
	return nil
}

@(private="file")
wfc_validate_faces :: proc(label: string, faces: json.Object) -> (error_message: Maybe(string)) {
	for face_name in WFC_FACE_NAMES {
		value, has_face := faces[face_name]
		if !has_face || value == nil {
			return fmt.tprintf("{} exige o rótulo '{}'", label, face_name)
		}
		if face_label, is_string := value.(json.String); !is_string || face_label == "" {
			return fmt.tprintf("{}: '{}' deve ser um rótulo não vazio", label, face_name)
		}
	}
	return nil
}

@(private="file")
wfc_optional_integer :: proc(
	object: json.Object,
	label: string,
	field: string,
	minimum: i64,
	maximum: i64,
	default_value: i64,
) -> (
	integer: i64,
	error_message: Maybe(string),
) {
	value, has_value := object[field]
	if !has_value || value == nil {
		return default_value, nil
	}
	parsed, is_integer := wfc_integer(value)
	if !is_integer || parsed < minimum || parsed > maximum {
		return default_value, fmt.tprintf("{}: '{}' deve ser inteiro entre {} e {}", label, field, minimum, maximum)
	}
	return parsed, nil
}

@(private="file")
wfc_integer :: proc(value: json.Value) -> (i64, bool) {
	#partial switch number in value {
	case json.Integer:
		return number, true
	case json.Float:
		if math.abs(number) <= 9007199254740992.0 && math.trunc(number) == number {
			return i64(number), true
		}
	}
	return 0, false
}

@(private="file")
wfc_integral_numbers :: proc(value: json.Value) -> json.Value {
	if integer, is_integer := wfc_integer(value); is_integer {
		return integer
	}
	#partial switch content in value {
	case json.Array:
		converted := make(json.Array, len(content), context.temp_allocator)
		for item, index in content {
			converted[index] = wfc_integral_numbers(item)
		}
		return converted
	case json.Object:
		converted := make(json.Object, len(content), context.temp_allocator)
		for key, item in content {
			converted[key] = wfc_integral_numbers(item)
		}
		return converted
	}
	return value
}
