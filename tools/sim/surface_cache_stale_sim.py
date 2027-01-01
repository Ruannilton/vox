#!/usr/bin/env python3
"""Luz que sobra no Surface Cache ao apagar a tocha em sala fechada: faces fora da tela congeladas e renovadas."""

import numpy as np

ROOM = np.array([12, 4, 12])
CAMERA = np.array([3.0, 1.7, 6.0])
TORCH = CAMERA - np.array([0.0, 0.25, 0.0])
TORCH_RANGE = 14.0
INTENSITY = 2.28
ALBEDO = 0.5
ACTIVE_FRAMES = 3
ALPHA_MIN = 0.025
MAX_HISTORY = 64
DIRTY_HISTORY = 4
REFRESH_INTERVAL = 16
REFRESH_HISTORY = 4
WARMUP_FRAMES = 600
DARK_FRAMES = 900
VISIBLE_RAYS = 8


def build_tiles():
    centers, normals = [], []
    for axis in range(3):
        first, second = [index for index in range(3) if index != axis]
        for side in (0, 1):
            for row in range(ROOM[first]):
                for column in range(ROOM[second]):
                    center = np.zeros(3)
                    center[axis] = side * ROOM[axis]
                    center[first], center[second] = row + 0.5, column + 0.5
                    normal = np.zeros(3)
                    normal[axis] = 1.0 - 2.0 * side
                    centers.append(center)
                    normals.append(normal)
    return np.array(centers), np.array(normals)


def tile_lookup(centers, normals):
    table = {}
    for index, (center, normal) in enumerate(zip(centers, normals)):
        axis = int(np.argmax(np.abs(normal)))
        side = int(normal[axis] < 0.0)
        cell = [int(value) for position, value in enumerate(center) if position != axis]
        table[(axis, side, *cell)] = index
    dense = np.zeros((3, 2, 12, 12), dtype=np.int64)
    for key, index in table.items():
        dense[key] = index
    return dense


def trace(points, normals, dense, generator):
    values = generator.random((len(points), 2))
    radius, angle = np.sqrt(values[:, 0]), 2.0 * np.pi * values[:, 1]
    axis = np.argmax(np.abs(normals), axis=1)
    tangent, bitangent = np.eye(3)[(axis + 1) % 3], np.eye(3)[(axis + 2) % 3]
    direction = (tangent * (radius * np.cos(angle))[:, None] + bitangent * (radius * np.sin(angle))[:, None]
                 + normals * np.sqrt(np.maximum(1.0 - values[:, 0], 1e-9))[:, None])
    direction = np.where(np.abs(direction) < 1e-9, 1e-9, direction)
    exits = np.where(direction > 0.0, (ROOM - points) / direction, -points / direction)
    exits[np.arange(len(points)), axis] = np.where(
        np.sum(direction * normals, axis=1) > 0.0, exits[np.arange(len(points)), axis], np.inf)
    hit_axis = np.argmin(exits, axis=1)
    hit = points + direction * np.min(exits, axis=1)[:, None]
    side = (direction[np.arange(len(points)), hit_axis] > 0.0).astype(int)
    others = np.array([[1, 2], [0, 2], [0, 1]])[hit_axis]
    cell = np.clip(np.floor(np.take_along_axis(hit, others, axis=1)).astype(int), 0, ROOM[others] - 1)
    return hit, dense[hit_axis, side, cell[:, 0], cell[:, 1]]


def torch_light(points, normals):
    delta = TORCH - points
    distance_squared = np.sum(delta * delta, axis=1)
    distance = np.sqrt(distance_squared)
    cosine = np.maximum(np.sum(delta * normals, axis=1), 0.0) / np.maximum(distance, 1e-5)
    window = np.clip(1.0 - (distance / TORCH_RANGE) ** 4, 0.0, 1.0) ** 2
    return INTENSITY * cosine * window / (distance_squared + 0.16)


def simulate(refresh, seed=3):
    generator = np.random.default_rng(seed)
    centers, normals = build_tiles()
    dense = tile_lookup(centers, normals)
    view = centers - CAMERA
    visible = view[:, 0] > 0.7 * np.linalg.norm(view, axis=1)
    count = len(centers)
    radiance, samples = np.zeros(count), np.zeros(count)
    last_used = np.full(count, -1)
    has_data = np.zeros(count, dtype=bool)
    jitter = generator.integers(0, REFRESH_INTERVAL, count)
    brightness, active_counts = [], []
    for frame in range(WARMUP_FRAMES + DARK_FRAMES):
        torch = frame < WARMUP_FRAMES
        last_used[visible] = frame
        active = (last_used >= 0) & (frame - last_used <= ACTIVE_FRAMES)
        if frame == WARMUP_FRAMES:
            samples[active] = np.minimum(samples[active], DIRTY_HISTORY)
        active_counts.append(int(active.sum()))
        for pass_index in range(VISIBLE_RAYS):
            tiles = np.flatnonzero(active if pass_index == 0 else active & visible)
            hit, hit_tile = trace(centers[tiles], normals[tiles], dense, generator)
            bounce = np.where(has_data[hit_tile], radiance[hit_tile], 0.0)
            direct = torch_light(hit, normals[hit_tile]) if torch else 0.0
            value = ALBEDO * (direct + bounce)
            missing = np.unique(hit_tile[~has_data[hit_tile]])
            last_used[missing] = frame
            if refresh:
                stale = np.unique(hit_tile)
                stale = stale[has_data[stale] & (frame - last_used[stale] > REFRESH_INTERVAL + jitter[stale])]
                last_used[stale] = frame
                samples[stale] = np.minimum(samples[stale], REFRESH_HISTORY)
            samples[tiles] = np.minimum(samples[tiles] + 1, MAX_HISTORY)
            radiance[tiles] += (value - radiance[tiles]) * np.maximum(1.0 / samples[tiles], ALPHA_MIN)
        has_data |= active
        brightness.append(radiance[visible].mean())
    return np.array(brightness), np.array(active_counts), int(visible.sum()), count


def main():
    results = {}
    for name, refresh in (("congeladas", False), ("renovadas", True)):
        brightness, active, visible, total = simulate(refresh)
        lit = brightness[WARMUP_FRAMES - 200:WARMUP_FRAMES]
        dark = brightness[WARMUP_FRAMES:] / lit.mean()
        steps = (60, 120, 240, 480, 899)
        results[name] = (dark, lit.mean(), lit.std() / lit.mean())
        print(f"{name:<11} acesa={lit.mean():.4f} variação={lit.std() / lit.mean():.4f} "
              f"ativas={active[300:].mean():.0f} de {total} (visíveis {visible}) "
              + " ".join(f"{step}q={dark[step] * 100:.2f}%" for step in steps))
    frozen, renewed = results["congeladas"], results["renovadas"]
    assert frozen[0][-1] > 0.1, "a simulação não reproduz o resto de luz"
    assert renewed[0][240] < 0.04, "a luz ainda sobra depois de 240 quadros"
    assert renewed[0][-1] < 0.001, "a luz não some"
    assert renewed[2] < 0.02, "a renovação deixou a luz acesa instável"
    print("OK")


if __name__ == "__main__":
    main()
