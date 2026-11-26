import common;

static const float INTERSECT_TRIANGLE_EPSILON = 1e-8;
static const float SHADOW_RAY_MESH_EPSILON    = 1e-3;
static const float SPARSE_AXIS_EPSILON        = 1e-6;
static const float SPARSE_STEP_EPSILON        = 1e-4;
static const int   SPARSE_DDA_MAX_STEPS       = 96;

// Curva suavizada do AO por nível de oclusão (0..3 lados/canto vizinhos opacos)
static const float AO_CURVE_OPEN     = 1.0;
static const float AO_CURVE_ONE_SIDE = 0.82;
static const float AO_CURVE_CORNER   = 0.58;
static const float AO_CURVE_PINCH    = 0.30;
// Espalha a interpolação bilinear por ~2 voxels (frações u/w comprimidas)
static const float AO_FRACTION_SOFTEN = 0.5;

float exit_t(float3 ro, float3 inv_rd, float3 rd, int3 cell_min, int3 cell_size) {
    float3 bound = float3(cell_min) + float3(rd.x > 0 ? float(cell_size.x) : 0.0,
                                             rd.y > 0 ? float(cell_size.y) : 0.0,
                                             rd.z > 0 ? float(cell_size.z) : 0.0);
    float3 t = (bound - ro) * inv_rd;
    return min(t.x, min(t.y, t.z));
}

// Möller–Trumbore sem backface culling; aceita hits t_min < t < t_best.
bool intersect_triangle(
    float3 ray_origin,
    float3 ray_direction,
    float3 vertex0,
    float3 vertex1,
    float3 vertex2,
    float t_min,
    float t_best,
    out float hit_t,
    out float3 hit_normal
) {
    float3 edge1 = vertex1 - vertex0;
    float3 edge2 = vertex2 - vertex0;
    hit_t = 0.0;
    hit_normal = float3(0.0, 1.0, 0.0);
    float3 pvec = cross(ray_direction, edge2);
    float determinant = dot(edge1, pvec);
    if (abs(determinant) < INTERSECT_TRIANGLE_EPSILON) return false;
    float inverse_determinant = 1.0 / determinant;
    float3 tvec = ray_origin - vertex0;
    float u = dot(tvec, pvec) * inverse_determinant;
    if (u < 0.0 || u > 1.0) return false;
    float3 qvec = cross(tvec, edge1);
    float v = dot(ray_direction, qvec) * inverse_determinant;
    if (v < 0.0 || u + v > 1.0) return false;
    float t = dot(edge2, qvec) * inverse_determinant;
    if (t <= t_min || t >= t_best) return false;
    hit_t = t;
    hit_normal = normalize(cross(edge1, edge2));
    return true;
}

// Interseção do raio contra os triângulos reais do template do voxel, transformados
// para o espaço mundo exatamente como o caminho primário (rotação yaw por bloco).
// any_hit = true: retorna no primeiro triângulo (sem atualizar t_best/hit_normal).
// Retorna true se algum triângulo foi atingido antes de t_best (atualizado in-place).
bool intersect_voxel_mesh(
    int3 world_voxel,
    BlockDefinition def,
    MeshTemplate tmpl,
    float3 ray_origin,
    float3 ray_direction,
    float t_min,
    inout float t_best,
    out float3 hit_normal,
    bool any_hit
) {
    float3 voxel_min_world = float3(world_voxel);
    bool found = false;
    float3 candidate_normal = float3(0.0, 1.0, 0.0);
    hit_normal = candidate_normal;

    if ((tmpl.flags & TEMPLATE_FLAG_HEAVY) != 0u) {
        HeavyTemplate heavy = heavy_templates[tmpl.heavy_index];
        for (uint meshlet_index = heavy.meshlet_base;
             meshlet_index < heavy.meshlet_base + heavy.meshlet_count;
             meshlet_index++) {
            TemplateMeshlet meshlet = template_meshlets[meshlet_index];
            float3 meshlet_center = voxel_min_world + rotate_vertex_yaw(
                float3(meshlet.center_x, meshlet.center_y, meshlet.center_z), def.rotation);
            float3 to_center = meshlet_center - ray_origin;
            float3 closest_point = ray_origin + ray_direction *
                clamp(dot(to_center, ray_direction), t_min, t_best);
            if (distance(closest_point, meshlet_center) > meshlet.radius) continue;

            for (uint tri = 0; tri < meshlet.triangle_count; tri++) {
                uint packed_tri = template_triangles[meshlet.triangle_offset + tri];
                uint3 indices = uint3(packed_tri & 0xFFu, (packed_tri >> 8u) & 0xFFu, (packed_tri >> 16u) & 0xFFu);
                float3 vertex0 = voxel_min_world + rotate_vertex_yaw(template_vertices[meshlet.vertex_offset + indices.x].xyz, def.rotation);
                float3 vertex1 = voxel_min_world + rotate_vertex_yaw(template_vertices[meshlet.vertex_offset + indices.y].xyz, def.rotation);
                float3 vertex2 = voxel_min_world + rotate_vertex_yaw(template_vertices[meshlet.vertex_offset + indices.z].xyz, def.rotation);
                float triangle_t;
                float3 triangle_normal;
                if (intersect_triangle(ray_origin, ray_direction, vertex0, vertex1, vertex2,
                                       t_min, t_best, triangle_t, triangle_normal)) {
                    if (any_hit) return true;
                    t_best = triangle_t;
                    candidate_normal = triangle_normal;
                    found = true;
                }
            }
        }
    } else {
        for (uint tri = 0; tri < tmpl.triangle_count; tri++) {
            uint packed_tri = template_triangles[tmpl.triangle_offset + tri];
            uint3 indices = uint3(packed_tri & 0xFFu, (packed_tri >> 8u) & 0xFFu, (packed_tri >> 16u) & 0xFFu);
            float3 vertex0 = voxel_min_world + rotate_vertex_yaw(template_vertices[tmpl.vertex_offset + indices.x].xyz, def.rotation);
            float3 vertex1 = voxel_min_world + rotate_vertex_yaw(template_vertices[tmpl.vertex_offset + indices.y].xyz, def.rotation);
            float3 vertex2 = voxel_min_world + rotate_vertex_yaw(template_vertices[tmpl.vertex_offset + indices.z].xyz, def.rotation);
            float triangle_t;
            float3 triangle_normal;
            if (intersect_triangle(ray_origin, ray_direction, vertex0, vertex1, vertex2,
                                   t_min, t_best, triangle_t, triangle_normal)) {
                if (any_hit) return true;
                t_best = triangle_t;
                candidate_normal = triangle_normal;
                found = true;
            }
        }
    }

    if (found && dot(candidate_normal, ray_direction) > 0.0) candidate_normal = -candidate_normal;
    hit_normal = candidate_normal;
    return found;
}

// Rotação yaw só da parte linear (rotate_vertex_yaw é afim: f(v) - f(0) = R·v).
float3 rotate_vector_yaw(float3 v, uint rotation) {
    return rotate_vertex_yaw(v, rotation) - rotate_vertex_yaw(float3(0.0), rotation);
}

// ----------------------------------------------------------------------------
// VS-26/T3.1: DDA local 32³ sobre a grade sparse do template (VS-26/ADR-PT2).
// Conversão mundo→grade: espaço do voxel [0,1]³ → rotação yaw inversa →
// grid = (p - offset) * 32 * max(D) / D_eixo (regra de encaixe da F1; com
// max(D) < 32 a réplica floor(g*D/32) corresponde a essa escala contínua).
// t permanece em unidades mundo (direção escalada, não renormalizada).
// ----------------------------------------------------------------------------
bool sparse_intersect_voxel(
    int3 world_voxel,
    BlockDefinition def,
    float3 ray_origin,
    float3 ray_direction,
    float t_min,
    inout float t_best,
    out float3 hit_normal,
    out float3 hit_color,
    bool any_hit
) {
    hit_normal = float3(0.0, 1.0, 0.0);
    hit_color = float3(0.0);

    SparseTemplateDescriptor descriptor = sparse_template_descriptors[def.mesh_template_index];
    uint inverse_rotation = (4u - (def.rotation & 3u)) & 3u;

    float3 voxel_origin = ray_origin - float3(world_voxel);
    float3 local_origin = rotate_vertex_yaw(voxel_origin, inverse_rotation);
    float3 local_direction = rotate_vertex_yaw(voxel_origin + ray_direction, inverse_rotation) - local_origin;

    uint source_x = max(descriptor.source_size_x, 1u);
    uint source_y = max(descriptor.source_size_y, 1u);
    uint source_z = max(descriptor.source_size_z, 1u);
    float max_dimension = float(max(source_x, max(source_y, source_z)));
    float3 grid_scale = float3(
        32.0 * max_dimension / float(source_x),
        32.0 * max_dimension / float(source_y),
        32.0 * max_dimension / float(source_z));
    float3 grid_offset = float3(
        (1.0 - float(source_x) / max_dimension) * 0.5,
        0.0,
        (1.0 - float(source_z) / max_dimension) * 0.5);

    float3 grid_origin = (local_origin - grid_offset) * grid_scale;
    float3 grid_direction_in = local_direction * grid_scale;
    float3 grid_direction = float3(
        abs(grid_direction_in.x) < SPARSE_AXIS_EPSILON ? SPARSE_AXIS_EPSILON : grid_direction_in.x,
        abs(grid_direction_in.y) < SPARSE_AXIS_EPSILON ? SPARSE_AXIS_EPSILON : grid_direction_in.y,
        abs(grid_direction_in.z) < SPARSE_AXIS_EPSILON ? SPARSE_AXIS_EPSILON : grid_direction_in.z);
    float3 inverse_direction = 1.0 / grid_direction;

    float3 box_t0 = (float3(0.0) - grid_origin) * inverse_direction;
    float3 box_t1 = (float3(SPARSE_GRID_SIZE) - grid_origin) * inverse_direction;
    float3 box_tmin = min(box_t0, box_t1);
    float3 box_tmax = max(box_t0, box_t1);
    float t_enter = max(max(box_tmin.x, box_tmin.y), box_tmin.z);
    float t_exit = min(min(box_tmax.x, box_tmax.y), box_tmax.z);
    float t_start = max(t_enter, t_min);
    float t_limit = min(t_exit, t_best);
    if (t_start >= t_limit) return false;

    float3 step_sign = sign(grid_direction);
    float3 step_positive = step_sign * 0.5 + 0.5;
    float3 t_delta = abs(inverse_direction);

    float t = t_start;
    float3 position = grid_origin + grid_direction * (t + SPARSE_STEP_EPSILON);
    int3 cell = clamp(int3(floor(position)), int3(0), int3(SPARSE_GRID_SIZE - 1));
    float3 t_axis = (float3(cell) + step_positive - grid_origin) * inverse_direction;
    int entry_axis = -1;
    if (t_enter > t_min) {
        entry_axis = box_tmin.x > box_tmin.y
            ? (box_tmin.x > box_tmin.z ? 0 : 2)
            : (box_tmin.y > box_tmin.z ? 1 : 2);
    }

    [loop] for (int step = 0; step < SPARSE_DDA_MAX_STEPS && t < t_limit; step++) {
        uint linear = uint(cell.x) + 32u * (uint(cell.z) + 32u * uint(cell.y));
        uint word = sparse_bitmasks[descriptor.bitmask_word_offset + (linear >> 5u)];

        if (word == 0u) {
            // word zero = linha x inteira vazia (uma word por linha y,z): salta
            // até a próxima fronteira y/z sem consultar bits nem índices de cor.
            float t_row_exit = min(t_axis.y, t_axis.z);
            if (t_row_exit >= t_limit) return false;
            entry_axis = t_axis.y < t_axis.z ? 1 : 2;
            t = t_row_exit;
            position = grid_origin + grid_direction * (t + SPARSE_STEP_EPSILON);
            cell = clamp(int3(floor(position)), int3(0), int3(SPARSE_GRID_SIZE - 1));
            t_axis = (float3(cell) + step_positive - grid_origin) * inverse_direction;
            continue;
        }

        if (((word >> (linear & 31u)) & 1u) != 0u) {
            float t_hit = entry_axis < 0 ? t_start : t;
            if (t_hit >= t_best) return false;
            if (any_hit) return true;

            float3 local_normal;
            if (entry_axis < 0) {
                float3 magnitude = abs(grid_direction);
                uint dominant_axis = magnitude.x > magnitude.y
                    ? (magnitude.x > magnitude.z ? 0u : 2u)
                    : (magnitude.y > magnitude.z ? 1u : 2u);
                local_normal = float3(0.0);
                local_normal[dominant_axis] = -step_sign[dominant_axis];
            } else {
                local_normal = float3(0.0);
                local_normal[entry_axis] = -step_sign[entry_axis];
            }

            uint color_word = sparse_color_indices[(descriptor.color_offset >> 2u) + (linear >> 2u)];
            uint color_index = (color_word >> ((linear & 3u) * 8u)) & 0xFFu;
            uint palette_entry = sparse_palettes[descriptor.palette_offset + min(color_index, descriptor.palette_count - 1u)];

            t_best = t_hit;
            hit_normal = rotate_vector_yaw(local_normal, def.rotation & 3u);
            hit_color = float3(
                float(palette_entry & 0xFFu),
                float((palette_entry >> 8u) & 0xFFu),
                float((palette_entry >> 16u) & 0xFFu)) / 255.0;
            return true;
        }

        uint advance_axis = t_axis.x < t_axis.y
            ? (t_axis.x < t_axis.z ? 0u : 2u)
            : (t_axis.y < t_axis.z ? 1u : 2u);
        t = t_axis[advance_axis];
        t_axis[advance_axis] += t_delta[advance_axis];
        cell[advance_axis] += int(step_sign[advance_axis]);
        entry_axis = int(advance_axis);
        if (cell[advance_axis] < 0 || cell[advance_axis] >= SPARSE_GRID_SIZE) return false;
    }
    return false;
}

bool trace_occluded(float3 ro, float3 rd_in, float t_max, int3 ignore_voxel) {
    float3 rd = float3(abs(rd_in.x) < 1e-6 ? 1e-6 : rd_in.x,
                       abs(rd_in.y) < 1e-6 ? 1e-6 : rd_in.y,
                       abs(rd_in.z) < 1e-6 ? 1e-6 : rd_in.z);
    float3 inv_rd = 1.0 / rd;
    float t = 0.0;

    [loop] for (uint i = 0; i < 192 && t < t_max; i++) {
        float3 p  = ro + rd * (t + 1e-3);
        int3   w  = int3(floor(p));
        int3   cc = w >> 5; // CHUNK_SIZE = 32
        uint slot = chunk_slot_at(cc);

        int3 cell_min, cell_size;
        if (slot == NEIGHBOR_SLOT_INVALID ||
            (chunk_headers[slot].flags & CHUNK_FLAG_EMPTY) != 0u) {
            cell_min = cc << 5;
            cell_size = int3(32); // chunk ausente/vazio: aberto
        } else {
            int3 l    = w - (cc << 5);
            uint base = slot * OCCUPANCY_WORDS_PER_CHUNK;
            uint cell = uint(l.x >> 3) + 4u * (uint(l.z >> 3) + 4u * uint(l.y >> 3));
            if (((occupancy_pool[base + BRICKS_PER_CHUNK + (cell >> 5)] >> (cell & 31u)) & 1u) == 0u) {
                cell_min = (w >> 3) << 3;
                cell_size = int3(8); // célula grossa vazia
            } else {
                uint brick_index = brick_index_from_coordinate(l / BRICK_SIZE);
                uint opaque_word = occupancy_pool[base + OPAQUE_WORD_BASE + brick_index];
                bool descend_to_voxels = opaque_word != 0u;
                if (!descend_to_voxels) {
                    uint ray_candidate_bits = occupancy_pool[base + HEAVY_BRICK_WORD_BASE + (brick_index >> 5u)];
                    descend_to_voxels = ((ray_candidate_bits >> (brick_index & 31u)) & 1u) != 0u;
                }
                if (!descend_to_voxels) {
                    cell_min  = int3((w.x >> 2) << 2, (w.y >> 1) << 1, (w.z >> 2) << 2);
                    cell_size = BRICK_SIZE;
                } else {
                    uint occupancy_word = occupancy_pool[base + brick_index];
                    uint bit = bit_index_from_local_coordinate(l % BRICK_SIZE);
                    if (all(w == ignore_voxel)) {
                        cell_min = w;
                        cell_size = int3(1);
                    } else if (((opaque_word >> bit) & 1u) != 0u) {
                        return true;
                    } else {
                        if (((occupancy_word >> bit) & 1u) != 0u) {
                            uint block_id = read_block_identifier_fast(slot, l);
                            if (block_id != 0u) {
                                BlockDefinition def = global_block_registry[block_id];
                                MeshTemplate tmpl = mesh_templates[def.mesh_template_index];
                                bool shadow_candidate = (tmpl.flags & TEMPLATE_FLAG_HEAVY) != 0u ||
                                    ((tmpl.flags & TEMPLATE_FLAG_VMESH) != 0u &&
                                     (tmpl.flags & TEMPLATE_FLAG_FULL_CUBE) == 0u &&
                                     tmpl.triangle_count > 0u);
                                if (shadow_candidate) {
                                    if ((tmpl.flags & TEMPLATE_FLAG_SPARSE_PRESENT) != 0u) {
                                        float sparse_t = t_max;
                                        float3 sparse_normal;
                                        float3 sparse_color;
                                        if (sparse_intersect_voxel(w, def, ro, rd,
                                                                   t + SHADOW_RAY_MESH_EPSILON, sparse_t,
                                                                   sparse_normal, sparse_color, true)) {
                                            return true;
                                        }
                                    } else {
                                        float mesh_t = t_max;
                                        float3 mesh_normal;
                                        if (intersect_voxel_mesh(w, def, tmpl, ro, rd,
                                                                 t + SHADOW_RAY_MESH_EPSILON, mesh_t, mesh_normal, true)) {
                                            return true;
                                        }
                                    }
                                }
                            }
                        }
                        cell_min = w;
                        cell_size = int3(1);
                    }
                }
            }
        }
        t = max(exit_t(ro, inv_rd, rd, cell_min, cell_size), t + 1e-4);
    }
    return false;
}

float corner_ao(bool side1, bool side2, bool corner) {
    if (side1 && side2) return AO_CURVE_PINCH;
    uint occlusion_level = uint(side1) + uint(side2) + uint(corner);
    if (occlusion_level == 0u) return AO_CURVE_OPEN;
    if (occlusion_level == 1u) return AO_CURVE_ONE_SIDE;
    return AO_CURVE_CORNER;
}


float voxel_ao(float3 world_pos, float3 normal) {
    float3 an = abs(normal);
    if (max(an.x, max(an.y, an.z)) < 0.99) return 1.0; // faces diagonais (plantas): sem AO

    int3 n  = int3(round(normal));
    int3 t1 = (an.x > 0.5) ? int3(0, 1, 0) : int3(1, 0, 0);

    int3 t2 = (an.z > 0.5) ? int3(1, 0, 0) : int3(0, 0, 1);

    int3   own = int3(floor(world_pos - normal * 0.01));
    int3   v   = own + n; // voxel à frente da face
    float3 fr  = world_pos - float3(own);
    float  u   = saturate(dot(fr, float3(t1)) * AO_FRACTION_SOFTEN);
    float  w   = saturate(dot(fr, float3(t2)) * AO_FRACTION_SOFTEN);

    bool e1 = opaque_at_world(v + t1), e2 = opaque_at_world(v - t1);
    bool f1 = opaque_at_world(v + t2), f2 = opaque_at_world(v - t2);
    float a00 = corner_ao(e2, f2, opaque_at_world(v - t1 - t2));
    float a10 = corner_ao(e1, f2, opaque_at_world(v + t1 - t2));
    float a01 = corner_ao(e2, f1, opaque_at_world(v - t1 + t2));
    float a11 = corner_ao(e1, f1, opaque_at_world(v + t1 + t2));
    return lerp(lerp(a00, a10, u), lerp(a01, a11, u), w);
}

// Amostragem trilinear simples do volume de block light RGB.
float3 sample_block_light(float3 world_pos, float3 normal) {
    float3 p    = world_pos + normal * 0.5;
    int3   base = int3(floor(p));
    float3 f    = saturate(p - float3(base));
    float3 c000 = float3(block_light_at_world(base));
    float3 c100 = float3(block_light_at_world(base + int3(1, 0, 0)));
    float3 c010 = float3(block_light_at_world(base + int3(0, 1, 0)));
    float3 c110 = float3(block_light_at_world(base + int3(1, 1, 0)));
    float3 c001 = float3(block_light_at_world(base + int3(0, 0, 1)));
    float3 c101 = float3(block_light_at_world(base + int3(1, 0, 1)));
    float3 c011 = float3(block_light_at_world(base + int3(0, 1, 1)));
    float3 c111 = float3(block_light_at_world(base + int3(1, 1, 1)));
    float3 cx00 = lerp(c000, c100, f.x);
    float3 cx10 = lerp(c010, c110, f.x);
    float3 cx01 = lerp(c001, c101, f.x);
    float3 cx11 = lerp(c011, c111, f.x);
    float3 cxy0 = lerp(cx00, cx10, f.y);
    float3 cxy1 = lerp(cx01, cx11, f.y);
    return lerp(cxy0, cxy1, f.z) / 15.0;
}

float3 shade_surface(float3 world_pos, float3 normal, float3 albedo, uint block_id) {
    float3 ray_origin = world_pos + normal * 0.01;
    int3   own_voxel  = int3(floor(world_pos - normal * 0.01));

    // Sol
    float3 L   = light_globals.sun_direction.xyz;
    float  ndl = max(dot(normal, L), 0.0);
    float  sun_visibility = 0.0;
    if (ndl > 0.0) {
        sun_visibility = trace_occluded(ray_origin, L, light_globals.params.x, own_voxel) ? 0.0 : 1.0;
    }
    if (light_globals.counts.y == 1u) return float3(sun_visibility);
    float3 sun = light_globals.sun_color.rgb * ndl * sun_visibility;

    // Ambiente: gradiente de céu pela normal, modulado pelo AO.
    float ao = lerp(1.0, voxel_ao(world_pos, normal), light_globals.params.y);
    if (light_globals.counts.y == 2u) return float3(ao);
    float3 ambient = lerp(light_globals.sky_horizon.rgb, light_globals.sky_zenith.rgb,
                          normal.y * 0.5 + 0.5) * ao;

    // Block light propagada (volume RGB).
    float3 block_light = sample_block_light(world_pos, normal) * light_globals.params.z;
    if (light_globals.counts.y == 3u) return block_light;

    // Luzes dinâmicas (no máximo counts.x ≤ 2): shadow ray direto por luz.
    float3 dynamic_light = float3(0.0);
    uint dynamic_count = min(light_globals.counts.x, 2u);
    for (uint i = 0; i < dynamic_count; i++) {
        float4 pr   = light_globals.dynamic_light_position_radius[i];
        float3 to_l = pr.xyz - world_pos;
        float  dist = length(to_l);
        if (dist >= pr.w) continue;
        float3 Ld = to_l / dist;
        float  nd = max(dot(normal, Ld), 0.0);
        if (nd <= 0.0) continue;
        if (trace_occluded(ray_origin, Ld, dist, own_voxel)) continue;
        float window = saturate(1.0 - pow(dist / pr.w, 4.0));
        dynamic_light += light_globals.dynamic_light_color[i].rgb * nd * window * window / (dist * dist + 1.0);
    }

    float3 emission = global_block_registry[block_id & 0x7FFFFFFFu].emission_color;
    return albedo * (sun + ambient + block_light + dynamic_light) + emission;
}
