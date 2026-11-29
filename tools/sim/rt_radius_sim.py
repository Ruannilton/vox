#!/usr/bin/env python3
"""Simulacao do raio de path tracing (Etapa 1): early-out, denoise/history e fade no composite."""

import math


def saturate(value):
    return max(0.0, min(1.0, value))


def rt_within_radius(world_position, camera_position, max_distance):
    if max_distance <= 0.0:
        return False
    dx = world_position[0] - camera_position[0]
    dy = world_position[1] - camera_position[1]
    dz = world_position[2] - camera_position[2]
    return (dx * dx + dy * dy + dz * dz) < (max_distance * max_distance)


def rt_composite_weight(world_position, camera_position, max_distance):
    if max_distance <= 0.0:
        return 0.0
    dx = world_position[0] - camera_position[0]
    dy = world_position[1] - camera_position[1]
    dz = world_position[2] - camera_position[2]
    distance = math.sqrt(dx * dx + dy * dy + dz * dz)
    fade_width = min(16.0, max_distance * 0.25)
    return saturate((max_distance - distance) / max(fade_width, 1e-3))


def simulate_rt_pipeline(pixels, camera_position, max_distance):
    """Espelha rt_trace -> rt_accumulate -> rt_denoise -> composite."""
    radiance = {}
    history = {}
    filtered = {}
    composite = {}

    for px, data in pixels.items():
        block_id = data["block_id"]
        pos = data["world_position"]
        albedo = data["albedo"]
        direct = data["direct"]
        if block_id == 0 or not rt_within_radius(pos, camera_position, max_distance):
            radiance[px] = (0.0, 0.0, 0.0, 0.0)
        else:
            radiance[px] = (*data["trace_rgb"], 1.0)

        if block_id == 0 or not rt_within_radius(pos, camera_position, max_distance):
            history[px] = (0.0, 0.0, 0.0, 0.0)
        else:
            prev = data.get("history_rgb")
            if prev is None:
                history[px] = radiance[px]
            else:
                alpha = 0.05
                history[px] = (
                    prev[0] * (1.0 - alpha) + radiance[px][0] * alpha,
                    prev[1] * (1.0 - alpha) + radiance[px][1] * alpha,
                    prev[2] * (1.0 - alpha) + radiance[px][2] * alpha,
                    alpha,
                )

    for px, data in pixels.items():
        block_id = data["block_id"]
        pos = data["world_position"]
        if block_id == 0 or not rt_within_radius(pos, camera_position, max_distance):
            filtered[px] = (0.0, 0.0, 0.0, 0.0)
        else:
            weighted = list(history[px][:3])
            wsum = 1.0
            for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                nb = (px[0] + dx, px[1] + dy)
                if nb not in history or history[nb][3] <= 0.0:
                    continue
                weighted[0] += history[nb][0]
                weighted[1] += history[nb][1]
                weighted[2] += history[nb][2]
                wsum += 1.0
            filtered[px] = (weighted[0] / wsum, weighted[1] / wsum, weighted[2] / wsum, history[px][3])

    for px, data in pixels.items():
        block_id = data["block_id"]
        if block_id == 0:
            composite[px] = (0.0, 0.2, 0.8)
            continue
        pos = data["world_position"]
        albedo = data["albedo"]
        direct = data["direct"]
        weight = rt_composite_weight(pos, camera_position, max_distance)
        if weight > 0.0:
            ind = filtered[px][:3]
            composite[px] = (
                direct[0] + ind[0] * weight * albedo[0],
                direct[1] + ind[1] * weight * albedo[1],
                direct[2] + ind[2] * weight * albedo[2],
            )
        else:
            composite[px] = direct

    return radiance, history, filtered, composite


def main():
    camera = (0.0, 0.0, 0.0)
    max_distance = 128.0  # 4 chunks

    # 1. Raio = 0 desativa completamente PT e retorna apenas direto
    pixels = {
        (0, 0): {"block_id": 1, "world_position": (10.0, 0.0, 0.0), "albedo": (0.8, 0.8, 0.8), "direct": (0.2, 0.2, 0.2), "trace_rgb": (1.0, 0.5, 0.2)},
        (1, 0): {"block_id": 1, "world_position": (120.0, 0.0, 0.0), "albedo": (0.8, 0.8, 0.8), "direct": (0.2, 0.2, 0.2), "trace_rgb": (1.0, 0.5, 0.2)},
        (2, 0): {"block_id": 1, "world_position": (150.0, 0.0, 0.0), "albedo": (0.8, 0.8, 0.8), "direct": (0.3, 0.3, 0.3), "trace_rgb": (1.0, 0.5, 0.2)},
        (3, 0): {"block_id": 0, "world_position": (0.0, 0.0, 0.0), "albedo": (0.0, 0.0, 0.0), "direct": (0.0, 0.0, 0.0), "trace_rgb": (0.0, 0.0, 0.0)},
    }
    rad0, hist0, filt0, comp0 = simulate_rt_pipeline(pixels, camera, 0.0)
    assert rad0[(0, 0)] == (0.0, 0.0, 0.0, 0.0)
    assert hist0[(0, 0)] == (0.0, 0.0, 0.0, 0.0)
    assert filt0[(0, 0)] == (0.0, 0.0, 0.0, 0.0)
    assert comp0[(0, 0)] == (0.2, 0.2, 0.2)

    # 2. Raio = 128 u: dentro do nucleo weight=1.0; na borda [112..128) fade suave; >=128 weight=0.0
    rad, hist, filt, comp = simulate_rt_pipeline(pixels, camera, max_distance)
    assert rad[(0, 0)][3] == 1.0
    assert rad[(1, 0)][3] == 1.0
    assert rad[(2, 0)] == (0.0, 0.0, 0.0, 0.0)
    assert hist[(2, 0)] == (0.0, 0.0, 0.0, 0.0)
    assert filt[(2, 0)] == (0.0, 0.0, 0.0, 0.0)
    assert comp[(2, 0)] == (0.3, 0.3, 0.3)

    assert rt_composite_weight((50.0, 0.0, 0.0), camera, max_distance) == 1.0
    w_fade = rt_composite_weight((120.0, 0.0, 0.0), camera, max_distance)
    assert abs(w_fade - 0.5) < 1e-6, f"esperado 0.5 no meio da faixa de 16u, got {w_fade}"
    assert rt_composite_weight((128.0, 0.0, 0.0), camera, max_distance) == 0.0

    # Monotonicidade da rampa
    prev_w = 1.0
    for d in range(0, 160):
        w = rt_composite_weight((float(d), 0.0, 0.0), camera, max_distance)
        assert 0.0 <= w <= 1.0 and w <= prev_w + 1e-9
        prev_w = w

    # 3. Denoiser nao contamina pixel interno com pixel fora do raio (alpha == 0 ignorado)
    assert abs(filt[(1, 0)][0] - 1.0) < 1e-6

    print("SIM OK rt_radius: early-out por raio (0 e >0), isolacao no denoise/historico e fade suave no composite")


if __name__ == "__main__":
    main()
