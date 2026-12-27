import math
import random

from shader_constants import SHADERS, expect, read_constant

MINIMUM_HEIGHT_STEP = read_constant(SHADERS / "lib" / "atmospheric_fog.slang", "FOG_MINIMUM_HEIGHT_STEP")
NUMERIC_STEPS = 4000


def density(height_above_base, falloff):
    return 1.0 if height_above_base <= 0.0 else math.exp(-height_above_base / falloff)


def column(height_above_base, falloff):
    if height_above_base <= 0.0:
        return height_above_base
    return falloff * (1.0 - math.exp(-height_above_base / falloff))


def closed_depth(start, end, length, base, falloff, base_density):
    start_above, end_above = start - base, end - base
    step = end_above - start_above
    if abs(step) < MINIMUM_HEIGHT_STEP:
        average = density((start_above + end_above) * 0.5, falloff)
    else:
        average = (column(end_above, falloff) - column(start_above, falloff)) / step
    return base_density * average * length


def numeric_depth(start, end, length, base, falloff, base_density):
    total = sum(
        density(start + (end - start) * (index + 0.5) / NUMERIC_STEPS - base, falloff)
        for index in range(NUMERIC_STEPS)
    )
    return base_density * length * total / NUMERIC_STEPS


def main():
    generator = random.Random(98)
    cases = [
        ("horizontal", lambda start: start),
        ("quase horizontal", lambda start: start + generator.uniform(-0.1, 0.1)),
        ("para cima", lambda start: start + generator.uniform(1.0, 400.0)),
        ("para baixo", lambda start: start - generator.uniform(1.0, 400.0)),
    ]
    for name, end_height in cases:
        largest_error = 0.0
        for _ in range(150):
            base = generator.uniform(60.0, 240.0)
            falloff = generator.uniform(1.0, 60.0)
            start = base + generator.uniform(-60.0, 120.0)
            end = end_height(start)
            length = max(abs(end - start) * generator.uniform(1.0, 4.0), generator.uniform(1.0, 600.0))
            closed = closed_depth(start, end, length, base, falloff, 0.02)
            numeric = numeric_depth(start, end, length, base, falloff, 0.02)
            if not math.isfinite(closed) or closed < 0.0:
                raise SystemExit(f"FALHOU: valor inválido em raio {name}")
            largest_error = max(largest_error, abs(math.exp(-closed) - math.exp(-numeric)))
            if numeric > 1e-4:
                largest_error = max(largest_error, abs(closed - numeric) / numeric)
        expect(largest_error < 0.01, f"raio {name}: erro máximo de {largest_error * 100.0:.3f}%")


if __name__ == "__main__":
    main()
