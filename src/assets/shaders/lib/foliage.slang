import common;

static const float  FOLIAGE_OVERHANG          = 0.7;
static const float  FOLIAGE_TUFT_HALF_SIZE    = 0.86;
static const float  FOLIAGE_TUFT_TILT         = 0.24;
static const float  FOLIAGE_TUFT_TURN         = 0.5;
static const float  FOLIAGE_TUFT_LIFT_MINIMUM = 0.10;
static const float  FOLIAGE_TUFT_LIFT_RANGE   = 0.12;
static const float  FOLIAGE_TUFT_FADE_START   = 56.0;
static const float  FOLIAGE_TUFT_FADE_END     = 80.0;
static const float  FOLIAGE_INNER_UV_SCALE    = 0.44;
static const float  FOLIAGE_INNER_DARKENING   = 0.38;
static const float  FOLIAGE_SCATTER_REACH     = 0.18;
static const float  FOLIAGE_SCATTER_SCALE     = 0.15;
static const float  FOLIAGE_HALF_TURN         = 3.14159265;
static const float  FOLIAGE_CANOPY_LIFT       = 0.15;
static const float  FOLIAGE_PLANT_LIFT        = 0.6;

uint foliage_hash(int3 voxel) {
    uint value = (uint(voxel.x) * 0x8DA6B343u) ^ (uint(voxel.y) * 0xCB1AB31Fu) ^ (uint(voxel.z) * 0xD8163841u);
    value = (value ^ (value >> 16u)) * 0x45D9F3B3u;
    value = (value ^ (value >> 16u)) * 0x45D9F3B3u;
    return value ^ (value >> 16u);
}

float foliage_signed_unit(uint hash, uint shift) {
    return float((hash >> shift) & 255u) / 127.5 - 1.0;
}

bool block_has_tufts(BlockDefinition definition) {
    return (definition.flags & BLOCK_DEFINITION_FLAG_FOLIAGE_TUFTS) != 0u;
}

float foliage_tuft_scale(float3 voxel_min_world) {
    float camera_distance = length(voxel_min_world + 0.5 - push_constants.camera_position);
    return 1.0 - smoothstep(FOLIAGE_TUFT_FADE_START, FOLIAGE_TUFT_FADE_END, camera_distance);
}

float3 foliage_brick_margin(uint occupancy_word, uint opaque_word) {
    return (occupancy_word & ~opaque_word) != 0u ? float3(FOLIAGE_OVERHANG) : float3(0.0);
}

float3 foliage_tuft_corner(int3 world_voxel, uint face_index, float2 corner_uv, float tuft_scale) {
    uint hash = foliage_hash(world_voxel * 6 + int3(int(face_index), 0, 0));
    float3 outward = float3(FACE_NORMALS[face_index]);
    uint axis = face_index >> 1u;
    float3 side = axis == 0u ? float3(0.0, 0.0, 1.0) : float3(1.0, 0.0, 0.0);
    float3 rise = axis == 1u ? float3(0.0, 0.0, 1.0) : float3(0.0, 1.0, 0.0);

    float turn = FOLIAGE_TUFT_TURN * foliage_signed_unit(hash, 0u);
    float3 turned_side = side * cos(turn) + rise * sin(turn) + outward * (FOLIAGE_TUFT_TILT * foliage_signed_unit(hash, 8u));
    float3 turned_rise = rise * cos(turn) - side * sin(turn) + outward * (FOLIAGE_TUFT_TILT * foliage_signed_unit(hash, 16u));
    float lift = FOLIAGE_TUFT_LIFT_MINIMUM + FOLIAGE_TUFT_LIFT_RANGE * (float(hash >> 24u) / 255.0);
    float2 offset = (corner_uv * 2.0 - 1.0) * (FOLIAGE_TUFT_HALF_SIZE * tuft_scale);
    return float3(0.5) + outward * (0.5 + lift * tuft_scale) + turned_side * offset.x + turned_rise * offset.y;
}

float2 foliage_tuft_uv(int3 world_voxel, uint face_index, float2 corner_uv) {
    bool mirrored = ((foliage_hash(world_voxel) >> face_index) & 1u) != 0u;
    return mirrored ? float2(1.0 - corner_uv.x, corner_uv.y) : corner_uv;
}

float2 foliage_inner_uv(BlockDefinition definition, float2 corner_uv) {
    return block_has_tufts(definition) ? 0.5 + (corner_uv - 0.5) * FOLIAGE_INNER_UV_SCALE : corner_uv;
}

float3 foliage_scattered_position(float3 local_position, int3 world_voxel) {
    uint hash = foliage_hash(world_voxel);
    float angle = FOLIAGE_HALF_TURN * foliage_signed_unit(hash, 0u);
    float scale = 1.0 + FOLIAGE_SCATTER_SCALE * foliage_signed_unit(hash, 8u);
    float2 reach = FOLIAGE_SCATTER_REACH * float2(foliage_signed_unit(hash, 16u), foliage_signed_unit(hash, 24u));
    float2 centered = (local_position.xz - 0.5) * scale;
    float2 turned = float2(
        centered.x * cos(angle) - centered.y * sin(angle),
        centered.x * sin(angle) + centered.y * cos(angle));
    return float3(turned.x + 0.5 + reach.x, local_position.y * scale, turned.y + 0.5 + reach.y);
}

float3 foliage_soft_normal(uint encoded_face, float3 surface_normal) {
    if (encoded_face == 0u) {
        return normalize(float3(surface_normal.x, abs(surface_normal.y) + FOLIAGE_PLANT_LIFT, surface_normal.z));
    }
    float3 outward = float3(FACE_NORMALS[encoded_face - 1u]);
    return normalize(outward + float3(0.0, FOLIAGE_CANOPY_LIFT, 0.0));
}

uint pack_foliage_shade(float tuft_scale) {
    return uint(tuft_scale * 15.0 + 0.5) << TRANSITION_FOLIAGE_SHADE_SHIFT;
}

float foliage_shade(uint transition) {
    return 1.0 - FOLIAGE_INNER_DARKENING * float((transition >> TRANSITION_FOLIAGE_SHADE_SHIFT) & 15u) / 15.0;
}
