static const uint ELEMENTS_PER_GROUP = 32;
// bit 0 = amostra atlas R8 | bit 1 = triangulo arbitrario (pos_size=xy0/xy1, uv_rect.xy=xy2, reserved=a0|a1<<8|a2<<16) | bit 2 = icone RGBA8 Texture2DArray (reserved=layer)
static const uint FLAG_TEXTURED      = 1u;
static const uint FLAG_TRIANGLE      = 2u;
static const uint FLAG_ICON_ARRAY    = 4u;

struct UIElement
{
    float4 pos_size;
    float4 uv_rect;
    float4 clip_rect;
    uint   color;          // RGBA8 sRGB empacotado (r no byte menos significativo)
    float  corner_radius;
    uint   flags;
    uint   reserved;
};

struct PushConstants
{
    float2 screen_size;
    uint   element_count;
    uint   target_srgb;
};

[[vk::push_constant]] ConstantBuffer<PushConstants> pc;
[[vk::binding(0, 0)]] StructuredBuffer<UIElement>   elements;
[[vk::binding(1, 0)]] Sampler2D                     atlas;
[[vk::binding(2, 0)]] Sampler2DArray                icon_array;

struct VertexOut
{
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
    float2 local    : TEXCOORD1;
    nointerpolation uint element : TEXCOORD2;
};

[shader("mesh")]
[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void mesh_main(
    uint tid : SV_GroupIndex,
    uint3 gid : SV_GroupID,
    OutputVertices<VertexOut, 128> verts,
    OutputIndices<uint3, 64> tris)
{
    uint base  = gid.x * ELEMENTS_PER_GROUP;
    uint count = min(ELEMENTS_PER_GROUP, pc.element_count - base);

    SetMeshOutputCounts(count * 4, count * 2);

    if (tid < count)
    {
        uint index = base + tid;
        UIElement e = elements[index];

        uint v0 = tid * 4;
        if ((e.flags & FLAG_TRIANGLE) != 0)
        {
            float2 points[3] = { e.pos_size.xy, e.pos_size.zw, e.uv_rect.xy };
            float  alphas[3] = {
                float((e.reserved >>  0) & 0xFFu) / 255.0,
                float((e.reserved >>  8) & 0xFFu) / 255.0,
                float((e.reserved >> 16) & 0xFFu) / 255.0
            };

            VertexOut first_vertex;
            [ForceUnroll]
            for (uint c = 0; c < 3; c++)
            {
                float2 ndc = points[c] / pc.screen_size * 2.0 - 1.0;

                VertexOut v;
                v.position = float4(ndc, 0.0, 1.0);
                v.uv       = float2(0.0, 0.0);
                v.local    = float2(alphas[c], 0.0);
                v.element  = index;
                verts[v0 + c] = v;
                if (c == 0)
                {
                    first_vertex = v;
                }
            }
            verts[v0 + 3] = first_vertex;

            tris[tid * 2 + 0] = uint3(v0, v0 + 1, v0 + 2);
            tris[tid * 2 + 1] = uint3(v0, v0, v0);
        }
        else
        {
            float2 origin = e.pos_size.xy;
            float2 size   = e.pos_size.zw;

            [ForceUnroll]
            for (uint c = 0; c < 4; c++)
            {
                float2 corner = float2(c & 1, c >> 1);
                float2 pixel  = origin + corner * size;
                float2 ndc = pixel / pc.screen_size * 2.0 - 1.0;

                VertexOut v;
                v.position = float4(ndc, 0.0, 1.0);
                v.uv       = lerp(e.uv_rect.xy, e.uv_rect.zw, corner);
                v.local    = (corner - 0.5) * size;
                v.element  = index;
                verts[v0 + c] = v;
            }

            tris[tid * 2 + 0] = uint3(v0, v0 + 1, v0 + 2);
            tris[tid * 2 + 1] = uint3(v0 + 1, v0 + 3, v0 + 2);
        }
    }
}

float3 srgb_to_linear(float3 c)
{
    return select(c <= 0.04045, c / 12.92, pow((c + 0.055) / 1.055, 2.4));
}

float sd_rounded_box(float2 p, float2 half_size, float r)
{
    float2 q = abs(p) - half_size + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

[shader("fragment")]
float4 frag_main(VertexOut v) : SV_Target0
{
    UIElement e = elements[v.element];

    float2 p = v.position.xy;
    if (p.x < e.clip_rect.x || p.y < e.clip_rect.y ||
        p.x >= e.clip_rect.z || p.y >= e.clip_rect.w)
        discard;

    float4 c = float4(
        float((e.color >>  0) & 0xFF),
        float((e.color >>  8) & 0xFF),
        float((e.color >> 16) & 0xFF),
        float((e.color >> 24) & 0xFF)) / 255.0;

    if (pc.target_srgb != 0)
        c.rgb = srgb_to_linear(c.rgb);

    if ((e.flags & FLAG_ICON_ARRAY) != 0)
    {
        float4 texel = icon_array.SampleLevel(float3(v.uv, float(e.reserved)), 0);
        if (pc.target_srgb != 0)
            texel.rgb = srgb_to_linear(texel.rgb);
        return float4(c.rgb * texel.rgb, c.a * texel.a);
    }

    float coverage = 1.0;

    if ((e.flags & FLAG_TRIANGLE) != 0)
    {
        coverage *= v.local.x;
    }
    else
    {
        if ((e.flags & FLAG_TEXTURED) != 0)
            coverage *= atlas.SampleLevel(v.uv, 0).r;

        if (e.corner_radius > 0.0)
        {
            float2 half_size = e.pos_size.zw * 0.5;
            float  r = min(e.corner_radius, min(half_size.x, half_size.y));
            coverage *= saturate(0.5 - sd_rounded_box(v.local, half_size, r));
        }
    }

    c.a *= coverage;
    return c;
}
