import common;
import lighting;
import rt;
import lib.surface_cache_common;

static const uint SC_WF_FLAG_TEMPLATE_COLOR = 1u << 29u;
static const uint SC_WF_FLAG_EMITTER_RAY    = 1u << 29u;
static const uint SC_FLAG_GLOBAL_RESET      = 1u << 0u;
static const uint SC_NEE_CANDIDATES         = 8u;
static const uint SC_REFRESH_INTERVAL       = 16u;
static const uint SC_REFRESH_MAX_SAMPLES    = 4u;

void sc_zero_tile_luxels(SurfaceCacheGlobals* sc, uint pool_slot, bool is_1x1) {
    SurfaceCacheLuxel empty_luxel;
    empty_luxel.radiance_rgb9e5 = 0u;
    empty_luxel.stats_meta = 0u;
    if (is_1x1) {
        sc_luxels_1x1(sc)[pool_slot] = empty_luxel;
        sc_filtered_1x1(sc)[pool_slot] = 0u;
    } else {
        uint base_idx = pool_slot * SURFACE_CACHE_LUXELS_PER_4X4;
        for (uint i = 0u; i < SURFACE_CACHE_LUXELS_PER_4X4; i++) {
            sc_luxels_4x4(sc)[base_idx + i] = empty_luxel;
            sc_filtered_4x4(sc)[base_idx + i] = 0u;
        }
    }
}

uint sc_insert_or_touch(
    SurfaceCacheGlobals* sc,
    int3 voxel,
    uint face_id,
    uint block_id,
    bool want_1x1,
    bool non_cubic,
    bool offscreen,
    uint current_frame
) {
    uint key_lo;
    uint key_hi;
    sc_pack_key(voxel, face_id, key_lo, key_hi);
    uint bucket = sc_bucket_index(key_lo, key_hi);
    uint base_slot = bucket * SURFACE_CACHE_BUCKET_WAYS;
    SurfaceCacheHashEntry* table = sc_hash_table(sc);
    SurfaceCacheTileHeader* headers = sc_tile_headers(sc);

    uint empty_way = 0xFFFFFFFFu;
    uint oldest_way = 0xFFFFFFFFu;
    uint oldest_age = 30u;

    for (uint way = 0u; way < SURFACE_CACHE_BUCKET_WAYS; way++) {
        uint slot = base_slot + way;
        uint entry_hi;
        InterlockedAdd(table[slot].key_hi, 0u, entry_hi);
        if (entry_hi == 0u) {
            if (empty_way == 0xFFFFFFFFu) empty_way = slot;
            continue;
        }
        if ((entry_hi & SC_HASH_KEY_LOCKED) != 0u) {
            return SURFACE_CACHE_TILE_INVALID;
        }
        if (entry_hi == key_hi && table[slot].key_lo == key_lo) {
            if (table[slot].last_used_frame != current_frame) {
                uint prev_frame;
                InterlockedMax(table[slot].last_used_frame, current_frame, prev_frame);
                headers[slot].last_used_frame = current_frame;
            }
            return slot;
        }
        uint age = current_frame - table[slot].last_used_frame;
        if (age > oldest_age) {
            oldest_age = age;
            oldest_way = slot;
        }
    }

    uint target_slot = empty_way != 0xFFFFFFFFu ? empty_way : oldest_way;
    if (empty_way != 0xFFFFFFFFu
        && sc_freelist_4x4(sc)[0] >= SURFACE_CACHE_POOL_4X4_CAPACITY
        && sc_freelist_1x1(sc)[0] >= SURFACE_CACHE_POOL_1X1_CAPACITY) {
        target_slot = oldest_way;
    }
    if (target_slot == 0xFFFFFFFFu) {
        return SURFACE_CACHE_TILE_INVALID;
    }

    uint expected_hi = (target_slot == empty_way) ? 0u : table[target_slot].key_hi;
    if ((expected_hi & SC_HASH_KEY_LOCKED) != 0u) {
        return SURFACE_CACHE_TILE_INVALID;
    }
    uint prev_hi;
    InterlockedCompareExchange(table[target_slot].key_hi, expected_hi, SC_HASH_KEY_LOCKED, prev_hi);
    if (prev_hi != expected_hi) {
        return SURFACE_CACHE_TILE_INVALID;
    }

    for (uint way = 0u; way < SURFACE_CACHE_BUCKET_WAYS; way++) {
        uint slot = base_slot + way;
        if (slot == target_slot) continue;
        uint other_hi;
        InterlockedAdd(table[slot].key_hi, 0u, other_hi);
        if (other_hi == key_hi && table[slot].key_lo == key_lo) {
            uint restore;
            InterlockedExchange(table[target_slot].key_hi, expected_hi, restore);
            return slot;
        }
    }

    bool is_1x1 = want_1x1;
    uint pool_slot = 0u;
    if (expected_hi == 0u) {
        if (!is_1x1) {
            uint alloc_slot;
            InterlockedAdd(sc_freelist_4x4(sc)[0], 1u, alloc_slot);
            if (alloc_slot < SURFACE_CACHE_POOL_4X4_CAPACITY) {
                pool_slot = alloc_slot;
            } else {
                is_1x1 = true;
            }
        }
        if (is_1x1) {
            uint alloc_slot;
            InterlockedAdd(sc_freelist_1x1(sc)[0], 1u, alloc_slot);
            if (alloc_slot >= SURFACE_CACHE_POOL_1X1_CAPACITY) {
                uint dummy;
                InterlockedExchange(table[target_slot].key_hi, 0u, dummy);
                return SURFACE_CACHE_TILE_INVALID;
            }
            pool_slot = alloc_slot;
        }
    } else {
        SurfaceCacheTileHeader old_hdr = headers[target_slot];
        pool_slot = old_hdr.pool_slot_and_priority & 0xFFFFFu;
        is_1x1 = (old_hdr.meta & SC_TILE_FLAG_LOD_1X1) != 0u;
    }

    sc_zero_tile_luxels(sc, pool_slot, is_1x1);

    SurfaceCacheTileHeader hdr;
    hdr.voxel_x = voxel.x;
    hdr.voxel_y = voxel.y;
    hdr.voxel_z = voxel.z;
    // bits 0..3 = face_id | bit 3 = lod_1x1 | bit 4 = non_cubic | bit 5 = offscreen | bits 6..14 = dirty_boost | bits 14..32 = block_id
    hdr.meta = (face_id & 7u)
        | (is_1x1 ? SC_TILE_FLAG_LOD_1X1 : 0u)
        | (non_cubic ? SC_TILE_FLAG_NON_CUBIC : 0u)
        | (offscreen ? SC_TILE_FLAG_OFFSCREEN : 0u)
        | ((block_id & 0x3FFFFu) << 14u);
    hdr.last_used_frame = current_frame;
    hdr.pool_slot_and_priority = (pool_slot & 0xFFFFFu) | (128u << 20u);
    headers[target_slot] = hdr;

    table[target_slot].key_lo = key_lo;
    table[target_slot].tile_index = target_slot;
    table[target_slot].last_used_frame = current_frame;
    AllMemoryBarrier();
    uint published;
    InterlockedExchange(table[target_slot].key_hi, key_hi, published);
    return target_slot;
}

bool sc_reserve_offscreen_update(SurfaceCacheGlobals* sc) {
    uint offscreen_cap = sc.params_0.w >> 16u;
    uint previous_updates;
    InterlockedAdd(sc_counters(sc)[SC_COUNTER_OFFSCREEN], 1u, previous_updates);
    return previous_updates < offscreen_cap;
}

uint sc_limit_history(uint stats_meta, uint max_samples) {
    uint sample_count = min((stats_meta >> 16u) & 0xFFu, max_samples);
    return (stats_meta & 0xFF00FFFFu) | (sample_count << 16u);
}

void sc_refresh_stale_tile(SurfaceCacheGlobals* sc, uint slot, uint current_frame) {
    SurfaceCacheHashEntry* table = sc_hash_table(sc);
    uint last_used_frame = table[slot].last_used_frame;
    uint refresh_age = SC_REFRESH_INTERVAL + pcg_hash(slot) % SC_REFRESH_INTERVAL;
    if (current_frame - last_used_frame <= refresh_age || !sc_reserve_offscreen_update(sc)) return;

    uint previous_frame;
    InterlockedCompareExchange(table[slot].last_used_frame, last_used_frame, current_frame, previous_frame);
    if (previous_frame != last_used_frame) return;

    SurfaceCacheTileHeader hdr = sc_tile_headers(sc)[slot];
    sc_tile_headers(sc)[slot].last_used_frame = current_frame;
    uint pool_slot = hdr.pool_slot_and_priority & 0xFFFFFu;
    if ((hdr.meta & SC_TILE_FLAG_LOD_1X1) != 0u) {
        uint stats_meta = sc_luxels_1x1(sc)[pool_slot].stats_meta;
        sc_luxels_1x1(sc)[pool_slot].stats_meta = sc_limit_history(stats_meta, SC_REFRESH_MAX_SAMPLES);
        return;
    }
    uint base_idx = pool_slot * SURFACE_CACHE_LUXELS_PER_4X4;
    for (uint i = 0u; i < SURFACE_CACHE_LUXELS_PER_4X4; i++) {
        uint stats_meta = sc_luxels_4x4(sc)[base_idx + i].stats_meta;
        sc_luxels_4x4(sc)[base_idx + i].stats_meta = sc_limit_history(stats_meta, SC_REFRESH_MAX_SAMPLES);
    }
}

float sc_luminance(float3 color) {
    return dot(color, float3(0.2126, 0.7152, 0.0722));
}

[shader("compute")]
[numthreads(8, 8, 1)]
void sc_mark_visible(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    if (rt_globals.surface_cache_globals_address == 0ull) return;
    SurfaceCacheGlobals* sc = surface_cache_globals_ptr();
    uint viewport_width = uint(rt_globals.viewport_and_flags.x);
    uint viewport_height = uint(rt_globals.viewport_and_flags.y);
    uint current_frame = sc.params_0.x;

    static const int2 BAYER_2X2[4] = {
        int2(0, 0), int2(1, 1), int2(1, 0), int2(0, 1)
    };
    int2 jitter = BAYER_2X2[current_frame & 3u];
    int2 pixel = int2(dispatch_thread_id.xy) * 2 + jitter;
    if (uint(pixel.x) >= viewport_width || uint(pixel.y) >= viewport_height) return;

    uint packed_guide = guide_normal_block_image.Load(int3(pixel, 0));
    uint block_id;
    float3 normal;
    unpack_guide_normal_block(packed_guide, normal, block_id);
    if (block_id == 0u || is_dynamic_entity_guide(block_id)) return;

    float2 viewport_size = rt_globals.viewport_and_flags.xy;
    float depth = depth_image.Load(int3(pixel, 0));
    float3 world_position = reconstruct_world_position(
        pixel, depth, viewport_size, rt_globals.inv_view_projection_matrix);
    if (!rt_within_radius(world_position)) return;

    BlockDefinition def = global_block_registry[block_id & 0x7FFFFFFFu];
    bool is_full_cube = (mesh_templates[def.mesh_template_index].flags & TEMPLATE_FLAG_FULL_CUBE) != 0u;
    bool non_cubic = !is_full_cube;
    uint face_id = sc_face_index_from_normal(normal);
    float3 abs_normal = abs(normal);
    float3 snapped = is_full_cube
        ? lerp(world_position, round(world_position), step(0.99, abs_normal))
        : world_position;
    int3 voxel = int3(floor(snapped - normal * 0.01));
    float cam_dist = length(world_position - push_constants.camera_position);
    bool is_transparent = (def.flags & BLOCK_DEFINITION_FLAG_TRANSPARENT) != 0u;
    bool want_1x1 = cam_dist > sc.params_1.x || non_cubic || is_transparent;

    uint key_lo;
    uint key_hi;
    sc_pack_key(voxel, face_id, key_lo, key_hi);
    bool same_in_wave = WaveActiveAllEqual(key_lo) && WaveActiveAllEqual(key_hi);
    if (same_in_wave && !WaveIsFirstLane()) return;

    sc_insert_or_touch(sc, voxel, face_id, block_id, want_1x1, non_cubic, false, current_frame);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void sc_build_schedule(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    if (rt_globals.surface_cache_globals_address == 0ull) return;
    SurfaceCacheGlobals* sc = surface_cache_globals_ptr();
    uint slot = dispatch_thread_id.x;
    if (slot >= SURFACE_CACHE_HASH_CAPACITY) return;

    SurfaceCacheHashEntry entry = sc_hash_table(sc)[slot];
    bool active = false;
    if (entry.key_hi != 0u && (entry.key_hi & SC_HASH_KEY_LOCKED) == 0u) {
        uint current_frame = sc.params_0.x;
        bool global_reset = (sc.params_0.w & SC_FLAG_GLOBAL_RESET) != 0u;
        uint current_epoch = (sc.params_0.w >> 8u) & 0xFFu;
        uint max_history_m = max(4u, min(uint(round(sc.params_1.w)), 64u));
        SurfaceCacheTileHeader hdr = sc_tile_headers(sc)[slot];
        bool is_1x1 = (hdr.meta & SC_TILE_FLAG_LOD_1X1) != 0u;
        uint pool_slot = hdr.pool_slot_and_priority & 0xFFFFFu;

        if (global_reset) {
            if (is_1x1) {
                sc_luxels_1x1(sc)[pool_slot].stats_meta &= 0xFF00FFFFu;
            } else {
                uint base_idx = pool_slot * SURFACE_CACHE_LUXELS_PER_4X4;
                for (uint i = 0u; i < SURFACE_CACHE_LUXELS_PER_4X4; i++) {
                    sc_luxels_4x4(sc)[base_idx + i].stats_meta &= 0xFF00FFFFu;
                }
            }
        } else {
            if (is_1x1) {
                uint meta = sc_luxels_1x1(sc)[pool_slot].stats_meta;
                uint prev_epoch = (meta >> 24u) & 0xFFu;
                uint epoch_diff = (current_epoch - prev_epoch) & 0xFFu;
                uint cur_m = (meta >> 16u) & 0xFFu;
                if (epoch_diff >= 2u) {
                    sc_luxels_1x1(sc)[pool_slot].stats_meta = (meta & 0x0000FFFFu) | (current_epoch << 24u);
                } else if (cur_m > max_history_m) {
                    sc_luxels_1x1(sc)[pool_slot].stats_meta = (meta & 0xFF00FFFFu) | (max_history_m << 16u);
                }
            } else {
                uint base_idx = pool_slot * SURFACE_CACHE_LUXELS_PER_4X4;
                for (uint i = 0u; i < SURFACE_CACHE_LUXELS_PER_4X4; i++) {
                    uint meta = sc_luxels_4x4(sc)[base_idx + i].stats_meta;
                    uint prev_epoch = (meta >> 24u) & 0xFFu;
                    uint epoch_diff = (current_epoch - prev_epoch) & 0xFFu;
                    uint cur_m = (meta >> 16u) & 0xFFu;
                    if (epoch_diff >= 2u) {
                        sc_luxels_4x4(sc)[base_idx + i].stats_meta = (meta & 0x0000FFFFu) | (current_epoch << 24u);
                    } else if (cur_m > max_history_m) {
                        sc_luxels_4x4(sc)[base_idx + i].stats_meta = (meta & 0xFF00FFFFu) | (max_history_m << 16u);
                    }
                }
            }
        }

        if (current_frame - entry.last_used_frame <= 3u) {
            uint dirty_count = min(sc.params_0.z, SURFACE_CACHE_MAX_DIRTY_SPHERES);
            uint dirty_boost = 0u;
            float3 center = float3(float(hdr.voxel_x) + 0.5, float(hdr.voxel_y) + 0.5, float(hdr.voxel_z) + 0.5);
            for (uint si = 0u; si < dirty_count; si++) {
                SurfaceCacheDirtySphere sphere = sc.dirty_spheres[si];
                float3 d = center - sphere.center_and_radius.xyz;
                float r = sphere.center_and_radius.w;
                if (dot(d, d) <= r * r) {
                    uint max_m = min(sphere.max_m_and_flags.x, 255u);
                    dirty_boost = max(dirty_boost, min(sphere.max_m_and_flags.y, 255u));
                    if (is_1x1) {
                        uint meta = sc_luxels_1x1(sc)[pool_slot].stats_meta;
                        uint cur_m = (meta >> 16u) & 0xFFu;
                        if (cur_m > max_m) {
                            sc_luxels_1x1(sc)[pool_slot].stats_meta = (meta & 0xFF00FFFFu) | (max_m << 16u);
                        }
                    } else {
                        uint base_idx = pool_slot * SURFACE_CACHE_LUXELS_PER_4X4;
                        for (uint i = 0u; i < SURFACE_CACHE_LUXELS_PER_4X4; i++) {
                            uint meta = sc_luxels_4x4(sc)[base_idx + i].stats_meta;
                            uint cur_m = (meta >> 16u) & 0xFFu;
                            if (cur_m > max_m) {
                                sc_luxels_4x4(sc)[base_idx + i].stats_meta = (meta & 0xFF00FFFFu) | (max_m << 16u);
                            }
                        }
                    }
                }
            }
            if (dirty_boost > 0u) {
                sc_tile_headers(sc)[slot].meta = (hdr.meta & ~(0x7Fu << 6u)) | (min(dirty_boost, 127u) << 6u);
            }
            active = true;
        }
    }

    uint lane_offset = WavePrefixCountBits(active);
    uint wave_total = WaveActiveCountBits(active);
    uint wave_base = 0u;
    if (WaveIsFirstLane() && wave_total > 0u) {
        InterlockedAdd(sc_counters(sc)[SC_COUNTER_ACTIVE_TILES], wave_total, wave_base);
    }
    wave_base = WaveReadLaneFirst(wave_base);
    if (active) {
        uint out_idx = wave_base + lane_offset;
        if (out_idx < SURFACE_CACHE_TILE_CAPACITY) {
            sc_active_tiles(sc)[out_idx] = slot;
        }
    }
}

[shader("compute")]
[numthreads(64, 1, 1)]
void sc_wf_raygen(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    if (rt_globals.surface_cache_globals_address == 0ull) return;
    SurfaceCacheGlobals* sc = surface_cache_globals_ptr();
    uint active_count = min(sc_counters(sc)[SC_COUNTER_ACTIVE_TILES], SURFACE_CACHE_TILE_CAPACITY);
    uint ray_budget = sc.params_0.y;
    uint ray_idx = dispatch_thread_id.x;
    uint current_frame = sc.params_0.x;

    bool emit = false;
    WfRayItem ray_item;
    ray_item.origin_x = 0.0;
    ray_item.origin_y = 0.0;
    ray_item.origin_z = 0.0;
    ray_item.oct_dir = 0u;
    ray_item.pixel_and_flags = 0u;
    ray_item.throughput_rgb9e5 = 0u;
    uint packed_target = 0u;

    if (active_count > 0u && ray_idx < ray_budget) {
        uint pass_id = ray_idx / active_count;
        uint tile_pos = ((ray_idx % active_count) + (current_frame * 65537u)) % active_count;
        uint tile_index = sc_active_tiles(sc)[tile_pos];
        SurfaceCacheTileHeader hdr = sc_tile_headers(sc)[tile_index];
        bool is_1x1 = (hdr.meta & SC_TILE_FLAG_LOD_1X1) != 0u;
        bool non_cubic = (hdr.meta & SC_TILE_FLAG_NON_CUBIC) != 0u;
        uint max_passes = is_1x1 ? 1u : 16u;

        if (pass_id < max_passes) {
            uint luxel_idx = is_1x1 ? 0u : ((pass_id + ((current_frame * 5u + tile_index) & 15u)) & 15u);
            uint face_id = hdr.meta & 7u;
            int3 voxel = int3(hdr.voxel_x, hdr.voxel_y, hdr.voxel_z);

            uint seed = pcg_hash(tile_index ^ (luxel_idx * 0x9E3779B9u) ^ (current_frame * 0x85EBCA6Bu));
            float jx = float(pcg_hash(seed)) * (1.0 / 4294967296.0);
            float jy = float(pcg_hash(seed ^ 0x27D4EB2Du)) * (1.0 / 4294967296.0);
            uint tile_hash = pcg_hash(tile_index);
            float2 direction_sample = rt_low_discrepancy_sample(
                current_frame * SURFACE_CACHE_LUXELS_PER_4X4 + luxel_idx,
                uint2(tile_hash, pcg_hash(tile_hash ^ 0x27D4EB2Du)));

            float2 uv = is_1x1
                ? float2(jx, jy)
                : float2((float(luxel_idx & 3u) + jx) * 0.25, (float(luxel_idx >> 2u) + jy) * 0.25);
            float3 normal = float3(FACE_NORMALS[face_id]);
            float3 origin = sc_face_world_position(voxel, face_id, uv, non_cubic ? 0.03 : 0.015);
            float3 bounce_dir = rt_cosine_hemisphere_sample(direction_sample, normal);

            ray_item.origin_x = origin.x;
            ray_item.origin_y = origin.y;
            ray_item.origin_z = origin.z;
            ray_item.oct_dir = pack_oct_dir16(bounce_dir);
            ray_item.pixel_and_flags = tile_index;
            ray_item.throughput_rgb9e5 = pack_rgb9e5(float3(1.0, 1.0, 1.0));
            // bits 0..18 = tile_index | bits 18..22 = luxel_idx
            packed_target = (tile_index & 0x3FFFFu) | ((luxel_idx & 0xFu) << 18u);
            emit = true;
        }
    }

    uint lane_offset = WavePrefixCountBits(emit);
    uint wave_total = WaveActiveCountBits(emit);
    uint wave_base = 0u;
    if (WaveIsFirstLane() && wave_total > 0u) {
        InterlockedAdd(sc_counters(sc)[SC_COUNTER_RAYS], wave_total, wave_base);
    }
    wave_base = WaveReadLaneFirst(wave_base);
    if (emit) {
        uint slot = wave_base + lane_offset;
        if (slot < ray_budget) {
            wf_ray_queue_ptr()[slot] = ray_item;
            sc_ray_targets(sc)[slot] = packed_target;
            sc_ray_radiance(sc)[slot] = 0u;
        }
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void sc_wf_finalize_ray() {
    if (rt_globals.surface_cache_globals_address == 0ull) return;
    SurfaceCacheGlobals* sc = surface_cache_globals_ptr();
    uint* counters = sc_counters(sc);
    uint active_count = min(counters[SC_COUNTER_ACTIVE_TILES], SURFACE_CACHE_TILE_CAPACITY);
    uint ray_count = min(counters[SC_COUNTER_RAYS], sc.params_0.y);
    counters[SC_DISPATCH_ACTIVE_BASE + 0u] = (active_count + 63u) / 64u;
    counters[SC_DISPATCH_ACTIVE_BASE + 1u] = 1u;
    counters[SC_DISPATCH_ACTIVE_BASE + 2u] = 1u;
    counters[SC_DISPATCH_ACTIVE_BASE + 3u] = 0u;
    counters[SC_DISPATCH_RAY_BASE + 0u] = (ray_count + 63u) / 64u;
    counters[SC_DISPATCH_RAY_BASE + 1u] = 1u;
    counters[SC_DISPATCH_RAY_BASE + 2u] = 1u;
    counters[SC_DISPATCH_RAY_BASE + 3u] = 0u;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void sc_wf_intersect(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    if (rt_globals.surface_cache_globals_address == 0ull) return;
    SurfaceCacheGlobals* sc = surface_cache_globals_ptr();
    uint ray_budget = sc.params_0.y;
    uint ray_count = min(sc_counters(sc)[SC_COUNTER_RAYS], ray_budget);
    uint ray_idx = dispatch_thread_id.x;

    bool emit_hit = false;
    WfHitItem hit_item;
    hit_item.hit_x = 0.0;
    hit_item.hit_y = 0.0;
    hit_item.hit_z = 0.0;
    hit_item.t = 0.0;
    hit_item.normal_block = 0u;
    hit_item.pixel_and_flags = 0u;

    if (ray_idx < ray_count) {
        WfRayItem ray_item = wf_ray_queue_ptr()[ray_idx];
        uint tile_index = sc_ray_targets(sc)[ray_idx] & 0x3FFFFu;
        SurfaceCacheTileHeader hdr = sc_tile_headers(sc)[tile_index];
        int3 own_voxel = int3(hdr.voxel_x, hdr.voxel_y, hdr.voxel_z);
        float3 origin = float3(ray_item.origin_x, ray_item.origin_y, ray_item.origin_z);
        float3 direction = unpack_oct_dir16(ray_item.oct_dir);
        float secondary_t_max = rt_globals.gi_parameters.y;

        RayHit bounce_hit = trace_ray(origin, direction, secondary_t_max, own_voxel);
        if (!bounce_hit.hit) {
            float3 sky = lerp(
                light_globals.sky_horizon.rgb,
                light_globals.sky_zenith.rgb,
                direction.y * 0.5 + 0.5)
                * sky_exposure_at_ray_end(origin + direction * secondary_t_max);
            sc_ray_radiance(sc)[ray_idx] = pack_rgb9e5(sky);
        } else {
            float3 hit_point = origin + direction * bounce_hit.t;
            uint flags = 0u;
            if (bounce_hit.has_template_color) {
                sc_ray_radiance(sc)[ray_idx] = pack_rgb9e5(bounce_hit.template_color);
                flags |= SC_WF_FLAG_TEMPLATE_COLOR;
            }
            hit_item.hit_x = hit_point.x;
            hit_item.hit_y = hit_point.y;
            hit_item.hit_z = hit_point.z;
            hit_item.t = bounce_hit.t;
            hit_item.normal_block = pack_guide_normal_block(bounce_hit.face_normal, bounce_hit.block_id);
            hit_item.pixel_and_flags = ray_idx | flags;
            emit_hit = true;
        }
    }

    uint lane_offset = WavePrefixCountBits(emit_hit);
    uint wave_total = WaveActiveCountBits(emit_hit);
    uint wave_base = 0u;
    if (WaveIsFirstLane() && wave_total > 0u) {
        InterlockedAdd(sc_counters(sc)[SC_COUNTER_HITS], wave_total, wave_base);
    }
    wave_base = WaveReadLaneFirst(wave_base);
    if (emit_hit) {
        uint slot = wave_base + lane_offset;
        if (slot < ray_budget) {
            wf_hit_queue_ptr()[slot] = hit_item;
        }
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void sc_wf_finalize_hit() {
    if (rt_globals.surface_cache_globals_address == 0ull) return;
    SurfaceCacheGlobals* sc = surface_cache_globals_ptr();
    uint* counters = sc_counters(sc);
    uint hit_count = min(counters[SC_COUNTER_HITS], sc.params_0.y);
    counters[SC_DISPATCH_HIT_BASE + 0u] = (hit_count + 63u) / 64u;
    counters[SC_DISPATCH_HIT_BASE + 1u] = 1u;
    counters[SC_DISPATCH_HIT_BASE + 2u] = 1u;
    counters[SC_DISPATCH_HIT_BASE + 3u] = 0u;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void sc_wf_hit_shade(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    if (rt_globals.surface_cache_globals_address == 0ull) return;
    SurfaceCacheGlobals* sc = surface_cache_globals_ptr();
    uint ray_budget = sc.params_0.y;
    uint hit_count = min(sc_counters(sc)[SC_COUNTER_HITS], ray_budget);
    uint index = dispatch_thread_id.x;
    uint current_frame = sc.params_0.x;
    float max_radiance = sc.params_1.y;
    float max_albedo = sc.params_1.z;

    bool emit_shadow = false;
    WfShadowRayItem shadow_item;
    shadow_item.origin_x = 0.0;
    shadow_item.origin_y = 0.0;
    shadow_item.origin_z = 0.0;
    shadow_item.oct_dir = 0u;
    shadow_item.t_max = 0.0;
    shadow_item.radiance_rgb9e5 = 0u;
    shadow_item.pixel_and_flags = 0u;

    if (index < hit_count) {
        WfHitItem hit_item = wf_hit_queue_ptr()[index];
        uint ray_idx = hit_item.pixel_and_flags & 0x0FFFFFFFu;
        uint seed = pcg_hash(ray_idx ^ (current_frame * 0x9E3779B9u));

        float3 hit_point = float3(hit_item.hit_x, hit_item.hit_y, hit_item.hit_z);
        float3 hit_normal;
        uint block_id;
        unpack_guide_normal_block(hit_item.normal_block, hit_normal, block_id);
        BlockDefinition hit_definition = global_block_registry[block_id];
        float metallic = saturate(hit_definition.base_metallic);

        float3 hit_albedo;
        if ((hit_item.pixel_and_flags & SC_WF_FLAG_TEMPLATE_COLOR) != 0u) {
            hit_albedo = unpack_rgb9e5(sc_ray_radiance(sc)[ray_idx]);
        } else {
            uint face_index = rt_face_index_from_normal(hit_normal);
            hit_albedo = rt_sample_block_albedo(hit_point, hit_normal, hit_definition, face_index);
        }

        float3 immediate_radiance = rt_hit_emission(hit_definition);
        float3 sun_direction = light_globals.sun_direction.xyz;
        float ndl = max(dot(hit_normal, sun_direction), 0.0);
        float3 sun_contrib = ndl > 0.0
            ? (light_globals.sun_color.rgb * (1.4 * ndl) * hit_albedo * (1.0 - metallic))
            : float3(0.0);
        float sun_lum = sc_luminance(sun_contrib);

        uint hit_face = sc_face_index_from_normal(hit_normal);
        int3 hit_voxel = int3(floor(hit_point - hit_normal * 0.01));
        float2 hit_uv = sc_face_uv(hit_point, hit_voxel, hit_face);
        uint cached_slot = sc_find_tile(sc, hit_voxel, hit_face);
        float4 cached = sc_sample_tile(sc, cached_slot, hit_voxel, hit_face, hit_uv, true);
        if (cached.a > 0.0) {
            float3 bounce_albedo = min(hit_albedo, float3(max_albedo)) * (1.0 - metallic);
            immediate_radiance += bounce_albedo * cached.rgb;
            sc_refresh_stale_tile(sc, cached_slot, current_frame);
        } else if (sc_reserve_offscreen_update(sc)) {
            sc_insert_or_touch(sc, hit_voxel, hit_face, block_id, true, false, true, current_frame);
        }

        float3 nee_contrib = float3(0.0);
        float3 nee_direction = float3(0.0, 1.0, 0.0);
        float nee_distance = 0.0;
        bool nee_needs_shadow = false;
        bool bounce_shadows_enabled = (light_globals.counts.z & RENDER_FLAG_GI_BOUNCE_SHADOWS) != 0u;

        if ((light_globals.counts.z & ENTITY_LIGHT_GLOBAL_FLAG_ENABLED) != 0u) {
            int cell_index = entity_light_grid_cell_from_world(hit_point);
            if (cell_index >= 0) {
                uint2 header = entity_light_grid_headers_ptr()[uint(cell_index)];
                uint cell_capacity = header.x >> 20u;
                uint cell_count = min(header.y, cell_capacity);
                if (cell_count > 0u) {
                    uint base_offset = header.x & 0xFFFFFu;
                    bool exhaustive = cell_count <= SC_NEE_CANDIDATES;
                    uint candidate_count = exhaustive ? cell_count : SC_NEE_CANDIDATES;
                    float importance_multiplier = exhaustive ? 1.0 : (float(cell_count) / float(candidate_count));
                    uint pick_seed = seed ^ 0x9E3779B9u ^ uint(cell_index);
                    uint start_offset = exhaustive ? 0u : (entity_light_pcg_hash(pick_seed) % cell_count);
                    float hit_shadow_fade = shadow_distance_fade(hit_point);
                    float3 diffuse_albedo = hit_albedo * (1.0 - metallic);

                    float3 unshadowed_nee = float3(0.0);
                    float shadow_weight_sum = 0.0;
                    float3 chosen_shadow_radiance = float3(0.0);
                    float chosen_shadow_luma = 0.0;

                    for (uint candidate_index = 0u; candidate_index < candidate_count; candidate_index++) {
                        uint list_offset = candidate_index;
                        if (!exhaustive) {
                            uint bucket_start = (candidate_index * cell_count) / candidate_count;
                            uint bucket_end = ((candidate_index + 1u) * cell_count) / candidate_count;
                            uint bucket_size = max(bucket_end - bucket_start, 1u);
                            uint jitter = entity_light_pcg_hash(pick_seed ^ (candidate_index * 0x85EBCA6Bu)) % bucket_size;
                            list_offset = (start_offset + bucket_start + jitter) % cell_count;
                        }
                        uint instance_index = entity_light_grid_indices_ptr()[base_offset + list_offset];
                        LightInstance instance = entity_light_instances_ptr()[instance_index];
                        uint packed_sample = 0u;
                        float3 sample_point = resolve_light_sample_point(
                            instance, hit_point, 0u, true, pick_seed ^ (candidate_index * 0xC2B2AE35u) ^ 0x517CC1B7u, packed_sample);
                        float3 local_radiance;
                        float3 local_direction;
                        float local_distance;
                        evaluate_light_sample(
                            instance, hit_point, hit_normal, sample_point,
                            local_radiance, local_direction, local_distance);
                        local_radiance *= entity_light_mean_radiance_scale(instance);
                        float local_luma = entity_light_luminance(local_radiance);
                        if (local_luma <= 1e-5) {
                            continue;
                        }
                        bool cast_shadow = bounce_shadows_enabled
                            && (instance.packed_meta & LIGHT_FLAG_CAST_SHADOWS) != 0u
                            && hit_shadow_fade > 0.0
                            && min(max(local_distance - 0.02, 0.0), light_globals.params.x) > 0.02;
                        if (!cast_shadow) {
                            unshadowed_nee += local_radiance * importance_multiplier;
                        } else {
                            float candidate_weight = local_luma * importance_multiplier;
                            shadow_weight_sum += candidate_weight;
                            float pick_shadow = float(pcg_hash(pick_seed ^ (candidate_index * 0x27D4EB2Du))) * (1.0 / 4294967296.0);
                            if (pick_shadow * shadow_weight_sum <= candidate_weight) {
                                chosen_shadow_radiance = local_radiance;
                                chosen_shadow_luma = local_luma;
                                nee_direction = local_direction;
                                nee_distance = local_distance;
                                nee_needs_shadow = true;
                            }
                        }
                    }

                    immediate_radiance = min(immediate_radiance + unshadowed_nee * diffuse_albedo, float3(max_radiance));
                    if (nee_needs_shadow && chosen_shadow_luma > 1e-5) {
                        nee_contrib = min(chosen_shadow_radiance * (shadow_weight_sum / chosen_shadow_luma) * diffuse_albedo, float3(max_radiance));
                    } else {
                        nee_needs_shadow = false;
                    }
                }
            }
        }

        if (!bounce_shadows_enabled) {
            immediate_radiance = min(immediate_radiance + sun_contrib, float3(max_radiance));
            sc_ray_radiance(sc)[ray_idx] = pack_rgb9e5(immediate_radiance);
        } else {
            sc_ray_radiance(sc)[ray_idx] = pack_rgb9e5(min(immediate_radiance, float3(max_radiance)));
            float nee_lum = nee_needs_shadow ? sc_luminance(nee_contrib) : 0.0;
            float total_lum = sun_lum + nee_lum;
            if (total_lum > 1e-6) {
                bool pick_sun = true;
                float3 chosen_contrib = sun_contrib;
                if (sun_lum > 0.0 && nee_lum > 0.0) {
                    float p_sun = sun_lum / total_lum;
                    float rand_val = float(pcg_hash(seed ^ 0xC2B2AE35u)) * (1.0 / 4294967296.0);
                    if (rand_val < p_sun) {
                        pick_sun = true;
                        chosen_contrib = min(sun_contrib / max(p_sun, 1e-4), float3(max_radiance));
                    } else {
                        pick_sun = false;
                        chosen_contrib = min(nee_contrib / max(1.0 - p_sun, 1e-4), float3(max_radiance));
                    }
                } else if (nee_lum > 0.0) {
                    pick_sun = false;
                    chosen_contrib = nee_contrib;
                }
                float3 shadow_origin = hit_point + hit_normal * 0.025;
                shadow_item.origin_x = shadow_origin.x;
                shadow_item.origin_y = shadow_origin.y;
                shadow_item.origin_z = shadow_origin.z;
                shadow_item.oct_dir = pack_oct_dir16(pick_sun ? sun_direction : nee_direction);
                shadow_item.t_max = pick_sun ? light_globals.params.x : nee_distance;
                shadow_item.radiance_rgb9e5 = pack_rgb9e5(chosen_contrib);
                // bits 0..20 = ray_idx | bits 20..23 = hit_face | bit 29 = emitter_ray
                shadow_item.pixel_and_flags = (ray_idx & 0xFFFFFu)
                    | ((hit_face & 7u) << 20u)
                    | (pick_sun ? 0u : SC_WF_FLAG_EMITTER_RAY);
                emit_shadow = true;
            }
        }
    }

    uint lane_offset = WavePrefixCountBits(emit_shadow);
    uint wave_total = WaveActiveCountBits(emit_shadow);
    uint wave_base = 0u;
    if (WaveIsFirstLane() && wave_total > 0u) {
        InterlockedAdd(sc_counters(sc)[SC_COUNTER_SHADOWS], wave_total, wave_base);
    }
    wave_base = WaveReadLaneFirst(wave_base);
    if (emit_shadow) {
        uint slot = wave_base + lane_offset;
        if (slot < ray_budget) {
            wf_shadow_queue_ptr()[slot] = shadow_item;
        }
    }
}

[shader("compute")]
[numthreads(1, 1, 1)]
void sc_wf_finalize_shadow() {
    if (rt_globals.surface_cache_globals_address == 0ull) return;
    SurfaceCacheGlobals* sc = surface_cache_globals_ptr();
    uint* counters = sc_counters(sc);
    uint shadow_count = min(counters[SC_COUNTER_SHADOWS], sc.params_0.y);
    counters[SC_DISPATCH_SHADOW_BASE + 0u] = (shadow_count + 63u) / 64u;
    counters[SC_DISPATCH_SHADOW_BASE + 1u] = 1u;
    counters[SC_DISPATCH_SHADOW_BASE + 2u] = 1u;
    counters[SC_DISPATCH_SHADOW_BASE + 3u] = 0u;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void sc_wf_shadow_traverse(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    if (rt_globals.surface_cache_globals_address == 0ull) return;
    SurfaceCacheGlobals* sc = surface_cache_globals_ptr();
    uint shadow_count = min(sc_counters(sc)[SC_COUNTER_SHADOWS], sc.params_0.y);
    uint index = dispatch_thread_id.x;
    if (index >= shadow_count) return;

    WfShadowRayItem item = wf_shadow_queue_ptr()[index];
    uint ray_idx = item.pixel_and_flags & 0xFFFFFu;
    uint hit_face = min((item.pixel_and_flags >> 20u) & 7u, 5u);
    float3 hit_normal = float3(FACE_NORMALS[hit_face]);
    float3 origin = float3(item.origin_x, item.origin_y, item.origin_z);
    float3 direction = unpack_oct_dir16(item.oct_dir);
    int3 own_voxel = int3(floor(origin - hit_normal * 0.035));

    bool occluded;
    if ((item.pixel_and_flags & SC_WF_FLAG_EMITTER_RAY) != 0u) {
        int3 emitter_voxel = int3(floor(origin + direction * item.t_max));
        float ray_limit = min(max(item.t_max - 0.02, 0.0), light_globals.params.x);
        occluded = ray_limit > 0.02
            && trace_occluded_emitter(origin, direction, ray_limit, own_voxel, emitter_voxel);
    } else {
        occluded = trace_occluded(origin, direction, item.t_max, own_voxel);
    }

    if (!occluded) {
        float3 prev = unpack_rgb9e5(sc_ray_radiance(sc)[ray_idx]);
        float3 contrib = unpack_rgb9e5(item.radiance_rgb9e5);
        sc_ray_radiance(sc)[ray_idx] = pack_rgb9e5(min(prev + contrib, float3(sc.params_1.y)));
    }
}

[shader("compute")]
[numthreads(64, 1, 1)]
void sc_luxel_integrate(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    if (rt_globals.surface_cache_globals_address == 0ull) return;
    SurfaceCacheGlobals* sc = surface_cache_globals_ptr();
    uint ray_count = min(sc_counters(sc)[SC_COUNTER_RAYS], sc.params_0.y);
    uint ray_idx = dispatch_thread_id.x;
    if (ray_idx >= ray_count) return;

    uint packed_target = sc_ray_targets(sc)[ray_idx];
    uint tile_index = packed_target & 0x3FFFFu;
    uint luxel_idx = (packed_target >> 18u) & 0xFu;
    SurfaceCacheTileHeader hdr = sc_tile_headers(sc)[tile_index];
    bool is_1x1 = (hdr.meta & SC_TILE_FLAG_LOD_1X1) != 0u;
    uint pool_slot = hdr.pool_slot_and_priority & 0xFFFFFu;

    SurfaceCacheLuxel prev_luxel = is_1x1
        ? sc_luxels_1x1(sc)[pool_slot]
        : sc_luxels_4x4(sc)[pool_slot * SURFACE_CACHE_LUXELS_PER_4X4 + luxel_idx];

    uint current_epoch = (sc.params_0.w >> 8u) & 0xFFu;
    uint max_history_m = max(4u, min(uint(round(sc.params_1.w)), 64u));
    float3 sample_rad = min(unpack_rgb9e5(sc_ray_radiance(sc)[ray_idx]), float3(sc.params_1.y));
    float3 prev_rad = unpack_rgb9e5(prev_luxel.radiance_rgb9e5);
    uint prev_m = (prev_luxel.stats_meta >> 16u) & 0xFFu;
    uint prev_epoch = (prev_luxel.stats_meta >> 24u) & 0xFFu;
    uint epoch_diff = (current_epoch - prev_epoch) & 0xFFu;
    if (epoch_diff >= 1u) {
        prev_m = min(prev_m, epoch_diff >= 2u ? 0u : 2u);
    }
    float prev_lum = sc_luminance(prev_rad);
    float sample_lum = sc_luminance(sample_rad);

    if (prev_m >= 6u) {
        float max_allowed_lum = max(prev_lum * 3.5 + 0.5, 2.5);
        if (sample_lum > max_allowed_lum) {
            sample_rad *= (max_allowed_lum / max(sample_lum, 1e-5));
            sample_lum = max_allowed_lum;
        }
    }
    uint new_m = min(prev_m + 1u, max_history_m);
    float alpha = max(1.0 / float(new_m), max(0.025, 1.0 / float(max_history_m)));
    float3 integrated = lerp(prev_rad, sample_rad, alpha);
    float prev_var = float(prev_luxel.stats_meta & 0xFFFFu) * (16.0 / 65535.0);
    float delta = abs(sample_lum - sc_luminance(integrated));
    float new_var = lerp(prev_var, delta, alpha);
    uint var_u16 = uint(round(saturate(new_var / 16.0) * 65535.0)) & 0xFFFFu;

    SurfaceCacheLuxel out_luxel;
    out_luxel.radiance_rgb9e5 = pack_rgb9e5(integrated);
    // bits 0..16 = luma_variance_u16 | bits 16..24 = sample_count_m | bits 24..32 = lighting_epoch
    out_luxel.stats_meta = var_u16 | (new_m << 16u) | (current_epoch << 24u);

    if (is_1x1) {
        sc_luxels_1x1(sc)[pool_slot] = out_luxel;
    } else {
        sc_luxels_4x4(sc)[pool_slot * SURFACE_CACHE_LUXELS_PER_4X4 + luxel_idx] = out_luxel;
    }
}

float4 sc_fetch_raw_coplanar(
    SurfaceCacheGlobals* sc,
    int3 voxel,
    uint face_id,
    uint center_pool_slot,
    int lx,
    int ly
) {
    if (lx >= 0 && lx <= 3 && ly >= 0 && ly <= 3) {
        SurfaceCacheLuxel l = sc_luxels_4x4(sc)[center_pool_slot * SURFACE_CACHE_LUXELS_PER_4X4 + uint(ly) * 4u + uint(lx)];
        uint m = (l.stats_meta >> 16u) & 0xFFu;
        return float4(unpack_rgb9e5(l.radiance_rgb9e5), m > 0u ? 1.0 : 0.0);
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
        SurfaceCacheTileHeader n_hdr = sc_tile_headers(sc)[neighbor_slot];
        uint n_pool = n_hdr.pool_slot_and_priority & 0xFFFFFu;
        SurfaceCacheLuxel l = (n_hdr.meta & SC_TILE_FLAG_LOD_1X1) != 0u
            ? sc_luxels_1x1(sc)[n_pool]
            : sc_luxels_4x4(sc)[n_pool * SURFACE_CACHE_LUXELS_PER_4X4 + uint(uy) * 4u + uint(ux)];
        uint m = (l.stats_meta >> 16u) & 0xFFu;
        return float4(unpack_rgb9e5(l.radiance_rgb9e5), m > 0u ? 1.0 : 0.0);
    }

    uint cx = uint(clamp(lx, 0, 3));
    uint cy = uint(clamp(ly, 0, 3));
    SurfaceCacheLuxel l = sc_luxels_4x4(sc)[center_pool_slot * SURFACE_CACHE_LUXELS_PER_4X4 + cy * 4u + cx];
    uint m = (l.stats_meta >> 16u) & 0xFFu;
    return float4(unpack_rgb9e5(l.radiance_rgb9e5), m > 0u ? 1.0 : 0.0);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void sc_denoise_coplanar(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    if (rt_globals.surface_cache_globals_address == 0ull) return;
    SurfaceCacheGlobals* sc = surface_cache_globals_ptr();
    uint active_count = min(sc_counters(sc)[SC_COUNTER_ACTIVE_TILES], SURFACE_CACHE_TILE_CAPACITY);
    uint idx = dispatch_thread_id.x;
    if (idx >= active_count) return;

    uint tile_index = sc_active_tiles(sc)[idx];
    SurfaceCacheTileHeader hdr = sc_tile_headers(sc)[tile_index];
    uint pool_slot = hdr.pool_slot_and_priority & 0xFFFFFu;
    uint face_id = hdr.meta & 7u;
    int3 voxel = int3(hdr.voxel_x, hdr.voxel_y, hdr.voxel_z);

    if ((hdr.meta & SC_TILE_FLAG_LOD_1X1) != 0u) {
        SurfaceCacheLuxel center_l = sc_luxels_1x1(sc)[pool_slot];
        uint center_m = (center_l.stats_meta >> 16u) & 0xFFu;
        float3 sum = center_m > 0u ? (unpack_rgb9e5(center_l.radiance_rgb9e5) * 4.0) : float3(0.0);
        float w_sum = center_m > 0u ? 4.0 : 0.0;
        int3 tangent_u;
        int3 tangent_v;
        sc_face_tangents(face_id, tangent_u, tangent_v);
        int3 offsets[4] = { tangent_u, -tangent_u, tangent_v, -tangent_v };
        for (uint i = 0u; i < 4u; i++) {
            uint n_slot = sc_find_tile(sc, voxel + offsets[i], face_id);
            if (n_slot != SURFACE_CACHE_TILE_INVALID) {
                SurfaceCacheTileHeader n_hdr = sc_tile_headers(sc)[n_slot];
                uint n_pool = n_hdr.pool_slot_and_priority & 0xFFFFFu;
                SurfaceCacheLuxel n_l = (n_hdr.meta & SC_TILE_FLAG_LOD_1X1) != 0u
                    ? sc_luxels_1x1(sc)[n_pool]
                    : sc_luxels_4x4(sc)[n_pool * SURFACE_CACHE_LUXELS_PER_4X4 + 5u];
                uint n_m = (n_l.stats_meta >> 16u) & 0xFFu;
                if (n_m > 0u) {
                    sum += unpack_rgb9e5(n_l.radiance_rgb9e5);
                    w_sum += 1.0;
                }
            }
        }
        if (w_sum > 0.0) {
            sc_filtered_1x1(sc)[pool_slot] = pack_rgb9e5(sum / w_sum);
            uint prev_meta;
            InterlockedOr(sc_tile_headers(sc)[tile_index].meta, SC_TILE_FLAG_HAS_DATA, prev_meta);
        } else {
            uint prev_meta;
            InterlockedAnd(sc_tile_headers(sc)[tile_index].meta, ~SC_TILE_FLAG_HAS_DATA, prev_meta);
        }
        return;
    }

    uint base_idx = pool_slot * SURFACE_CACHE_LUXELS_PER_4X4;
    float3 tile_sum = float3(0.0);
    uint tile_valid = 0u;
    for (uint i = 0u; i < SURFACE_CACHE_LUXELS_PER_4X4; i++) {
        SurfaceCacheLuxel l = sc_luxels_4x4(sc)[base_idx + i];
        if (((l.stats_meta >> 16u) & 0xFFu) > 0u) {
            tile_sum += unpack_rgb9e5(l.radiance_rgb9e5);
            tile_valid += 1u;
        }
    }
    float3 tile_mean = tile_valid > 0u ? (tile_sum / float(tile_valid)) : float3(0.0);
    static const float KERNEL[3] = { 1.0, 2.0, 1.0 };
    bool any_written = false;

    for (int ly = 0; ly < 4; ly++) {
        for (int lx = 0; lx < 4; lx++) {
            float3 sum = float3(0.0);
            float w_sum = 0.0;
            for (int dy = -1; dy <= 1; dy++) {
                for (int dx = -1; dx <= 1; dx++) {
                    float w = KERNEL[dx + 1] * KERNEL[dy + 1];
                    float4 s = sc_fetch_raw_coplanar(sc, voxel, face_id, pool_slot, lx + dx, ly + dy);
                    if (s.a > 0.0) {
                        sum += s.rgb * w;
                        w_sum += w;
                    }
                }
            }
            if (w_sum > 0.0) {
                sc_filtered_4x4(sc)[base_idx + uint(ly) * 4u + uint(lx)] = pack_rgb9e5(sum / w_sum);
                any_written = true;
            } else if (tile_valid > 0u) {
                sc_filtered_4x4(sc)[base_idx + uint(ly) * 4u + uint(lx)] = pack_rgb9e5(tile_mean);
                any_written = true;
            } else {
                sc_filtered_4x4(sc)[base_idx + uint(ly) * 4u + uint(lx)] = 0u;
            }
        }
    }
    if (any_written) {
        uint prev_meta;
        InterlockedOr(sc_tile_headers(sc)[tile_index].meta, SC_TILE_FLAG_HAS_DATA, prev_meta);
    } else {
        uint prev_meta;
        InterlockedAnd(sc_tile_headers(sc)[tile_index].meta, ~SC_TILE_FLAG_HAS_DATA, prev_meta);
    }
}
