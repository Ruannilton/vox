use tracing::info;
use vox_vpack::TextureMipChain;

pub const TEXTURE_MIP_ALPHA_TEST_THRESHOLD: u32 = 128;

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

pub fn texture_mip_chain_log(
    source_label: &str,
    chain: &TextureMipChain,
    effective_levels: u32,
) {
    let effective_bytes =
        texture_mip_chain_total_bytes(chain.width, chain.height, chain.layers, effective_levels);
    let vram_ratio = effective_bytes as f64 / chain.mip0_bytes.max(1) as f64;
    info!(
        "VS-29/VS-33 mipmaps ({}): {}x{}x{} | {} niveis (de {} no .vpack) | {} bytes (mip0={} bytes, razao={:.6})",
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
        let has_alpha = mip0_slice.chunks_exact(4).any(|texel| texel[3] < 255);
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
                .chunks_exact(4)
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
            "VS-29 cobertura alfa [{} camada {}]: {}",
            source_label, layer_index, coverage_summary
        );
    }
}
