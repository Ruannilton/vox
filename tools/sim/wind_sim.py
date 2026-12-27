import numpy as np

from shader_constants import ENGINE, SHADERS, expect, read_constant

CONSTANTS = SHADERS / "lib" / "constants.slang"
WIND = ENGINE / "wind.rs"
GUST_CELLS = read_constant(WIND, "GUST_CELL_BLOCKS")
GUST_WEIGHTS = read_constant(WIND, "GUST_WEIGHTS")
GUST_MASK = read_constant(WIND, "GUST_LATTICE_MASK")
GUST_SEEDS = (0x51AB7C03, 0x1F83D9AB)
BLADE_REACH = read_constant(CONSTANTS, "WIND_SWAY_BLADE_REACH")
LEAF_REACH = read_constant(CONSTANTS, "WIND_SWAY_LEAF_REACH")
FULL_SPEED = read_constant(CONSTANTS, "WIND_SWAY_FULL_SPEED")
RUST_POINTS = [(0.0, 0.0), (5.5, -3.25), (130.75, 512.5), (-900.125, 77.0)]


def multiply(value, factor):
    return (value * np.uint64(factor)) & np.uint64(0xFFFFFFFF)


def lattice_value(cell_x, cell_z, seed):
    value = np.uint64(seed) ^ multiply(cell_x & GUST_MASK, 0x8DA6B343) ^ multiply(cell_z & GUST_MASK, 0xD8163841)
    for _ in range(2):
        value = multiply(value ^ (value >> np.uint64(16)), 0x45D9F3B3)
    return ((value ^ (value >> np.uint64(16))) & np.uint64(0xFFFF)).astype(np.float64) / 65535.0


def gust_noise(x, z):
    total = np.zeros(np.broadcast(x, z).shape)
    for cell_blocks, weight, seed in zip(GUST_CELLS, GUST_WEIGHTS, GUST_SEEDS):
        scaled_x, scaled_z = np.asarray(x) / cell_blocks, np.asarray(z) / cell_blocks
        cell_x, cell_z = np.floor(scaled_x).astype(np.int64), np.floor(scaled_z).astype(np.int64)
        amount_x, amount_z = scaled_x - cell_x, scaled_z - cell_z
        fraction_x = amount_x * amount_x * (3.0 - 2.0 * amount_x)
        fraction_z = amount_z * amount_z * (3.0 - 2.0 * amount_z)

        def corner(step_x, step_z):
            wrapped_x = ((cell_x + step_x) & GUST_MASK).astype(np.uint64)
            wrapped_z = ((cell_z + step_z) & GUST_MASK).astype(np.uint64)
            return lattice_value(wrapped_x, wrapped_z, seed)

        near_row = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * fraction_x
        far_row = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * fraction_x
        total += weight * ((near_row + (far_row - near_row) * fraction_z) * 2.0 - 1.0)
    return total


def sway_length(speed, phase, reach):
    bend = np.clip(speed / FULL_SPEED, 0.0, 1.0)
    shake = np.sqrt(bend)
    along = 0.55 * bend + 0.35 * shake * np.sin(phase)
    across = 0.25 * shake * np.sin(phase * 0.73 + 1.7)
    length = np.hypot(along, across)
    return length * reach / np.maximum(length, 1.0)


def check_shared_constants():
    pairs = [
        ("WIND_GUST_CELL_WIDE", GUST_CELLS[0]),
        ("WIND_GUST_CELL_NARROW", GUST_CELLS[1]),
        ("WIND_GUST_WEIGHT_WIDE", GUST_WEIGHTS[0]),
        ("WIND_GUST_WEIGHT_NARROW", GUST_WEIGHTS[1]),
        ("WIND_GUST_LATTICE_MASK", GUST_MASK),
        ("WIND_ALTITUDE_GAIN", read_constant(WIND, "ALTITUDE_GAIN")),
        ("WIND_SOURCE_SPREAD", read_constant(WIND, "SOURCE_SPREAD")),
        ("WIND_MAX_SOURCES", read_constant(WIND, "MAX_WIND_SOURCES")),
    ]
    for name, engine_value in pairs:
        expect(read_constant(CONSTANTS, name) == engine_value, f"{name} igual na engine e no shader")
    shader = (SHADERS / "lib" / "wind.slang").read_text(encoding="utf-8")
    engine = WIND.read_text(encoding="utf-8").replace("_", "")
    for seed in GUST_SEEDS:
        expect(f"0x{seed:08X}u" in shader and f"0x{seed:08X}" in engine, f"semente 0x{seed:08X} igual nos dois lados")


def check_gusts():
    generator = np.random.default_rng(7)
    x, z = generator.uniform(-9000.0, 9000.0, (2, 400_000))
    values = gust_noise(x, z)
    expect(np.abs(values).max() <= 1.0, "rajada fica entre -1 e 1")
    expect(abs(values.mean()) < 0.03, f"rajada tem média perto de zero ({values.mean():.4f})")
    step = 0.05
    change = np.abs(gust_noise(x + step, z) - values).max()
    expect(change < 0.05, f"rajada é contínua ao andar {step} bloco ({change:.4f})")
    period = GUST_CELLS[0] * (GUST_MASK + 1)
    expect(np.allclose(gust_noise(x + period, z - period), values, atol=1e-6), "deslocamento reduzido ao período não muda a rajada")


def check_sway():
    speed, phase = np.meshgrid(np.linspace(0.0, 60.0, 241), np.linspace(0.0, 200.0, 4001))
    expect(sway_length(speed, phase, BLADE_REACH).max() <= BLADE_REACH, "planta nunca passa da margem usada no culling")
    expect(LEAF_REACH <= BLADE_REACH, "folha cabe na mesma margem")
    expect(sway_length(0.0, 3.0, BLADE_REACH) == 0.0, "sem vento a planta fica parada")


if __name__ == "__main__":
    check_shared_constants()
    check_gusts()
    check_sway()
    print("valores de referência:", [round(float(gust_noise(*point)), 6) for point in RUST_POINTS])
