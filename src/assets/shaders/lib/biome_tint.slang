import common;

uint biome_tint_kind(BlockDefinition definition, uint face_index) {
    uint tint = definition.biome_tint;
    bool face_enabled = ((tint >> (BIOME_TINT_FACE_SHIFT + face_index)) & 1u) != 0u;
    return face_enabled && light_globals.biome_tint_address != 0ull ? tint & 3u : 0u;
}

uint biome_map_word_index(int2 texel, uint kind) {
    uint2 wrapped = uint2(texel & (BIOME_MAP_SIZE - 1));
    uint2 tile = wrapped >> uint(BIOME_MAP_TILE_SHIFT);
    uint2 local_texel = wrapped & uint((1 << BIOME_MAP_TILE_SHIFT) - 1);
    uint tile_index = tile.y * uint(BIOME_MAP_TILES_PER_AXIS) + tile.x;
    uint texel_index = (tile_index << uint(2 * BIOME_MAP_TILE_SHIFT))
        + (local_texel.y << uint(BIOME_MAP_TILE_SHIFT)) + local_texel.x;
    return texel_index * 2u + (kind == BIOME_TINT_KIND_FOLIAGE ? 1u : 0u);
}

float3 biome_tone_at_texel(int2 texel, uint kind) {
    int2 minimum = light_globals.biome_map_window.xy;
    int2 clamped_texel = clamp(texel, minimum, minimum + BIOME_MAP_SIZE - 1);
    uint packed_tone = ((uint*)light_globals.biome_tint_address)[biome_map_word_index(clamped_texel, kind)];
    float3 tone = float3(
        float(packed_tone & 0xFFu),
        float((packed_tone >> 8u) & 0xFFu),
        float((packed_tone >> 16u) & 0xFFu));
    return tone * (BIOME_TONE_SCALE / 255.0);
}

float3 biome_tone(float2 world_xz, uint kind) {
    float2 texel_position = world_xz / BIOME_MAP_BLOCKS_PER_TEXEL - 0.5;
    float2 lower = floor(texel_position);
    float2 fraction = texel_position - lower;
    int2 base_texel = int2(lower);
    float3 near_row = lerp(
        biome_tone_at_texel(base_texel, kind),
        biome_tone_at_texel(base_texel + int2(1, 0), kind),
        fraction.x);
    float3 far_row = lerp(
        biome_tone_at_texel(base_texel + int2(0, 1), kind),
        biome_tone_at_texel(base_texel + int2(1, 1), kind),
        fraction.x);
    return lerp(near_row, far_row, fraction.y);
}

float3 biome_tinted_albedo(float3 albedo, float2 world_xz, uint kind, float mask) {
    return saturate(albedo * lerp(float3(1.0), biome_tone(world_xz, kind), saturate(mask)));
}
