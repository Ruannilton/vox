import math
import random
import re
import sys
from pathlib import Path

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
SHADER_DIRECTORY = REPOSITORY_ROOT / "src" / "assets" / "shaders" / "lib"
BUILDER_SOURCE = REPOSITORY_ROOT / "tools" / "vox-pack-cli" / "src" / "builder_assets.rs"
LEAVES_PER_GROUP = 8
VISIBLE_FACES_MAXIMUM = 3
SPRITE_RADIUS = 1.0
SAMPLES = 20000


def shader_constants(name: str) -> dict[str, float]:
    text = (SHADER_DIRECTORY / name).read_text(encoding="utf-8")
    return {key: float(value) for key, value in re.findall(r"static const \w+\s+(\w+)\s*=\s*([\d.]+)u?;", text)}


def builder_constants() -> dict[str, float]:
    text = BUILDER_SOURCE.read_text(encoding="utf-8")
    return {key: float(value) for key, value in re.findall(r"const (FOLIAGE_\w+): f64 = (-?[\d.]+);", text)}


def tuft_overhang(foliage: dict[str, float]) -> float:
    generator = random.Random(1)
    half = foliage["FOLIAGE_TUFT_HALF_SIZE"]
    worst = 0.0
    for _ in range(SAMPLES):
        turn = foliage["FOLIAGE_TUFT_TURN"] * generator.choice((-1, 1, generator.uniform(-1, 1)))
        tilts = [foliage["FOLIAGE_TUFT_TILT"] * generator.choice((-1, 1)) for _ in range(2)]
        lift = foliage["FOLIAGE_TUFT_LIFT_MINIMUM"] + foliage["FOLIAGE_TUFT_LIFT_RANGE"] * generator.random()
        angle = generator.uniform(0, math.tau)
        across, along = (half * SPRITE_RADIUS * value for value in (math.cos(angle), math.sin(angle)))
        side = across * math.cos(turn) - along * math.sin(turn)
        rise = across * math.sin(turn) + along * math.cos(turn)
        outward = lift + across * tilts[0] + along * tilts[1]
        worst = max(worst, abs(side) - 0.5, abs(rise) - 0.5, outward)
    return worst


def plant_overhang(foliage: dict[str, float], builder: dict[str, float]) -> float:
    scale = 1 + foliage["FOLIAGE_SCATTER_SCALE"]
    horizontal = builder["FOLIAGE_MESH_RADIUS"] * scale + foliage["FOLIAGE_SCATTER_REACH"] - 0.5
    return max(horizontal, builder["FOLIAGE_MESH_TOP"] * scale - 1, -builder["FOLIAGE_MESH_BOTTOM"] * scale)


def main() -> int:
    foliage = shader_constants("foliage.slang")
    limits = shader_constants("constants.slang")
    overhang = foliage["FOLIAGE_OVERHANG"]
    checks = {
        "vertices de 8 folhas": (LEAVES_PER_GROUP * VISIBLE_FACES_MAXIMUM * 8, limits["MESH_VERTEX_MAXIMUM"]),
        "triangulos de 8 folhas": (LEAVES_PER_GROUP * VISIBLE_FACES_MAXIMUM * 4, limits["MESH_TRIANGLE_MAXIMUM"]),
        "vertices de 8 plantas": (LEAVES_PER_GROUP * limits["MAX_TEMPLATE_VERTICES"], limits["MESH_VERTEX_MAXIMUM"]),
        "triangulos de 8 plantas": (LEAVES_PER_GROUP * limits["MAX_TEMPLATE_TRIANGLES"], limits["MESH_TRIANGLE_MAXIMUM"]),
        "sobra do tufo": (tuft_overhang(foliage), overhang),
        "sobra da planta": (plant_overhang(foliage, builder_constants()), overhang),
    }
    failures = 0
    for name, (value, limit) in checks.items():
        passed = value <= limit + 1e-9
        failures += not passed
        print(f"{'ok   ' if passed else 'FALHA'} {name}: {value:.3f} de {limit:.3f}")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
