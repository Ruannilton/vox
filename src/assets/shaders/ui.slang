// ui.slang — GUI GPU-driven: 1 thread de mesh shader expande 1 UIElement em 1 quad.
//
// Entry points: mesh_main (mesh) e frag_main (fragment), mesmo modulo (ui.spv).

static const uint ELEMENTS_PER_GROUP = 32;   // 32 elementos * 4 vértices = 128 vértices; * 2 triângulos = 64
static const uint FLAG_TEXTURED      = 1u;   // amostra o atlas (R8) como cobertura (texto/ícones)

// 64 bytes — espelha UI_Element em src/ui/ui.odin.
struct UIElement
{
    float4 pos_size;       // x, y, largura, altura (pixels do framebuffer)
    float4 uv_rect;        // u_min, v_min, u_max, v_max
    float4 clip_rect;      // x_min, y_min, x_max, y_max (pixels)
    uint   color;          // RGBA8 sRGB empacotado (r no byte menos significativo)
    float  corner_radius;  // pixels
    uint   flags;
    uint   reserved;
};

struct PushConstants
{
    float2 screen_size;    // pixels do framebuffer
    uint   element_count;
    uint   target_srgb;    // 1: alvo *_SRGB, entrega linear (o hardware codifica na escrita)
};

[[vk::push_constant]] ConstantBuffer<PushConstants> pc;
[[vk::binding(0, 0)]] StructuredBuffer<UIElement>   elements;
[[vk::binding(1, 0)]] Sampler2D                     atlas;

struct VertexOut
{
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
    float2 local    : TEXCOORD1;                 // pixels, relativo ao centro do quad
    nointerpolation uint element : TEXCOORD2;    // índice no SSBO (atributos constantes lidos no fragment)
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

    // Valor uniforme no workgroup: chamado por todas as threads.
    SetMeshOutputCounts(count * 4, count * 2);

    if (tid < count)
    {
        uint index = base + tid;
        UIElement e = elements[index];

        float2 origin = e.pos_size.xy;
        float2 size   = e.pos_size.zw;

        [ForceUnroll]
        for (uint c = 0; c < 4; c++)
        {
            float2 corner = float2(c & 1, c >> 1);          // (0,0) (1,0) (0,1) (1,1)
            float2 pixel  = origin + corner * size;
            // Vulkan: NDC y cresce para baixo, igual ao espaço de pixels (sem inverter y).
            float2 ndc = pixel / pc.screen_size * 2.0 - 1.0;

            VertexOut v;
            v.position = float4(ndc, 0.0, 1.0);
            v.uv       = lerp(e.uv_rect.xy, e.uv_rect.zw, corner);
            v.local    = (corner - 0.5) * size;
            v.element  = index;
            verts[tid * 4 + c] = v;
        }

        uint v0 = tid * 4;
        tris[tid * 2 + 0] = uint3(v0, v0 + 1, v0 + 2);
        tris[tid * 2 + 1] = uint3(v0 + 1, v0 + 3, v0 + 2);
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

    // Clip por elemento: dispensa vkCmdSetScissor e quebra de draw.
    float2 p = v.position.xy;
    if (p.x < e.clip_rect.x || p.y < e.clip_rect.y ||
        p.x >= e.clip_rect.z || p.y >= e.clip_rect.w)
        discard;

    float coverage = 1.0;

    // SampleLevel: não depende de derivadas implícitas depois do discard.
    if ((e.flags & FLAG_TEXTURED) != 0)
        coverage *= atlas.SampleLevel(v.uv, 0).r;

    if (e.corner_radius > 0.0)
    {
        float2 half_size = e.pos_size.zw * 0.5;
        float  r = min(e.corner_radius, min(half_size.x, half_size.y));
        coverage *= saturate(0.5 - sd_rounded_box(v.local, half_size, r));
    }

    float4 c = float4(
        float((e.color >>  0) & 0xFF),
        float((e.color >>  8) & 0xFF),
        float((e.color >> 16) & 0xFF),
        float((e.color >> 24) & 0xFF)) / 255.0;

    // Alvo *_SRGB: o hardware codifica na escrita; entregamos linear somente nesse caso.
    if (pc.target_srgb != 0)
        c.rgb = srgb_to_linear(c.rgb);
    c.a *= coverage;
    return c;
}
