import common;
import voxel_grid;
import culling;
import foliage;

groupshared uint shared_brick_solidity[7];
groupshared uint shared_material_planes[MATERIAL_PLANE_COUNT_MAXIMUM];
groupshared uint shared_occupancy_word;
groupshared uint shared_plane_count;
groupshared uint shared_palette_size;
groupshared uint shared_has_translucent;

struct BrickItem {
    uint visible_index;
    uint brick_index;
    uint part;
    uint subdivision;
    int3 brick_coord;
};

struct BrickVoxel {
    BlockDefinition definition;
    MeshTemplate mesh_template;
    int3 world_voxel;
    float3 voxel_min_world;
    uint voxel_slot;
    uint block_id;
    uint face_mask;
    float tuft_scale;
    bool is_drawn;
    bool is_fast_cube;
};

BrickItem unpack_brick_item(uint item) {
    BrickItem brick;
    brick.visible_index = item & 0xFFFFu;
    brick.brick_index = (item >> 16u) & 1023u;
    brick.part = (item >> 26u) & 3u;
    brick.subdivision = (item >> 28u) & 3u;
    brick.brick_coord = brick_coordinate_from_index(brick.brick_index);
    return brick;
}

void load_shared_brick(VisibleChunk chunk, BrickItem brick, uint thread) {
    uint slot = chunk.storage_slot_index;
    if (thread == 0u) {
        shared_occupancy_word = occupancy_pool[slot * OCCUPANCY_WORDS_PER_CHUNK + brick.brick_index];
        shared_plane_count = chunk_headers[slot].plane_count;
        shared_palette_size = chunk_headers[slot].palette_size;
        shared_brick_solidity[0] = read_brick_solidity(slot, brick.brick_coord);
    } else if (thread < 7u) {
        shared_brick_solidity[thread] = read_brick_solidity_b2(
            slot,
            brick.brick_coord + FACE_NORMALS[thread - 1u],
            chunk.neighbor_slots);
    }
    if (thread < MATERIAL_PLANE_COUNT_MAXIMUM) {
        uint plane_count = chunk_headers[slot].plane_count;
        shared_material_planes[thread] = (thread < plane_count)
            ? material_plane_pool[slot * MATERIAL_WORDS_PER_CHUNK + thread * BRICKS_PER_CHUNK + brick.brick_index]
            : 0u;
    }
}

bool shared_brick_has_translucent(uint slot, uint thread) {
    if (thread == 0u) shared_has_translucent = 0u;
    GroupMemoryBarrierWithGroupSync();
    for (uint palette_index = thread; palette_index < shared_palette_size; palette_index += 32u) {
        uint candidate_block_id = chunk_headers[slot].palette[palette_index];
        if ((global_block_registry[candidate_block_id].flags & BLOCK_DEFINITION_FLAG_TRANSLUCENT) != 0u) {
            InterlockedOr(shared_has_translucent, 1u);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    return shared_has_translucent != 0u;
}

uint compute_visible_face_mask_cached(uint voxel_slot, int3 local_in_brick, float3 voxel_min_world, float3 camera_position) {
    uint face_mask = 0u;
    bool solid_pos_x = (((local_in_brick.x < 3 ? (shared_brick_solidity[0] >> (voxel_slot + 1u)) : (shared_brick_solidity[1] >> (voxel_slot - 3u))) & 1u) != 0u);
    if (!solid_pos_x && camera_position.x > voxel_min_world.x + 1.0) face_mask |= 1u << 0u;

    bool solid_neg_x = (((local_in_brick.x > 0 ? (shared_brick_solidity[0] >> (voxel_slot - 1u)) : (shared_brick_solidity[2] >> (voxel_slot + 3u))) & 1u) != 0u);
    if (!solid_neg_x && camera_position.x < voxel_min_world.x) face_mask |= 1u << 1u;

    bool solid_pos_y = (((local_in_brick.y < 1 ? (shared_brick_solidity[0] >> (voxel_slot + 16u)) : (shared_brick_solidity[3] >> (voxel_slot - 16u))) & 1u) != 0u);
    if (!solid_pos_y && camera_position.y > voxel_min_world.y + 1.0) face_mask |= 1u << 2u;

    bool solid_neg_y = (((local_in_brick.y > 0 ? (shared_brick_solidity[0] >> (voxel_slot - 16u)) : (shared_brick_solidity[4] >> (voxel_slot + 16u))) & 1u) != 0u);
    if (!solid_neg_y && camera_position.y < voxel_min_world.y) face_mask |= 1u << 3u;

    bool solid_pos_z = (((local_in_brick.z < 3 ? (shared_brick_solidity[0] >> (voxel_slot + 4u)) : (shared_brick_solidity[5] >> (voxel_slot - 12u))) & 1u) != 0u);
    if (!solid_pos_z && camera_position.z > voxel_min_world.z + 1.0) face_mask |= 1u << 4u;

    bool solid_neg_z = (((local_in_brick.z > 0 ? (shared_brick_solidity[0] >> (voxel_slot - 4u)) : (shared_brick_solidity[6] >> (voxel_slot + 12u))) & 1u) != 0u);
    if (!solid_neg_z && camera_position.z < voxel_min_world.z) face_mask |= 1u << 5u;

    return face_mask;
}

BrickVoxel resolve_brick_voxel(VisibleChunk chunk, BrickItem brick, uint thread, bool is_translucent_pass) {
    uint slot = chunk.storage_slot_index;
    uint voxels_in_group = VOXELS_PER_BRICK >> brick.subdivision;
    uint voxel_slot = brick.part * voxels_in_group + min(thread, voxels_in_group - 1u);
    int3 local_in_brick = local_coordinate_from_bit_index(voxel_slot);
    int3 voxel_coord = brick.brick_coord * BRICK_SIZE + local_in_brick;

    BrickVoxel voxel = {};
    voxel.voxel_slot = voxel_slot;
    voxel.world_voxel = chunk.chunk_world_origin + voxel_coord;
    voxel.voxel_min_world = float3(voxel.world_voxel);
    if (thread < voxels_in_group && ((shared_occupancy_word >> voxel_slot) & 1u) != 0u) {
        uint palette_index = 0u;
        uint plane_count = shared_plane_count;
        for (uint plane = 0u; plane < plane_count; plane++) {
            palette_index |= ((shared_material_planes[plane] >> voxel_slot) & 1u) << plane;
        }
        voxel.block_id = chunk_headers[slot].palette[min(palette_index, max(shared_palette_size, 1u) - 1u)];
        voxel.definition = global_block_registry[voxel.block_id];
        bool is_translucent = (voxel.definition.flags & BLOCK_DEFINITION_FLAG_TRANSLUCENT) != 0u;
        voxel.mesh_template = mesh_templates[voxel.definition.mesh_template_index];
        voxel.is_drawn = is_translucent == is_translucent_pass && voxel.mesh_template.triangle_count > 0u;

        if (voxel.is_drawn) {
            if ((voxel.mesh_template.flags & TEMPLATE_FLAG_HAS_FLUSH_FACES) != 0u) {
                uint uncached_flags = BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES | BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK;
                voxel.face_mask = (voxel.definition.flags & uncached_flags) != 0u
                    ? compute_visible_face_mask(
                        slot,
                        voxel_coord,
                        chunk.chunk_world_origin,
                        push_constants.camera_position,
                        chunk.neighbor_slots,
                        voxel.block_id,
                        voxel.definition.flags)
                    : compute_visible_face_mask_cached(
                        voxel_slot,
                        local_in_brick,
                        voxel.voxel_min_world,
                        push_constants.camera_position);
            }

            voxel.is_fast_cube = (voxel.mesh_template.flags & TEMPLATE_FLAG_FULL_CUBE) != 0u
                && (voxel.mesh_template.flags & TEMPLATE_FLAG_VMESH) == 0u
                && (voxel.definition.rotation & 3u) == 0u;
            if (voxel.is_fast_cube && block_has_tufts(voxel.definition)) {
                voxel.tuft_scale = foliage_tuft_scale(voxel.voxel_min_world);
            }
        }
    }
    return voxel;
}

uint cube_quads_per_face(BrickVoxel voxel) {
    return voxel.tuft_scale > 0.0 ? 2u : 1u;
}

uint cube_quad_count(BrickVoxel voxel) {
    return uint(countbits(voxel.face_mask)) * cube_quads_per_face(voxel);
}

uint template_visible_triangle_count(BrickVoxel voxel) {
    uint triangle_count = 0u;
    for (uint triangle_index = 0u; triangle_index < voxel.mesh_template.triangle_count; triangle_index++) {
        uint packed_triangle = template_triangles[voxel.mesh_template.triangle_offset + triangle_index];
        if (triangle_survives_culling(packed_triangle, voxel.definition.rotation, voxel.face_mask)) {
            triangle_count++;
        }
    }
    return triangle_count;
}
