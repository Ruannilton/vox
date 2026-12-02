package engine

import "core:fmt"
import "core:log"
import "core:strings"
import vpack "../vpack"

TEXTURE_MIP_LEVELS_CAP :: vpack.TEXTURE_MIP_LEVELS_CAP
TEXTURE_MIP_ALPHA_TEST_THRESHOLD :: vpack.TEXTURE_MIP_ALPHA_TEST_THRESHOLD

@(private)
texture_mip_chain_destroy :: proc(chain: ^Texture_Mip_Chain) {
	vpack.texture_mip_chain_destroy(chain)
}

@(private)
texture_mip_fnv1a_64 :: proc "contextless" (data: []u8) -> u64 {
	return vpack.fnv1a_64(data)
}

@(private)
texture_mip_chain_log :: proc(source_label: string, chain: ^Texture_Mip_Chain, effective_levels: u32) {
	effective_bytes := texture_mip_chain_total_bytes(chain.width, chain.height, chain.layers, effective_levels)
	vram_ratio := f64(effective_bytes) / f64(max(chain.mip0_bytes, u64(1)))
	log.infof(
		"VS-29/VS-33 mipmaps ({}): {}x{}x{} | {} níveis (de {} no .vpack) | {} bytes (mip0={} bytes, razão={:.6f})",
		source_label,
		chain.width,
		chain.height,
		chain.layers,
		effective_levels,
		chain.level_count,
		effective_bytes,
		chain.mip0_bytes,
		vram_ratio,
	)

	if effective_levels <= 1 || len(chain.pixels) == 0 {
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

		for level_index in 0 ..< effective_levels {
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
