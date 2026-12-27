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
    }
}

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

    uint base_v = WavePrefixSum(active ? 4u : 0u);
    uint base_t = WavePrefixSum(active ? 2u : 0u);
    uint total_v = WaveActiveSum(active ? 4u : 0u);
    uint total_t = WaveActiveSum(active ? 2u : 0u);
    SetMeshOutputCounts(total_v, total_t);
    if (!active) return;

    FluidMicroParticle p = particles[index];
    float size = 0.08;
    float2 offsets[4] = {
        float2(-size, -size),
        float2( size, -size),
        float2( size,  size),
        float2(-size,  size)
    };
    float2 uvs[4] = {
        float2(0.0, 0.0),
        float2(1.0, 0.0),
        float2(1.0, 1.0),
        float2(0.0, 1.0)
    };
    float3 to_cam = normalize(push_constants.camera_position - p.position);
    float3 right = normalize(cross(float3(0.0, 1.0, 0.0), to_cam));
    float3 up = cross(to_cam, right);
    float alpha = saturate(p.ttl);

    [unroll]
    for (uint c = 0u; c < 4u; c++) {
        ParticleVertex v;
        float3 wp = p.position + right * offsets[c].x + up * offsets[c].y;
        v.clip_position = mul(push_constants.view_projection_matrix, float4(wp, 1.0));
        v.quad_uv = uvs[c];
        float3 light_tint = ((light_globals.counts.z & RENDER_FLAG_LIT) != 0u)
            ? max(light_globals.sun_color.rgb + light_globals.sky_zenith.rgb * 0.6, float3(0.18))
            : float3(1.0);
        v.color = float4(float3(0.85, 0.94, 1.0) * light_tint, alpha * 0.65);
        verts[base_v + c] = v;
    }
    tris[base_t + 0u] = uint3(base_v + 0u, base_v + 1u, base_v + 2u);
    tris[base_t + 1u] = uint3(base_v + 0u, base_v + 2u, base_v + 3u);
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
