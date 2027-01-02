import common;
import brick_geometry;
import geometry_list;

struct TerrainFace {
    uint visible_index;
    uint brick_index;
    uint voxel_slot;
    uint block_id;
    uint primitive;
    bool is_template;
};

uint2* terrain_face_records_ptr() {
    return (uint2*)geometry_list_at(push_constants.geometry_address, TERRAIN_FACE_CAPACITY, 0u).records();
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
