#!/usr/bin/env python3
"""Simulacao da luz indireta reduzida: cobertura dos raios e media da radiancia no ReSTIR temporal."""

import random

WIDTH = 32
HEIGHT = 16
HALF_WIDTH = (WIDTH + 1) // 2
MAX_CONFIDENCE = {False: 12, True: 24}
MAX_AGE = {False: 24, True: 96}
BRIGHT_RADIANCE = 4.0
DIM_RADIANCE = 0.2
BRIGHT_PROBABILITY = 0.2
WARMUP_FRAMES = 64
MEASURED_FRAMES = 1200
TOLERANCE = 0.05


def x_parity(y, frame_index):
    return (y ^ frame_index) & 1


def full_pixel(half_x, y, frame_index):
    return half_x * 2 + x_parity(y, frame_index)


def traces_ray(half_x, frame_index, reduced):
    if not reduced:
        return True
    return ((half_x ^ (frame_index >> 1)) & 1) == 0


def check_coverage(reduced, period):
    for start in range(8):
        hits = {}
        for frame_index in range(start, start + period):
            for y in range(HEIGHT):
                for half_x in range(HALF_WIDTH):
                    if traces_ray(half_x, frame_index, reduced):
                        key = (full_pixel(half_x, y, frame_index), y)
                        hits[key] = hits.get(key, 0) + 1
        assert len(hits) == WIDTH * HEIGHT, f"periodo {period}: {len(hits)} pixels cobertos"
        assert set(hits.values()) == {1}, f"periodo {period}: repeticoes {set(hits.values())}"


def history_source(x, frame_index, y):
    previous_parity = x_parity(y, (frame_index ^ 1) & 1)
    if (x & 1) == previous_parity:
        return x
    preferred = 1 if (frame_index & 1) != 0 else -1
    for offset in (preferred, -preferred):
        candidate = min(max(x + offset, 0), WIDTH - 1)
        if (candidate & 1) == previous_parity:
            return candidate
    return None


def temporal(sample, history, keep_dark_history, generator):
    weight_sum = sample if sample is not None else 0.0
    confidence = 1 if sample is not None else 0
    selected = sample
    age = 0
    if history is not None:
        previous_radiance, previous_weight, previous_confidence, previous_age = history
        usable = previous_confidence > 0 and previous_age < MAX_AGE[keep_dark_history] and (previous_weight > 0.0 or keep_dark_history)
        if usable:
            clamped = min(previous_confidence, MAX_CONFIDENCE[keep_dark_history])
            previous_contribution = previous_radiance * previous_weight * clamped
            if previous_contribution > 0.0 or keep_dark_history:
                weight_sum += previous_contribution
                confidence += clamped
                replaces = previous_contribution > 0.0 and generator.random() * weight_sum <= previous_contribution
                if sample is None or replaces:
                    selected = previous_radiance
                    age = min(previous_age + 1, MAX_AGE[keep_dark_history])
    if confidence == 0:
        return None
    final_weight = weight_sum / (confidence * selected) if selected and selected > 1e-6 else 0.0
    return (selected, final_weight, min(confidence, MAX_CONFIDENCE[keep_dark_history]), age)


def true_mean(dim_radiance):
    return BRIGHT_PROBABILITY * BRIGHT_RADIANCE + (1.0 - BRIGHT_PROBABILITY) * dim_radiance


def simulate(reduced, missing_ray_is_black, seed, dim_radiance=DIM_RADIANCE):
    generator = random.Random(seed)
    previous = {}
    total = 0.0
    measured = 0
    for frame_index in range(WARMUP_FRAMES + MEASURED_FRAMES):
        current = {}
        for y in range(HEIGHT):
            for half_x in range(HALF_WIDTH):
                sample = None
                if traces_ray(half_x, frame_index, reduced):
                    bright = generator.random() < BRIGHT_PROBABILITY
                    sample = BRIGHT_RADIANCE if bright else dim_radiance
                elif missing_ray_is_black:
                    sample = 0.0
                source = history_source(full_pixel(half_x, y, frame_index), frame_index, y)
                history = None if source is None else previous.get((source >> 1, y))
                current[(half_x, y)] = temporal(sample, history, reduced, generator)
        previous = current
        if frame_index >= WARMUP_FRAMES:
            for reservoir in current.values():
                if reservoir is None:
                    if reduced:
                        continue
                    measured += 1
                    continue
                total += reservoir[0] * reservoir[1]
                measured += 1
    return total / measured


def main():
    check_coverage(reduced=False, period=2)
    check_coverage(reduced=True, period=4)
    print("cobertura: completo = 1 raio por pixel a cada 2 quadros; reduzido = 1 a cada 4")

    full = simulate(reduced=False, missing_ray_is_black=False, seed=1)
    reduced = simulate(reduced=True, missing_ray_is_black=False, seed=2)
    naive = simulate(reduced=True, missing_ray_is_black=True, seed=3)
    print(f"media real={true_mean(DIM_RADIANCE):.4f} completo={full:.4f} reduzido={reduced:.4f} "
          f"(raio ausente como amostra preta={naive:.4f})")
    assert abs(reduced - full) / full < TOLERANCE, "reduzido desvia do completo"
    assert abs(reduced - true_mean(DIM_RADIANCE)) / true_mean(DIM_RADIANCE) < TOLERANCE, "reduzido desvia da media real"
    assert naive < full * (1.0 - TOLERANCE), "controle negativo nao detectou o vies"

    dark_full = simulate(reduced=False, missing_ray_is_black=False, seed=1, dim_radiance=0.0)
    dark_reduced = simulate(reduced=True, missing_ray_is_black=False, seed=2, dim_radiance=0.0)
    print(f"amostras pretas: media real={true_mean(0.0):.4f} completo={dark_full:.4f} reduzido={dark_reduced:.4f} "
          "(completo descarta historico de peso zero)")
    assert abs(dark_reduced - true_mean(0.0)) / true_mean(0.0) < TOLERANCE, "reduzido desvia com amostras pretas"
    print("OK")


if __name__ == "__main__":
    main()
