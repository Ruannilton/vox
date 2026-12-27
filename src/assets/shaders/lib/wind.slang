import common;

float wind_lattice_value(int2 cell, uint seed) {
    int2 wrapped = cell & WIND_GUST_LATTICE_MASK;
    uint value = seed ^ (uint(wrapped.x) * 0x8DA6B343u) ^ (uint(wrapped.y) * 0xD8163841u);
    value = (value ^ (value >> 16u)) * 0x45D9F3B3u;
    value = (value ^ (value >> 16u)) * 0x45D9F3B3u;
    return float((value ^ (value >> 16u)) & 0xFFFFu) / 65535.0;
}

float wind_gust_octave(float2 traveled, float cell_blocks, uint seed) {
    float2 scaled = traveled / cell_blocks;
    float2 lower = floor(scaled);
    float2 amount = scaled - lower;
    float2 fraction = amount * amount * (3.0 - 2.0 * amount);
    int2 cell = int2(lower);
    float near_row = lerp(wind_lattice_value(cell, seed), wind_lattice_value(cell + int2(1, 0), seed), fraction.x);
    float far_row = lerp(wind_lattice_value(cell + int2(0, 1), seed), wind_lattice_value(cell + int2(1, 1), seed), fraction.x);
    return lerp(near_row, far_row, fraction.y) * 2.0 - 1.0;
}

float wind_gust_noise(float2 traveled) {
    return WIND_GUST_WEIGHT_WIDE * wind_gust_octave(traveled, WIND_GUST_CELL_WIDE, 0x51AB7C03u)
        + WIND_GUST_WEIGHT_NARROW * wind_gust_octave(traveled, WIND_GUST_CELL_NARROW, 0x1F83D9ABu);
}

WindGlobals* wind_globals_ptr() {
    return (WindGlobals*)light_globals.wind_globals_address;
}

bool wind_available() {
    return light_globals.wind_globals_address != 0ull;
}

float3 wind_through_field(WindFieldGlobals field, float3 world_position, float3 free_wind) {
    if (field.cells_address == 0ull) return free_wind;
    float3 local_position = world_position - float3(field.origin);
    float3 inside = min(local_position, float3(WIND_GRID_SIZE * WIND_CELL_BLOCKS) - local_position);
    float coverage = saturate(min(inside.x, min(inside.y, inside.z)) / WIND_EDGE_FADE_BLOCKS);
    if (coverage <= 0.0) return free_wind;
    int3 cell = clamp(int3(floor(local_position / float(WIND_CELL_BLOCKS))), int3(0), WIND_GRID_SIZE - 1);
    uint cell_index = uint(cell.x + WIND_GRID_SIZE.x * (cell.z + WIND_GRID_SIZE.z * cell.y));
    uint packed_cell = ((uint*)field.cells_address)[cell_index];
    int3 components = int3(
        int(packed_cell << 24u) >> 24,
        int(packed_cell << 16u) >> 24,
        int(packed_cell << 8u) >> 24);
    float3 relative = float3(components) * (WIND_FIELD_LIMIT / 127.0);
    float3 sheltered = float3(
        relative.x * field.rotation.x - relative.z * field.rotation.y,
        relative.y,
        relative.x * field.rotation.y + relative.z * field.rotation.x) * length(free_wind.xz);
    return lerp(free_wind, sheltered, coverage);
}

float3 wind_from_sources(WindGlobals* globals, float3 world_position) {
    float3 total = float3(0.0);
    uint source_count = min(globals.source_count_and_padding.x, WIND_MAX_SOURCES);
    for (uint source_index = 0u; source_index < source_count; source_index++) {
        WindSourceData source = globals.sources[source_index];
        float3 offset = world_position - source.position;
        if (all(source.direction == 0.0)) {
            float source_distance = length(offset);
            total += offset / max(source_distance, 1e-3) * source.strength_and_padding.x * saturate(1.0 - source_distance / source.range);
            continue;
        }
        float along = dot(offset, source.direction);
        if (along < 0.0 || along > source.range) continue;
        float progress = along / source.range;
        float radius = source.radius * (1.0 + WIND_SOURCE_SPREAD * progress);
        float aside = saturate(1.0 - length(offset - source.direction * along) / radius);
        total += source.direction * (source.strength_and_padding.x * (1.0 - progress) * aside * aside * (3.0 - 2.0 * aside));
    }
    return total;
}

float3 wind_velocity_at(float3 world_position) {
    if (!wind_available()) return float3(0.0);
    WindGlobals* globals = wind_globals_ptr();
    float3 free_wind = float3(globals.velocity.x, 0.0, globals.velocity.y);
    float gust = max(1.0 + globals.gustiness * wind_gust_noise(world_position.xz - globals.gust_offset), 0.0);
    float2 altitude_range = globals.altitude_range;
    float climb = saturate((world_position.y - altitude_range.x) / max(altitude_range.y - altitude_range.x, 1.0));
    gust *= 1.0 + WIND_ALTITUDE_GAIN * climb * climb * (3.0 - 2.0 * climb);
    float3 current = wind_through_field(globals.fields[0], world_position, free_wind);
    if (globals.field_blend < 1.0) {
        current = lerp(wind_through_field(globals.fields[1], world_position, free_wind), current, globals.field_blend);
    }
    return current * gust + wind_from_sources(globals, world_position);
}

float wind_sway_presence(float3 world_position) {
    if (!wind_available()) return 0.0;
    float camera_distance = length(world_position - push_constants.camera_position);
    return 1.0 - smoothstep(WIND_SWAY_FADE_START, WIND_SWAY_FADE_END, camera_distance);
}

float3 wind_sway_margin(float3 box_min, float3 box_size) {
    if (!wind_available()) return float3(0.0);
    float3 nearest = clamp(push_constants.camera_position, box_min, box_min + box_size);
    bool reachable = length(nearest - push_constants.camera_position) < WIND_SWAY_FADE_END;
    return reachable ? float3(WIND_SWAY_BLADE_REACH, 0.0, WIND_SWAY_BLADE_REACH) : float3(0.0);
}

// bits 2..3 de biome_tint = estilo (0 parado, 1 haste, 2 folhas, 3 pendente) | bits 4..7 = força
float3 wind_sway(uint biome_tint, float3 world_position, float height_in_block) {
    uint style = (biome_tint >> WIND_STYLE_SHIFT) & 3u;
    if (style == WIND_STYLE_NONE) return float3(0.0);
    float presence = wind_sway_presence(world_position);
    if (presence <= 0.0) return float3(0.0);

    float2 wind = wind_velocity_at(world_position).xz;
    float speed = length(wind);
    if (speed < 1e-3) return float3(0.0);
    float2 direction = wind / speed;
    float bend = saturate(speed / WIND_SWAY_FULL_SPEED);
    float shake = sqrt(bend);
    float time_seconds = light_globals.wind_and_time.w;
    float phase = time_seconds * WIND_SWAY_RATE + dot(world_position, WIND_SWAY_PHASE);
    float2 lean = direction * (0.55 * bend + 0.35 * shake * sin(phase))
        + float2(-direction.y, direction.x) * (0.25 * shake * sin(phase * 0.73 + 1.7));
    float strength = float((biome_tint >> WIND_STRENGTH_SHIFT) & 15u) / 15.0;
    float reach = style == WIND_STYLE_BLADE
        ? WIND_SWAY_BLADE_REACH * saturate(height_in_block) * saturate(height_in_block)
        : WIND_SWAY_LEAF_REACH;
    lean *= strength * reach * presence / max(length(lean), 1.0);
    return float3(lean.x, 0.0, lean.y);
}

float2 wind_wave_slope(float3 world_position, float time_seconds) {
    float2 wind = wind_velocity_at(world_position + float3(0.0, 0.5, 0.0)).xz;
    float speed = length(wind);
    float2 direction = speed > 1e-3 ? wind / speed : float2(0.0);
    float2 slope = float2(0.0);
    [unroll]
    for (uint wave = 0u; wave < 4u; wave++) {
        float2 wave_vector = WIND_WAVE_VECTORS[wave].xy;
        float alignment = dot(normalize(wave_vector), direction);
        float weight = 0.2 + 0.8 * saturate(alignment);
        float phase = dot(wave_vector, world_position.xz) - WIND_WAVE_VECTORS[wave].z * time_seconds;
        slope += wave_vector * (weight * cos(phase));
    }
    float amplitude = lerp(WIND_WAVE_CALM, WIND_WAVE_ROUGH, saturate(speed / WIND_SWAY_FULL_SPEED));
    return slope * amplitude;
}
