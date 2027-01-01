import common;

static const uint SC_HASH_KEY_LOCKED       = 0x10000000u;
static const uint SC_TILE_FLAG_LOD_1X1     = 1u << 3u;
static const uint SC_TILE_FLAG_NON_CUBIC   = 1u << 4u;
static const uint SC_TILE_FLAG_OFFSCREEN   = 1u << 5u;
static const uint SC_TILE_FLAG_HAS_DATA    = 1u << 13u;

static const uint SC_COUNTER_ACTIVE_TILES  = 0u;
static const uint SC_COUNTER_RAYS          = 1u;
static const uint SC_COUNTER_HITS          = 2u;
static const uint SC_COUNTER_SHADOWS       = 3u;
static const uint SC_COUNTER_OFFSCREEN     = 4u;

static const uint SC_DISPATCH_ACTIVE_BASE  = 8u;
static const uint SC_DISPATCH_RAY_BASE     = 12u;
static const uint SC_DISPATCH_HIT_BASE     = 16u;
static const uint SC_DISPATCH_SHADOW_BASE  = 20u;

static const int SC_KEY_X_BIAS = 524288;
static const int SC_KEY_Y_BIAS = 32768;
static const int SC_KEY_Z_BIAS = 524288;

SurfaceCacheHashEntry* sc_hash_table(SurfaceCacheGlobals* sc) {
    return (SurfaceCacheHashEntry*)sc.hash_table_address;
}

SurfaceCacheTileHeader* sc_tile_headers(SurfaceCacheGlobals* sc) {
    return (SurfaceCacheTileHeader*)sc.tile_headers_address;
}

SurfaceCacheLuxel* sc_luxels_4x4(SurfaceCacheGlobals* sc) {
    return (SurfaceCacheLuxel*)sc.luxel_pool_4x4_address;
}

uint* sc_filtered_4x4(SurfaceCacheGlobals* sc) {
    return (uint*)sc.filtered_4x4_address;
}

SurfaceCacheLuxel* sc_luxels_1x1(SurfaceCacheGlobals* sc) {
    return (SurfaceCacheLuxel*)sc.luxel_pool_1x1_address;
}

uint* sc_filtered_1x1(SurfaceCacheGlobals* sc) {
    return (uint*)sc.filtered_1x1_address;
}

uint* sc_freelist_4x4(SurfaceCacheGlobals* sc) {
    return (uint*)sc.freelist_4x4_address;
}

uint* sc_freelist_1x1(SurfaceCacheGlobals* sc) {
    return (uint*)sc.freelist_1x1_address;
}

uint* sc_active_tiles(SurfaceCacheGlobals* sc) {
    return (uint*)sc.active_tiles_address;
}

uint* sc_counters(SurfaceCacheGlobals* sc) {
    return (uint*)sc.counters_address;
}

uint* sc_ray_targets(SurfaceCacheGlobals* sc) {
    return (uint*)sc.ray_target_address;
}

uint* sc_ray_radiance(SurfaceCacheGlobals* sc) {
    return (uint*)sc.ray_radiance_address;
}

// bits key_lo: 0..20 = x_biased | 20..32 = y_biased_lo
// bits key_hi: 0..4 = y_biased_hi | 4..24 = z_biased | 24..27 = face_id | 27 = valid_tag | 28 = locked
void sc_pack_key(int3 voxel, uint face_id, out uint key_lo, out uint key_hi) {
    uint bx = uint(voxel.x + SC_KEY_X_BIAS) & 0xFFFFFu;
    uint by = uint(voxel.y + SC_KEY_Y_BIAS) & 0xFFFFu;
    uint bz = uint(voxel.z + SC_KEY_Z_BIAS) & 0xFFFFFu;
    key_lo = bx | ((by & 0xFFFu) << 20u);
    key_hi = (by >> 12u) | (bz << 4u) | ((face_id & 7u) << 24u) | (1u << 27u);
}

uint sc_bucket_index(uint key_lo, uint key_hi) {
    uint h = key_lo ^ (key_hi * 0x9E3779B1u);
    h ^= h >> 16u;
    h *= 0x7FEB352Du;
    h ^= h >> 15u;
    h *= 0x846CA68Bu;
    h ^= h >> 16u;
    return h & (SURFACE_CACHE_BUCKET_COUNT - 1u);
}

void sc_face_tangents(uint face_id, out int3 tangent_u, out int3 tangent_v) {
    if (face_id == 0u || face_id == 1u) {
        tangent_u = int3(0, 0, 1);
        tangent_v = int3(0, 1, 0);
    } else if (face_id == 2u || face_id == 3u) {
        tangent_u = int3(1, 0, 0);
        tangent_v = int3(0, 0, 1);
    } else {
        tangent_u = int3(1, 0, 0);
        tangent_v = int3(0, 1, 0);
    }
}

uint sc_face_index_from_normal(float3 normal) {
    float3 abs_normal = abs(normal);
    if (abs_normal.y >= abs_normal.x && abs_normal.y >= abs_normal.z) {
        return normal.y >= 0.0 ? 2u : 3u;
    }
    if (abs_normal.x >= abs_normal.z) {
        return normal.x >= 0.0 ? 0u : 1u;
    }
    return normal.z >= 0.0 ? 4u : 5u;
}

float2 sc_face_uv(float3 world_position, int3 voxel, uint face_id) {
    float3 local = saturate(world_position - float3(voxel));
    if (face_id == 0u || face_id == 1u) {
        return float2(local.z, local.y);
    }
    if (face_id == 2u || face_id == 3u) {
        return float2(local.x, local.z);
    }
    return float2(local.x, local.y);
}

float3 sc_face_world_position(int3 voxel, uint face_id, float2 uv, float bias) {
    float3 normal = float3(FACE_NORMALS[face_id]);
    int3 tangent_u;
    int3 tangent_v;
    sc_face_tangents(face_id, tangent_u, tangent_v);
    float3 base = float3(voxel);
    if (face_id == 0u) base.x += 1.0;
    else if (face_id == 2u) base.y += 1.0;
    else if (face_id == 4u) base.z += 1.0;
    return base + float3(tangent_u) * uv.x + float3(tangent_v) * uv.y + normal * bias;
}

uint sc_find_tile(SurfaceCacheGlobals* sc, int3 voxel, uint face_id) {
    uint key_lo;
    uint key_hi;
    sc_pack_key(voxel, face_id, key_lo, key_hi);
    uint bucket = sc_bucket_index(key_lo, key_hi);
    uint base_slot = bucket * SURFACE_CACHE_BUCKET_WAYS;
    SurfaceCacheHashEntry* table = sc_hash_table(sc);
    for (uint way = 0u; way < SURFACE_CACHE_BUCKET_WAYS; way++) {
        SurfaceCacheHashEntry entry = table[base_slot + way];
        if (entry.key_hi == 0u || (entry.key_hi & SC_HASH_KEY_LOCKED) != 0u) {
            continue;
        }
        if (entry.key_lo == key_lo && entry.key_hi == key_hi) {
            return base_slot + way;
        }
    }
    return SURFACE_CACHE_TILE_INVALID;
}

float3 sc_fetch_coplanar_1x1(
    SurfaceCacheGlobals* sc,
    int3 voxel,
    uint face_id,
    float3 center_color,
    int du,
    int dv
) {
    if (du == 0 && dv == 0) {
        return center_color;
    }
    int3 tangent_u;
    int3 tangent_v;
    sc_face_tangents(face_id, tangent_u, tangent_v);
    int3 neighbor_voxel = voxel + tangent_u * du + tangent_v * dv;
    uint neighbor_slot = sc_find_tile(sc, neighbor_voxel, face_id);
    if (neighbor_slot != SURFACE_CACHE_TILE_INVALID) {
        SurfaceCacheTileHeader n_hdr = sc_tile_headers(sc)[neighbor_slot];
        if ((n_hdr.meta & SC_TILE_FLAG_HAS_DATA) != 0u) {
            uint n_pool = n_hdr.pool_slot_and_priority & 0xFFFFFu;
            if ((n_hdr.meta & SC_TILE_FLAG_LOD_1X1) != 0u) {
                return unpack_rgb9e5(sc_filtered_1x1(sc)[n_pool]);
            }
            uint ux = du < 0 ? 3u : (du > 0 ? 0u : 1u);
            uint uy = dv < 0 ? 3u : (dv > 0 ? 0u : 1u);
            uint packed = sc_filtered_4x4(sc)[n_pool * SURFACE_CACHE_LUXELS_PER_4X4 + uy * 4u + ux];
            return unpack_rgb9e5(packed);
        }
    }
    return center_color;
}

float3 sc_fetch_coplanar_luxel(
    SurfaceCacheGlobals* sc,
    int3 voxel,
    uint face_id,
    uint center_pool_slot,
    int lx,
    int ly
) {
    if (lx >= 0 && lx <= 3 && ly >= 0 && ly <= 3) {
        uint packed = sc_filtered_4x4(sc)[center_pool_slot * SURFACE_CACHE_LUXELS_PER_4X4 + uint(ly) * 4u + uint(lx)];
        return unpack_rgb9e5(packed);
    }

    int3 tangent_u;
    int3 tangent_v;
    sc_face_tangents(face_id, tangent_u, tangent_v);
    int3 neighbor_voxel = voxel;
    int ux = lx;
    int uy = ly;
    if (ux < 0) {
        neighbor_voxel -= tangent_u;
        ux = 3;
    } else if (ux > 3) {
        neighbor_voxel += tangent_u;
        ux = 0;
    }
    if (uy < 0) {
        neighbor_voxel -= tangent_v;
        uy = 3;
    } else if (uy > 3) {
        neighbor_voxel += tangent_v;
        uy = 0;
    }

    uint neighbor_slot = sc_find_tile(sc, neighbor_voxel, face_id);
    if (neighbor_slot != SURFACE_CACHE_TILE_INVALID) {
        SurfaceCacheTileHeader hdr = sc_tile_headers(sc)[neighbor_slot];
        if ((hdr.meta & SC_TILE_FLAG_HAS_DATA) != 0u) {
            uint n_pool = hdr.pool_slot_and_priority & 0xFFFFFu;
            if ((hdr.meta & SC_TILE_FLAG_LOD_1X1) != 0u) {
                return unpack_rgb9e5(sc_filtered_1x1(sc)[n_pool]);
            }
            uint packed = sc_filtered_4x4(sc)[n_pool * SURFACE_CACHE_LUXELS_PER_4X4 + uint(uy) * 4u + uint(ux)];
            return unpack_rgb9e5(packed);
        }
    }

    uint cx = uint(clamp(lx, 0, 3));
    uint cy = uint(clamp(ly, 0, 3));
    uint packed_center = sc_filtered_4x4(sc)[center_pool_slot * SURFACE_CACHE_LUXELS_PER_4X4 + cy * 4u + cx];
    return unpack_rgb9e5(packed_center);
}

float4 sc_sample_tile(
    SurfaceCacheGlobals* sc,
    uint slot,
    int3 voxel,
    uint face_id,
    float2 uv,
    bool use_nearest
) {
    if (slot == SURFACE_CACHE_TILE_INVALID) {
        return float4(0.0, 0.0, 0.0, 0.0);
    }
    SurfaceCacheTileHeader hdr = sc_tile_headers(sc)[slot];
    if ((hdr.meta & SC_TILE_FLAG_HAS_DATA) == 0u) {
        return float4(0.0, 0.0, 0.0, 0.0);
    }
    uint pool_slot = hdr.pool_slot_and_priority & 0xFFFFFu;
    uint current_epoch = (sc.params_0.w >> 8u) & 0xFFu;
    if ((hdr.meta & SC_TILE_FLAG_LOD_1X1) != 0u) {
        uint luxel_epoch = (sc_luxels_1x1(sc)[pool_slot].stats_meta >> 24u) & 0xFFu;
        if (((current_epoch - luxel_epoch) & 0xFFu) >= 2u) {
            return float4(0.0, 0.0, 0.0, 0.0);
        }
        float3 center_color = unpack_rgb9e5(sc_filtered_1x1(sc)[pool_slot]);
        if (use_nearest) {
            return float4(center_color, 1.0);
        }
        int sx = uv.x >= 0.5 ? 1 : -1;
        int sy = uv.y >= 0.5 ? 1 : -1;
        float wx = abs(uv.x - 0.5);
        float wy = abs(uv.y - 0.5);
        float3 c00 = center_color;
        float3 c10 = sc_fetch_coplanar_1x1(sc, voxel, face_id, center_color, sx, 0);
        float3 c01 = sc_fetch_coplanar_1x1(sc, voxel, face_id, center_color, 0, sy);
        float3 c11 = sc_fetch_coplanar_1x1(sc, voxel, face_id, center_color, sx, sy);
        return float4(lerp(lerp(c00, c10, wx), lerp(c01, c11, wx), wy), 1.0);
    }
    int sample_lx = clamp(int(floor(uv.x * 4.0)), 0, 3);
    int sample_ly = clamp(int(floor(uv.y * 4.0)), 0, 3);
    uint sample_epoch = (sc_luxels_4x4(sc)[pool_slot * SURFACE_CACHE_LUXELS_PER_4X4 + uint(sample_ly) * 4u + uint(sample_lx)].stats_meta >> 24u) & 0xFFu;
    if (((current_epoch - sample_epoch) & 0xFFu) >= 2u) {
        return float4(0.0, 0.0, 0.0, 0.0);
    }
    if (use_nearest) {
        uint packed = sc_filtered_4x4(sc)[pool_slot * SURFACE_CACHE_LUXELS_PER_4X4 + uint(sample_ly) * 4u + uint(sample_lx)];
        return float4(unpack_rgb9e5(packed), 1.0);
    }
    float fx = uv.x * 4.0 - 0.5;
    float fy = uv.y * 4.0 - 0.5;
    int x0 = int(floor(fx));
    int y0 = int(floor(fy));
    float tx = fx - float(x0);
    float ty = fy - float(y0);
    float3 c00 = sc_fetch_coplanar_luxel(sc, voxel, face_id, pool_slot, x0, y0);
    float3 c10 = sc_fetch_coplanar_luxel(sc, voxel, face_id, pool_slot, x0 + 1, y0);
    float3 c01 = sc_fetch_coplanar_luxel(sc, voxel, face_id, pool_slot, x0, y0 + 1);
    float3 c11 = sc_fetch_coplanar_luxel(sc, voxel, face_id, pool_slot, x0 + 1, y0 + 1);
    float3 color = lerp(lerp(c00, c10, tx), lerp(c01, c11, tx), ty);
    return float4(color, 1.0);
}

float4 sc_sample_face(
    SurfaceCacheGlobals* sc,
    int3 voxel,
    uint face_id,
    float2 uv,
    bool use_nearest
) {
    return sc_sample_tile(sc, sc_find_tile(sc, voxel, face_id), voxel, face_id, uv, use_nearest);
}

float4 sc_sample_world_surface(
    SurfaceCacheGlobals* sc,
    float3 world_position,
    float3 normal,
    uint block_id,
    bool use_nearest
) {
    BlockDefinition def = global_block_registry[block_id & 0x7FFFFFFFu];
    bool is_full_cube = (mesh_templates[def.mesh_template_index].flags & TEMPLATE_FLAG_FULL_CUBE) != 0u;
    uint face_id = sc_face_index_from_normal(normal);
    float3 abs_normal = abs(normal);
    float3 snapped = is_full_cube
        ? lerp(world_position, round(world_position), step(0.99, abs_normal))
        : world_position;
    int3 voxel = int3(floor(snapped - normal * 0.01));
    float2 uv = sc_face_uv(snapped, voxel, face_id);
    float4 sample_val = sc_sample_face(sc, voxel, face_id, uv, use_nearest);
    if (sample_val.a > 0.0) {
        return sample_val;
    }
    int3 tangent_u;
    int3 tangent_v;
    sc_face_tangents(face_id, tangent_u, tangent_v);
    float3 sum = float3(0.0);
    float count = 0.0;
    float4 n0 = sc_sample_face(sc, voxel + tangent_u, face_id, float2(0.5, 0.5), true);
    if (n0.a > 0.0) { sum += n0.rgb; count += 1.0; }
    float4 n1 = sc_sample_face(sc, voxel - tangent_u, face_id, float2(0.5, 0.5), true);
    if (n1.a > 0.0) { sum += n1.rgb; count += 1.0; }
    float4 n2 = sc_sample_face(sc, voxel + tangent_v, face_id, float2(0.5, 0.5), true);
    if (n2.a > 0.0) { sum += n2.rgb; count += 1.0; }
    float4 n3 = sc_sample_face(sc, voxel - tangent_v, face_id, float2(0.5, 0.5), true);
    if (n3.a > 0.0) { sum += n3.rgb; count += 1.0; }
    if (count > 0.0) {
        return float4(sum / count, 1.0);
    }
    return float4(0.0, 0.0, 0.0, 0.0);
}

float4 sc_sample_mob(
    SurfaceCacheGlobals* sc,
    float3 world_position,
    float3 normal
) {
    int3 base_voxel = int3(floor(world_position));
    float3 accum = float3(0.0);
    float weight_sum = 0.0;
    static const int3 PROBE_OFFSETS[5] = {
        int3(0, -1, 0),
        int3(1, 0, 0),
        int3(-1, 0, 0),
        int3(0, 0, 1),
        int3(0, 0, -1)
    };
    static const uint PROBE_FACES[5] = { 2u, 1u, 0u, 5u, 4u };
    [unroll]
    for (uint i = 0u; i < 5u; i++) {
        int3 v = base_voxel + PROBE_OFFSETS[i];
        float4 s = sc_sample_face(sc, v, PROBE_FACES[i], float2(0.5, 0.5), true);
        if (s.a > 0.0) {
            float w = max(dot(normal, float3(FACE_NORMALS[PROBE_FACES[i]])), 0.25);
            accum += s.rgb * w;
            weight_sum += w;
        }
    }
    if (weight_sum <= 0.0) {
        return float4(0.0, 0.0, 0.0, 0.0);
    }
    return float4(accum / weight_sum, 1.0);
}
