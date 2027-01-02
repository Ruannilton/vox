static const uint ELEMENTS_PER_GROUP = 32;
// bit 0 = atlas R8 legado | bit 1 = triangulo arbitrario | bit 2 = icone RGBA8 Texture2DArray | bit 3 = atlas RGBA8 UI | bit 4 = atlas R8 texto | bit 5 = borda SDF | bit 6 = gradiente vertical | bit 7 = gradiente horizontal | bit 8 = sombra suave SDF
static const uint FLAG_TEXTURED      = 1u;
static const uint FLAG_TRIANGLE      = 2u;
static const uint FLAG_ICON_ARRAY    = 4u;
static const uint FLAG_UI_ATLAS      = 8u;
static const uint FLAG_TEXT_ATLAS    = 16u;
static const uint FLAG_BORDER        = 32u;
static const uint FLAG_GRADIENT_V    = 64u;
static const uint FLAG_GRADIENT_H    = 128u;
static const uint FLAG_SOFT_SHADOW   = 256u;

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
[[vk::binding(3, 0)]] Sampler2D                     ui_atlas;
[[vk::binding(4, 0)]] Sampler2D                     text_atlas;

struct VertexOut
{
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
    float2 local    : TEXCOORD1;
    nointerpolation uint element : TEXCOORD2;
};

static const uint UI_VERTICES_PER_ELEMENT = 6;
static const uint UI_QUAD_CORNERS[6] = { 0, 1, 2, 1, 3, 2 };

VertexOut ui_element_vertex(uint index, uint corner)
{
    UIElement e = elements[index];
    float2 unit = float2(corner & 1, corner >> 1);
    VertexOut v;
    v.element = index;
    float2 pixel;
    if ((e.flags & FLAG_TRIANGLE) != 0)
    {
        uint point = corner < 3 ? corner : 0;
        pixel   = point == 0 ? e.pos_size.xy : (point == 1 ? e.pos_size.zw : e.uv_rect.xy);
        v.uv    = float2(0.0, 0.0);
        v.local = float2(float((e.reserved >> (point * 8)) & 0xFFu) / 255.0, 0.0);
    }
    else
    {
        pixel   = e.pos_size.xy + unit * e.pos_size.zw;
        v.uv    = lerp(e.uv_rect.xy, e.uv_rect.zw, unit);
        v.local = (unit - 0.5) * e.pos_size.zw;
    }
    v.position = float4(pixel / pc.screen_size * 2.0 - 1.0, 0.0, 1.0);
    return v;
}

uint ui_element_corner(uint index, uint element_vertex)
{
    bool is_triangle = (elements[index].flags & FLAG_TRIANGLE) != 0;
    return is_triangle && element_vertex >= 3 ? 0 : UI_QUAD_CORNERS[element_vertex];
}

[shader("mesh")]
[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void build_ui_mesh(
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
        uint first_vertex = tid * 4;
        [ForceUnroll]
        for (uint corner = 0; corner < 4; corner++)
            verts[first_vertex + corner] = ui_element_vertex(index, corner);
        for (uint triangle_index = 0; triangle_index < 2; triangle_index++)
        {
            uint first_corner = triangle_index * 3;
            tris[tid * 2 + triangle_index] = first_vertex + uint3(
                ui_element_corner(index, first_corner),
                ui_element_corner(index, first_corner + 1),
                ui_element_corner(index, first_corner + 2));
        }
    }
}

[shader("vertex")]
VertexOut ui_shape_vertex(uint vertex_index : SV_VulkanVertexID)
{
    uint index = vertex_index / UI_VERTICES_PER_ELEMENT;
    return ui_element_vertex(index, ui_element_corner(index, vertex_index % UI_VERTICES_PER_ELEMENT));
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

float4 unpack_rgba8(uint packed)
{
    return float4(
        float((packed >>  0) & 0xFFu),
        float((packed >>  8) & 0xFFu),
        float((packed >> 16) & 0xFFu),
        float((packed >> 24) & 0xFFu)) / 255.0;
}

[shader("fragment")]
float4 frag_main(VertexOut v) : SV_Target0
{
    UIElement e = elements[v.element];

    float2 p = v.position.xy;
    if (p.x < e.clip_rect.x || p.y < e.clip_rect.y ||
        p.x >= e.clip_rect.z || p.y >= e.clip_rect.w)
        discard;

    float4 c = unpack_rgba8(e.color);

    if (pc.target_srgb != 0)
        c.rgb = srgb_to_linear(c.rgb);

    if ((e.flags & (FLAG_GRADIENT_V | FLAG_GRADIENT_H)) != 0)
    {
        float4 c_end = unpack_rgba8(e.reserved);
        if (pc.target_srgb != 0)
            c_end.rgb = srgb_to_linear(c_end.rgb);
        float2 size = max(e.pos_size.zw, float2(1.0, 1.0));
        float2 unit_uv = saturate(v.local / size + 0.5);
        float t = ((e.flags & FLAG_GRADIENT_H) != 0) ? unit_uv.x : unit_uv.y;
        c = lerp(c, c_end, t);
    }

    if ((e.flags & FLAG_ICON_ARRAY) != 0)
    {
        float4 texel = icon_array.SampleLevel(float3(v.uv, float(e.reserved)), 0);
        if (pc.target_srgb != 0)
            texel.rgb = srgb_to_linear(texel.rgb);
        return float4(c.rgb * texel.rgb, c.a * texel.a);
    }

    if ((e.flags & FLAG_UI_ATLAS) != 0)
    {
        float4 texel = ui_atlas.SampleLevel(v.uv, 0);
        if (pc.target_srgb != 0)
            texel.rgb = srgb_to_linear(texel.rgb);
        float coverage = 1.0;
        if (e.corner_radius > 0.0)
        {
            float2 half_size = e.pos_size.zw * 0.5;
            float  r = min(e.corner_radius, min(half_size.x, half_size.y));
            coverage *= saturate(0.5 - sd_rounded_box(v.local, half_size, r));
        }
        return float4(c.rgb * texel.rgb, c.a * texel.a * coverage);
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

        if ((e.flags & FLAG_TEXT_ATLAS) != 0)
            coverage *= text_atlas.SampleLevel(v.uv, 0).r;

        if ((e.flags & FLAG_SOFT_SHADOW) != 0)
        {
            float blur = float(e.reserved & 0xFFFFu) / 16.0;
            float2 half_size = max(e.pos_size.zw * 0.5 - blur, float2(0.0, 0.0));
            float r = min(e.corner_radius, min(half_size.x, half_size.y));
            float d = sd_rounded_box(v.local, half_size, r);
            coverage *= saturate(0.5 - d / max(blur, 1.0));
        }
        else if ((e.flags & FLAG_BORDER) != 0)
        {
            float border_width = float(e.reserved & 0xFFFFu) / 16.0;
            float2 half_size = e.pos_size.zw * 0.5;
            float r = min(e.corner_radius, min(half_size.x, half_size.y));
            float d = sd_rounded_box(v.local, half_size, r);
            float outer = saturate(0.5 - d);
            float inner = saturate(0.5 - (d + border_width));
            coverage *= saturate(outer - inner);
        }
        else if (e.corner_radius > 0.0)
        {
            float2 half_size = e.pos_size.zw * 0.5;
            float  r = min(e.corner_radius, min(half_size.x, half_size.y));
            coverage *= saturate(0.5 - sd_rounded_box(v.local, half_size, r));
        }
    }

    c.a *= coverage;
    return c;
}
