import common;

struct ParticleVertex {
    float4 clip_position : SV_Position;
    float2 quad_uv       : TEXCOORD0;
    float4 color         : COLOR0;
};

struct WboitOutput {
    float4 accum  : SV_Target0;
    float  reveal : SV_Target1;
};

[shader("compute")]
[numthreads(64, 1, 1)]
void fluid_micro_step(uint3 tid : SV_DispatchThreadID) {
    if (rt_globals.fluid_globals_address == 0ull) return;
    FluidGlobals* fg = fluid_globals_ptr();
    uint capacity = fg.counts.z;
    uint index = tid.x;
    if (index >= capacity) return;

    FluidMicroParticle* particles = (FluidMicroParticle*)fg.micro_particles_address;
    FluidMicroParticle p = particles[index];
    if (p.ttl <= 0.0) return;

    float dt = 1.0 / 60.0;
    p.velocity.y -= 18.0 * dt;
    p.position += p.velocity * dt;
    p.ttl -= dt;
    particles[index] = p;

    if (tid.x == 0u) {
        uint* state = (uint*)fg.micro_particle_state_address;
        state[0u] = (capacity + 31u) >> 5u;
        state[1u] = 1u;
        state[2u] = 1u;
        state[FLUID_DROPLET_DRAW_WORD + 0u] = capacity * SHAPE_VERTICES_PER_QUAD;
        state[FLUID_DROPLET_DRAW_WORD + 1u] = 1u;
        state[FLUID_DROPLET_DRAW_WORD + 2u] = 0u;
        state[FLUID_DROPLET_DRAW_WORD + 3u] = 0u;
    }
}

ParticleVertex droplet_vertex(FluidMicroParticle particle, uint corner) {
    static const float2 DROPLET_CORNERS[4] = {
        float2(0.0, 0.0), float2(1.0, 0.0), float2(1.0, 1.0), float2(0.0, 1.0)
    };
    static const float DROPLET_HALF_SIZE = 0.08;
    float2 uv = DROPLET_CORNERS[corner];
    float2 offset = (uv * 2.0 - 1.0) * DROPLET_HALF_SIZE;
    float3 to_camera = normalize(push_constants.camera_position - particle.position);
    float3 right = normalize(cross(float3(0.0, 1.0, 0.0), to_camera));
    float3 up = cross(to_camera, right);
    float3 world_position = particle.position + right * offset.x + up * offset.y;
    float3 light_tint = ((light_globals.counts.z & RENDER_FLAG_LIT) != 0u)
        ? max(light_globals.sun_color.rgb + light_globals.sky_zenith.rgb * 0.6, float3(0.18))
        : float3(1.0);

    ParticleVertex vertex;
    vertex.clip_position = mul(push_constants.view_projection_matrix, float4(world_position, 1.0));
    vertex.quad_uv = uv;
    vertex.color = float4(float3(0.85, 0.94, 1.0) * light_tint, saturate(particle.ttl) * 0.65);
    return vertex;
}

groupshared uint shared_is_active[32];

[shader("mesh")]
[numthreads(32, 1, 1)]
[outputtopology("triangle")]
void fluid_micro_mesh(
    uint3 group_id : SV_GroupID,
    uint3 local_id : SV_GroupThreadID,
    OutputVertices<ParticleVertex, 128> verts,
    OutputIndices<uint3, 64> tris
) {
    if (rt_globals.fluid_globals_address == 0ull) {
        SetMeshOutputCounts(0u, 0u);
        return;
    }
    FluidGlobals* fg = fluid_globals_ptr();
    uint index = group_id.x * 32u + local_id.x;
    uint capacity = fg.counts.z;
    FluidMicroParticle* particles = (FluidMicroParticle*)fg.micro_particles_address;
    bool active = index < capacity && particles[index].ttl > 0.0;

    shared_is_active[local_id.x] = active ? 1u : 0u;
    GroupMemoryBarrierWithGroupSync();
    uint quad = 0u;
    uint total_quads = 0u;
    for (uint lane = 0u; lane < 32u; lane++) {
        if (lane == local_id.x) quad = total_quads;
        total_quads += shared_is_active[lane];
    }
    SetMeshOutputCounts(total_quads * 4u, total_quads * 2u);
    if (!active) return;

    uint first_vertex = quad * 4u;
    [unroll]
    for (uint corner = 0u; corner < 4u; corner++) {
        verts[first_vertex + corner] = droplet_vertex(particles[index], corner);
    }
    tris[quad * 2u + 0u] = first_vertex + uint3(0u, 1u, 2u);
    tris[quad * 2u + 1u] = first_vertex + uint3(0u, 2u, 3u);
}

[shader("vertex")]
ParticleVertex fluid_droplet_vertex(uint vertex_index : SV_VulkanVertexID) {
    FluidMicroParticle particle =
        ((FluidMicroParticle*)fluid_globals_ptr().micro_particles_address)[vertex_index / SHAPE_VERTICES_PER_QUAD];
    if (particle.ttl <= 0.0) return (ParticleVertex)0;
    return droplet_vertex(particle, SHAPE_QUAD_CORNERS[vertex_index % SHAPE_VERTICES_PER_QUAD]);
}

[shader("fragment")]
WboitOutput fluid_micro_fragment(ParticleVertex input) {
    float2 d = input.quad_uv - float2(0.5, 0.5);
    float mask = saturate(1.0 - dot(d, d) * 4.0);
    float alpha = input.color.a * mask;
    WboitOutput output;
    if (alpha < 0.01) {
        output.accum = float4(0.0);
        output.reveal = 0.0;
        return output;
    }
    float w = clamp(alpha * 4.0, 1e-2, 16.0);
    output.accum = float4(input.color.rgb * alpha * w, alpha * w);
    output.reveal = alpha;
    return output;
}
