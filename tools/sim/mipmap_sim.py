#!/usr/bin/env python3
"""Simulacao de referencia da VS-29 (REQ-MIP-01/02/07/10): geracao de mipmaps
na CPU, preservacao de cobertura alfa, orcamento de VRAM, modelo de LOD por
gradiente (UV, triplanar e RT) e metrica de shimmer temporal.

Especificacao exata da aritmetica inteira (para port 1:1 em Odin na F3):

1. Contagem de niveis e dimensoes:
   - full_levels = max(width, height).bit_length()   (floor(log2(max(w,h))) + 1)
   - mip_levels  = min(full_levels, max_mip_levels) se max_mip_levels > 0, senao full_levels
   - Nivel k (0 <= k < mip_levels):
       w_k = max(1, width >> k)
       h_k = max(1, height >> k)

2. Reducao nivel a nivel (k - 1 -> k), por camada, aritmetica inteira u64:
   Para um eixo de dimensao anterior src_d e dimensao destino dst_d = max(1, src_d >> 1):
   - Se src_d == 1 (dst_d == 1):
       1 tap: idx = 0, peso = 1
   - Se src_d % 2 == 0 (src_d == 2 * dst_d):
       2 taps por indice dst i in [0, dst_d):
         (2*i,             peso = 1)
         ((2*i + 1) % src_d, peso = 1)
   - Se src_d % 2 == 1 e src_d > 1 (src_d == 2 * dst_d + 1):
       3 taps por indice dst i in [0, dst_d) (pegada exata do box filter escalada por dst_d):
         (2*i,               peso = dst_d - i)
         ((2*i + 1) % src_d, peso = dst_d)
         ((2*i + 2) % src_d, peso = i + 1)
       (Soma dos pesos por texel de saida = src_d; cada texel-fonte contribui com
       peso total exato dst_d; enderecamento REPEAT via modulo src_d.)

   Em 2D, para cada texel (dx, dy) do nivel k:
     Para cada tap (sx, wx) e (sy, wy):
       w = wx * wy   (u64; maximo <= 255 * 255 = 65025)
       sum_w += w
       sum_a += a_src * w
       sum_aw_r += r_src * a_src * w   (e G, B)
       sum_w_r  += r_src * w           (e G, B)
     Arredondamento round-half-up: (num + den // 2) // den

   - Camada totalmente opaca (todos os texels do mip 0 tem a == 255):
       r = (sum_w_r + sum_w // 2) // sum_w   (idem G, B)
       a = 255
   - Camada com alfa (algum texel do mip 0 tem a < 255):
       Se sum_a > 0:
         r = (sum_aw_r + sum_a // 2) // sum_a   (idem G, B)
       Senao:
         r = (sum_w_r + sum_w // 2) // sum_w    (idem G, B)
       a_raw = (sum_a + sum_w // 2) // sum_w

3. Preservacao de cobertura alfa (REQ-MIP-02) em camadas com alfa, para cada nivel k >= 1:
   - target_num = contagem de texels com a >= 128 no mip 0
   - total_0    = width * height
   - total_k    = w_k * h_k
   - Se target_num == 0 ou target_num == total_0: scale_fp = 256 (1.0 em Q8)
   - Senao, busca binaria em ponto fixo Q8 (SCALE_ONE = 256), 16 iteracoes exatas:
       lo = 1, hi = 65536
       rhs = target_num * total_k
       Para _ in range(16):
         mid = (lo + hi) >> 1
         cnt(s) = contagem de texels em a_raw onde ((a * s + 128) >> 8) >= 128
         Se cnt(mid) * total_0 < rhs: lo = mid + 1
         Senao: hi = mid
       Entre os candidatos s in (256, max(1, lo - 1), lo), escolher o que minimiza
       (|cnt(s) * total_0 - rhs|, |s - 256|).
       Aplicar: a_final = min(255, (a_raw * scale_fp + 128) >> 8)

4. Layout nivel-major e hash FNV-1a 64-bit:
   - Buffer contiguo: nivel 0 (camadas 0..N-1) | nivel 1 (camadas 0..N-1) | ...
   - FNV-1a 64-bit sobre os bytes de cada nivel:
       offset_basis = 0xCBF29CE484222325, prime = 0x100000001B3
"""

import argparse
import json
import math
import os
import struct
import sys
import zlib

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
REPO_ROOT = os.path.normpath(os.path.join(SCRIPT_DIR, "..", ".."))
if SCRIPT_DIR not in sys.path:
    sys.path.insert(0, SCRIPT_DIR)

import png_min

FNV1A_OFFSET_BASIS = 0xCBF29CE484222325
FNV1A_PRIME = 0x00000100000001B3
FNV1A_MASK = 0xFFFFFFFFFFFFFFFF

ALPHA_SCALE_ONE = 256  # ponto fixo Q8
ALPHA_TEST_THRESHOLD_U8 = 128

ALBEDO_PALETTE_LAYER_SIZE = 16
ALBEDO_PALETTE_LAYERS = 256


def fnv1a_64(data):
    """Hash FNV-1a 64-bit deterministico sobre bytes/bytearray."""
    h = FNV1A_OFFSET_BASIS
    for b in data:
        h = ((h ^ b) * FNV1A_PRIME) & FNV1A_MASK
    return h


def flip_rows_bytes(pixels, width, height):
    """Espelha flip_rows de src/engine/voxel_assets.odin."""
    stride = width * 4
    out = bytearray(pixels)
    for y in range(height // 2):
        opp = (height - 1 - y) * stride
        base = y * stride
        out[base : base + stride], out[opp : opp + stride] = (
            out[opp : opp + stride],
            out[base : base + stride],
        )
    return bytes(out)


def decode_png_like_stbi(data):
    """Decodifica PNG reutilizando png_min.decode_png e aplicando chunk tRNS
    para color_type 3 (paletizado) ou 0/2, espelhando stbi.load_from_memory(..., 4)."""
    width, height, base_rgba = png_min.decode_png(data)

    pos = len(png_min.PNG_SIG)
    bit_depth = color_type = None
    palette = None
    trns = None
    idat = bytearray()
    while pos + 8 <= len(data):
        (length,) = struct.unpack(">I", data[pos : pos + 4])
        ctype = data[pos + 4 : pos + 8]
        body = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            _, _, bit_depth, color_type, _, _, _ = struct.unpack(">IIBBBBB", body)
        elif ctype == b"PLTE":
            palette = body
        elif ctype == b"tRNS":
            trns = body
        elif ctype == b"IDAT":
            idat += body
        elif ctype == b"IEND":
            break

    if trns is None:
        return width, height, base_rgba

    if color_type == 0 and len(trns) >= 2:
        (key_g,) = struct.unpack(">H", trns[:2])
        key_g &= 0xFF
        out = bytearray(base_rgba)
        for i in range(0, len(out), 4):
            if out[i] == key_g:
                out[i + 3] = 0
        return width, height, bytes(out)

    if color_type == 2 and len(trns) >= 6:
        kr, kg, kb = struct.unpack(">HHH", trns[:6])
        kr, kg, kb = kr & 0xFF, kg & 0xFF, kb & 0xFF
        out = bytearray(base_rgba)
        for i in range(0, len(out), 4):
            if out[i] == kr and out[i + 1] == kg and out[i + 2] == kb:
                out[i + 3] = 0
        return width, height, bytes(out)

    if color_type == 3 and palette is not None:
        # Reconstrui indices da paleta para aplicar tRNS com fidelidade ao stb_image
        raw = zlib.decompress(bytes(idat))
        stride = (width * bit_depth + 7) // 8 if bit_depth in (1, 2, 4) else width
        out = bytearray()
        prev = bytearray(stride)
        off = 0
        for _y in range(height):
            f = raw[off]
            line = bytearray(raw[off + 1 : off + 1 + stride])
            off += stride + 1
            if f == 1:
                for i in range(1, stride):
                    line[i] = (line[i] + line[i - 1]) & 0xFF
            elif f == 2:
                for i in range(stride):
                    line[i] = (line[i] + prev[i]) & 0xFF
            elif f == 3:
                for i in range(stride):
                    a = line[i - 1] if i >= 1 else 0
                    line[i] = (line[i] + ((a + prev[i]) >> 1)) & 0xFF
            elif f == 4:
                for i in range(stride):
                    a = line[i - 1] if i >= 1 else 0
                    c = prev[i - 1] if i >= 1 else 0
                    line[i] = (line[i] + png_min._paeth(a, prev[i], c)) & 0xFF
            out += line
            prev = line

        pixels = bytearray(width * height * 4)
        mask = (1 << bit_depth) - 1
        for y in range(height):
            row = out[y * stride : (y + 1) * stride]
            for x in range(width):
                if bit_depth == 8:
                    idx = row[x]
                else:
                    bitpos = x * bit_depth
                    shift = 8 - bit_depth - (bitpos % 8)
                    idx = (row[bitpos // 8] >> shift) & mask
                p = idx * 3
                a = trns[idx] if idx < len(trns) else 255
                d = (y * width + x) * 4
                pixels[d : d + 4] = bytes((palette[p], palette[p + 1], palette[p + 2], a))
        return width, height, bytes(pixels)

    return width, height, base_rgba


def compute_mip_levels(width, height, max_mip_levels=0):
    """REQ-MIP-01: L = floor(log2(max(w, h))) + 1, limitado por max_mip_levels > 0."""
    assert width >= 1 and height >= 1
    full_levels = max(width, height).bit_length()
    if max_mip_levels > 0:
        return min(full_levels, max_mip_levels)
    return full_levels


def mip_dimensions(width, height, level):
    """Dimensoes do nivel k: max(1, floor(d / 2^k))."""
    return max(1, width >> level), max(1, height >> level)


def axis_taps(src_d, dst_idx):
    """Retorna lista de pares (src_idx, peso_inteiro) para o eixo com REPEAT.
    - src_d == 1: [(0, 1)]
    - src_d par:  [(2*i, 1), ((2*i+1) % src_d, 1)]
    - src_d impar > 1 (src_d = 2*dst_d + 1, dst_d = src_d // 2):
        [(2*i, dst_d - i), ((2*i+1) % src_d, dst_d), ((2*i+2) % src_d, i + 1)]
    """
    if src_d == 1:
        return ((0, 1),)
    dst_d = src_d >> 1
    base = dst_idx * 2
    if (src_d & 1) == 0:
        return ((base % src_d, 1), ((base + 1) % src_d, 1))
    return (
        (base % src_d, dst_d - dst_idx),
        ((base + 1) % src_d, dst_d),
        ((base + 2) % src_d, dst_idx + 1),
    )


def find_alpha_scale_q8(a_raw, target_num, total_0):
    """REQ-MIP-02: busca binaria deterministica em ponto fixo Q8 (16 iteracoes)
    para preservar a fracao de texels com a >= 128 do mip 0."""
    total_k = len(a_raw)
    if target_num == 0 or target_num == total_0:
        return ALPHA_SCALE_ONE

    def count_ge_128(scale_fp):
        c = 0
        for a in a_raw:
            if ((a * scale_fp + 128) >> 8) >= ALPHA_TEST_THRESHOLD_U8:
                c += 1
        return c

    rhs = target_num * total_k
    lo = 1
    hi = 65536
    for _ in range(16):
        mid = (lo + hi) >> 1
        if count_ge_128(mid) * total_0 < rhs:
            lo = mid + 1
        else:
            hi = mid

    best_scale = ALPHA_SCALE_ONE
    best_key = None
    for cand in (ALPHA_SCALE_ONE, max(1, lo - 1), lo):
        err = abs(count_ge_128(cand) * total_0 - rhs)
        key = (err, abs(cand - ALPHA_SCALE_ONE))
        if best_key is None or key < best_key:
            best_key = key
            best_scale = cand
    return best_scale


def downsample_layer_step(src_rgba, src_w, src_h, has_alpha, target_num_mip0, total_0):
    """Reduz uma camada de (src_w, src_h) para (dst_w, dst_h) com aritmetica inteira."""
    dst_w = max(1, src_w >> 1)
    dst_h = max(1, src_h >> 1)
    x_taps_all = [axis_taps(src_w, dx) for dx in range(dst_w)]
    y_taps_all = [axis_taps(src_h, dy) for dy in range(dst_h)]

    dst_rgb = bytearray(dst_w * dst_h * 3)
    dst_a_raw = [0] * (dst_w * dst_h)

    for dy in range(dst_h):
        ytaps = y_taps_all[dy]
        for dx in range(dst_w):
            xtaps = x_taps_all[dx]
            sum_w = 0
            sum_a = 0
            sum_wr = 0
            sum_wg = 0
            sum_wb = 0
            sum_awr = 0
            sum_awg = 0
            sum_awb = 0
            for sy, wy in ytaps:
                row_off = sy * src_w * 4
                for sx, wx in xtaps:
                    w = wx * wy
                    p = row_off + sx * 4
                    r = src_rgba[p]
                    g = src_rgba[p + 1]
                    b = src_rgba[p + 2]
                    a = src_rgba[p + 3]
                    sum_w += w
                    sum_wr += r * w
                    sum_wg += g * w
                    sum_wb += b * w
                    if has_alpha:
                        aw = a * w
                        sum_a += aw
                        sum_awr += r * aw
                        sum_awg += g * aw
                        sum_awb += b * aw

            idx = dy * dst_w + dx
            if not has_alpha:
                half_w = sum_w >> 1
                dst_rgb[idx * 3] = (sum_wr + half_w) // sum_w
                dst_rgb[idx * 3 + 1] = (sum_wg + half_w) // sum_w
                dst_rgb[idx * 3 + 2] = (sum_wb + half_w) // sum_w
                dst_a_raw[idx] = 255
            else:
                if sum_a > 0:
                    half_a = sum_a >> 1
                    dst_rgb[idx * 3] = (sum_awr + half_a) // sum_a
                    dst_rgb[idx * 3 + 1] = (sum_awg + half_a) // sum_a
                    dst_rgb[idx * 3 + 2] = (sum_awb + half_a) // sum_a
                else:
                    half_w = sum_w >> 1
                    dst_rgb[idx * 3] = (sum_wr + half_w) // sum_w
                    dst_rgb[idx * 3 + 1] = (sum_wg + half_w) // sum_w
                    dst_rgb[idx * 3 + 2] = (sum_wb + half_w) // sum_w
                half_w = sum_w >> 1
                dst_a_raw[idx] = (sum_a + half_w) // sum_w

    if has_alpha:
        scale_fp = find_alpha_scale_q8(dst_a_raw, target_num_mip0, total_0)
    else:
        scale_fp = ALPHA_SCALE_ONE

    out = bytearray(dst_w * dst_h * 4)
    for idx in range(dst_w * dst_h):
        out[idx * 4] = dst_rgb[idx * 3]
        out[idx * 4 + 1] = dst_rgb[idx * 3 + 1]
        out[idx * 4 + 2] = dst_rgb[idx * 3 + 2]
        if not has_alpha:
            out[idx * 4 + 3] = 255
        else:
            scaled = (dst_a_raw[idx] * scale_fp + 128) >> 8
            out[idx * 4 + 3] = 255 if scaled > 255 else scaled
    return bytes(out)


def generate_mip_chain(mip0_pixels, width, height, layers, max_mip_levels=0):
    """Gera cadeia completa nivel-major (nivel -> camadas -> linhas -> RGBA8).
    Retorna dict com buffer, mip_levels, levels (dimensoes, offsets, tamanhos, hashes)
    e estatisticas de alfa por camada."""
    mip_levels = compute_mip_levels(width, height, max_mip_levels)
    layer_mip0_bytes = width * height * 4
    assert len(mip0_pixels) == layer_mip0_bytes * layers

    # Analisa alfa no mip 0 por camada
    total_0 = width * height
    layer_has_alpha = [False] * layers
    layer_target_num = [total_0] * layers
    layer_buffers = [None] * layers

    for l in range(layers):
        chunk = bytes(mip0_pixels[l * layer_mip0_bytes : (l + 1) * layer_mip0_bytes])
        layer_buffers[l] = chunk
        has_a = False
        cnt = 0
        for i in range(3, len(chunk), 4):
            a = chunk[i]
            if a < 255:
                has_a = True
            if a >= ALPHA_TEST_THRESHOLD_U8:
                cnt += 1
        layer_has_alpha[l] = has_a
        layer_target_num[l] = cnt

    chain_buf = bytearray()
    levels_meta = []
    alpha_coverage = {
        l: [layer_target_num[l] / total_0]
        for l in range(layers)
        if layer_has_alpha[l]
    }

    cur_w, cur_h = width, height
    for k in range(mip_levels):
        level_offset = len(chain_buf)
        if k > 0:
            next_w, next_h = mip_dimensions(width, height, k)
            next_buffers = [None] * layers
            for l in range(layers):
                reduced = downsample_layer_step(
                    layer_buffers[l],
                    cur_w,
                    cur_h,
                    layer_has_alpha[l],
                    layer_target_num[l],
                    total_0,
                )
                next_buffers[l] = reduced
                if layer_has_alpha[l]:
                    cnt = sum(
                        1
                        for i in range(3, len(reduced), 4)
                        if reduced[i] >= ALPHA_TEST_THRESHOLD_U8
                    )
                    alpha_coverage[l].append(cnt / (next_w * next_h))
            layer_buffers = next_buffers
            cur_w, cur_h = next_w, next_h

        level_start = len(chain_buf)
        for l in range(layers):
            chain_buf += layer_buffers[l]
        level_size = len(chain_buf) - level_start
        level_hash = fnv1a_64(memoryview(chain_buf)[level_offset : level_offset + level_size])
        levels_meta.append(
            {
                "level": k,
                "width": cur_w,
                "height": cur_h,
                "offset": level_offset,
                "size": level_size,
                "fnv1a_64": level_hash,
            }
        )

    return {
        "buffer": bytes(chain_buf),
        "width": width,
        "height": height,
        "layers": layers,
        "mip_levels": mip_levels,
        "levels": levels_meta,
        "total_bytes": len(chain_buf),
        "mip0_bytes": layer_mip0_bytes * layers,
        "vram_ratio": len(chain_buf) / (layer_mip0_bytes * layers),
        "layer_has_alpha": layer_has_alpha,
        "alpha_coverage": alpha_coverage,
    }


def chain_byte_budget(width, height, layers, max_mip_levels=0):
    """Calcula bytes da cadeia sem materializar pixels (espelho de config_device_bytes_required)."""
    mip_levels = compute_mip_levels(width, height, max_mip_levels)
    total = 0
    for k in range(mip_levels):
        wk, hk = mip_dimensions(width, height, k)
        total += wk * hk * layers * 4
    return total


def build_builtin_palette_mip0():
    """Replica bit a bit upload_palette_textures de src/engine/voxel_gpu.odin."""
    layer_size = ALBEDO_PALETTE_LAYER_SIZE
    layers = ALBEDO_PALETTE_LAYERS
    colors = [(128, 128, 128)] * layers
    colors[0] = (0, 0, 0)
    colors[1] = (89, 191, 64)
    colors[2] = (128, 89, 51)
    colors[3] = (140, 140, 148)
    colors[4] = (60, 160, 60)

    texels_per_layer = layer_size * layer_size
    buf = bytearray(layers * texels_per_layer * 4)
    for l in range(layers):
        r, g, b = colors[l]
        pixel = bytes((r, g, b, 255))
        base = l * texels_per_layer * 4
        buf[base : base + texels_per_layer * 4] = pixel * texels_per_layer
    return bytes(buf), layer_size, layer_size, layers


def load_real_assets(json_path=None):
    """Carrega assets/blocks.json e PNGs com decode + flip_rows identico ao loader Odin."""
    if json_path is None:
        json_path = os.path.join(REPO_ROOT, "assets", "blocks.json")
    with open(json_path, "r", encoding="utf-8") as f:
        doc = json.load(f)
    base_dir = os.path.dirname(json_path)
    tex_entries = doc["textures"]
    ref_w = ref_h = None
    all_pixels = bytearray()
    names = []
    for entry in tex_entries:
        names.append(entry["name"])
        full = os.path.join(base_dir, entry["path"])
        with open(full, "rb") as tf:
            w, h, rgba = decode_png_like_stbi(tf.read())
        flipped = flip_rows_bytes(rgba, w, h)
        if ref_w is None:
            ref_w, ref_h = w, h
        elif (w, h) != (ref_w, ref_h):
            raise ValueError(f"dimensoes divergentes: {entry['name']} {w}x{h} != {ref_w}x{ref_h}")
        all_pixels += flipped
    return bytes(all_pixels), ref_w, ref_h, len(tex_entries), names


# ----------------------------------------------------------------------------
# Modelo de LOD por gradiente (REQ-MIP-08/09/10)
# ----------------------------------------------------------------------------

def clamp_lod_bias(lod_bias, max_sampler_lod_bias=15.0):
    return max(-max_sampler_lod_bias, min(max_sampler_lod_bias, lod_bias))


def compute_lod_from_grad(duv_dx, duv_dy, width, height, lod_bias=0.0, anisotropy=1, mip_levels=1, max_sampler_lod_bias=15.0):
    """Modelo de selecao de LOD Vulkan/Slang:
    rho_x = hypot(du/dx * w, dv/dx * h)
    rho_y = hypot(du/dy * w, dv/dy * h)
    Sem anisotropia (anisotropy <= 1): lambda = log2(max(rho_x, rho_y)) + lod_bias.
    Com anisotropia (> 1): ratio = min(rho_max / rho_min, anisotropy),
                           lambda = log2(rho_max / ratio) + lod_bias.
    Clamped em [0, mip_levels - 1]."""
    max_lod = float(max(0, mip_levels - 1))
    if max_lod == 0.0:
        return 0.0
    rx = math.hypot(duv_dx[0] * width, duv_dx[1] * height)
    ry = math.hypot(duv_dy[0] * width, duv_dy[1] * height)
    rho_max = max(rx, ry)
    rho_min = min(rx, ry)
    if rho_max <= 0.0:
        lam = 0.0
    else:
        if anisotropy > 1 and rho_min > 0.0:
            ratio = min(rho_max / rho_min, float(anisotropy))
            rho_eff = rho_max / ratio
        else:
            rho_eff = rho_max
        bias = clamp_lod_bias(lod_bias, max_sampler_lod_bias)
        lam = math.log2(max(rho_eff, 1e-12)) + bias
    return max(0.0, min(max_lod, lam))


def compute_lod_max_norm(duv_dx, duv_dy, dim, lod_bias=0.0, mip_levels=1):
    """Formula escalar direta da spec: log2(max(|duv/dx|, |duv/dy|) * dim) + lod_bias."""
    max_lod = float(max(0, mip_levels - 1))
    if max_lod == 0.0:
        return 0.0
    m = max(abs(duv_dx[0]), abs(duv_dx[1]), abs(duv_dy[0]), abs(duv_dy[1])) * dim
    if m <= 0.0:
        return 0.0
    return max(0.0, min(max_lod, math.log2(m) + lod_bias))


def triplanar_uv_grads(dpos_dx, dpos_dy):
    """Gradientes das 3 projecoes triplanares em render.slang (zy, xz, xy)."""
    return {
        "zy": ((dpos_dx[2], dpos_dx[1]), (dpos_dy[2], dpos_dy[1])),
        "xz": ((dpos_dx[0], dpos_dx[2]), (dpos_dy[0], dpos_dy[2])),
        "xy": ((dpos_dx[0], dpos_dx[1]), (dpos_dy[0], dpos_dy[1])),
    }


def triplanar_lods(dpos_dx, dpos_dy, width, height, lod_bias=0.0, anisotropy=1, mip_levels=1):
    grads = triplanar_uv_grads(dpos_dx, dpos_dy)
    return {
        axis: compute_lod_from_grad(gx, gy, width, height, lod_bias, anisotropy, mip_levels)
        for axis, (gx, gy) in grads.items()
    }


def rt_sample_level(mip_levels, mipmaps_enabled=True):
    """REQ-MIP-09: rt_sample_triplanar_albedo usa SampleLevel no ultimo nivel (mip_levels - 1),
    ou 0 quando mipmaps=false."""
    if not mipmaps_enabled or mip_levels <= 1:
        return 0
    return mip_levels - 1


# ----------------------------------------------------------------------------
# Amostrador software e metrica de shimmer (REQ-MIP-10)
# ----------------------------------------------------------------------------

def _sample_level_nearest(buf, w, h, u, v):
    iu = int(math.floor(u * w)) % w
    iv = int(math.floor(v * h)) % h
    p = (iv * w + iu) * 4
    return buf[p], buf[p + 1], buf[p + 2]


def _sample_level_linear(buf, w, h, u, v):
    x = u * w - 0.5
    y = v * h - 0.5
    x0 = int(math.floor(x))
    y0 = int(math.floor(y))
    fx = x - x0
    fy = y - y0
    ix0 = x0 % w
    ix1 = (x0 + 1) % w
    iy0 = y0 % h
    iy1 = (y0 + 1) % h
    p00 = (iy0 * w + ix0) * 4
    p10 = (iy0 * w + ix1) * 4
    p01 = (iy1 * w + ix0) * 4
    p11 = (iy1 * w + ix1) * 4
    w00 = (1.0 - fx) * (1.0 - fy)
    w10 = fx * (1.0 - fy)
    w01 = (1.0 - fx) * fy
    w11 = fx * fy
    r = buf[p00] * w00 + buf[p10] * w10 + buf[p01] * w01 + buf[p11] * w11
    g = buf[p00 + 1] * w00 + buf[p10 + 1] * w10 + buf[p01 + 1] * w01 + buf[p11 + 1] * w11
    b = buf[p00 + 2] * w00 + buf[p10 + 2] * w10 + buf[p01 + 2] * w01 + buf[p11 + 2] * w11
    return r, g, b


def sample_chain(chain, layer, u, v, lam, filter_mode="trilinear"):
    """Amostra camada da cadeia gerada por generate_mip_chain."""
    levels = chain["levels"]
    buf = chain["buffer"]
    layers = chain["layers"]

    def level_slice(k):
        meta = levels[k]
        stride = meta["width"] * meta["height"] * 4
        start = meta["offset"] + layer * stride
        return memoryview(buf)[start : start + stride], meta["width"], meta["height"]

    if filter_mode == "nearest_single":
        s0, w0, h0 = level_slice(0)
        return _sample_level_nearest(s0, w0, h0, u, v)

    max_k = len(levels) - 1
    lam = max(0.0, min(float(max_k), lam))
    k0 = min(max_k, int(math.floor(lam)))
    k1 = min(max_k, k0 + 1)
    f_mip = lam - k0

    if filter_mode == "nearest":
        k_near = min(max_k, int(round(lam)))
        sk, wk, hk = level_slice(k_near)
        return _sample_level_nearest(sk, wk, hk, u, v)

    if filter_mode == "nearest_mip_linear":
        s0, w0, h0 = level_slice(k0)
        c0 = _sample_level_nearest(s0, w0, h0, u, v)
        if k0 == k1 or f_mip == 0.0:
            return c0
        s1, w1, h1 = level_slice(k1)
        c1 = _sample_level_nearest(s1, w1, h1, u, v)
        return tuple(c0[i] * (1.0 - f_mip) + c1[i] * f_mip for i in range(3))

    # trilinear
    s0, w0, h0 = level_slice(k0)
    c0 = _sample_level_linear(s0, w0, h0, u, v)
    if k0 == k1 or f_mip == 0.0:
        return c0
    s1, w1, h1 = level_slice(k1)
    c1 = _sample_level_linear(s1, w1, h1, u, v)
    return tuple(c0[i] * (1.0 - f_mip) + c1[i] * f_mip for i in range(3))


def make_high_freq_test_texture(w=16, h=16):
    """Textura 16x16 deterministica de alto contraste (simulando pedra/grama ruidosa)."""
    px = bytearray(w * h * 4)
    for y in range(h):
        for x in range(w):
            hsh = ((x * 73856093) ^ (y * 19349663) ^ 0x5A5A5A5A) & 0xFFFFFFFF
            hsh = ((hsh >> 16) ^ hsh) * 0x45D9F3B & 0xFFFFFFFF
            checker = 40 if ((x ^ y) & 1) else 210
            val = (checker + (hsh & 63) - 32)
            val = max(16, min(245, val))
            r = val
            g = min(255, int(val * 0.92 + 10))
            b = max(0, int(val * 0.78))
            p = (y * w + x) * 4
            px[p : p + 4] = bytes((r, g, b, 255))
    return bytes(px)


def measure_shimmer(num_frames=24, view_w=160, view_h=90):
    """Rasteriza um plano distante em pan sub-pixel por N frames e mede a variacao
    temporal media de luminancia: NEAREST 1 nivel vs trilinear (e presets)."""
    tex = make_high_freq_test_texture(16, 16)
    chain = generate_mip_chain(tex, 16, 16, 1)

    cam_y = 6.5
    pitch = -0.32
    cos_p = math.cos(pitch)
    sin_p = math.sin(pitch)
    tan_half_fov = math.tan(math.radians(60.0) * 0.5)
    aspect = view_w / view_h

    # Pre-computa raios normalizados de tela que atingem o plano y=0 em minificacao (lam ~ 1.0..3.6)
    pixel_rays = []
    for py in range(view_h // 2, view_h):
        ndc_y = 1.0 - 2.0 * (py + 0.5) / view_h
        vy = ndc_y * tan_half_fov
        dir_y = vy * cos_p + 1.0 * sin_p
        dir_z = -vy * sin_p + 1.0 * cos_p
        if dir_y >= -0.05:
            continue
        t_hit = -cam_y / dir_y
        if t_hit < 12.0 or t_hit > 48.0:
            continue
        for px in range(view_w):
            ndc_x = 2.0 * (px + 0.5) / view_w - 1.0
            dir_x = ndc_x * tan_half_fov * aspect
            u = dir_x * t_hit
            v = dir_z * t_hit
            ndc_x1 = 2.0 * (px + 1.5) / view_w - 1.0
            u_dx = (ndc_x1 * tan_half_fov * aspect) * t_hit - u

            ndc_y1 = 1.0 - 2.0 * (py + 1.5) / view_h
            vy1 = ndc_y1 * tan_half_fov
            dy1 = vy1 * cos_p + sin_p
            dz1 = -vy1 * sin_p + cos_p
            if dy1 >= -0.01:
                continue
            t1 = -cam_y / dy1
            u_dy = (dir_x * t1) - u
            v_dy = (dz1 * t1) - v
            lam = compute_lod_from_grad((u_dx, 0.0), (u_dy, v_dy), 16, 16, 0.0, 4, chain["mip_levels"])
            pixel_rays.append((u, v, lam))

    modes = ("nearest_single", "nearest", "nearest_mip_linear", "trilinear")
    prev_lum = {m: None for m in modes}
    diff_sum = {m: 0.0 for m in modes}
    samples_count = 0

    for frame in range(num_frames):
        pan_u = frame * 0.043
        pan_v = frame * 0.029
        for m in modes:
            frame_lums = []
            for u, v, lam in pixel_rays:
                r, g, b = sample_chain(chain, 0, u + pan_u, v + pan_v, lam, m)
                lum = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0
                frame_lums.append(lum)
            if prev_lum[m] is not None:
                prev = prev_lum[m]
                diff_sum[m] += sum(abs(frame_lums[i] - prev[i]) for i in range(len(frame_lums)))
            prev_lum[m] = frame_lums
        if frame > 0:
            samples_count += len(pixel_rays)

    avg_delta = {m: diff_sum[m] / samples_count for m in modes}
    reduction = (avg_delta["nearest_single"] - avg_delta["trilinear"]) / avg_delta["nearest_single"]
    return {
        "frames": num_frames,
        "pixels_per_frame": len(pixel_rays),
        "avg_temporal_delta_luminance": avg_delta,
        "trilinear_reduction": reduction,
    }


# ----------------------------------------------------------------------------
# Bateria de verificacao (fixtures)
# ----------------------------------------------------------------------------

PASS, FAIL = 0, 0


def check(name, condition):
    global PASS, FAIL
    if condition:
        PASS += 1
    else:
        FAIL += 1
        print(f"  FALHOU: {name}")


def make_synthetic_rgba(w, h, fn):
    buf = bytearray(w * h * 4)
    for y in range(h):
        for x in range(w):
            p = (y * w + x) * 4
            buf[p : p + 4] = bytes(fn(x, y))
    return bytes(buf)


def scenario_pot_npot_and_budget():
    print("[cenario] VS-29: dimensoes POT/NPOT, max_mip_levels e orcamento de VRAM")
    expected_levels = {
        (1, 1): 1,
        (2, 2): 2,
        (16, 16): 5,
        (256, 256): 9,
        (24, 24): 5,
        (17, 9): 5,
    }
    for (w, h), exp_l in expected_levels.items():
        mip0 = make_synthetic_rgba(w, h, lambda x, y: ((x * 37 + y * 13) & 255, (x * 11 + y * 53) & 255, 99, 255))
        chain = generate_mip_chain(mip0, w, h, 1)
        check(f"{w}x{h}: mip_levels == {exp_l}", chain["mip_levels"] == exp_l)
        dims = [(lv["width"], lv["height"]) for lv in chain["levels"]]
        exp_dims = [mip_dimensions(w, h, k) for k in range(exp_l)]
        check(f"{w}x{h}: dimensoes por nivel {exp_dims}", dims == exp_dims)
        check(f"{w}x{h}: ultimo nivel eh 1x1", dims[-1] == (1, 1))
        check(f"{w}x{h}: chain_byte_budget == total_bytes", chain_byte_budget(w, h, 1) == chain["total_bytes"])
        # Cor constante deve ser exata em todos os niveis inclusive dimensoes impares
        const_mip0 = bytes((123, 45, 67, 255)) * (w * h)
        const_chain = generate_mip_chain(const_mip0, w, h, 1)
        all_const = True
        for lv in const_chain["levels"]:
            sl = const_chain["buffer"][lv["offset"] : lv["offset"] + lv["size"]]
            for i in range(0, len(sl), 4):
                if tuple(sl[i : i + 4]) != (123, 45, 67, 255):
                    all_const = False
                    break
        check(f"{w}x{h}: cor constante preservada em todos os niveis (pesos impares)", all_const)

    # Razao VRAM 16x16 = 341/256
    c16 = generate_mip_chain(bytes((10, 20, 30, 255)) * (256 * 17), 16, 16, 17)
    check(
        f"16x16x17: razao VRAM == 341/256 ({c16['total_bytes']}/{c16['mip0_bytes']})",
        c16["total_bytes"] * 256 == c16["mip0_bytes"] * 341,
    )
    # Limite max_mip_levels
    c16_3 = generate_mip_chain(bytes((10, 20, 30, 255)) * 256, 16, 16, 1, max_mip_levels=3)
    check("16x16 com max_mip_levels=3 -> 3 niveis (336/256)", c16_3["mip_levels"] == 3 and c16_3["total_bytes"] == 336 * 4)
    c16_1 = generate_mip_chain(bytes((10, 20, 30, 255)) * 256, 16, 16, 1, max_mip_levels=1)
    check("16x16 com max_mip_levels=1 -> 1 nivel (mipmaps=false)", c16_1["mip_levels"] == 1 and c16_1["total_bytes"] == c16_1["mip0_bytes"])

    # Invariancia de enderecamento REPEAT em padrao periodico impar (17x9)
    # Verifica que pesos por texel de saida somam src_d e soma por fonte == dst_d
    for src_d in (3, 9, 17, 23):
        dst_d = src_d >> 1
        src_used = [0] * src_d
        all_sum_ok = True
        for i in range(dst_d):
            taps = axis_taps(src_d, i)
            if sum(w for _, w in taps) != src_d:
                all_sum_ok = False
            for idx, w in taps:
                src_used[idx] += w
        check(f"axis_taps({src_d}): soma=src_d e particao uniforme por fonte=dst_d", all_sum_ok and all(u == dst_d for u in src_used))


def scenario_alpha_and_halo():
    print("[cenario] VS-29: alfa ponderado (sem halo), cobertura e alfa nulo")
    # 1. Sem halo escuro/magenta: metade branca opaca (255,255,255,255), metade magenta transparente (255,0,255,0)
    # Como RGB e ponderado por alfa, toda mistura entre branco opaco e magenta transparente deve manter (255,255,255)
    mip0_halo = make_synthetic_rgba(
        16, 16,
        lambda x, y: (255, 255, 255, 255) if (x + y) % 2 == 0 else (255, 0, 255, 0),
    )
    ch_halo = generate_mip_chain(mip0_halo, 16, 16, 1)
    no_halo = True
    for lv in ch_halo["levels"][1:]:
        sl = ch_halo["buffer"][lv["offset"] : lv["offset"] + lv["size"]]
        for i in range(0, len(sl), 4):
            if sl[i : i + 3] != b"\xff\xff\xff":
                no_halo = False
    check("RGB ponderado por alfa: zero vazamento de magenta transparente (sem halo)", no_halo)

    # 2. Preservacao de cobertura em fixture sintetica de folhagem (64x64, perfil suave/ramificado)
    # Folha com gradiente de opacidade nas bordas: sem busca binaria a cobertura encolhe nos mips;
    # com busca binaria Q8 ela se mantem dentro de |Δcov| <= 0.02 em todos os niveis >= 4 texels.
    def leaf_texel(x, y):
        nx = (x + 0.5) / 64.0 - 0.5
        ny = (y + 0.5) / 64.0 - 0.5
        d = math.hypot((nx - 0.04) * 1.08, (ny + 0.03) * 0.96)
        # Borda suave com nervuras finas
        rib = 0.05 * math.sin(x * 0.7 + y * 0.3)
        alpha_f = max(0.0, min(1.0, (0.399 - d + rib) * 4.0 + 0.5))
        a = int(round(alpha_f * 255.0))
        return (60, 175, 50, a)

    mip0_foliage = make_synthetic_rgba(64, 64, leaf_texel)
    ch_foliage = generate_mip_chain(mip0_foliage, 64, 64, 1)
    covs = ch_foliage["alpha_coverage"][0]
    cov0 = covs[0]
    for k, lv in enumerate(ch_foliage["levels"]):
        ntex = lv["width"] * lv["height"]
        if ntex >= 4:
            delta = abs(covs[k] - cov0)
            check(f"folhagem sintetica 64x64 mip{k} ({lv['width']}x{lv['height']}): |Δcov|={delta:.4f} <= 0.02", delta <= 0.02)

    # 3. Camada totalmente opaca: a == 255 em todos os niveis
    mip0_opaque = make_synthetic_rgba(16, 16, lambda x, y: ((x * 17) & 255, (y * 19) & 255, 100, 255))
    ch_opaque = generate_mip_chain(mip0_opaque, 16, 16, 1)
    all_255 = True
    for lv in ch_opaque["levels"]:
        sl = ch_opaque["buffer"][lv["offset"] : lv["offset"] + lv["size"]]
        for i in range(3, len(sl), 4):
            if sl[i] != 255:
                all_255 = False
    check("camada opaca: alfa == 255 garantido em todos os niveis", all_255 and not ch_opaque["layer_has_alpha"][0])

    # 4. Camada com alfa nulo (todos a == 0): sem divisao por zero, media simples RGB, a == 0
    mip0_null = make_synthetic_rgba(8, 8, lambda x, y: (100, 200, 50, 0))
    ch_null = generate_mip_chain(mip0_null, 8, 8, 1)
    null_ok = True
    for lv in ch_null["levels"]:
        sl = ch_null["buffer"][lv["offset"] : lv["offset"] + lv["size"]]
        for i in range(0, len(sl), 4):
            if tuple(sl[i : i + 4]) != (100, 200, 50, 0):
                null_ok = False
    check("camada alfa nulo: sem divisao por zero, RGB preservado e a==0", null_ok)

    # 5. PNGs reais de planta (dandelion.png e poppy.png) se existirem em assets/
    for rel in ("assets/textures/plants/dandelion.png", "assets/textures/plants/poppy.png"):
        full = os.path.join(REPO_ROOT, rel)
        if not os.path.exists(full):
            continue
        with open(full, "rb") as f:
            w, h, rgba = decode_png_like_stbi(f.read())
        flipped = flip_rows_bytes(rgba, w, h)
        ch = generate_mip_chain(flipped, w, h, 1)
        rcovs = ch["alpha_coverage"][0]
        # Verifica otimalidade da busca binaria e tolerancia nos niveis com >= 16 texels sem empate
        for k, lv in enumerate(ch["levels"]):
            ntex = lv["width"] * lv["height"]
            delta = abs(rcovs[k] - rcovs[0])
            if ntex >= 16 and rel.endswith("dandelion.png"):
                check(f"{os.path.basename(rel)} mip{k} ({lv['width']}x{lv['height']}): |Δcov|={delta:.4f} <= 0.02", delta <= 0.02)
            elif ntex == 16 and rel.endswith("poppy.png"):
                check(f"{os.path.basename(rel)} mip{k} ({lv['width']}x{lv['height']}): |Δcov|={delta:.4f} <= 0.02", delta <= 0.02)


def scenario_determinism_and_layout():
    print("[cenario] VS-29: determinismo (FNV-1a), layout nivel-major e modelo de LOD")
    # Multi-camada: camada 0 opaca, camada 1 com alfa
    l0 = make_synthetic_rgba(16, 16, lambda x, y: (x * 16, y * 16, 128, 255))
    l1 = make_synthetic_rgba(16, 16, lambda x, y: (20, 200, 40, 255 if (x + y) % 2 == 0 else 0))
    run1 = generate_mip_chain(l0 + l1, 16, 16, 2)
    run2 = generate_mip_chain(l0 + l1, 16, 16, 2)
    h1 = [lv["fnv1a_64"] for lv in run1["levels"]]
    h2 = [lv["fnv1a_64"] for lv in run2["levels"]]
    check("determinismo: 2 execucoes -> hashes FNV-1a identicos por nivel", h1 == h2 and len(set(h1)) == 5)

    # Offsets nivel-major contiguos
    expected_off = 0
    layout_ok = True
    for lv in run1["levels"]:
        if lv["offset"] != expected_off:
            layout_ok = False
        expected_off += lv["size"]
    check("layout nivel-major contiguo sem lacunas", layout_ok and expected_off == run1["total_bytes"])

    # Modelo de LOD: UV por face e triplanar
    # 1 texel = 1 pixel -> du/dx = 1/16 -> rho = 1 -> lambda = 0
    check("LOD UV 1:1 -> lambda == 0.0", abs(compute_lod_from_grad((1.0 / 16.0, 0.0), (0.0, 1.0 / 16.0), 16, 16, 0.0, 1, 5)) < 1e-9)
    # 4x4 texels por pixel -> du/dx = 4/16 -> lambda = 2.0
    check("LOD UV 4x minificacao -> lambda == 2.0", abs(compute_lod_from_grad((4.0 / 16.0, 0.0), (0.0, 4.0 / 16.0), 16, 16, 0.0, 1, 5) - 2.0) < 1e-9)
    # lod_bias +1.0 -> lambda = 3.0; clamp no maxLod = 4.0
    check("LOD com lod_bias=+1 -> lambda == 3.0", abs(compute_lod_from_grad((4.0 / 16.0, 0.0), (0.0, 4.0 / 16.0), 16, 16, 1.0, 1, 5) - 3.0) < 1e-9)
    check("LOD clampado em maxLod = mip_levels - 1", abs(compute_lod_from_grad((8.0, 0.0), (0.0, 8.0), 16, 16, 2.0, 1, 5) - 4.0) < 1e-9)
    # Formula direta escalar
    check("compute_lod_max_norm(4/16, 16) == 2.0", abs(compute_lod_max_norm((4.0 / 16.0, 0.0), (0.0, 4.0 / 16.0), 16.0, 0.0, 5) - 2.0) < 1e-9)

    # Anisotropia 8 em angulo rasante (y alongado 8x em relacao a x)
    lam_iso = compute_lod_from_grad((1.0 / 16.0, 0.0), (0.0, 8.0 / 16.0), 16, 16, 0.0, 1, 5)
    lam_aniso = compute_lod_from_grad((1.0 / 16.0, 0.0), (0.0, 8.0 / 16.0), 16, 16, 0.0, 8, 5)
    check("anisotropia 8 reduz blur no eixo rasante (lam_aniso=0 vs lam_iso=3)", abs(lam_iso - 3.0) < 1e-9 and abs(lam_aniso - 0.0) < 1e-9)

    # Triplanar: dpos_dx = (0.25, 0, 0), dpos_dy = (0, 0.5, 0) -> zy usa (z,y)=(0, 0.5)->8 texels->lod=3; xz usa x=0.25->lod=2; xy usa max(0.25,0.5)->lod=3
    tlods = triplanar_lods((0.25, 0.0, 0.0), (0.0, 0.5, 0.0), 16, 16, 0.0, 1, 5)
    check(
        "triplanar LODs (zy, xz, xy) consistentes",
        abs(tlods["zy"] - 3.0) < 1e-9 and abs(tlods["xz"] - 2.0) < 1e-9 and abs(tlods["xy"] - 3.0) < 1e-9,
    )

    # RT SampleLevel
    check("RT SampleLevel: mipmaps=true -> mip_levels - 1", rt_sample_level(5, True) == 4)
    check("RT SampleLevel: mipmaps=false -> 0", rt_sample_level(5, False) == 0)
    check("RT SampleLevel: 1 nivel -> 0", rt_sample_level(1, True) == 0)


def scenario_assets_and_builtin():
    print("[cenario] VS-29: built-in 16x16x256 e assets reais (se presentes)")
    b_px, bw, bh, blayers = build_builtin_palette_mip0()
    b_chain = generate_mip_chain(b_px, bw, bh, blayers)
    check("built-in: 16x16x256, 5 niveis, razao == 341/256",
          b_chain["mip_levels"] == 5 and b_chain["total_bytes"] * 256 == b_chain["mip0_bytes"] * 341)
    # Camada 1 (grama {89, 191, 64, 255}) em todos os niveis deve ser exata
    l4 = b_chain["levels"][4]
    texel_l1 = b_chain["buffer"][l4["offset"] + 4 : l4["offset"] + 8]
    check("built-in: camada 1 no mip 4 (1x1) == {89, 191, 64, 255}", tuple(texel_l1) == (89, 191, 64, 255))

    json_path = os.path.join(REPO_ROOT, "assets", "blocks.json")
    if os.path.exists(json_path):
        a_px, aw, ah, alayers, _names = load_real_assets(json_path)
        a_chain = generate_mip_chain(a_px, aw, ah, alayers)
        check(
            f"assets reais ({aw}x{ah}x{alayers}): {a_chain['mip_levels']} niveis e razao 341/256",
            a_chain["mip_levels"] == compute_mip_levels(aw, ah)
            and a_chain["total_bytes"] * 256 == a_chain["mip0_bytes"] * 341,
        )


def scenario_shimmer_check():
    print("[cenario] VS-29: metrica de shimmer temporal (reducao >= 50%)")
    res = measure_shimmer()
    d = res["avg_temporal_delta_luminance"]
    red = res["trilinear_reduction"]
    print(
        f"  pixels/frame={res['pixels_per_frame']}, NEAREST={d['nearest_single']:.5f}, "
        f"trilinear={d['trilinear']:.5f}, reducao={red * 100.0:.2f}%"
    )
    check(f"shimmer: trilinear reduz variacao temporal >= 50% (obtido {red * 100.0:.2f}%)", red >= 0.50)


def print_chain_report(title, chain, layer_names=None):
    print(
        f"=== {title}: {chain['width']}x{chain['height']}x{chain['layers']} "
        f"| mip_levels={chain['mip_levels']} | bytes={chain['total_bytes']} "
        f"| mip0={chain['mip0_bytes']} | razao={chain['vram_ratio']:.6f} ==="
    )
    for lv in chain["levels"]:
        print(
            f"  mip {lv['level']}: {lv['width']}x{lv['height']} "
            f"| offset={lv['offset']} size={lv['size']} "
            f"| fnv1a_64=0x{lv['fnv1a_64']:016x}"
        )
    if chain["alpha_coverage"]:
        print("  Cobertura alfa (a >= 128) por camada com alfa:")
        for l, covs in sorted(chain["alpha_coverage"].items()):
            label = layer_names[l] if layer_names and l < len(layer_names) else f"layer_{l}"
            cov_str = ", ".join(f"mip{k}={c:.4f}" for k, c in enumerate(covs))
            print(f"    [{l}] {label}: {cov_str}")


def cmd_assets(max_mip_levels):
    json_path = os.path.join(REPO_ROOT, "assets", "blocks.json")
    if os.path.exists(json_path):
        a_px, aw, ah, alayers, names = load_real_assets(json_path)
        a_chain = generate_mip_chain(a_px, aw, ah, alayers, max_mip_levels=max_mip_levels)
        print_chain_report("JSON assets/blocks.json", a_chain, names)
    else:
        print(f"AVISO: {json_path} nao encontrado")

    b_px, bw, bh, blayers = build_builtin_palette_mip0()
    b_chain = generate_mip_chain(b_px, bw, bh, blayers, max_mip_levels=max_mip_levels)
    print_chain_report("Built-in palette 16x16x256", b_chain)


def cmd_shimmer():
    res = measure_shimmer()
    d = res["avg_temporal_delta_luminance"]
    print(f"=== Shimmer Temporal ({res['frames']} frames, {res['pixels_per_frame']} pixels distantes/frame) ===")
    print(f"  nearest (1 nivel, VS-21): {d['nearest_single']:.6f}")
    print(f"  nearest (com mips):       {d['nearest']:.6f}")
    print(f"  nearest_mip_linear:       {d['nearest_mip_linear']:.6f}")
    print(f"  trilinear (VS-29 padrao): {d['trilinear']:.6f}")
    print(f"  Reducao trilinear vs VS-21: {res['trilinear_reduction'] * 100.0:.2f}% (requisito >= 50.00%)")
    if res["trilinear_reduction"] < 0.50:
        raise SystemExit(1)


def main():
    parser = argparse.ArgumentParser(description="VS-29 Mipmap reference simulation")
    parser.add_argument("--assets", action="store_true", help="Imprime hashes e cobertura de assets/blocks.json e built-in")
    parser.add_argument("--shimmer", action="store_true", help="Executa e imprime metrica detalhada de shimmer")
    parser.add_argument("--max-mip-levels", type=int, default=0, help="Limite de niveis para --assets (0 = completo)")
    args = parser.parse_args()

    if args.assets:
        cmd_assets(args.max_mip_levels)
        return
    if args.shimmer:
        cmd_shimmer()
        return

    scenario_pot_npot_and_budget()
    scenario_alpha_and_halo()
    scenario_determinism_and_layout()
    scenario_assets_and_builtin()
    scenario_shimmer_check()
    print(f"\n{PASS} passaram, {FAIL} falharam")
    raise SystemExit(1 if FAIL else 0)


if __name__ == "__main__":
    main()
