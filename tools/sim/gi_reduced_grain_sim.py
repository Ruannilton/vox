#!/usr/bin/env python3
"""Granulação da luz global reduzida longe da origem do mundo: deriva do histórico e peso do filtro por confiança."""

import re
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import closed_room_gi_sim as room

SHADERS = Path(__file__).resolve().parents[2] / "src" / "assets" / "shaders"
PIXELS = 80
PIXEL_SIZE = 1.0 / 32.0
WARMUP_FRAMES = 220
MEASURED_FRAMES = 24
LIGHT_OFF_FRAMES = 100
MAXIMUM_CONFIDENCE = 24
MAXIMUM_AGE = 96
WEIGHT_CLAMP = 32.0
JACOBIAN_CLAMP = 2.0
MINIMUM_COSINE = 0.05
MINIMUM_HIT_DISTANCE = 0.15
OLD_STILL_TOLERANCE = 1e-3
NEW_STILL_TOLERANCE = 0.25
VIEWPORT = np.array([1280, 720])
NEAR_ORIGIN = np.array([10.3, 20.2, 10.7])
FAR_FROM_ORIGIN = np.array([500.3, 60.2, 700.7])
FIRST_PASS_TAPS = ((-1, -1, 1.0), (1, -1, 1.0), (-1, 1, 1.0), (1, 1, 1.0),
                   (-2, 0, 0.5), (2, 0, 0.5), (0, -2, 0.5), (0, 2, 0.5))
DIAGONAL_TAPS = ((-1, -1), (1, -1), (-1, 1), (1, 1))
AXIS_TAPS = ((-1, 0), (1, 0), (0, -1), (0, 1))
SCENES = {
    "tocha no meio": (np.array([4.5, 1.68, 4.5]), np.array([5.5, 5.5])),
    "tocha perto da parede": (np.array([1.5, 1.68, 4.5]), np.array([2.5, 3.0])),
    "tocha no canto": (np.array([1.5, 2.68, 1.5]), np.array([0.1, 2.5])),
}


def still_camera_subpixel_error(eye):
    """Erro em pixels, em precisão simples, ao levar um pixel ao mundo e de volta com a câmera parada."""
    forward = np.array([0.6, -0.5, 0.7])
    forward /= np.linalg.norm(forward)
    right = np.cross(forward, [0.0, 1.0, 0.0])
    right /= np.linalg.norm(right)
    view = np.eye(4)
    view[:3, :3] = np.stack([right, np.cross(right, forward), -forward])
    view[:3, 3] = -view[:3, :3] @ eye
    near = 0.1
    focal = 1.0 / np.tan(np.radians(35.0))
    projection = np.array([
        [focal * VIEWPORT[1] / VIEWPORT[0], 0.0, 0.0, 0.0],
        [0.0, -focal, 0.0, 0.0],
        [0.0, 0.0, 0.0, near],
        [0.0, 0.0, -1.0, 0.0]])
    view_projection = projection @ view
    generator = np.random.default_rng(3)
    pixel = generator.integers(0, VIEWPORT, (20000, 2)).astype(np.float32)
    depth = (near / generator.uniform(1.0, 12.0, 20000)).astype(np.float32)
    clip = np.column_stack([(pixel + 0.5) / VIEWPORT.astype(np.float32) * 2.0 - 1.0, depth, np.ones_like(depth)])
    world = clip.astype(np.float32) @ np.linalg.inv(view_projection).T.astype(np.float32)
    world = np.column_stack([world[:, :3] / world[:, 3:], np.ones_like(depth)]).astype(np.float32)
    projected = world @ view_projection.T.astype(np.float32)
    column = (projected[:, 0] / projected[:, 3] * np.float32(0.5) + np.float32(0.5)) * np.float32(VIEWPORT[0])
    return np.abs(column - pixel[:, 0] - np.float32(0.5))


def trace(points, random_values):
    radiance, direction = room.floor_radiance(points, random_values, False)
    exits = np.where(direction > 0.0, (room.ROOM - points) / direction, -points / direction)
    axis = np.argmin(exits, axis=-1)[..., None]
    hit = points + direction * np.take_along_axis(exits, axis, axis=-1)
    normal = -np.sign(np.take_along_axis(direction, axis, axis=-1)) * np.eye(3)[axis[..., 0]]
    return radiance, hit, normal


def target_density(radiance, hit, normal, points):
    delta = hit - points
    distance = np.linalg.norm(delta, axis=-1)
    direction = delta / np.maximum(distance, 1e-9)[..., None]
    cosine = direction[..., 1]
    valid = ((radiance > 1e-6) & (distance > MINIMUM_HIT_DISTANCE) & (cosine > MINIMUM_COSINE)
             & (np.sum(-direction * normal, axis=-1) > MINIMUM_COSINE))
    return np.where(valid, radiance * cosine, 0.0), np.maximum(cosine, 0.0)


def reconnection_jacobian(hit, normal, destination, source):
    from_source, from_destination = hit - source, hit - destination
    source_squared = np.maximum(np.sum(from_source ** 2, axis=-1), 1e-4)
    destination_squared = np.maximum(np.sum(from_destination ** 2, axis=-1), 1e-4)
    source_cosine = np.maximum(np.sum(-normal * from_source, axis=-1) / np.sqrt(source_squared), MINIMUM_COSINE)
    destination_cosine = np.sum(-normal * from_destination, axis=-1) / np.sqrt(destination_squared)
    ratio = destination_cosine / source_cosine * source_squared / destination_squared
    return np.where(destination_cosine <= MINIMUM_COSINE, 0.0, np.clip(ratio, 0.0, JACOBIAN_CLAMP))


def shifted(image, column, row):
    return np.roll(image, (row, column), axis=(0, 1))


def weighted_filter(image, weight, scale):
    total = image * weight
    total_weight = weight.copy()
    for column, row, tap_weight in FIRST_PASS_TAPS:
        total += shifted(image * weight, column * scale, row * scale) * tap_weight
        total_weight += shifted(weight, column * scale, row * scale) * tap_weight
    return total / np.maximum(total_weight, 1e-9)


def denoise(resolved, confidence, owned, weight_by_confidence):
    weight = np.where(owned, confidence if weight_by_confidence else (confidence > 0) * 1.0, 0.0)
    image = np.where(owned, weighted_filter(resolved, weight, 1), 0.0)
    image = np.where(owned, weighted_filter(image, owned * 1.0, 2), 0.0)
    diagonal = sum(shifted(image, column, row) for column, row in DIAGONAL_TAPS)
    axis = sum(shifted(image, column, row) for column, row in AXIS_TAPS)
    return np.where(owned, (image + 0.5 * diagonal) / 3.0, axis / 4.0)


def simulate(scene, drifting_share, weight_by_confidence, light_off=False):
    torch, origin = SCENES[scene]
    room.TORCH = torch
    room.EMITTER_MIN = np.floor(torch)
    room.EMITTER_MAX = room.EMITTER_MIN + 1.0
    generator = np.random.default_rng(1)
    shape = (PIXELS, PIXELS)
    column, row = np.meshgrid(np.arange(PIXELS), np.arange(PIXELS))
    points = np.stack([
        (column + 0.5) * PIXEL_SIZE + origin[0], np.full(shape, 0.01), (row + 0.5) * PIXEL_SIZE + origin[1]], axis=-1)
    pixel_hash = room.pcg_hash((column + row * VIEWPORT[0]).astype(np.uint32)) * room.UINT_SCALE
    offset = np.stack([np.modf(column * room.R2_ALPHA[0] + row * room.R2_ALPHA[1])[0], pixel_hash], axis=-1)
    radiance, weight, confidence, age = (np.zeros(shape) for _ in range(4))
    hit, normal = np.zeros(shape + (3,)), np.zeros(shape + (3,))
    images = []
    for frame in range(WARMUP_FRAMES + (LIGHT_OFF_FRAMES if light_off else MEASURED_FRAMES)):
        owned = ((column ^ row ^ frame) & 1) == 0
        traced = owned & ((((column >> 1) ^ (frame >> 1)) & 1) == 0)
        sample, sample_hit, sample_normal = trace(points, np.modf(offset + (frame // 4) * room.R2_ALPHA)[0])
        sample = np.where(traced & (not light_off or frame < WARMUP_FRAMES), sample, 0.0)
        density, _ = target_density(sample, sample_hit, sample_normal, points)
        weight_sum = np.where(density > 1e-6, sample, 0.0)

        alternating = 1 if frame & 1 else -1
        reversed_side = generator.random(shape) < drifting_share * 0.5
        source = (row, np.clip(column + np.where(reversed_side, -alternating, alternating), 0, PIXELS - 1))
        usable = (confidence[source] > 0) & (age[source] < MAXIMUM_AGE)
        previous_confidence = np.where(usable, np.minimum(confidence[source], MAXIMUM_CONFIDENCE), 0.0)
        previous_density, _ = target_density(radiance[source], hit[source], normal[source], points)
        previous_weight = (previous_density * weight[source] * previous_confidence
                           * reconnection_jacobian(hit[source], normal[source], points, points[source]))
        weight_sum = weight_sum + previous_weight
        total = traced + previous_confidence
        keep = usable & (~traced | ((previous_weight > 0.0) & (generator.random(shape) * weight_sum <= previous_weight)))

        age = np.where(keep, np.minimum(age[source] + 1, MAXIMUM_AGE), 0.0)
        radiance = np.where(keep, radiance[source], sample)
        hit = np.where(keep[..., None], hit[source], sample_hit)
        normal = np.where(keep[..., None], normal[source], sample_normal)
        density, cosine = target_density(radiance, hit, normal, points)
        weight = np.where((total > 0) & (density > 1e-6),
                          np.minimum(weight_sum / np.maximum(total * density, 1e-12), WEIGHT_CLAMP), 0.0)
        confidence = np.minimum(total, MAXIMUM_CONFIDENCE)
        if frame >= WARMUP_FRAMES - 1:
            images.append(denoise(radiance * weight * cosine, confidence, owned, weight_by_confidence))
    return np.array(images), points


def measure(images, expected):
    border = 10
    error = (images[1:] / expected - 1.0)[:, border:-border, border:-border]
    grain = float(np.sqrt(np.mean((error - error.mean(axis=(1, 2), keepdims=True)) ** 2)))
    bright_dots = float(np.quantile(error - np.median(error), 0.999))
    return grain, bright_dots, float(error.mean())


def check_shader_contract():
    wavefront = (SHADERS / "wavefront_pt.slang").read_text(encoding="utf-8")
    tolerance = re.search(r"GI_STILL_PIXEL_TOLERANCE\s*= ([0-9.]+);", wavefront)
    assert tolerance and float(tolerance.group(1)) == NEW_STILL_TOLERANCE
    assert "abs(subpixel_x) > GI_STILL_PIXEL_TOLERANCE" in wavefront
    assert "rt_gi_reservoir_confidence" in (SHADERS / "rt.slang").read_text(encoding="utf-8")


def main():
    check_shader_contract()
    near_error = still_camera_subpixel_error(NEAR_ORIGIN)
    far_error = still_camera_subpixel_error(FAR_FROM_ORIGIN)
    near_share = float(np.mean(near_error > OLD_STILL_TOLERANCE))
    far_share = float(np.mean(far_error > OLD_STILL_TOLERANCE))
    fixed_share = float(np.mean(far_error > NEW_STILL_TOLERANCE))
    print(f"pixels que escolhem o vizinho pelo erro de arredondamento: perto da origem {near_share:.1%}, "
          f"a 860 blocos {far_share:.1%}, a 860 blocos com a nova tolerância {fixed_share:.1%}")
    assert near_share < 0.01 and far_share > 0.5 and fixed_share == 0.0

    for scene in SCENES:
        before, points = simulate(scene, far_share, False)
        after, _ = simulate(scene, fixed_share, True)
        expected = room.reference(points, False, 768)
        before_result, after_result = measure(before, expected), measure(after, expected)
        for name, (grain, bright_dots, bias) in (("antes", before_result), ("depois", after_result)):
            print(f"{scene:<22} {name:<6} granulação={grain:.3f} pontos claros={bright_dots:+.3f} desvio={bias:+.3f}")
        assert after_result[0] < before_result[0] * 0.6, "a granulação não caiu o esperado"
        assert after_result[1] < before_result[1] * 0.7, "os pontos claros não caíram o esperado"
        assert abs(after_result[2]) < 0.01, "a média da luz desviou da referência"

    dark, _ = simulate("tocha no meio", fixed_share, True, light_off=True)
    remaining = float(dark[-1].mean() / dark[0].mean())
    print(f"luz que sobra {LIGHT_OFF_FRAMES} quadros depois de apagar a tocha: {remaining:.1%}")
    assert remaining < 0.01
    print("OK")


if __name__ == "__main__":
    main()
