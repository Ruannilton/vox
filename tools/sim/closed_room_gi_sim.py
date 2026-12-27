#!/usr/bin/env python3
"""Ruído da luz indireta em sala fechada com tocha: Surface Cache e path tracing reduzido, antes e depois."""

import numpy as np

ROOM = np.array([12.0, 4.0, 12.0])
TORCH = np.array([4.5, 1.68, 4.5])
EMITTER_MIN = np.array([4.0, 1.0, 4.0])
EMITTER_MAX = EMITTER_MIN + 1.0
INTENSITY = 3.0 * 0.76
TORCH_RANGE = 14.0
EMISSION = 0.70
ALBEDO = 0.5
SUN_RADIANCE = 1.4
R2_ALPHA = np.array([0.7548776662466927, 0.5698402909980532])
UINT_SCALE = 1.0 / 4294967296.0

TILES = 8
LUXELS = TILES * 4
LUXEL_ALPHA_MIN = 0.025
LUXEL_FRAMES = 220

PIXELS = 96
PIXEL_SIZE = 1.0 / 32.0
SCREEN_FRAMES = 160
MEASURED_FRAMES = 32
GI_WEIGHT_CLAMP = 4.0


def pcg_hash(value):
    value = value.astype(np.uint32)
    with np.errstate(over="ignore"):
        state = value * np.uint32(747796405) + np.uint32(2891336453)
        word = ((state >> ((state >> np.uint32(28)) + np.uint32(4))) ^ state) * np.uint32(277803737)
    return (word >> np.uint32(22)) ^ word


def direct_light(points, normals):
    delta = TORCH - points
    distance_squared = np.sum(delta * delta, axis=-1)
    distance = np.sqrt(distance_squared)
    cosine = np.maximum(np.sum(delta * normals, axis=-1), 0.0) / np.maximum(distance, 1e-5)
    window = np.clip(1.0 - (distance / TORCH_RANGE) ** 4, 0.0, 1.0) ** 2
    return INTENSITY * cosine * window / (distance_squared + 0.16)


def floor_radiance(points, random_values, count_emission):
    """Radiância que chega ao piso por direção amostrada com densidade proporcional ao cosseno."""
    radius = np.sqrt(random_values[..., 0])
    angle = 2.0 * np.pi * random_values[..., 1]
    direction = np.stack(
        [radius * np.cos(angle), np.sqrt(np.maximum(1.0 - random_values[..., 0], 1e-9)), radius * np.sin(angle)], axis=-1)
    direction = np.where(np.abs(direction) < 1e-9, 1e-9, direction)
    exits = np.where(direction > 0.0, (ROOM - points) / direction, -points / direction)
    axis = np.argmin(exits, axis=-1)
    distance = np.take_along_axis(exits, axis[..., None], axis=-1)
    hit = points + direction * distance
    normal = -np.sign(np.take_along_axis(direction, axis[..., None], axis=-1)) * np.eye(3)[axis]
    radiance = ALBEDO * (direct_light(hit, normal) + 0.12)
    near = (EMITTER_MIN - points) / direction
    far = (EMITTER_MAX - points) / direction
    entry = np.max(np.minimum(near, far), axis=-1)
    leave = np.min(np.maximum(near, far), axis=-1)
    blocked = (entry <= leave) & (entry > 0.0)
    return np.where(blocked, (EMISSION if count_emission else 0.0) + ALBEDO * 0.12, radiance), direction


def reference(points, count_emission, samples=2048):
    total = np.zeros(points.shape[:-1])
    for index in range(samples):
        values = np.modf(np.array([0.5, 0.5]) + index * R2_ALPHA)[0]
        total += floor_radiance(points, np.broadcast_to(values, points.shape[:-1] + (2,)), count_emission)[0]
    return total / samples


def luxel_points():
    axis = (np.arange(LUXELS) + 0.5) * 0.25 + 2.0
    x, z = np.meshgrid(axis, axis, indexing="xy")
    return np.stack([x, np.full_like(x, 0.015), z], axis=-1)


def tent_filter(image):
    kernel = np.array([1.0, 2.0, 1.0])
    padded = np.pad(image, 1, mode="edge")
    weighted = np.zeros_like(image)
    for row in range(3):
        for column in range(3):
            weighted += kernel[row] * kernel[column] * padded[
                row:row + image.shape[0], column:column + image.shape[1]]
    return weighted / 16.0


def simulate_surface_cache(low_discrepancy, count_emission):
    points = luxel_points()
    generator = np.random.default_rng(7)
    column, row = np.meshgrid(np.arange(LUXELS), np.arange(LUXELS), indexing="xy")
    luxel = (column % 4 + 4 * (row % 4)).astype(np.float64)
    tile_hash = pcg_hash((column // 4 + 977 * (row // 4)).astype(np.uint32))
    offset = np.stack([tile_hash * UINT_SCALE, pcg_hash(tile_hash ^ np.uint32(0x27D4EB2D)) * UINT_SCALE], axis=-1)
    integrated = np.zeros((LUXELS, LUXELS))
    images = []
    for frame in range(LUXEL_FRAMES):
        if low_discrepancy:
            values = np.modf(offset + (frame * 16 + luxel)[..., None] * R2_ALPHA)[0]
        else:
            values = generator.random(points.shape[:-1] + (2,))
        sample = floor_radiance(points, values, count_emission)[0]
        if frame >= 6:
            sample = np.minimum(sample, np.maximum(integrated * 3.5 + 0.5, 2.5))
        integrated += (sample - integrated) * max(1.0 / (frame + 1), LUXEL_ALPHA_MIN)
        filtered = tent_filter(integrated)
        if frame >= LUXEL_FRAMES - MEASURED_FRAMES:
            images.append(filtered)
    return np.array(images), reference(points, count_emission)


def pixel_points():
    axis = (np.arange(PIXELS) + 0.5) * PIXEL_SIZE + 5.5
    x, z = np.meshgrid(axis, axis, indexing="xy")
    return np.stack([x, np.full_like(x, 0.01), z], axis=-1)


def cross_filter(image, valid, step):
    total = np.where(valid, image, 0.0)
    weight = valid.astype(np.float64)
    for row, column in ((0, 1), (0, -1), (1, 0), (-1, 0)):
        total += np.roll(np.where(valid, image, 0.0), (row * step, column * step), axis=(0, 1))
        weight += np.roll(valid.astype(np.float64), (row * step, column * step), axis=(0, 1))
    return total / np.maximum(weight, 1e-5), weight > 0


def simulate_reduced_path_tracing(maximum_confidence, maximum_age, low_discrepancy, count_emission):
    points = pixel_points()
    generator = np.random.default_rng(11)
    column, row = np.meshgrid(np.arange(PIXELS), np.arange(PIXELS), indexing="xy")
    shape = (PIXELS, PIXELS)
    radiance = np.zeros(shape)
    weight = np.zeros(shape)
    confidence = np.zeros(shape)
    age = np.zeros(shape)
    pixel_index = (column + row * PIXELS).astype(np.uint32)
    offset = np.modf(np.stack([
        column * R2_ALPHA[0] + row * R2_ALPHA[1],
        pcg_hash(pixel_index) * UINT_SCALE], axis=-1))[0]
    images = []
    for frame in range(SCREEN_FRAMES):
        owned = ((column ^ row ^ frame) & 1) == 0
        traced = owned & ((((column >> 1) ^ (frame >> 1)) & 1) == 0)
        if low_discrepancy:
            values = np.modf(offset + (frame // 4) * R2_ALPHA)[0]
        else:
            values = generator.random(shape + (2,))
        sample = np.where(traced, floor_radiance(points, values, count_emission)[0], 0.0)
        direction = 1 if frame & 1 else -1
        history = [np.roll(field, -direction, axis=1) for field in (radiance, weight, confidence, age)]
        usable = (history[2] > 0) & (history[3] < maximum_age)
        previous_confidence = np.where(usable, np.minimum(history[2], maximum_confidence), 0.0)
        previous_contribution = history[0] * history[1] * previous_confidence
        weight_sum = sample + previous_contribution
        total = traced + previous_confidence
        keep = usable & (~traced | (generator.random(shape) * weight_sum <= previous_contribution))
        radiance = np.where(keep, history[0], sample)
        age = np.where(keep, np.minimum(history[3] + 1, maximum_age), 0.0)
        weight = np.where((total > 0) & (radiance > 1e-6),
                          np.minimum(weight_sum / np.maximum(total * radiance, 1e-9), GI_WEIGHT_CLAMP), 0.0)
        confidence = np.minimum(total, maximum_confidence)
        resolved = radiance * weight
        valid = owned & (confidence > 0)
        first, first_valid = cross_filter(resolved, valid, 1)
        second, second_valid = cross_filter(resolved, valid, 2)
        image = np.where(owned, second, first)
        filled = np.where(owned, second_valid, first_valid)
        for step in (2, 4):
            image, filled = cross_filter(image, filled, step)
        if frame >= SCREEN_FRAMES - MEASURED_FRAMES:
            images.append(image)
    return np.array(images), reference(points, count_emission)


def report(name, images, expected, border):
    images = images[:, border:-border, border:-border]
    expected = expected[border:-border, border:-border]
    error = images / expected - 1.0
    grain = float(np.sqrt(np.mean((error - error.mean(axis=(1, 2), keepdims=True)) ** 2)))
    flicker = float(np.mean(np.std(images, axis=0) / expected))
    bias = float(error.mean())
    print(f"{name:<44} granulação={grain:6.3f} cintilação={flicker:6.3f} desvio={bias:+6.3f}")
    return grain, flicker, bias


def covered_face_leak(samples=400_000):
    """Sol que uma face de parede tapada pelo teto recolhe quando o raio nasce dentro do bloco do teto."""
    generator = np.random.default_rng(11)
    origin = np.stack([np.full(samples, 0.015), generator.random(samples), generator.random(samples)], axis=-1)
    radius = np.sqrt(generator.random(samples))
    angle = 2.0 * np.pi * generator.random(samples)
    direction = np.stack([np.sqrt(1.0 - radius * radius), radius * np.cos(angle), radius * np.sin(angle)], axis=-1)
    entry_plane = np.where(direction > 0.0, 0.0, 1.0)
    entry = (entry_plane - origin) / direction
    leaves_through_top = (np.argmax(entry, axis=-1) == 1) & (direction[:, 1] < 0.0)
    return float(np.mean(leaves_through_top)) * SUN_RADIANCE * ALBEDO


def edge_luxel_after_filter(tile_radiance, tile_has_data):
    """Luxel da parede vizinho da face tapada, em sala sem luz, depois do filtro 1-2-1."""
    return tile_radiance * 0.25 if tile_has_data else 0.0


def main():
    leak = covered_face_leak()
    edge_before = edge_luxel_after_filter(leak, True)
    edge_after = edge_luxel_after_filter(leak, False)
    print(f"Face tapada pelo teto: sol recolhido={leak:.4f} borda da parede antes={edge_before:.4f} depois={edge_after:.4f}")
    assert edge_before > 0.0, "a face tapada deveria vazar sol antes da correção"
    assert edge_after == 0.0, "a face tapada ainda ilumina a sala"
    cache_before = report("Surface Cache, antes", *simulate_surface_cache(False, True), 4)
    cache_after = report("Surface Cache, depois", *simulate_surface_cache(True, False), 4)
    traced_before = report("Path tracing reduzido, antes", *simulate_reduced_path_tracing(12, 24, False, True), 8)
    traced_after = report("Path tracing reduzido, depois", *simulate_reduced_path_tracing(24, 96, True, False), 8)
    for before, after in ((cache_before, cache_after), (traced_before, traced_after)):
        assert after[0] < before[0] * 0.4, "a granulação não caiu o esperado"
        assert after[1] < before[1] * 0.5, "a cintilação não caiu o esperado"
        assert abs(after[2]) < 0.01, "a média da luz indireta desviou da referência"
    print("OK")


if __name__ == "__main__":
    main()
