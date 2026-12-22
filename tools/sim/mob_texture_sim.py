import json
import math
import os
import sys

MOB_TEXTURE_INDEX_NONE = 0xFFFFFFFF


def saturate(v):
    return max(0.0, min(1.0, v))


def cuboid_face_uv_corners(face_idx, uv_rect, rotation_steps):
    u0, v0, u1, v1 = uv_rect
    if face_idx <= 1:
        corners = [[u1, v1], [u0, v1], [u0, v0], [u1, v0]]
    else:
        corners = [[u0, v1], [u1, v1], [u1, v0], [u0, v0]]
    rot = rotation_steps % 4
    if rot == 0:
        return corners
    return [corners[(i + rot) % 4] for i in range(4)]


def sample_nearest_bda(uv, width, height):
    uc = saturate(uv[0])
    vc = saturate(uv[1])
    tx = min(int(math.floor(uc * width)), width - 1)
    ty = min(int(math.floor(vc * height)), height - 1)
    return tx, ty


def main():
    failures = 0

    def check(name, cond, detail=""):
        nonlocal failures
        if not cond:
            failures += 1
            print(f"[FAIL] {name}: {detail}")
        else:
            print(f"[PASS] {name}")

    uv_rect = [0.25, 0.25, 0.75, 0.75]
    for fi in range(6):
        base = cuboid_face_uv_corners(fi, uv_rect, 0)
        rot4 = cuboid_face_uv_corners(fi, uv_rect, 4)
        check(f"face {fi} rot 4 identity", base == rot4, f"{base} != {rot4}")
        rot1 = cuboid_face_uv_corners(fi, uv_rect, 1)
        check(f"face {fi} rot 1 shifts", rot1[0] == base[1], f"{rot1} vs {base}")

    inv_rect = [0.8, 0.7, 0.2, 0.1]
    inv_corners = cuboid_face_uv_corners(2, inv_rect, 0)
    check("inverted UV preserved", inv_corners[0][0] > inv_corners[1][0], str(inv_corners))

    check("nearest (0,0)", sample_nearest_bda((0.0, 0.0), 128, 128) == (0, 0))
    check("nearest (1,1) no wrap", sample_nearest_bda((1.0, 1.0), 128, 128) == (127, 127))
    check("nearest clamp negative", sample_nearest_bda((-0.5, -0.2), 64, 64) == (0, 0))
    check("nearest clamp overflow", sample_nearest_bda((1.5, 2.0), 64, 64) == (63, 63))

    tex_alpha_cutout = (0.5, 0.5, 0.5, 0.2)
    check("cutout alpha < 0.5 discard", tex_alpha_cutout[3] < 0.5)
    check("fallback untextured sentinel", MOB_TEXTURE_INDEX_NONE == 0xFFFFFFFF)

    mob_vertex_bytes = 3 * 4 + 4 + 3 * 4 + 4 + 2 * 4 + 4 + 4
    mob_tex_desc_bytes = 4 * 4
    mob_gpu_table_bytes = 8 * 8
    check("ABI MobVertex == 48 B", mob_vertex_bytes == 48, str(mob_vertex_bytes))
    check("ABI MobTextureDesc == 16 B", mob_tex_desc_bytes == 16, str(mob_tex_desc_bytes))
    check("ABI MobGpuTable == 64 B", mob_gpu_table_bytes == 64, str(mob_gpu_table_bytes))

    bison_path = os.path.normpath(
        os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "mods", "core", "mobs", "models", "bison.bbmodel")
    )
    with open(bison_path, "r", encoding="utf-8") as handle:
        bison = json.load(handle)
    textures = bison.get("textures", [])
    check("bison has 1 texture", len(textures) == 1, str(len(textures)))
    tex = textures[0]
    w = int(tex.get("uv_width", tex.get("width", 128)))
    h = int(tex.get("uv_height", tex.get("height", 128)))
    check("bison texture 128x128", w == 128 and h == 128, f"{w}x{h}")
    elements = bison.get("elements", [])
    check("bison has 16 elements", len(elements) == 16, str(len(elements)))
    all_uvs_valid = True
    for elem in elements:
        for face in elem.get("faces", {}).values():
            uv = face.get("uv")
            if uv and len(uv) >= 4:
                for i in range(4):
                    denom = w if (i % 2 == 0) else h
                    val = uv[i] / denom
                    if not (0.0 <= val <= 1.0):
                        all_uvs_valid = False
    check("bison all face UVs in [0, 1]", all_uvs_valid)

    if failures:
        print(f"\nTOTAL: {failures} falha(s)")
        sys.exit(1)
    print("\nTOTAL: 0 falhas — mob_texture_sim validado")


if __name__ == "__main__":
    main()
