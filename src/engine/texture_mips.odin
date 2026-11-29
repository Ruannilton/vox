package engine

import "core:fmt"
import "core:log"
import "core:strings"
import "core:time"

TEXTURE_MIP_LEVELS_CAP :: 9
TEXTURE_MIP_FNV1A_OFFSET_BASIS :: u64(0xCBF29CE484222325)
TEXTURE_MIP_FNV1A_PRIME :: u64(0x00000100000001B3)
TEXTURE_MIP_ALPHA_SCALE_ONE :: u64(256)
TEXTURE_MIP_ALPHA_TEST_THRESHOLD :: u64(128)
TEXTURE_MIP_ALPHA_BINARY_SEARCH_STEPS :: 16

Texture_Mip_Level_Info :: struct {
	width:  u32,
	height: u32,
	offset: u64,
	size:   u64,
}

Texture_Mip_Chain :: struct {
	pixels:        []u8,
	levels:        [TEXTURE_MIP_LEVELS_CAP]Texture_Mip_Level_Info,
	level_count:   u32,
	width:         u32,
	height:        u32,
	layers:        u32,
	total_bytes:   u64,
	mip0_bytes:    u64,
	generation_ms: f64,
}

Axis_Tap :: struct {
	source_index: u32,
	weight:       u64,
}

Axis_Tap_List :: struct {
	taps:  [3]Axis_Tap,
	count: u32,
}

@(private)
texture_mip_chain_generate :: proc(
	mip0_pixels: []u8,
	width: u32,
	height: u32,
	layers: u32,
	max_mip_levels: u32,
	mipmaps_enabled: bool,
) -> Texture_Mip_Chain {
	ZoneN("assets_texture_mip_generate")
	start_tick := time.tick_now()

	mip_levels := texture_mip_chain_level_count(width, height, max_mip_levels, mipmaps_enabled)
	mip_levels = min(mip_levels, u32(TEXTURE_MIP_LEVELS_CAP))

	layer_mip0_bytes := u64(width) * u64(height) * 4
	mip0_bytes := layer_mip0_bytes * u64(layers)
	total_bytes := texture_mip_chain_total_bytes(width, height, layers, mip_levels)
	assert(u64(len(mip0_pixels)) == mip0_bytes)

	output_pixels := make([]u8, int(total_bytes), context.allocator)
	copy(output_pixels[0:mip0_bytes], mip0_pixels)

	chain := Texture_Mip_Chain {
		pixels      = output_pixels,
		level_count = mip_levels,
		width       = width,
		height      = height,
		layers      = layers,
		total_bytes = total_bytes,
		mip0_bytes  = mip0_bytes,
	}
	chain.levels[0] = Texture_Mip_Level_Info {
		width  = width,
		height = height,
		offset = 0,
		size   = mip0_bytes,
	}

	if mip_levels <= 1 {
		chain.generation_ms = time.duration_milliseconds(time.tick_since(start_tick))
		return chain
	}

	total_mip0_texels := u64(width) * u64(height)
	layer_has_alpha := make([]bool, int(layers), context.allocator)
	defer delete(layer_has_alpha)
	layer_target_alpha_count := make([]u64, int(layers), context.allocator)
	defer delete(layer_target_alpha_count)

	for layer_index in 0 ..< layers {
		layer_start := u64(layer_index) * layer_mip0_bytes
		layer_slice := mip0_pixels[layer_start : layer_start + layer_mip0_bytes]
		has_alpha := false
		opaque_count: u64 = 0
		for alpha_offset := 3; alpha_offset < len(layer_slice); alpha_offset += 4 {
			alpha_value := layer_slice[alpha_offset]
			if alpha_value < 255 {
				has_alpha = true
			}
			if u64(alpha_value) >= TEXTURE_MIP_ALPHA_TEST_THRESHOLD {
				opaque_count += 1
			}
		}
		layer_has_alpha[layer_index] = has_alpha
		layer_target_alpha_count[layer_index] = opaque_count
	}

	first_reduced_width := max(u32(1), width >> 1)
	first_reduced_height := max(u32(1), height >> 1)
	x_taps_scratch := make([]Axis_Tap_List, int(first_reduced_width), context.allocator)
	defer delete(x_taps_scratch)
	y_taps_scratch := make([]Axis_Tap_List, int(first_reduced_height), context.allocator)
	defer delete(y_taps_scratch)
	alpha_raw_scratch := make([]u64, int(u64(first_reduced_width) * u64(first_reduced_height)), context.allocator)
	defer delete(alpha_raw_scratch)

	previous_width := width
	previous_height := height
	running_offset := mip0_bytes

	for level_index in u32(1) ..< mip_levels {
		next_width := max(u32(1), width >> level_index)
		next_height := max(u32(1), height >> level_index)
		previous_layer_bytes := u64(previous_width) * u64(previous_height) * 4
		next_layer_bytes := u64(next_width) * u64(next_height) * 4
		level_size := next_layer_bytes * u64(layers)

		previous_level_offset := chain.levels[level_index - 1].offset
		x_taps := x_taps_scratch[:next_width]
		y_taps := y_taps_scratch[:next_height]
		for destination_x in 0 ..< next_width {
			x_taps[destination_x] = build_axis_taps(previous_width, destination_x)
		}
		for destination_y in 0 ..< next_height {
			y_taps[destination_y] = build_axis_taps(previous_height, destination_y)
		}

		alpha_raw := alpha_raw_scratch[:u64(next_width) * u64(next_height)]
		for layer_index in 0 ..< layers {
			source_start := previous_level_offset + u64(layer_index) * previous_layer_bytes
			destination_start := running_offset + u64(layer_index) * next_layer_bytes
			source_layer := output_pixels[source_start : source_start + previous_layer_bytes]
			destination_layer := output_pixels[destination_start : destination_start + next_layer_bytes]

			downsample_layer_step(
				source_layer,
				destination_layer,
				previous_width,
				next_width,
				next_height,
				x_taps,
				y_taps,
				alpha_raw,
				layer_has_alpha[layer_index],
				layer_target_alpha_count[layer_index],
				total_mip0_texels,
			)
		}

		chain.levels[level_index] = Texture_Mip_Level_Info {
			width  = next_width,
			height = next_height,
			offset = running_offset,
			size   = level_size,
		}
		running_offset += level_size
		previous_width = next_width
		previous_height = next_height
	}

	assert(running_offset == total_bytes)
	chain.generation_ms = time.duration_milliseconds(time.tick_since(start_tick))
	return chain
}

@(private)
texture_mip_chain_destroy :: proc(chain: ^Texture_Mip_Chain) {
	if chain.pixels != nil {
		delete(chain.pixels)
	}
	chain^ = {}
}

@(private)
texture_mip_fnv1a_64 :: proc "contextless" (data: []u8) -> u64 {
	hash_value := TEXTURE_MIP_FNV1A_OFFSET_BASIS
	for byte_value in data {
		hash_value = (hash_value ~ u64(byte_value)) * TEXTURE_MIP_FNV1A_PRIME
	}
	return hash_value
}

@(private)
texture_mip_chain_log :: proc(source_label: string, chain: ^Texture_Mip_Chain) {
	vram_ratio := f64(chain.total_bytes) / f64(max(chain.mip0_bytes, u64(1)))
	log.infof(
		"VS-29 mipmaps ({}): {}x{}x{} | {} níveis | {} bytes (mip0={} bytes, razão={:.6f}) | tempo={:.3f} ms",
		source_label,
		chain.width,
		chain.height,
		chain.layers,
		chain.level_count,
		chain.total_bytes,
		chain.mip0_bytes,
		vram_ratio,
		chain.generation_ms,
	)

	if chain.level_count <= 1 || len(chain.pixels) == 0 {
		return
	}

	layer_mip0_bytes := u64(chain.width) * u64(chain.height) * 4
	for layer_index in 0 ..< chain.layers {
		mip0_start := u64(layer_index) * layer_mip0_bytes
		mip0_slice := chain.pixels[mip0_start : mip0_start + layer_mip0_bytes]
		has_alpha := false
		for alpha_offset := 3; alpha_offset < len(mip0_slice); alpha_offset += 4 {
			if mip0_slice[alpha_offset] < 255 {
				has_alpha = true
				break
			}
		}
		if !has_alpha {
			continue
		}

		coverage_builder := strings.builder_make(context.allocator)
		defer strings.builder_destroy(&coverage_builder)

		for level_index in 0 ..< chain.level_count {
			level_info := chain.levels[level_index]
			level_layer_bytes := u64(level_info.width) * u64(level_info.height) * 4
			layer_start := level_info.offset + u64(layer_index) * level_layer_bytes
			layer_slice := chain.pixels[layer_start : layer_start + level_layer_bytes]
			opaque_texels: u64 = 0
			for alpha_offset := 3; alpha_offset < len(layer_slice); alpha_offset += 4 {
				if u64(layer_slice[alpha_offset]) >= TEXTURE_MIP_ALPHA_TEST_THRESHOLD {
					opaque_texels += 1
				}
			}
			coverage := f64(opaque_texels) / f64(u64(level_info.width) * u64(level_info.height))
			if level_index > 0 {
				strings.write_string(&coverage_builder, ", ")
			}
			fmt.sbprintf(&coverage_builder, "mip%d=%.4f", level_index, coverage)
		}
		log.infof("VS-29 cobertura alfa [{} camada {}]: {}", source_label, layer_index, strings.to_string(coverage_builder))
	}
}

@(private="file")
build_axis_taps :: proc "contextless" (source_dimension: u32, destination_index: u32) -> Axis_Tap_List {
	if source_dimension == 1 {
		return Axis_Tap_List {
			taps = {
				0 = {source_index = 0, weight = 1},
			},
			count = 1,
		}
	}
	destination_dimension := source_dimension >> 1
	base_index := destination_index * 2
	if (source_dimension & 1) == 0 {
		return Axis_Tap_List {
			taps = {
				0 = {source_index = base_index % source_dimension, weight = 1},
				1 = {source_index = (base_index + 1) % source_dimension, weight = 1},
			},
			count = 2,
		}
	}
	return Axis_Tap_List {
		taps = {
			0 = {source_index = base_index % source_dimension, weight = u64(destination_dimension - destination_index)},
			1 = {source_index = (base_index + 1) % source_dimension, weight = u64(destination_dimension)},
			2 = {source_index = (base_index + 2) % source_dimension, weight = u64(destination_index + 1)},
		},
		count = 3,
	}
}

@(private="file")
downsample_layer_step :: proc "contextless" (
	source_rgba: []u8,
	destination_rgba: []u8,
	source_width: u32,
	destination_width: u32,
	destination_height: u32,
	x_taps: []Axis_Tap_List,
	y_taps: []Axis_Tap_List,
	alpha_raw: []u64,
	has_alpha: bool,
	target_alpha_count_mip0: u64,
	total_mip0_texels: u64,
) {
	for destination_y in 0 ..< destination_height {
		vertical_taps := y_taps[destination_y]
		for destination_x in 0 ..< destination_width {
			horizontal_taps := x_taps[destination_x]
			weight_sum: u64 = 0
			alpha_sum: u64 = 0
			weighted_red_sum: u64 = 0
			weighted_green_sum: u64 = 0
			weighted_blue_sum: u64 = 0
			alpha_weighted_red_sum: u64 = 0
			alpha_weighted_green_sum: u64 = 0
			alpha_weighted_blue_sum: u64 = 0

			for vertical_index in 0 ..< vertical_taps.count {
				vertical_tap := vertical_taps.taps[vertical_index]
				row_byte_offset := u64(vertical_tap.source_index) * u64(source_width) * 4
				for horizontal_index in 0 ..< horizontal_taps.count {
					horizontal_tap := horizontal_taps.taps[horizontal_index]
					combined_weight := horizontal_tap.weight * vertical_tap.weight
					pixel_offset := row_byte_offset + u64(horizontal_tap.source_index) * 4
					red := u64(source_rgba[pixel_offset + 0])
					green := u64(source_rgba[pixel_offset + 1])
					blue := u64(source_rgba[pixel_offset + 2])
					alpha := u64(source_rgba[pixel_offset + 3])

					weight_sum += combined_weight
					weighted_red_sum += red * combined_weight
					weighted_green_sum += green * combined_weight
					weighted_blue_sum += blue * combined_weight

					if has_alpha {
						alpha_weight := alpha * combined_weight
						alpha_sum += alpha_weight
						alpha_weighted_red_sum += red * alpha_weight
						alpha_weighted_green_sum += green * alpha_weight
						alpha_weighted_blue_sum += blue * alpha_weight
					}
				}
			}

			texel_index := u64(destination_y) * u64(destination_width) + u64(destination_x)
			destination_offset := texel_index * 4
			half_weight_sum := weight_sum >> 1

			if !has_alpha {
				destination_rgba[destination_offset + 0] = u8((weighted_red_sum + half_weight_sum) / weight_sum)
				destination_rgba[destination_offset + 1] = u8((weighted_green_sum + half_weight_sum) / weight_sum)
				destination_rgba[destination_offset + 2] = u8((weighted_blue_sum + half_weight_sum) / weight_sum)
				destination_rgba[destination_offset + 3] = 255
			} else {
				if alpha_sum > 0 {
					half_alpha_sum := alpha_sum >> 1
					destination_rgba[destination_offset + 0] = u8((alpha_weighted_red_sum + half_alpha_sum) / alpha_sum)
					destination_rgba[destination_offset + 1] = u8((alpha_weighted_green_sum + half_alpha_sum) / alpha_sum)
					destination_rgba[destination_offset + 2] = u8((alpha_weighted_blue_sum + half_alpha_sum) / alpha_sum)
				} else {
					destination_rgba[destination_offset + 0] = u8((weighted_red_sum + half_weight_sum) / weight_sum)
					destination_rgba[destination_offset + 1] = u8((weighted_green_sum + half_weight_sum) / weight_sum)
					destination_rgba[destination_offset + 2] = u8((weighted_blue_sum + half_weight_sum) / weight_sum)
				}
				alpha_raw[texel_index] = (alpha_sum + half_weight_sum) / weight_sum
			}
		}
	}

	if has_alpha {
		texel_count := u64(destination_width) * u64(destination_height)
		scale_fixed_point := find_alpha_scale_q8(alpha_raw[:texel_count], target_alpha_count_mip0, total_mip0_texels)
		for texel_index in 0 ..< texel_count {
			scaled_alpha := (alpha_raw[texel_index] * scale_fixed_point + 128) >> 8
			destination_rgba[texel_index * 4 + 3] = u8(min(scaled_alpha, u64(255)))
		}
	}
}

@(private="file")
find_alpha_scale_q8 :: proc "contextless" (alpha_raw: []u64, target_alpha_count_mip0: u64, total_mip0_texels: u64) -> u64 {
	total_level_texels := u64(len(alpha_raw))
	if target_alpha_count_mip0 == 0 || target_alpha_count_mip0 == total_mip0_texels {
		return TEXTURE_MIP_ALPHA_SCALE_ONE
	}

	target_scaled := target_alpha_count_mip0 * total_level_texels
	low: u64 = 1
	high: u64 = 65536
	for _ in 0 ..< TEXTURE_MIP_ALPHA_BINARY_SEARCH_STEPS {
		midpoint := (low + high) >> 1
		if count_alpha_ge_threshold(alpha_raw, midpoint) * total_mip0_texels < target_scaled {
			low = midpoint + 1
		} else {
			high = midpoint
		}
	}

	best_scale := TEXTURE_MIP_ALPHA_SCALE_ONE
	best_error := abs_diff_u64(count_alpha_ge_threshold(alpha_raw, TEXTURE_MIP_ALPHA_SCALE_ONE) * total_mip0_texels, target_scaled)
	best_distance: u64 = 0
	candidates := [2]u64{max(u64(1), low - 1), low}
	for candidate in candidates {
		error := abs_diff_u64(count_alpha_ge_threshold(alpha_raw, candidate) * total_mip0_texels, target_scaled)
		distance := abs_diff_u64(candidate, TEXTURE_MIP_ALPHA_SCALE_ONE)
		if error < best_error || (error == best_error && distance < best_distance) {
			best_error = error
			best_distance = distance
			best_scale = candidate
		}
	}
	return best_scale
}

@(private="file")
count_alpha_ge_threshold :: proc "contextless" (alpha_raw: []u64, scale_fixed_point: u64) -> u64 {
	opaque_count: u64 = 0
	for alpha_value in alpha_raw {
		if ((alpha_value * scale_fixed_point + 128) >> 8) >= TEXTURE_MIP_ALPHA_TEST_THRESHOLD {
			opaque_count += 1
		}
	}
	return opaque_count
}

@(private="file")
abs_diff_u64 :: proc "contextless" (first_value: u64, second_value: u64) -> u64 {
	if first_value >= second_value {
		return first_value - second_value
	}
	return second_value - first_value
}
