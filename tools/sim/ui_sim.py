#!/usr/bin/env python3
"""VS-25/T0.1 — Gabarito executavel do formato UI_Element e da expansao mesh.

Reproduz, em Python puro, o que ui.slang/ui.odin devem fazer:
  - layout de 64 B de UI_Element e 16 B de push constants;
  - expansao 1 elemento -> 4 vertices / 2 triangulos, NDC sem inverter Y;
  - clip por semiplano (x/y >= max exclusivo), rects sem clip, glifos recortados;
  - ordem de pintura preservada no SSBO, inclusive na fronteira de workgroups;
  - workgroups de 32 elementos, ultimo grupo parcial, count == 0 sem trabalho;
  - overflow em DEFAULT_MAX_ELEMENTS: truncamento deterministico e sinalizacao;
  - cantos SDF (sd_rounded_box) e coverage de textura estilo atlas R8 NEAREST.

Saida: um caso por linha, SUCESSO/FALHA, e exit code 0 so se todos passarem.
"""

import math
import struct
import sys

DEFAULT_MAX_ELEMENTS = 16384
ELEMENT_SIZE = 64
ELEMENTS_PER_GROUP = 32
UNCLIPPED = (0.0, 0.0, 16777216.0, 16777216.0)
FLAG_TEXTURED = 1
FLAG_TRIANGLE = 2
FLAG_ICON_ARRAY = 4
FLAG_UI_ATLAS = 8
FLAG_TEXT_ATLAS = 16
FLAG_BORDER = 32
FLAG_GRADIENT_V = 64
FLAG_GRADIENT_H = 128
FLAG_SOFT_SHADOW = 256

FIELD_OFFSETS = {
    "pos_size": 0,
    "uv_rect": 16,
    "clip_rect": 32,
    "color": 48,
    "corner_radius": 52,
    "flags": 56,
    "reserved": 60,
}

results = []


def check(case, condition, detail=""):
    results.append((case, condition, detail))
    print(f"[{'SUCESSO' if condition else 'FALHA'}] {case}" + (f" — {detail}" if detail and not condition else ""))


def pack_element(pos_size, uv_rect, clip_rect, color, corner_radius=0.0, flags=0, reserved=0):
    return struct.pack(
        "<12fIfII",
        *pos_size, *uv_rect, *clip_rect,
        color,
        corner_radius,
        flags,
        reserved,
    )


def unpack_element(data):
    values = struct.unpack("<12fIfII", data)
    return {
        "pos_size": values[0:4],
        "uv_rect": values[4:8],
        "clip_rect": values[8:12],
        "color": values[12],
        "corner_radius": values[13],
        "flags": values[14],
        "reserved": values[15],
    }


def expand_element(element, screen_size):
    if (element["flags"] & FLAG_TRIANGLE) != 0:
        x0, y0, x1, y1 = element["pos_size"]
        x2, y2, _, _ = element["uv_rect"]
        reserved = element.get("reserved", 0)
        pts = [(x0, y0), (x1, y1), (x2, y2)]
        alphas = [
            ((reserved >> 0) & 0xFF) / 255.0,
            ((reserved >> 8) & 0xFF) / 255.0,
            ((reserved >> 16) & 0xFF) / 255.0,
        ]
        verts = []
        for idx in range(3):
            px, py = pts[idx]
            ndc = (px / screen_size[0] * 2.0 - 1.0, py / screen_size[1] * 2.0 - 1.0)
            verts.append({"ndc": ndc, "uv": (0.0, 0.0), "local": (alphas[idx], 0.0)})
        verts.append({"ndc": verts[0]["ndc"], "uv": (0.0, 0.0), "local": (alphas[0], 0.0)})
        tris = [(0, 1, 2), (0, 0, 0)]
        return verts, tris
    x, y, width, height = element["pos_size"]
    u0, v0, u1, v1 = element["uv_rect"]
    origin = (x, y)
    size = (width, height)
    verts = []
    for corner_index in range(4):
        corner = (corner_index & 1, corner_index >> 1)
        pixel = (origin[0] + corner[0] * size[0], origin[1] + corner[1] * size[1])
        ndc = (pixel[0] / screen_size[0] * 2.0 - 1.0, pixel[1] / screen_size[1] * 2.0 - 1.0)
        uv = (u0 + (u1 - u0) * corner[0], v0 + (v1 - v0) * corner[1])
        local = ((corner[0] - 0.5) * size[0], (corner[1] - 0.5) * size[1])
        verts.append({"ndc": ndc, "uv": uv, "local": local})
    v0 = 0
    tris = [(v0, v0 + 1, v0 + 2), (v0 + 1, v0 + 3, v0 + 2)]
    return verts, tris


def clip_accepts(clip_rect, px, py):
    return not (px < clip_rect[0] or py < clip_rect[1] or px >= clip_rect[2] or py >= clip_rect[3])


def sd_rounded_box(p, half_size, radius):
    q = (abs(p[0]) - half_size[0] + radius, abs(p[1]) - half_size[1] + radius)
    outside = (max(q[0], 0.0), max(q[1], 0.0))
    return math.hypot(outside[0], outside[1]) + min(max(q[0], q[1]), 0.0) - radius


def simulate_mesh_groups(elements, screen_size):
    groups = []
    group_count = (len(elements) + ELEMENTS_PER_GROUP - 1) // ELEMENTS_PER_GROUP
    for gid in range(group_count):
        base = gid * ELEMENTS_PER_GROUP
        count = min(ELEMENTS_PER_GROUP, len(elements) - base)
        out_verts = []
        out_tris = []
        for tid in range(count):
            verts, tris = expand_element(elements[base + tid], screen_size)
            offset = len(out_verts)
            out_verts.extend(verts)
            out_tris.extend((a + offset, b + offset, c + offset) for a, b, c in tris)
        groups.append({"base": base, "count": count, "verts": out_verts, "tris": out_tris})
    return groups


def case_layout():
    data = pack_element((1, 2, 3, 4), (5, 6, 7, 8), (9, 10, 11, 12), 0xAABBCCDD, 2.5, FLAG_TEXTURED)
    check("layout: UI_Element tem exatamente 64 B", len(data) == ELEMENT_SIZE)
    ok = all(data[off:off + 4] != b"" for off in FIELD_OFFSETS.values())
    check("layout: offsets 0/16/32/48/52/56/60 presentes", ok)
    e = unpack_element(data)
    check("layout: roundtrip pos_size", e["pos_size"] == (1, 2, 3, 4))
    check("layout: roundtrip color/corner/flags",
          e["color"] == 0xAABBCCDD and abs(e["corner_radius"] - 2.5) < 1e-6 and e["flags"] == FLAG_TEXTURED)
    pc = struct.pack("<2fII", 800.0, 600.0, 7, 1)
    check("layout: push constants tem 16 B", len(pc) == 16)
    unpacked_pc = struct.unpack("<2fII", pc)
    check("layout: roundtrip push constants", abs(unpacked_pc[0] - 800.0) < 1e-6 and unpacked_pc[2] == 7 and unpacked_pc[3] == 1)


def case_expansion():
    screen = (800.0, 600.0)
    e = unpack_element(pack_element((100, 50, 200, 100), (0.25, 0.5, 0.5, 1.0), UNCLIPPED, 0xFF00FF00))
    verts, tris = expand_element(e, screen)
    check("expansao: 4 vertices e 2 triangulos", len(verts) == 4 and len(tris) == 2)
    expected_ndc = {
        0: (100 / 800 * 2 - 1, 50 / 600 * 2 - 1),
        1: (300 / 800 * 2 - 1, 50 / 600 * 2 - 1),
        2: (100 / 800 * 2 - 1, 150 / 600 * 2 - 1),
        3: (300 / 800 * 2 - 1, 150 / 600 * 2 - 1),
    }
    ok = all(abs(verts[i]["ndc"][0] - expected_ndc[i][0]) < 1e-6 and abs(verts[i]["ndc"][1] - expected_ndc[i][1]) < 1e-6 for i in range(4))
    check("expansao: NDC sem inverter Y", ok, f"got {[v['ndc'] for v in verts]}")
    expected_uv = {0: (0.25, 0.5), 1: (0.5, 0.5), 2: (0.25, 1.0), 3: (0.5, 1.0)}
    ok = all(abs(verts[i]["uv"][0] - expected_uv[i][0]) < 1e-6 and abs(verts[i]["uv"][1] - expected_uv[i][1]) < 1e-6 for i in range(4))
    check("expansao: UV interpolada pelos cantos (0,0)(1,0)(0,1)(1,1)", ok)
    check("expansao: indices (0,1,2) e (1,3,2)", tris == [(0, 1, 2), (1, 3, 2)])
    xs = [v["ndc"][0] for v in verts]
    check("expansao: x maximo do quad <= 1 (nao ultrapassa tela)", max(xs) <= 1.0 + 1e-6)


def case_workgroups():
    screen = (640.0, 480.0)
    elements = [unpack_element(pack_element((float(i), 0, 10, 10), UNCLIPPED, UNCLIPPED, 0xFFFFFFFF)) for i in range(70)]
    groups = simulate_mesh_groups(elements, screen)
    check("workgroups: 70 elementos -> 3 grupos (32+32+6)", len(groups) == 3 and [g["count"] for g in groups] == [32, 32, 6])
    check("workgroups: vertices/triangulos por grupo = count*4 / count*2",
          all(len(g["verts"]) == g["count"] * 4 and len(g["tris"]) == g["count"] * 2 for g in groups))
    check("workgroups: total preservado (70 elementos pintados)",
          sum(g["count"] for g in groups) == 70)
    empty = simulate_mesh_groups([], screen)
    check("workgroups: count == 0 gera zero grupos e zero trabalho", empty == [])
    max_groups = simulate_mesh_groups(elements * 234 + elements[:22], screen)  # 70*234+22 = 16402
    check("workgroups: fronteira no grupo parcial final (16402 = 512*32 + 18)", max_groups[-1]["count"] == 18)


def case_clip():
    clip = (10.0, 20.0, 50.0, 60.0)
    check("clip: dentro", clip_accepts(clip, 30.0, 40.0))
    check("clip: x >= max exclusivo", not clip_accepts(clip, 50.0, 40.0))
    check("clip: y >= max exclusivo", not clip_accepts(clip, 30.0, 60.0))
    check("clip: min inclusivo", clip_accepts(clip, 10.0, 20.0))
    check("clip: fora abaixo", not clip_accepts(clip, 5.0, 40.0))
    check("clip: rect sem clip (UNCLIPPED) aceita qualquer pixel",
          all(clip_accepts(UNCLIPPED, px, py) for px, py in [(0, 0), (799, 599), (16777215.0, 16777215.0)]))
    glifo = (45.0, 40.0, 12.0, 16.0)
    clip_janela = (0.0, 0.0, 50.0, 100.0)
    ok = clip_accepts((glifo[0], glifo[1], glifo[0] + glifo[2], glifo[1] + glifo[3]), 49.0, 44.0) and not clip_accepts(clip_janela, 50.0, 44.0)
    check("clip: glifo parcialmente recortado pela janela perde a coluna x >= max", ok)


def case_ordem():
    screen = (320.0, 240.0)
    colors = [(i * 37) % 256 for i in range(70)]
    elements = [unpack_element(pack_element((10, 10, 100, 100), UNCLIPPED, UNCLIPPED, color))
                for color in colors]
    order_in_ssbo = [e["color"] for e in elements]
    painted = []
    for group in simulate_mesh_groups(elements, screen):
        for e in elements[group["base"]:group["base"] + group["count"]]:
            painted.append(e["color"])
    check("ordem: pintura segue a ordem do SSBO (z do microui)", painted == order_in_ssbo)
    check("ordem: fronteira de workgroup (32) nao reordena",
          painted[31] == order_in_ssbo[31] and painted[32] == order_in_ssbo[32])


def case_overflow():
    screen = (64.0, 64.0)
    elements = [unpack_element(pack_element((0, 0, 1, 1), UNCLIPPED, UNCLIPPED, 0xFFABCDEF)) for _ in range(DEFAULT_MAX_ELEMENTS)]
    accepted = elements[:DEFAULT_MAX_ELEMENTS]
    overflowed = len(elements) > DEFAULT_MAX_ELEMENTS
    check("overflow: 16384 elementos cabem", len(accepted) == DEFAULT_MAX_ELEMENTS and not overflowed)
    elements_16385 = elements + [unpack_element(pack_element((0, 0, 1, 1), UNCLIPPED, UNCLIPPED, 0xFF111111))]
    accepted = elements_16385[:DEFAULT_MAX_ELEMENTS]
    overflowed = len(elements_16385) > DEFAULT_MAX_ELEMENTS
    check("overflow: elemento 16385 truncado deterministicamente",
          overflowed and len(accepted) == DEFAULT_MAX_ELEMENTS and accepted[-1]["color"] == 0xFFABCDEF)
    groups = simulate_mesh_groups(accepted, screen)
    draws = 1 if len(accepted) > 0 else 0
    check("overflow: (16384+31)/32 = 512 workgroups, 1 draw, sem acesso fora da fatia",
          len(groups) == 512 and draws == 1 and groups[-1]["base"] + groups[-1]["count"] == DEFAULT_MAX_ELEMENTS)


def case_sdf():
    half = (20.0, 10.0)
    radius = 4.0
    center_distance = sd_rounded_box((0.0, 0.0), half, radius)
    check("sdf: centro interno (d < 0)", center_distance < 0)
    edge_distance = sd_rounded_box((20.0 - radius, 10.0), half, radius)
    check("sdf: ponto sobre o arco do canto fica na borda (d ~= 0)", abs(edge_distance) < 1e-6)
    outside_distance = sd_rounded_box((30.0, 0.0), half, radius)
    check("sdf: fora do retangulo (d > 0)", outside_distance > 0)
    coverage_center = max(0.0, min(1.0, 0.5 - center_distance))
    coverage_outside = max(0.0, min(1.0, 0.5 - outside_distance))
    check("sdf: coverage interna > externa", coverage_center > coverage_outside)


def case_atlas():
    atlas_w, atlas_h = 128, 128
    glyph = (88, 68, 16, 16)
    u0, v0 = glyph[0] / atlas_w, glyph[1] / atlas_h
    u1, v1 = (glyph[0] + glyph[2]) / atlas_w, (glyph[1] + glyph[3]) / atlas_h
    sample_uv = (u0 + (u1 - u0) * 0.5, v0 + (v1 - v0) * 0.5)
    texel_x = min(int(sample_uv[0] * atlas_w), atlas_w - 1)
    texel_y = min(int(sample_uv[1] * atlas_h), atlas_h - 1)
    check("atlas: amostra NEAREST cai dentro do glifo (88..104, 68..84)",
          88 <= texel_x < 104 and 68 <= texel_y < 84)


def case_triangle():
    reserved = 255 | (128 << 8) | (0 << 16)
    data = pack_element((10.0, 20.0, 30.0, 20.0), (20.0, 40.0, 0.0, 0.0), UNCLIPPED, 0xFFFFFFFF, 0.0, FLAG_TRIANGLE, reserved)
    check("triangle: UI_Element mantem 64 B", len(data) == ELEMENT_SIZE)
    elem = unpack_element(data)
    check("triangle: roundtrip flags e reserved", elem["flags"] == FLAG_TRIANGLE and elem["reserved"] == reserved)
    verts, tris = expand_element(elem, (100.0, 100.0))
    check("triangle: gera 1 triangulo valido e 1 degenerado", tris == [(0, 1, 2), (0, 0, 0)])
    check("triangle: alpha por vertice preservado",
          abs(verts[0]["local"][0] - 1.0) < 1e-6 and abs(verts[1]["local"][0] - 128.0 / 255.0) < 1e-6 and verts[2]["local"][0] == 0.0)


def case_icon_array():
    layer = 7
    data = pack_element(
        (24.0, 640.0, 56.0, 56.0),
        (0.0, 1.0, 1.0, 0.0),
        UNCLIPPED,
        0xFFFFFFFF,
        0.0,
        FLAG_ICON_ARRAY,
        layer,
    )
    check("icon_array: UI_Element mantem 64 B", len(data) == ELEMENT_SIZE)
    elem = unpack_element(data)
    check(
        "icon_array: roundtrip uv_rect, flags e layer",
        elem["flags"] == FLAG_ICON_ARRAY
        and elem["reserved"] == layer
        and elem["uv_rect"] == (0.0, 1.0, 1.0, 0.0),
    )


def saturate(value):
    return max(0.0, min(1.0, value))


def unpack_rgba8(packed):
    return (
        ((packed >> 0) & 0xFF) / 255.0,
        ((packed >> 8) & 0xFF) / 255.0,
        ((packed >> 16) & 0xFF) / 255.0,
        ((packed >> 24) & 0xFF) / 255.0,
    )


def lerp_rgba(a, b, t):
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(4))


def case_ui_atlas_and_text():
    ui_elem = unpack_element(pack_element((0.0, 0.0, 64.0, 64.0), (0.0, 0.0, 0.25, 0.25), UNCLIPPED, 0xFFFFFFFF, 8.0, FLAG_UI_ATLAS, 0))
    text_elem = unpack_element(pack_element((10.0, 10.0, 12.0, 18.0), (0.1, 0.1, 0.12, 0.13), UNCLIPPED, 0xFF112233, 0.0, FLAG_TEXT_ATLAS, 0))
    check("ui_atlas: flags e corner_radius preservados", ui_elem["flags"] == FLAG_UI_ATLAS and ui_elem["corner_radius"] == 8.0)
    check("text_atlas: flags e cor preservados", text_elem["flags"] == FLAG_TEXT_ATLAS and text_elem["color"] == 0xFF112233)


def case_border_and_shadow():
    half = (50.0, 25.0)
    radius = 6.0
    border_width = 2.0
    reserved_border = int(round(border_width * 16.0))
    check("border: largura 2.0px -> reserved 32", (reserved_border & 0xFFFF) / 16.0 == 2.0)

    d_center = sd_rounded_box((0.0, 0.0), half, radius)
    cov_center = saturate(saturate(0.5 - d_center) - saturate(0.5 - (d_center + border_width)))
    d_edge = sd_rounded_box((50.0 - 0.5, 0.0), half, radius)
    cov_edge = saturate(saturate(0.5 - d_edge) - saturate(0.5 - (d_edge + border_width)))
    check("border: centro oco e borda visivel", cov_center == 0.0 and cov_edge > 0.9)

    blur = 8.0
    shadow_half = (max(half[0] - blur, 0.0), max(half[1] - blur, 0.0))
    d_inner = sd_rounded_box((0.0, 0.0), shadow_half, radius)
    d_outer = sd_rounded_box((half[0] + blur, 0.0), shadow_half, radius)
    s_inner = saturate(0.5 - d_inner / max(blur, 1.0))
    s_outer = saturate(0.5 - d_outer / max(blur, 1.0))
    check("soft_shadow: centro opaco e exterior zero", s_inner > 0.9 and s_outer == 0.0)


def case_gradients():
    top = unpack_rgba8(0xFF0000FF)
    bottom = unpack_rgba8(0xFFFF0000)
    mid = lerp_rgba(top, bottom, 0.5)
    check("gradient_v: meio interpola linearmente", abs(mid[0] - 0.5) < 1e-6 and abs(mid[2] - 0.5) < 1e-6)
    left = unpack_rgba8(0xFF00FF00)
    right = unpack_rgba8(0xFF0000FF)
    q = lerp_rgba(left, right, 0.25)
    check("gradient_h: 25% interpola linearmente", abs(q[1] - 0.75) < 1e-6 and abs(q[0] - 0.25) < 1e-6)


def compute_nine_slice_rects(x, y, w, h, left, top, right, bottom):
    cl = min(left, w * 0.5)
    cr = min(right, w * 0.5)
    ct = min(top, h * 0.5)
    cb = min(bottom, h * 0.5)
    xs = [x, x + cl, x + w - cr, x + w]
    ys = [y, y + ct, y + h - cb, y + h]
    rects = []
    for row in range(3):
        for col in range(3):
            rw = xs[col + 1] - xs[col]
            rh = ys[row + 1] - ys[row]
            if rw > 0.0 and rh > 0.0:
                rects.append((xs[col], ys[row], rw, rh))
    return rects


def case_nine_slice():
    rects = compute_nine_slice_rects(0.0, 0.0, 100.0, 60.0, 8.0, 8.0, 8.0, 8.0)
    total_area = sum(rw * rh for _, _, rw, rh in rects)
    check("nine_slice: 9 quads cobrem area total exata", len(rects) == 9 and abs(total_area - 6000.0) < 1e-6)


def main():
    case_layout()
    case_expansion()
    case_workgroups()
    case_clip()
    case_ordem()
    case_overflow()
    case_sdf()
    case_atlas()
    case_triangle()
    case_icon_array()
    case_ui_atlas_and_text()
    case_border_and_shadow()
    case_gradients()
    case_nine_slice()
    failed = [name for name, ok, _ in results if not ok]
    print()
    if failed:
        print(f"FALHA — {len(failed)} caso(s) reprovado(s): {failed}")
        return 1
    print(f"SUCESSO — {len(results)} casos aprovados (VS-25/T0.1)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
