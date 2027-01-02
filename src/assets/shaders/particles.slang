import common;
import lib.sky_exposure_common;
import lib.atmospheric_fog;
import lib.pbr;
import lib.wind;

static const uint  PARTICLES_PER_MESH_GROUP   = 32u;
static const uint  PARTICLE_EFFECT_NONE       = 255u;
static const uint  PARTICLE_FLAG_RESET        = 1u;
static const uint  PARTICLE_MAX_EMITTERS      = 16u;
static const uint  PARTICLE_OPEN_SKY_LEVEL    = 9u;
static const float PARTICLE_FADE_IN_FRACTION  = 0.12;
static const float PARTICLE_FADE_OUT_FRACTION = 0.25;
static const float PARTICLE_RETRY_SECONDS     = 0.4;
static const float PARTICLE_WAIT_SECONDS      = 3.0;
static const float PARTICLE_NEAR_FADE_START   = 0.3;
static const float PARTICLE_NEAR_FADE_END     = 1.2;
static const float PARTICLE_WIND_SHARE        = 0.25;
static const float PARTICLE_TWO_PI            = 6.2831853;

struct ParticleEffect {
    float4 color_and_opacity;
    float4 velocity_and_spread;
    float4 gravity_wind_sway_growth;
    float4 size_and_lifetime;
    uint   texture_layer;
    float  glow;
    uint2  padding;
};

struct ParticleSpawn {
    float3 position;
    uint   effect;
    float3 velocity;
    uint   seed;
};

// effect_and_seed: bits 0..8 = efeito (255 = livre) | bits 8..32 = semente
struct Particle {
    float3 position;
    uint   effect_and_seed;
    float  age;
    float  lifetime;
    uint   velocity_xy;
    uint   velocity_z_and_size;
};

struct ParticleGlobals {
    uint64_t particles_address;
    uint64_t visible_address;
    uint64_t indirect_address;
    uint64_t effects_address;
    uint64_t spawns_address;
    uint64_t reserved_address;
    uint     ambient_count;
    uint     event_count;
    uint     spawn_count;
    uint     event_head;
    uint     frame_seed;
    uint     flags;
    uint     emitter_count;
    uint     padding;
    float3   volume_half_extent;
    float    delta_seconds;
    float4   ambient_emitters[PARTICLE_MAX_EMITTERS];
};

struct ParticleVertex {
    float4 clip_position : SV_Position;
    float2 uv            : TEXCOORD0;
    nointerpolation uint   texture_layer : BLENDINDICES;
    nointerpolation float4 light_and_opacity : COLOR0;
    nointerpolation float4 fog : COLOR1;
    nointerpolation float  view_distance : TEXCOORD1;
};

struct WboitOutput {
    float4 accum  : SV_Target0;
    float  reveal : SV_Target1;
};

ParticleGlobals* particle_globals_ptr() {
    return (ParticleGlobals*)light_globals.particle_globals_address;
}

ParticleEffect particle_effect(uint effect_index) {
    return ((ParticleEffect*)particle_globals_ptr().effects_address)[effect_index];
}

float next_random(inout uint state) {
    state = pcg_hash(state);
    return float(state >> 8u) / 16777216.0;
}

float3 particle_velocity(Particle particle) {
    return float3(
        f16tof32(particle.velocity_xy & 0xFFFFu),
        f16tof32(particle.velocity_xy >> 16u),
        f16tof32(particle.velocity_z_and_size & 0xFFFFu));
}

void store_particle_motion(inout Particle particle, float3 velocity, float size) {
    particle.velocity_xy = f32tof16(velocity.x) | (f32tof16(velocity.y) << 16u);
    particle.velocity_z_and_size = f32tof16(velocity.z) | (f32tof16(size) << 16u);
}

bool particle_position_is_solid(float3 position) {
    int3 world_voxel = int3(floor(position));
    uint slot = chunk_slot_at(world_voxel >> 5);
    if (slot == NEIGHBOR_SLOT_INVALID) return false;
    if ((chunk_headers[slot].flags & CHUNK_FLAG_EMPTY) != 0u) return false;
    return is_voxel_solid_local(slot, world_voxel & 31);
}

bool ambient_position_is_open(float3 position) {
    if (particle_position_is_solid(position)) return false;
    return !sky_exposure_available()
        || sky_exposure_level(int3(floor(position))) >= PARTICLE_OPEN_SKY_LEVEL;
}

Particle waiting_particle(float seconds) {
    Particle particle;
    particle.position = float3(0.0);
    particle.effect_and_seed = PARTICLE_EFFECT_NONE;
    particle.age = 0.0;
    particle.lifetime = seconds;
    particle.velocity_xy = 0u;
    particle.velocity_z_and_size = 0u;
    return particle;
}

Particle spawned_particle(float3 position, float3 extra_velocity, uint effect_index, inout uint random_state) {
    ParticleEffect effect = particle_effect(effect_index);
    float3 spread = float3(next_random(random_state), next_random(random_state), next_random(random_state)) * 2.0 - 1.0;
    float3 velocity = effect.velocity_and_spread.xyz + extra_velocity + spread * effect.velocity_and_spread.w;
    float size = lerp(effect.size_and_lifetime.x, effect.size_and_lifetime.y, next_random(random_state));
    Particle particle;
    particle.position = position;
    particle.age = 0.0;
    particle.lifetime = lerp(effect.size_and_lifetime.z, effect.size_and_lifetime.w, next_random(random_state));
    particle.effect_and_seed = effect_index | (random_state & 0xFFFFFF00u);
    store_particle_motion(particle, velocity, size);
    return particle;
}

Particle ambient_particle(inout uint random_state) {
    ParticleGlobals* globals = particle_globals_ptr();
    float choice = next_random(random_state);
    uint emitter_count = min(globals.emitter_count, PARTICLE_MAX_EMITTERS);
    for (uint emitter_index = 0u; emitter_index < emitter_count; emitter_index++) {
        float4 emitter = globals.ambient_emitters[emitter_index];
        if (choice >= emitter.x) continue;
        float3 offset = float3(next_random(random_state), next_random(random_state), next_random(random_state)) * 2.0 - 1.0;
        float3 position = push_constants.camera_position + offset * globals.volume_half_extent;
        if (!ambient_position_is_open(position)) return waiting_particle(PARTICLE_RETRY_SECONDS);
        return spawned_particle(position, float3(0.0), uint(emitter.y), random_state);
    }
    return waiting_particle(PARTICLE_WAIT_SECONDS * (0.5 + next_random(random_state)));
}

bool move_particle(inout Particle particle, bool is_ambient) {
    ParticleGlobals* globals = particle_globals_ptr();
    ParticleEffect effect = particle_effect(particle.effect_and_seed & 0xFFu);
    float delta_seconds = globals.delta_seconds;
    float3 velocity = particle_velocity(particle);
    velocity.y -= effect.gravity_wind_sway_growth.x * delta_seconds;
    store_particle_motion(particle, velocity, f16tof32(particle.velocity_z_and_size >> 16u));
    float phase = particle.age * 1.7 + float(particle.effect_and_seed >> 8u) * 0.0013;
    float3 sway = float3(sin(phase), 0.35 * sin(phase * 1.9), cos(phase * 0.83)) * effect.gravity_wind_sway_growth.z;
    float3 wind = wind_velocity_at(particle.position)
        * (PARTICLE_WIND_SHARE * effect.gravity_wind_sway_growth.y);
    particle.position += (velocity + sway + wind) * delta_seconds;
    if (!is_ambient) return !particle_position_is_solid(particle.position);

    float3 volume_size = globals.volume_half_extent * 2.0;
    float3 wraps = round((particle.position - push_constants.camera_position) / volume_size);
    if (all(wraps == 0.0)) return !particle_position_is_solid(particle.position);
    particle.position -= wraps * volume_size;
    return ambient_position_is_open(particle.position);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void update_particles(uint3 dispatch_thread_id : SV_DispatchThreadID) {
    ParticleGlobals* globals = particle_globals_ptr();
    uint index = dispatch_thread_id.x;
    if (index >= globals.ambient_count + globals.event_count) return;
    Particle* particles = (Particle*)globals.particles_address;
    Particle particle = particles[index];
    bool is_ambient = index < globals.ambient_count;
    uint random_state = pcg_hash(index ^ globals.frame_seed);

    if ((globals.flags & PARTICLE_FLAG_RESET) != 0u) {
        particle = waiting_particle(is_ambient ? next_random(random_state) * PARTICLE_WAIT_SECONDS : 0.0);
    }
    if (!is_ambient) {
        uint ring_position = index - globals.ambient_count;
        uint spawn_index = (ring_position + globals.event_count - globals.event_head) % globals.event_count;
        if (spawn_index < globals.spawn_count) {
            ParticleSpawn spawn = ((ParticleSpawn*)globals.spawns_address)[spawn_index];
            random_state = pcg_hash(spawn.seed);
            particle = spawned_particle(spawn.position, spawn.velocity, spawn.effect, random_state);
            if (particle_position_is_solid(particle.position)) particle = waiting_particle(0.0);
        }
    }

    particle.age += globals.delta_seconds;
    bool is_alive = (particle.effect_and_seed & 0xFFu) != PARTICLE_EFFECT_NONE;
    if (is_alive && (particle.age >= particle.lifetime || !move_particle(particle, is_ambient))) {
        particle = waiting_particle(0.0);
        is_alive = false;
    }
    if (!is_alive && is_ambient && particle.age >= particle.lifetime) {
        particle = ambient_particle(random_state);
        is_alive = (particle.effect_and_seed & 0xFFu) != PARTICLE_EFFECT_NONE;
    }
    particles[index] = particle;
    if (!is_alive) return;

    float4 frustum_planes[6] = frustum_planes_from_vp(push_constants.view_projection_matrix);
    float3 half_size = float3(f16tof32(particle.velocity_z_and_size >> 16u) * 4.0);
    if (aabb_outside_frustum(particle.position - half_size, particle.position + half_size, frustum_planes)) return;
    uint* indirect = (uint*)globals.indirect_address;
    uint visible_index;
    InterlockedAdd(indirect[3u], 1u, visible_index);
    ((uint*)globals.visible_address)[visible_index] = index;
}

[shader("compute")]
[numthreads(1, 1, 1)]
void finalize_particles() {
    uint* indirect = (uint*)particle_globals_ptr().indirect_address;
    indirect[0u] = (indirect[3u] + PARTICLES_PER_MESH_GROUP - 1u) / PARTICLES_PER_MESH_GROUP;
    indirect[1u] = 1u;
    indirect[2u] = 1u;
    indirect[PARTICLE_DRAW_WORD + 0u] = indirect[3u] * SHAPE_VERTICES_PER_QUAD;
    indirect[PARTICLE_DRAW_WORD + 1u] = 1u;
    indirect[PARTICLE_DRAW_WORD + 2u] = 0u;
    indirect[PARTICLE_DRAW_WORD + 3u] = 0u;
}

float4 particle_light(Particle particle, ParticleEffect effect, float exposure) {
    float progress = particle.age / max(particle.lifetime, 1e-3);
    float fade = saturate(progress / PARTICLE_FADE_IN_FRACTION)
        * saturate((1.0 - progress) / PARTICLE_FADE_OUT_FRACTION);
    float camera_distance = length(particle.position - push_constants.camera_position);
    float near_fade = smoothstep(PARTICLE_NEAR_FADE_START, PARTICLE_NEAR_FADE_END, camera_distance);
    float3 light = float3(1.0);
    if ((light_globals.counts.z & RENDER_FLAG_LIT) != 0u) {
        float3 ambient = lerp(light_globals.sky_horizon.rgb, light_globals.sky_zenith.rgb, 0.5);
        light = ambient * sky_exposure_ambient_factor(exposure)
            + light_globals.sun_color.rgb * (0.6 * sky_exposure_untraced_sun(exposure));
    }
    float pulse = effect.glow > 0.0
        ? 0.6 + 0.4 * sin(particle.age * 3.1 + float(particle.effect_and_seed >> 8u) * 0.0007)
        : 0.0;
    light += float3(effect.glow * pulse);
    return float4(light * effect.color_and_opacity.rgb, effect.color_and_opacity.a * fade * near_fade);
}

struct ParticleQuad {
    float3 center;
    float3 right;
    float3 up;
    float4 light;
    float4 fog;
    uint texture_layer;
    float view_distance;
};

ParticleQuad resolve_particle_quad(uint visible_index) {
    ParticleGlobals* globals = particle_globals_ptr();
    uint particle_index = ((uint*)globals.visible_address)[visible_index];
    Particle particle = ((Particle*)globals.particles_address)[particle_index];
    ParticleEffect effect = particle_effect(particle.effect_and_seed & 0xFFu);
    float progress = particle.age / max(particle.lifetime, 1e-3);
    float size = f16tof32(particle.velocity_z_and_size >> 16u)
        * max(1.0 + effect.gravity_wind_sway_growth.w * progress, 0.0);

    float3 forward = normalize(particle.position - push_constants.camera_position);
    float3 reference_up = abs(forward.y) > 0.99 ? float3(1.0, 0.0, 0.0) : float3(0.0, 1.0, 0.0);
    float3 right = normalize(cross(forward, reference_up));
    float3 up = cross(right, forward);
    float spin = effect.gravity_wind_sway_growth.z * particle.age
        + float((particle.effect_and_seed >> 8u) & 1023u) * (PARTICLE_TWO_PI / 1024.0);
    float2 rotation = float2(cos(spin), sin(spin));

    float exposure = sky_exposure_at_ray_end(particle.position);
    ParticleQuad quad;
    quad.light = particle_light(particle, effect, exposure);
    AtmosphericFog fog = atmospheric_fog(particle.position, exposure);
    quad.view_distance = length(particle.position - push_constants.camera_position);
    quad.fog = float4(fog.color, fog.amount);
    quad.center = particle.position;
    quad.right = (right * rotation.x + up * rotation.y) * size;
    quad.up = (up * rotation.x - right * rotation.y) * size;
    quad.texture_layer = effect.texture_layer;
    return quad;
}

ParticleVertex particle_quad_vertex(ParticleQuad quad, uint corner) {
    float2 uv = float2(float(corner & 1u), float(corner >> 1u));
    float3 world_position = quad.center + quad.right * (uv.x - 0.5) + quad.up * (uv.y - 0.5);
    ParticleVertex output;
    output.clip_position = mul(push_constants.view_projection_matrix, float4(world_position, 1.0));
    output.uv = float2(uv.x, 1.0 - uv.y);
    output.texture_layer = quad.texture_layer;
    output.light_and_opacity = quad.light;
    output.fog = quad.fog;
    output.view_distance = quad.view_distance;
    return output;
}

[shader("mesh")]
[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void build_particle_mesh(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    OutputVertices<ParticleVertex, 128> verts,
    OutputIndices<uint3, 64> tris
) {
    ParticleGlobals* globals = particle_globals_ptr();
    uint visible_count = ((uint*)globals.indirect_address)[3u];
    uint first_visible = group_id.x * PARTICLES_PER_MESH_GROUP;
    uint particle_count = min(visible_count - min(first_visible, visible_count), PARTICLES_PER_MESH_GROUP);
    SetMeshOutputCounts(particle_count * 4u, particle_count * 2u);
    if (local_id.x >= particle_count) return;

    ParticleQuad quad = resolve_particle_quad(first_visible + local_id.x);
    uint first_vertex = local_id.x * 4u;
    [unroll]
    for (uint corner = 0u; corner < 4u; corner++) {
        verts[first_vertex + corner] = particle_quad_vertex(quad, corner);
    }
    tris[local_id.x * 2u] = uint3(first_vertex, first_vertex + 1u, first_vertex + 2u);
    tris[local_id.x * 2u + 1u] = uint3(first_vertex + 1u, first_vertex + 3u, first_vertex + 2u);
}

[shader("vertex")]
ParticleVertex particle_shape_vertex(uint vertex_index : SV_VulkanVertexID) {
    static const uint PARTICLE_CORNERS[6] = { 0u, 1u, 2u, 1u, 3u, 2u };
    return particle_quad_vertex(
        resolve_particle_quad(vertex_index / SHAPE_VERTICES_PER_QUAD), PARTICLE_CORNERS[vertex_index % SHAPE_VERTICES_PER_QUAD]);
}

[shader("fragment")]
WboitOutput shade_particle(ParticleVertex input) {
    float4 texel = block_albedo_textures.Sample(float3(input.uv, float(input.texture_layer)));
    float opacity = texel.a * input.light_and_opacity.a;
    if (opacity < 0.02) discard;
    float3 color = lerp(texel.rgb * input.light_and_opacity.rgb, input.fog.rgb, input.fog.a);
    float weight = wboit_weight(input.view_distance, opacity);
    WboitOutput output;
    output.accum = float4(color * opacity * weight, opacity * weight);
    output.reveal = opacity;
    return output;
}
