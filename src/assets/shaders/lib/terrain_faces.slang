import common;
import brick_geometry;

struct TerrainFace {
    uint visible_index;
    uint brick_index;
    uint voxel_slot;
    uint block_id;
    uint primitive;
    bool is_template;
};

uint* terrain_face_state_ptr() {
    uint64_t address = uint64_t(push_constants.batch_job_offset) | (uint64_t(push_constants.edit_job_offset) << 32u);
    return (uint*)address;
}

uint2* terrain_face_records_ptr() {
    uint command_words = 2u * TERRAIN_FACE_DRAW_MAXIMUM * TERRAIN_FACE_COMMAND_WORDS;
    return (uint2*)(terrain_face_state_ptr() + TERRAIN_FACE_STATE_WORDS + command_words);
}

// palavra 0: bits 0..15 = índice visível | bits 16..25 = brick | bits 26..30 = voxel | bit 31 = triângulo de template
// palavra 1: bits 0..15 = bloco | bits 16..23 = primitiva (triângulo, ou face nos bits 0..2 e ramo no bit 3)
uint2 pack_terrain_face(BrickItem brick, BrickVoxel voxel, uint primitive) {
    uint type_bit = voxel.is_fast_cube ? 0u : 1u << 31u;
    return uint2(
        brick.visible_index | (brick.brick_index << 16u) | (voxel.voxel_slot << 26u) | type_bit,
        (voxel.block_id & 0xFFFFu) | (primitive << 16u));
}

TerrainFace unpack_terrain_face(uint2 record) {
    TerrainFace face;
    face.visible_index = record.x & 0xFFFFu;
    face.brick_index = (record.x >> 16u) & 1023u;
    face.voxel_slot = (record.x >> 26u) & 31u;
    face.is_template = (record.x >> 31u) != 0u;
    face.block_id = record.y & 0xFFFFu;
    face.primitive = (record.y >> 16u) & 0xFFu;
    return face;
}
