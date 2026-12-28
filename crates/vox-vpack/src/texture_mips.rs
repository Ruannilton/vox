use crate::types::{TEXTURE_MIP_LEVELS_CAP, TextureMipChain, TextureMipLevelInfo};

const TEXTURE_MIP_ALPHA_SCALE_ONE: u64 = 256;
const TEXTURE_MIP_ALPHA_TEST_THRESHOLD: u64 = 128;
const TEXTURE_MIP_ALPHA_BINARY_SEARCH_STEPS: usize = 16;

#[derive(Clone, Copy, Default)]
struct AxisTap {
    source_index: u32,
    weight: u64,
}

#[derive(Clone, Copy, Default)]
struct AxisTapList {
    taps: [AxisTap; 3],
    count: u32,
}

pub fn texture_mip_chain_level_count(
    width: u32,
    height: u32,
    max_mip_levels: u32,
    mipmaps_enabled: bool,
) -> u32 {
    if !mipmaps_enabled {
        return 1;
    }
    let maximum_dimension = width.max(height);
    if maximum_dimension == 0 {
        return 1;
    }
    let mut full_levels: u32 = 0;
    let mut remaining = maximum_dimension;
    while remaining > 0 {
        full_levels += 1;
        remaining >>= 1;
    }
    if max_mip_levels > 0 && max_mip_levels < full_levels {
        return max_mip_levels;
    }
    full_levels
}

pub fn texture_mip_chain_total_bytes(width: u32, height: u32, layers: u32, mip_levels: u32) -> u64 {
    if width == 0 || height == 0 || layers == 0 || mip_levels == 0 {
        return 0;
    }
    let mut total_bytes: u64 = 0;
    for level_index in 0..mip_levels {
        let shift_amount = level_index.min(31);
        let level_width = (u64::from(width) >> shift_amount).max(1);
        let level_height = (u64::from(height) >> shift_amount).max(1);
        total_bytes += level_width * level_height * u64::from(layers) * 4;
    }
    total_bytes
}

pub fn texture_mip_chain_generate(
    mip0_pixels: &[u8],
    width: u32,
    height: u32,
    layers: u32,
    max_mip_levels: u32,
    mipmaps_enabled: bool,
) -> TextureMipChain {
    let mip_levels = texture_mip_chain_level_count(width, height, max_mip_levels, mipmaps_enabled)
        .min(TEXTURE_MIP_LEVELS_CAP as u32);

    let layer_mip0_bytes = u64::from(width) * u64::from(height) * 4;
    let mip0_bytes = layer_mip0_bytes * u64::from(layers);
    let total_bytes = texture_mip_chain_total_bytes(width, height, layers, mip_levels);
    assert_eq!(mip0_pixels.len() as u64, mip0_bytes);

    let mut output_pixels = vec![0u8; total_bytes as usize];
    output_pixels[..mip0_bytes as usize].copy_from_slice(mip0_pixels);

    let mut chain = TextureMipChain {
        pixels: output_pixels,
        levels: [TextureMipLevelInfo::default(); TEXTURE_MIP_LEVELS_CAP],
        level_count: mip_levels,
        width,
        height,
        layers,
        total_bytes,
        mip0_bytes,
    };
    chain.levels[0] = TextureMipLevelInfo {
        width,
        height,
        offset: 0,
        size: mip0_bytes,
    };

    if mip_levels <= 1 {
        return chain;
    }

    let total_mip0_texels = u64::from(width) * u64::from(height);
    let mut layer_has_alpha = vec![false; layers as usize];
    let mut layer_target_alpha_count = vec![0u64; layers as usize];

    for layer_index in 0..layers {
        let layer_start = (u64::from(layer_index) * layer_mip0_bytes) as usize;
        let layer_slice = &mip0_pixels[layer_start..layer_start + layer_mip0_bytes as usize];
        let mut has_alpha = false;
        let mut opaque_count: u64 = 0;
        let mut alpha_offset = 3;
        while alpha_offset < layer_slice.len() {
            let alpha_value = layer_slice[alpha_offset];
            if alpha_value < 255 {
                has_alpha = true;
            }
            if u64::from(alpha_value) >= TEXTURE_MIP_ALPHA_TEST_THRESHOLD {
                opaque_count += 1;
            }
            alpha_offset += 4;
        }
        layer_has_alpha[layer_index as usize] = has_alpha;
        layer_target_alpha_count[layer_index as usize] = opaque_count;
    }

    let first_reduced_width = (width >> 1).max(1);
    let first_reduced_height = (height >> 1).max(1);
    let mut x_taps_scratch = vec![AxisTapList::default(); first_reduced_width as usize];
    let mut y_taps_scratch = vec![AxisTapList::default(); first_reduced_height as usize];
    let mut alpha_raw_scratch =
        vec![0u64; (u64::from(first_reduced_width) * u64::from(first_reduced_height)) as usize];

    let mut previous_width = width;
    let mut previous_height = height;
    let mut running_offset = mip0_bytes;

    for level_index in 1..mip_levels {
        let next_width = (width >> level_index).max(1);
        let next_height = (height >> level_index).max(1);
        let previous_layer_bytes = u64::from(previous_width) * u64::from(previous_height) * 4;
        let next_layer_bytes = u64::from(next_width) * u64::from(next_height) * 4;
        let level_size = next_layer_bytes * u64::from(layers);

        let previous_level_offset = chain.levels[(level_index - 1) as usize].offset;
        let x_taps = &mut x_taps_scratch[..next_width as usize];
        let y_taps = &mut y_taps_scratch[..next_height as usize];
        for destination_x in 0..next_width {
            x_taps[destination_x as usize] = build_axis_taps(previous_width, destination_x);
        }
        for destination_y in 0..next_height {
            y_taps[destination_y as usize] = build_axis_taps(previous_height, destination_y);
        }

        let alpha_raw =
            &mut alpha_raw_scratch[..(u64::from(next_width) * u64::from(next_height)) as usize];
        for layer_index in 0..layers {
            let source_start =
                (previous_level_offset + u64::from(layer_index) * previous_layer_bytes) as usize;
            let destination_start =
                (running_offset + u64::from(layer_index) * next_layer_bytes) as usize;
            let source_end = source_start + previous_layer_bytes as usize;
            let destination_end = destination_start + next_layer_bytes as usize;

            let (source_half, destination_half) = chain.pixels.split_at_mut(destination_start);
            let source_layer = &source_half[source_start..source_end];
            let destination_layer = &mut destination_half[..destination_end - destination_start];

            downsample_layer_step(
                source_layer,
                destination_layer,
                previous_width,
                next_width,
                next_height,
                x_taps,
                y_taps,
                alpha_raw,
                layer_has_alpha[layer_index as usize],
                layer_target_alpha_count[layer_index as usize],
                total_mip0_texels,
            );
        }

        chain.levels[level_index as usize] = TextureMipLevelInfo {
            width: next_width,
            height: next_height,
            offset: running_offset,
            size: level_size,
        };
        running_offset += level_size;
        previous_width = next_width;
        previous_height = next_height;
    }

    assert_eq!(running_offset, total_bytes);
    chain
}

pub fn flip_rows_rgba(pixels: &mut [u8], width: usize, height: usize) {
    let stride = width * 4;
    let mut row_buffer = vec![0u8; stride];
    for row_index in 0..(height / 2) {
        let base_offset = row_index * stride;
        let opposite_offset = (height - 1 - row_index) * stride;
        row_buffer.copy_from_slice(&pixels[base_offset..base_offset + stride]);
        pixels.copy_within(opposite_offset..opposite_offset + stride, base_offset);
        pixels[opposite_offset..opposite_offset + stride].copy_from_slice(&row_buffer);
    }
}

fn build_axis_taps(source_dimension: u32, destination_index: u32) -> AxisTapList {
    if source_dimension == 1 {
        return AxisTapList {
            taps: [
                AxisTap {
                    source_index: 0,
                    weight: 1,
                },
                AxisTap::default(),
                AxisTap::default(),
            ],
            count: 1,
        };
    }
    let destination_dimension = source_dimension >> 1;
    let base_index = destination_index * 2;
    if (source_dimension & 1) == 0 {
        return AxisTapList {
            taps: [
                AxisTap {
                    source_index: base_index % source_dimension,
                    weight: 1,
                },
                AxisTap {
                    source_index: (base_index + 1) % source_dimension,
                    weight: 1,
                },
                AxisTap::default(),
            ],
            count: 2,
        };
    }
    AxisTapList {
        taps: [
            AxisTap {
                source_index: base_index % source_dimension,
                weight: u64::from(destination_dimension - destination_index),
            },
            AxisTap {
                source_index: (base_index + 1) % source_dimension,
                weight: u64::from(destination_dimension),
            },
            AxisTap {
                source_index: (base_index + 2) % source_dimension,
                weight: u64::from(destination_index + 1),
            },
        ],
        count: 3,
    }
}

#[allow(clippy::too_many_arguments)]
fn downsample_layer_step(
    source_rgba: &[u8],
    destination_rgba: &mut [u8],
    source_width: u32,
    destination_width: u32,
    destination_height: u32,
    x_taps: &[AxisTapList],
    y_taps: &[AxisTapList],
    alpha_raw: &mut [u64],
    has_alpha: bool,
    target_alpha_count_mip0: u64,
    total_mip0_texels: u64,
) {
    for destination_y in 0..destination_height {
        let vertical_taps = y_taps[destination_y as usize];
        for destination_x in 0..destination_width {
            let horizontal_taps = x_taps[destination_x as usize];
            let mut weight_sum: u64 = 0;
            let mut alpha_sum: u64 = 0;
            let mut weighted_red_sum: u64 = 0;
            let mut weighted_green_sum: u64 = 0;
            let mut weighted_blue_sum: u64 = 0;
            let mut alpha_weighted_red_sum: u64 = 0;
            let mut alpha_weighted_green_sum: u64 = 0;
            let mut alpha_weighted_blue_sum: u64 = 0;

            for vertical_index in 0..vertical_taps.count {
                let vertical_tap = vertical_taps.taps[vertical_index as usize];
                let row_byte_offset = u64::from(vertical_tap.source_index) * u64::from(source_width) * 4;
                for horizontal_index in 0..horizontal_taps.count {
                    let horizontal_tap = horizontal_taps.taps[horizontal_index as usize];
                    let combined_weight = horizontal_tap.weight * vertical_tap.weight;
                    let pixel_offset =
                        (row_byte_offset + u64::from(horizontal_tap.source_index) * 4) as usize;
                    let red = u64::from(source_rgba[pixel_offset]);
                    let green = u64::from(source_rgba[pixel_offset + 1]);
                    let blue = u64::from(source_rgba[pixel_offset + 2]);
                    let alpha = u64::from(source_rgba[pixel_offset + 3]);

                    weight_sum += combined_weight;
                    weighted_red_sum += red * combined_weight;
                    weighted_green_sum += green * combined_weight;
                    weighted_blue_sum += blue * combined_weight;

                    if has_alpha {
                        let alpha_weight = alpha * combined_weight;
                        alpha_sum += alpha_weight;
                        alpha_weighted_red_sum += red * alpha_weight;
                        alpha_weighted_green_sum += green * alpha_weight;
                        alpha_weighted_blue_sum += blue * alpha_weight;
                    }
                }
            }

            let texel_index =
                (u64::from(destination_y) * u64::from(destination_width) + u64::from(destination_x))
                    as usize;
            let destination_offset = texel_index * 4;
            let half_weight_sum = weight_sum >> 1;

            if !has_alpha {
                destination_rgba[destination_offset] =
                    ((weighted_red_sum + half_weight_sum) / weight_sum) as u8;
                destination_rgba[destination_offset + 1] =
                    ((weighted_green_sum + half_weight_sum) / weight_sum) as u8;
                destination_rgba[destination_offset + 2] =
                    ((weighted_blue_sum + half_weight_sum) / weight_sum) as u8;
                destination_rgba[destination_offset + 3] = 255;
            } else {
                if alpha_sum > 0 {
                    let half_alpha_sum = alpha_sum >> 1;
                    destination_rgba[destination_offset] =
                        ((alpha_weighted_red_sum + half_alpha_sum) / alpha_sum) as u8;
                    destination_rgba[destination_offset + 1] =
                        ((alpha_weighted_green_sum + half_alpha_sum) / alpha_sum) as u8;
                    destination_rgba[destination_offset + 2] =
                        ((alpha_weighted_blue_sum + half_alpha_sum) / alpha_sum) as u8;
                } else {
                    destination_rgba[destination_offset] =
                        ((weighted_red_sum + half_weight_sum) / weight_sum) as u8;
                    destination_rgba[destination_offset + 1] =
                        ((weighted_green_sum + half_weight_sum) / weight_sum) as u8;
                    destination_rgba[destination_offset + 2] =
                        ((weighted_blue_sum + half_weight_sum) / weight_sum) as u8;
                }
                alpha_raw[texel_index] = (alpha_sum + half_weight_sum) / weight_sum;
            }
        }
    }

    if has_alpha {
        let texel_count = (u64::from(destination_width) * u64::from(destination_height)) as usize;
        let scale_fixed_point = find_alpha_scale_q8(
            &alpha_raw[..texel_count],
            target_alpha_count_mip0,
            total_mip0_texels,
        );
        for texel_index in 0..texel_count {
            let scaled_alpha = (alpha_raw[texel_index] * scale_fixed_point + 128) >> 8;
            destination_rgba[texel_index * 4 + 3] = scaled_alpha.min(255) as u8;
        }
    }
}

fn find_alpha_scale_q8(
    alpha_raw: &[u64],
    target_alpha_count_mip0: u64,
    total_mip0_texels: u64,
) -> u64 {
    let total_level_texels = alpha_raw.len() as u64;
    if target_alpha_count_mip0 == 0 || target_alpha_count_mip0 == total_mip0_texels {
        return TEXTURE_MIP_ALPHA_SCALE_ONE;
    }

    let target_scaled = target_alpha_count_mip0 * total_level_texels;
    let mut low: u64 = 1;
    let mut high: u64 = 65536;
    for _ in 0..TEXTURE_MIP_ALPHA_BINARY_SEARCH_STEPS {
        let midpoint = (low + high) >> 1;
        if count_alpha_ge_threshold(alpha_raw, midpoint) * total_mip0_texels < target_scaled {
            low = midpoint + 1;
        } else {
            high = midpoint;
        }
    }

    let mut best_scale = TEXTURE_MIP_ALPHA_SCALE_ONE;
    let mut best_error = (count_alpha_ge_threshold(alpha_raw, TEXTURE_MIP_ALPHA_SCALE_ONE)
        * total_mip0_texels)
        .abs_diff(target_scaled);
    let mut best_distance: u64 = 0;
    for candidate in [low.saturating_sub(1).max(1), low] {
        let error = (count_alpha_ge_threshold(alpha_raw, candidate) * total_mip0_texels)
            .abs_diff(target_scaled);
        let distance = candidate.abs_diff(TEXTURE_MIP_ALPHA_SCALE_ONE);
        if error < best_error || (error == best_error && distance < best_distance) {
            best_error = error;
            best_distance = distance;
            best_scale = candidate;
        }
    }
    best_scale
}

fn count_alpha_ge_threshold(alpha_raw: &[u64], scale_fixed_point: u64) -> u64 {
    let mut opaque_count: u64 = 0;
    for &alpha_value in alpha_raw {
        if ((alpha_value * scale_fixed_point + 128) >> 8) >= TEXTURE_MIP_ALPHA_TEST_THRESHOLD {
            opaque_count += 1;
        }
    }
    opaque_count
}
