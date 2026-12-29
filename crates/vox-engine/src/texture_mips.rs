use tracing::info;
use vox_vpack::TextureMipChain;

pub const TEXTURE_MIP_ALPHA_TEST_THRESHOLD: u32 = 128;
pub const MIN_SAFE_TEXTURE_DIMENSION: u32 = 16;

pub fn texture_mip_chain_level_count(
    width: u32,
    height: u32,
    max_levels: u32,
    mipmaps_enabled: bool,
) -> u32 {
    crate::config::texture_mip_chain_level_count(width, height, max_levels, mipmaps_enabled)
}

pub fn texture_mip_chain_total_bytes(
    width: u32,
    height: u32,
    layers: u32,
    level_count: u32,
) -> u64 {
    let mut total: u64 = 0;
    let mut level_width = width.max(1);
    let mut level_height = height.max(1);
    for _ in 0..level_count.max(1) {
        total += (level_width as u64) * (level_height as u64) * (layers as u64) * 4;
        level_width = (level_width / 2).max(1);
        level_height = (level_height / 2).max(1);
    }
    total
}

pub fn ensure_safe_mip_chain_rgba8(
    width: u32,
    height: u32,
    pixels: &[u8],
) -> (u32, u32, Vec<Vec<u8>>) {
    let src_w = width.max(1);
    let src_h = height.max(1);
    let target_w = src_w.max(MIN_SAFE_TEXTURE_DIMENSION);
    let target_h = src_h.max(MIN_SAFE_TEXTURE_DIMENSION);

    let mut base = vec![0u8; (target_w * target_h * 4) as usize];
    for ty in 0..target_h {
        let sy = (ty * src_h) / target_h;
        for tx in 0..target_w {
            let sx = (tx * src_w) / target_w;
            let src_idx = ((sy * src_w + sx) * 4) as usize;
            let dst_idx = ((ty * target_w + tx) * 4) as usize;
            if src_idx + 4 <= pixels.len() {
                base[dst_idx..dst_idx + 4].copy_from_slice(&pixels[src_idx..src_idx + 4]);
            }
        }
    }

    let levels = texture_mip_chain_level_count(target_w, target_h, 0, true);
    let mut chain = Vec::with_capacity(levels as usize);
    chain.push(base);

    let mut cur_w = target_w;
    let mut cur_h = target_h;
    while cur_w > 1 || cur_h > 1 {
        let next_w = (cur_w / 2).max(1);
        let next_h = (cur_h / 2).max(1);
        let Some(prev) = chain.last() else {
            break;
        };
        let mut next = vec![0u8; (next_w * next_h * 4) as usize];
        for y in 0..next_h {
            for x in 0..next_w {
                let mut r_sum = 0.0f32;
                let mut g_sum = 0.0f32;
                let mut b_sum = 0.0f32;
                let mut a_sum = 0.0f32;
                let mut weight_sum = 0.0f32;
                for dy in 0..2 {
                    let py = (y * 2 + dy).min(cur_h - 1);
                    for dx in 0..2 {
                        let px = (x * 2 + dx).min(cur_w - 1);
                        let idx = ((py * cur_w + px) * 4) as usize;
                        let alpha = prev[idx + 3] as f32 / 255.0;
                        r_sum += (prev[idx] as f32) * alpha;
                        g_sum += (prev[idx + 1] as f32) * alpha;
                        b_sum += (prev[idx + 2] as f32) * alpha;
                        a_sum += alpha;
                        weight_sum += alpha;
                    }
                }
                let out_idx = ((y * next_w + x) * 4) as usize;
                let avg_alpha = a_sum * 0.25;
                if weight_sum > 1e-5 {
                    next[out_idx] = (r_sum / weight_sum).round().clamp(0.0, 255.0) as u8;
                    next[out_idx + 1] = (g_sum / weight_sum).round().clamp(0.0, 255.0) as u8;
                    next[out_idx + 2] = (b_sum / weight_sum).round().clamp(0.0, 255.0) as u8;
                }
                next[out_idx + 3] = (avg_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        chain.push(next);
        cur_w = next_w;
        cur_h = next_h;
    }

    (target_w, target_h, chain)
}

pub fn texture_mip_chain_log(source_label: &str, chain: &TextureMipChain, effective_levels: u32) {
    let effective_bytes =
        texture_mip_chain_total_bytes(chain.width, chain.height, chain.layers, effective_levels);
    let vram_ratio = effective_bytes as f64 / chain.mip0_bytes.max(1) as f64;
    info!(
        "Mipmaps ({}): {}x{}x{} | {} niveis (de {} no .vpack) | {} bytes (mip0={} bytes, razao={:.6})",
        source_label,
        chain.width,
        chain.height,
        chain.layers,
        effective_levels,
        chain.level_count,
        effective_bytes,
        chain.mip0_bytes,
        vram_ratio
    );

    if effective_levels <= 1 || chain.pixels.is_empty() {
        return;
    }

    let layer_mip0_bytes = (chain.width as usize) * (chain.height as usize) * 4;
    for layer_index in 0..chain.layers as usize {
        let mip0_start = layer_index * layer_mip0_bytes;
        let Some(mip0_slice) = chain.pixels.get(mip0_start..mip0_start + layer_mip0_bytes) else {
            continue;
        };
        let has_alpha = mip0_slice
            .as_chunks::<4>()
            .0
            .iter()
            .any(|texel| texel[3] < 255);
        if !has_alpha {
            continue;
        }

        let mut coverage_summary = String::new();
        for level_index in 0..effective_levels as usize {
            let level_info = chain.levels[level_index];
            let level_layer_bytes = (level_info.width as usize) * (level_info.height as usize) * 4;
            let layer_start = level_info.offset as usize + layer_index * level_layer_bytes;
            let Some(layer_slice) = chain
                .pixels
                .get(layer_start..layer_start + level_layer_bytes)
            else {
                continue;
            };
            let opaque_texels = layer_slice
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|texel| texel[3] as u32 >= TEXTURE_MIP_ALPHA_TEST_THRESHOLD)
                .count();
            let coverage = opaque_texels as f64
                / ((level_info.width as usize) * (level_info.height as usize)) as f64;
            if level_index > 0 {
                coverage_summary.push_str(", ");
            }
            coverage_summary.push_str(&format!("mip{}={:.4}", level_index, coverage));
        }
        info!(
            "Cobertura alfa [{} camada {}]: {}",
            source_label, layer_index, coverage_summary
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ensure_safe_mip_chain_upscales_4x4_and_preserves_16x16() {
        let small = vec![255u8; 4 * 4 * 4];
        let (w4, h4, mips4) = ensure_safe_mip_chain_rgba8(4, 4, &small);
        assert_eq!((w4, h4), (16, 16));
        assert_eq!(mips4.len(), 5);
        assert_eq!(mips4[0].len(), 16 * 16 * 4);
        assert_eq!(mips4[4].len(), 4);

        let normal = vec![128u8; 16 * 16 * 4];
        let (w16, h16, mips16) = ensure_safe_mip_chain_rgba8(16, 16, &normal);
        assert_eq!((w16, h16), (16, 16));
        assert_eq!(mips16.len(), 5);
    }
}
