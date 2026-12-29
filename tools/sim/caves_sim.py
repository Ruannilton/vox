import math
import re
import struct
import sys
from pathlib import Path

try:
    import numpy as np
except ModuleNotFoundError:
    np = None

SHADERS = Path(__file__).resolve().parents[2] / "src/assets/shaders"
PRIME_X = 501125321
PRIME_Y = 1136930381
PRIME_Z = 1720413743
HASH_MULTIPLIER = 0x27D4EB2D
UINT32_MASK = 0xFFFFFFFF
SEEDS = (13388, 1, 77, 4242, 987654)
AREA_SIDE = 160
WORLD_TOP = 208
SEA_LEVEL = 128
WALKING_HEIGHT = 3


def read_constants():
    source = (SHADERS / "worldgen_api.slang").read_text(encoding="utf-8")
    pairs = re.findall(r"public static const (?:float|int) (CAVE_\w+) = ([-\d.]+);", source)
    return {name: float(value) if "." in value else int(value) for name, value in pairs}


def read_gradients(name):
    source = (SHADERS / "lib/FastNoiseLite.slang").read_text(encoding="utf-8")
    body = re.search(r"static const float " + name + r"\[\] =\s*\{(.*?)\};", source, re.S).group(1)
    values = [float(value) for value in re.findall(r"-?\d*\.?\d+", body)]
    if np is not None:
        return np.array(values, dtype=np.float32)
    return [struct.unpack("f", struct.pack("f", value))[0] for value in values]


CAVE = read_constants()
GRADIENTS_3D = read_gradients("GRADIENTS_3D")
GRADIENTS_2D = read_gradients("GRADIENTS_2D")


def as_signed(value):
    value &= UINT32_MASK
    return value - (1 << 32) if value >= 1 << 31 else value


def hash_lattice(seed, primed):
    value = np.full(primed[0].shape, as_signed(seed), dtype=np.int32)
    for axis in primed:
        value = value ^ axis
    with np.errstate(over="ignore"):
        value = value * np.int32(HASH_MULTIPLIER)
    return value ^ (value >> 15)


def gradient_3d(seed, primed, offsets):
    index = hash_lattice(seed, primed) & (63 << 2)
    return sum(offsets[axis] * GRADIENTS_3D[index | axis] for axis in range(3))


def gradient_2d(seed, primed, offsets):
    index = hash_lattice(seed, primed) & (127 << 1)
    return offsets[0] * GRADIENTS_2D[index] + offsets[1] * GRADIENTS_2D[index | 1]


def fourth_power(value):
    clipped = np.maximum(value, 0)
    return (clipped * clipped) * (clipped * clipped)


def interp_quintic(t):
    return t * t * t * (t * (t * np.float32(6.0) - np.float32(15.0)) + np.float32(10.0))


def lerp(a, b, t):
    return a + t * (b - a)


def ping_pong(value):
    t = value - np.trunc(value * np.float32(0.5)).astype(np.float32) * np.float32(2.0)
    return np.where(t < np.float32(1.0), t, np.float32(2.0) - t)


def fractal_bounding(octaves, gain):
    abs_gain = abs(gain)
    amp = abs_gain
    amp_fractal = 1.0
    for _ in range(1, octaves):
        amp_fractal += amp
        amp *= abs_gain
    return np.float32(1.0 / amp_fractal)


def simplex_3d(seed, frequency, position):
    scaled = [np.asarray(axis, dtype=np.float32) * np.float32(frequency) for axis in position]
    rotation = sum(scaled) * np.float32(2.0 / 3.0)
    skewed = [rotation - axis for axis in scaled]
    cells = [np.where(axis >= 0, axis + 0.5, axis - 0.5).astype(np.int32) for axis in skewed]
    offsets = [axis - cell.astype(np.float32) for axis, cell in zip(skewed, cells)]
    signs = [np.where(axis >= 0, -1, 1).astype(np.int32) for axis in offsets]
    distances = [sign * -axis for sign, axis in zip(signs, offsets)]
    primes = [np.int32(PRIME_X), np.int32(PRIME_Y), np.int32(PRIME_Z)]
    value = np.zeros(scaled[0].shape, dtype=np.float32)
    with np.errstate(over="ignore"):
        lattice = [cell * prime for cell, prime in zip(cells, primes)]
        falloff = 0.6 - sum(axis * axis for axis in offsets)
        for turn in range(2):
            value += fourth_power(falloff) * gradient_3d(seed, lattice, offsets)
            first, second, third = distances
            takes_first = (first >= second) & (first >= third)
            takes_second = ~takes_first & (second > first) & (second >= third)
            takes = [takes_first, takes_second, ~takes_first & ~takes_second]
            near_offsets = [axis + take * sign for axis, take, sign in zip(offsets, takes, signs)]
            near_lattice = [
                axis - take * sign * prime for axis, take, sign, prime in zip(lattice, takes, signs, primes)
            ]
            near_falloff = falloff + 1 - sum(
                take * sign * 2 * axis for take, sign, axis in zip(takes, signs, near_offsets)
            )
            value += fourth_power(near_falloff) * gradient_3d(seed, near_lattice, near_offsets)
            if turn == 1:
                break
            distances = [0.5 - distance for distance in distances]
            offsets = [sign * distance for sign, distance in zip(signs, distances)]
            falloff = falloff + (0.75 - distances[0]) - (distances[1] + distances[2])
            lattice = [axis + ((sign >> 1) & prime) for axis, sign, prime in zip(lattice, signs, primes)]
            signs = [-sign for sign in signs]
            seed = ~seed
    return value * np.float32(32.69428253173828125)


def perlin_3d(seed, frequency, position):
    x, y, z = [np.asarray(axis, dtype=np.float32) * np.float32(frequency) for axis in position]
    x0 = np.floor(x).astype(np.int32)
    y0 = np.floor(y).astype(np.int32)
    z0 = np.floor(z).astype(np.int32)
    xd0 = x - x0.astype(np.float32)
    yd0 = y - y0.astype(np.float32)
    zd0 = z - z0.astype(np.float32)
    xd1 = xd0 - np.float32(1.0)
    yd1 = yd0 - np.float32(1.0)
    zd1 = zd0 - np.float32(1.0)
    xs = interp_quintic(xd0)
    ys = interp_quintic(yd0)
    zs = interp_quintic(zd0)
    with np.errstate(over="ignore"):
        px0 = x0 * np.int32(PRIME_X)
        py0 = y0 * np.int32(PRIME_Y)
        pz0 = z0 * np.int32(PRIME_Z)
        px1 = px0 + np.int32(PRIME_X)
        py1 = py0 + np.int32(PRIME_Y)
        pz1 = pz0 + np.int32(PRIME_Z)
        xf00 = lerp(gradient_3d(seed, (px0, py0, pz0), (xd0, yd0, zd0)),
                    gradient_3d(seed, (px1, py0, pz0), (xd1, yd0, zd0)), xs)
        xf10 = lerp(gradient_3d(seed, (px0, py1, pz0), (xd0, yd1, zd0)),
                    gradient_3d(seed, (px1, py1, pz0), (xd1, yd1, zd0)), xs)
        xf01 = lerp(gradient_3d(seed, (px0, py0, pz1), (xd0, yd0, zd1)),
                    gradient_3d(seed, (px1, py0, pz1), (xd1, yd0, zd1)), xs)
        xf11 = lerp(gradient_3d(seed, (px0, py1, pz1), (xd0, yd1, zd1)),
                    gradient_3d(seed, (px1, py1, pz1), (xd1, yd1, zd1)), xs)
    yf0 = lerp(xf00, xf10, ys)
    yf1 = lerp(xf01, xf11, ys)
    return lerp(yf0, yf1, zs) * np.float32(0.964921414852142333984375)


def fractal_3d(noise_type, fractal_type, seed, frequency, octaves, lacunarity, gain, position):
    single_fn = perlin_3d if noise_type == "perlin" else simplex_3d
    if octaves <= 1 or fractal_type == "none":
        return single_fn(seed, frequency, position)
    scaled = [np.asarray(axis, dtype=np.float32) * np.float32(frequency) for axis in position]
    total = np.zeros(scaled[0].shape, dtype=np.float32)
    amp = fractal_bounding(octaves, gain)
    cur_seed = as_signed(seed)
    lac = np.float32(lacunarity)
    gain_f = np.float32(gain)
    for _ in range(octaves):
        sample = single_fn(cur_seed, np.float32(1.0), scaled)
        if fractal_type == "fbm":
            total += sample * amp
        elif fractal_type == "ridged":
            abs_val = np.abs(sample)
            total += (abs_val * np.float32(-2.0) + np.float32(1.0)) * amp
        elif fractal_type == "pingpong":
            pp = ping_pong((sample + np.float32(1.0)) * np.float32(2.0))
            total += (pp - np.float32(0.5)) * np.float32(2.0) * amp
        cur_seed = as_signed(cur_seed + 1)
        scaled = [axis * lac for axis in scaled]
        amp = np.float32(amp * gain_f)
    return total


def simplex_2d(seed, frequency, world_x, world_z):
    root = math.sqrt(3.0)
    unskew = (3 - root) / 6
    scaled = [np.asarray(axis, dtype=np.float64) * frequency for axis in (world_x, world_z)]
    skew = sum(scaled) * 0.5 * (root - 1)
    skewed = [axis + skew for axis in scaled]
    cells = [np.floor(axis).astype(np.int32) for axis in skewed]
    fractions = [axis - cell for axis, cell in zip(skewed, cells)]
    shared = sum(fractions) * unskew
    first = [axis - shared for axis in fractions]
    middle_x = (first[0] >= first[1]).astype(np.int32)
    corners = [(0, 0), (middle_x, 1 - middle_x), (1, 1)]
    value = np.zeros(first[0].shape)
    with np.errstate(over="ignore"):
        for order, (corner_x, corner_z) in enumerate(corners):
            offsets = [
                first[0] - corner_x + order * unskew,
                first[1] - corner_z + order * unskew,
            ]
            lattice = [
                (cells[0] + corner_x).astype(np.int32) * np.int32(PRIME_X),
                (cells[1] + corner_z).astype(np.int32) * np.int32(PRIME_Y),
            ]
            falloff = 0.5 - offsets[0] ** 2 - offsets[1] ** 2
            value += fourth_power(falloff) * gradient_2d(seed, lattice, offsets)
    return value * 99.83685446303647


def tunnel_seed(seed, tunnel_index):
    return as_signed(seed ^ (((tunnel_index + 1) * 0x5BD1E995) & UINT32_MASK))


def terrain_heights(seed, world_x, world_z):
    hills = simplex_2d(seed + 501, 0.0035, world_x, world_z)
    detail = simplex_2d(seed + 502, 0.02, world_x, world_z)
    return np.clip(np.floor(150 + 34 * hills + 4 * detail), 90, WORLD_TOP - 1).astype(np.int32)


def wet_columns(seed, world_x, world_z, heights):
    river = np.abs(simplex_2d(seed + 503, 0.003, world_x, world_z)) < 0.02
    return river | (heights < SEA_LEVEL)


def grow_mask(mask, reach):
    padded = np.pad(mask, reach, mode="edge")
    grown = np.zeros_like(mask)
    size_x, size_z = mask.shape
    for offset_x in range(2 * reach + 1):
        for offset_z in range(2 * reach + 1):
            grown |= padded[offset_x:offset_x + size_x, offset_z:offset_z + size_z]
    return grown


def smoothstep(first, last, value):
    ratio = np.clip((value - first) / (last - first), 0, 1)
    return ratio * ratio * (3 - 2 * ratio)


def generate_caves(seed, origin=(0, 0), side=AREA_SIDE):
    world_x, world_z = np.meshgrid(
        np.arange(origin[0], origin[0] + side), np.arange(origin[1], origin[1] + side), indexing="ij"
    )
    heights = terrain_heights(seed, world_x, world_z)
    wet = wet_columns(seed, world_x, world_z, heights)
    reach = CAVE["CAVE_WATER_STEP"] * CAVE["CAVE_WATER_STEPS"]
    allowed = ~grow_mask(wet, reach) & (heights > SEA_LEVEL + CAVE["CAVE_SEA_MARGIN"])
    entrance_noise = simplex_2d(tunnel_seed(seed, 2), CAVE["CAVE_ENTRANCE_FREQUENCY"], world_x, world_z)
    opening = smoothstep(CAVE["CAVE_ENTRANCE_START"], CAVE["CAVE_ENTRANCE_FULL"], entrance_noise)
    roof = np.ceil(CAVE["CAVE_MINIMUM_ROOF"] * (1 - opening)).astype(np.int32)

    levels = np.arange(WORLD_TOP)
    depth = heights[:, :, None] - levels[None, None, :]
    underground = depth >= 0
    can_carve = (
        allowed[:, :, None]
        & underground
        & (depth <= CAVE["CAVE_MAXIMUM_DEPTH"])
        & (levels[None, None, :] >= CAVE["CAVE_WORLD_FLOOR"])
        & (depth >= roof[:, :, None])
    )
    width = CAVE["CAVE_TUNNEL_WIDTH"] + CAVE["CAVE_DEEP_WIDENING"] * depth / CAVE["CAVE_MAXIMUM_DEPTH"]
    position = np.broadcast_arrays(
        world_x[:, :, None], levels[None, None, :] * CAVE["CAVE_VERTICAL_STRETCH"], world_z[:, :, None]
    )
    carved = can_carve
    for tunnel_index in range(2):
        noise = simplex_3d(tunnel_seed(seed, tunnel_index), CAVE["CAVE_TUNNEL_FREQUENCY"], position)
        carved = carved & (np.abs(noise) <= width)
    return heights, wet, roof, depth, underground, carved


def generate_layered_caves(seed, layers, config, width_scale=1.0, origin=(0, 0), side=96):
    world_x, world_z = np.meshgrid(
        np.arange(origin[0], origin[0] + side), np.arange(origin[1], origin[1] + side), indexing="ij"
    )
    heights = terrain_heights(seed, world_x, world_z)
    wet = wet_columns(seed, world_x, world_z, heights)
    allowed = ~grow_mask(wet, config["water_guard_radius"]) & (heights > SEA_LEVEL + config["sea_margin"])
    entrance_noise = simplex_2d(tunnel_seed(seed, 2), config["entrance_frequency"], world_x, world_z)
    opening = smoothstep(config["entrance_start"], config["entrance_full"], entrance_noise)
    roof = np.ceil(config["minimum_roof"] * (1 - opening)).astype(np.int32)

    levels = np.arange(WORLD_TOP)
    depth = heights[:, :, None] - levels[None, None, :]
    alt = levels[None, None, :]
    base_mask = (
        allowed[:, :, None]
        & (depth >= 0)
        & (depth <= config["maximum_depth"])
        & (alt >= config["world_floor"])
        & (depth >= roof[:, :, None])
    )
    combined = np.zeros_like(base_mask)
    for idx, layer in enumerate(layers):
        layer_mask = (
            base_mask
            & (depth >= layer["depth_min"])
            & (depth <= layer["depth_max"])
            & (alt >= layer["altitude_min"])
            & (alt <= layer["altitude_max"])
        )
        if not layer_mask.any():
            continue
        pos = np.broadcast_arrays(
            world_x[:, :, None],
            alt * np.float32(layer["vertical_stretch"]),
            world_z[:, :, None],
        )
        layer_seed = as_signed(seed ^ layer["seed_offset"] ^ ((idx + 1) * 0x9E3779B9 & UINT32_MASK))
        depth_span = max(1, layer["depth_max"] - layer["depth_min"])
        depth_t = np.clip((depth - layer["depth_min"]) / depth_span, 0.0, 1.0)
        threshold = (layer["threshold"] + layer["deep_widening"] * depth_t) * width_scale
        if layer["kind"] == "tunnel":
            n0 = fractal_3d(
                layer["noise_type"], layer["fractal_type"], layer_seed,
                layer["frequency"], layer["octaves"], layer["lacunarity"], layer["gain"], pos
            )
            n1 = fractal_3d(
                layer["noise_type"], layer["fractal_type"], as_signed(layer_seed ^ 0x5BD1E995),
                layer["frequency"], layer["octaves"], layer["lacunarity"], layer["gain"], pos
            )
            hit = (np.abs(n0) <= threshold) & (np.abs(n1) <= threshold)
        elif layer["kind"] == "cavern":
            n0 = fractal_3d(
                layer["noise_type"], layer["fractal_type"], layer_seed,
                layer["frequency"], layer["octaves"], layer["lacunarity"], layer["gain"], pos
            )
            hit = n0 > (1.0 - threshold)
        elif layer["kind"] == "fissure":
            n0 = fractal_3d(
                layer["noise_type"], layer["fractal_type"], layer_seed,
                layer["frequency"], layer["octaves"], layer["lacunarity"], layer["gain"], pos
            )
            hit = np.abs(n0) <= threshold
        else:
            raise ValueError(f"tipo de camada desconhecido: {layer['kind']}")
        combined |= layer_mask & hit
    return heights, wet, roof, depth, combined


def connected_groups(cells):
    labels = np.where(cells, np.arange(1, cells.size + 1).reshape(cells.shape), 0)
    while True:
        previous = labels
        labels = labels.copy()
        for axis in range(3):
            for direction in (1, -1):
                shifted = np.moveaxis(labels, axis, 0)
                source = shifted[:-1] if direction == 1 else shifted[1:]
                target = shifted[1:] if direction == 1 else shifted[:-1]
                np.maximum(target, source, out=target, where=target > 0)
        if np.array_equal(previous, labels):
            return labels


def standing_cells(carved, levels_above=WALKING_HEIGHT):
    standing = carved.copy()
    for level in range(1, levels_above):
        standing[:, :, :-level] &= carved[:, :, level:]
        standing[:, :, -level:] = False
    floor = np.zeros_like(carved)
    floor[:, :, 1:] = ~carved[:, :, :-1]
    return standing & floor


def measure(seed):
    heights, wet, roof, depth, underground, carved = generate_caves(seed)
    dry = underground & (depth <= CAVE["CAVE_MAXIMUM_DEPTH"]) & ~wet[:, :, None]
    share = carved.sum() / dry.sum()
    under_water = int((carved & wet[:, :, None]).sum())
    thin_roof = int((carved & (depth < np.minimum(roof, CAVE["CAVE_MINIMUM_ROOF"])[:, :, None])).sum())
    entrances = int((carved & (depth == 0)).any(axis=2).sum())
    half = carved[::2, ::2, ::2]
    labels = connected_groups(half)
    sizes = np.bincount(labels[labels > 0]) if labels.any() else np.array([0])
    in_large_groups = sizes[sizes >= 100].sum() / max(1, half.sum())
    walkable = standing_cells(carved).sum() / max(1, (carved & ~np.pad(
        carved[:, :, :-1], ((0, 0), (0, 0), (1, 0)))).sum())
    return {
        "share": share,
        "under_water": under_water,
        "thin_roof": thin_roof,
        "entrances": entrances,
        "in_large_groups": in_large_groups,
        "walkable": walkable,
    }


def check(name, condition):
    print(f"{'OK  ' if condition else 'FALHA'} {name}")
    return bool(condition)


def print_reference_samples():
    pts = [
        (0.0, 0.0, 0.0),
        (12.5, 34.25, -7.75),
        (-43.0, 88.0, 19.5),
        (101.3, 17.8, 250.1),
    ]
    xs = np.array([p[0] for p in pts], dtype=np.float32)
    ys = np.array([p[1] for p in pts], dtype=np.float32)
    zs = np.array([p[2] for p in pts], dtype=np.float32)
    s_vals = simplex_3d(13388, 0.0125, (xs, ys, zs))
    p_vals = perlin_3d(13388, 0.025, (xs, ys, zs))
    fbm_vals = fractal_3d("simplex", "fbm", 13388, 0.015, 3, 2.0, 0.5, (xs, ys, zs))
    rid_vals = fractal_3d("perlin", "ridged", 13388, 0.02, 3, 2.0, 0.5, (xs, ys, zs))
    pp_vals = fractal_3d("simplex", "pingpong", 13388, 0.015, 2, 2.0, 0.5, (xs, ys, zs))
    print("referencias_3d:")
    for i, pt in enumerate(pts):
        print(
            f"  pt={pt} simplex={float(s_vals[i]):.8f} perlin={float(p_vals[i]):.8f} "
            f"fbm={float(fbm_vals[i]):.8f} ridged={float(rid_vals[i]):.8f} pingpong={float(pp_vals[i]):.8f}"
        )


def test_layered_caves():
    config = {
        "world_floor": 4,
        "maximum_depth": 160,
        "minimum_roof": 8,
        "sea_margin": 3,
        "water_guard_radius": 8,
        "entrance_frequency": 0.008,
        "entrance_start": 0.45,
        "entrance_full": 0.65,
    }
    layers = [
        {
            "kind": "tunnel",
            "noise_type": "simplex",
            "fractal_type": "none",
            "octaves": 1,
            "lacunarity": 2.0,
            "gain": 0.5,
            "seed_offset": 101,
            "frequency": 0.014,
            "vertical_stretch": 1.8,
            "threshold": 0.12,
            "deep_widening": 0.04,
            "depth_min": 0,
            "depth_max": 160,
            "altitude_min": 4,
            "altitude_max": 200,
        },
        {
            "kind": "cavern",
            "noise_type": "perlin",
            "fractal_type": "fbm",
            "octaves": 3,
            "lacunarity": 2.0,
            "gain": 0.5,
            "seed_offset": 202,
            "frequency": 0.018,
            "vertical_stretch": 1.5,
            "threshold": 0.62,
            "deep_widening": 0.08,
            "depth_min": 28,
            "depth_max": 160,
            "altitude_min": 6,
            "altitude_max": 110,
        },
        {
            "kind": "fissure",
            "noise_type": "simplex",
            "fractal_type": "ridged",
            "octaves": 2,
            "lacunarity": 2.0,
            "gain": 0.5,
            "seed_offset": 303,
            "frequency": 0.016,
            "vertical_stretch": 0.35,
            "threshold": 0.045,
            "deep_widening": 0.01,
            "depth_min": 10,
            "depth_max": 130,
            "altitude_min": 8,
            "altitude_max": 160,
        },
    ]
    _, wet, roof, depth, carved_narrow = generate_layered_caves(SEEDS[0], layers, config, width_scale=0.7)
    _, _, _, _, carved_base = generate_layered_caves(SEEDS[0], layers, config, width_scale=1.0)
    _, _, _, _, carved_wide = generate_layered_caves(SEEDS[0], layers, config, width_scale=1.4)
    alt = np.arange(WORLD_TOP)[None, None, :]
    ok = [
        check("camadas: nenhuma caverna sob agua", int((carved_base & wet[:, :, None]).sum()) == 0),
        check(
            "camadas: teto minimo respeitado fora das entradas",
            int((carved_base & (depth < np.minimum(roof, config["minimum_roof"])[:, :, None])).sum()) == 0,
        ),
        check("camadas: piso world_floor respeitado", int((carved_base & (alt < config["world_floor"])).sum()) == 0),
        check(
            "camadas: width_scale modula volume monotonicamente",
            carved_narrow.sum() < carved_base.sum() < carved_wide.sum(),
        ),
    ]
    whole = generate_layered_caves(SEEDS[0], layers, config, origin=(-32, -32), side=96)[4]
    part = generate_layered_caves(SEEDS[0], layers, config, origin=(0, 0), side=64)[4]
    ok.append(check(
        "camadas: deterministico independente da janela/ordem de chunk",
        np.array_equal(whole[48:80, 48:80], part[16:48, 16:48]),
    ))
    return all(ok)


def f32(value):
    return struct.unpack("f", struct.pack("f", value))[0]


def i32_mul(a, b):
    return as_signed((a * b) & UINT32_MASK)


def i32_add(a, b):
    return as_signed((a + b) & UINT32_MASK)


def scalar_hash_3d(seed, xp, yp, zp):
    return i32_mul(as_signed(seed) ^ xp ^ yp ^ zp, as_signed(HASH_MULTIPLIER))


def scalar_grad_3d(seed, xp, yp, zp, xd, yd, zd):
    h = scalar_hash_3d(seed, xp, yp, zp)
    h = (h ^ (h >> 15)) & (63 << 2)
    return f32(
        f32(xd * GRADIENTS_3D[h])
        + f32(yd * GRADIENTS_3D[h | 1])
        + f32(zd * GRADIENTS_3D[h | 2])
    )


def scalar_hash_2d(seed, xp, yp):
    return i32_mul(as_signed(seed) ^ xp ^ yp, as_signed(HASH_MULTIPLIER))


def scalar_grad_2d(seed, xp, yp, xd, yd):
    h = scalar_hash_2d(seed, xp, yp)
    h = (h ^ (h >> 15)) & (127 << 1)
    return f32(f32(xd * GRADIENTS_2D[h]) + f32(yd * GRADIENTS_2D[h | 1]))


def scalar_simplex_2d(seed, frequency, x, y):
    sqrt3 = f32(1.7320508075688772935274463415059)
    f2 = f32(0.5 * (sqrt3 - 1.0))
    g2 = f32((3.0 - sqrt3) / 6.0)
    x = f32(x * f32(frequency))
    y = f32(y * f32(frequency))
    t = f32(f32(x + y) * f2)
    x = f32(x + t)
    y = f32(y + t)
    i = math.floor(x)
    j = math.floor(y)
    xi = f32(x - f32(i))
    yi = f32(y - f32(j))
    i = i32_mul(i, PRIME_X)
    j = i32_mul(j, PRIME_Y)
    i1 = i32_add(i, PRIME_X)
    j1 = i32_add(j, PRIME_Y)
    s = f32(f32(xi + yi) * g2)
    x0 = f32(xi - s)
    y0 = f32(yi - s)
    n0 = n1 = n2 = 0.0
    a = f32(0.5 - f32(x0 * x0) - f32(y0 * y0))
    if a > 0.0:
        a2 = f32(a * a)
        n0 = f32(f32(a2 * a2) * scalar_grad_2d(seed, i, j, x0, y0))
    c = f32(f32(2.0 * f32(1.0 - f32(2.0 * g2))) * f32(1.0 / g2 - 2.0))
    x2 = f32(x0 - f32(1.0 - f32(2.0 * g2)))
    y2 = f32(y0 - f32(1.0 - f32(2.0 * g2)))
    d = f32(0.5 - f32(x2 * x2) - f32(y2 * y2))
    if d > 0.0:
        d2 = f32(d * d)
        n2 = f32(f32(d2 * d2) * scalar_grad_2d(seed, i1, j1, x2, y2))
    if x0 > y0:
        x1 = f32(x0 - f32(1.0 - g2))
        y1 = f32(y0 + g2)
        b = f32(0.5 - f32(x1 * x1) - f32(y1 * y1))
        if b > 0.0:
            b2 = f32(b * b)
            n1 = f32(f32(b2 * b2) * scalar_grad_2d(seed, i1, j, x1, y1))
    else:
        x1 = f32(x0 + g2)
        y1 = f32(y0 - f32(1.0 - g2))
        b = f32(0.5 - f32(x1 * x1) - f32(y1 * y1))
        if b > 0.0:
            b2 = f32(b * b)
            n1 = f32(f32(b2 * b2) * scalar_grad_2d(seed, i, j1, x1, y1))
    del c
    return f32(f32(n0 + n1 + n2) * f32(99.83685446303647))


def scalar_simplex_3d_transformed(seed, x, y, z):
    i = int(x + 0.5) if x >= 0 else int(x - 0.5)
    j = int(y + 0.5) if y >= 0 else int(y - 0.5)
    k = int(z + 0.5) if z >= 0 else int(z - 0.5)
    x0 = f32(x - f32(i))
    y0 = f32(y - f32(j))
    z0 = f32(z - f32(k))
    x_sign = int(-1.0 - x0) | 1
    y_sign = int(-1.0 - y0) | 1
    z_sign = int(-1.0 - z0) | 1
    ax0 = f32(x_sign * -x0)
    ay0 = f32(y_sign * -y0)
    az0 = f32(z_sign * -z0)
    i = i32_mul(i, PRIME_X)
    j = i32_mul(j, PRIME_Y)
    k = i32_mul(k, PRIME_Z)
    value = 0.0
    a = f32(f32(0.6 - f32(x0 * x0)) - f32(f32(y0 * y0) + f32(z0 * z0)))
    cur_seed = as_signed(seed)
    for turn in range(2):
        if a > 0.0:
            a2 = f32(a * a)
            value = f32(value + f32(f32(a2 * a2) * scalar_grad_3d(cur_seed, i, j, k, x0, y0, z0)))
        b = f32(a + 1.0)
        i1, j1, k1 = i, j, k
        x1, y1, z1 = x0, y0, z0
        if ax0 >= ay0 and ax0 >= az0:
            x1 = f32(x1 + f32(x_sign))
            b = f32(b - f32(f32(x_sign * 2) * x1))
            i1 = i32_add(i1, -i32_mul(x_sign, PRIME_X))
        elif ay0 > ax0 and ay0 >= az0:
            y1 = f32(y1 + f32(y_sign))
            b = f32(b - f32(f32(y_sign * 2) * y1))
            j1 = i32_add(j1, -i32_mul(y_sign, PRIME_Y))
        else:
            z1 = f32(z1 + f32(z_sign))
            b = f32(b - f32(f32(z_sign * 2) * z1))
            k1 = i32_add(k1, -i32_mul(z_sign, PRIME_Z))
        if b > 0.0:
            b2 = f32(b * b)
            value = f32(value + f32(f32(b2 * b2) * scalar_grad_3d(cur_seed, i1, j1, k1, x1, y1, z1)))
        if turn == 1:
            break
        ax0 = f32(0.5 - ax0)
        ay0 = f32(0.5 - ay0)
        az0 = f32(0.5 - az0)
        x0 = f32(x_sign * ax0)
        y0 = f32(y_sign * ay0)
        z0 = f32(z_sign * az0)
        a = f32(a + f32(f32(0.75 - ax0) - f32(ay0 + az0)))
        i = i32_add(i, (x_sign >> 1) & PRIME_X)
        j = i32_add(j, (y_sign >> 1) & PRIME_Y)
        k = i32_add(k, (z_sign >> 1) & PRIME_Z)
        x_sign = -x_sign
        y_sign = -y_sign
        z_sign = -z_sign
        cur_seed = as_signed(~cur_seed)
    return f32(value * f32(32.69428253173828125))


def scalar_perlin_3d_transformed(seed, x, y, z):
    x0 = math.floor(x)
    y0 = math.floor(y)
    z0 = math.floor(z)
    xd0 = f32(x - f32(x0))
    yd0 = f32(y - f32(y0))
    zd0 = f32(z - f32(z0))
    xd1 = f32(xd0 - 1.0)
    yd1 = f32(yd0 - 1.0)
    zd1 = f32(zd0 - 1.0)
    def quintic(t):
        return f32(f32(f32(t * t) * t) * f32(f32(t * f32(f32(t * 6.0) - 15.0)) + 10.0))
    def slerp(a, b, t):
        return f32(a + f32(t * f32(b - a)))
    xs = quintic(xd0)
    ys = quintic(yd0)
    zs = quintic(zd0)
    px0 = i32_mul(x0, PRIME_X)
    py0 = i32_mul(y0, PRIME_Y)
    pz0 = i32_mul(z0, PRIME_Z)
    px1 = i32_add(px0, PRIME_X)
    py1 = i32_add(py0, PRIME_Y)
    pz1 = i32_add(pz0, PRIME_Z)
    xf00 = slerp(scalar_grad_3d(seed, px0, py0, pz0, xd0, yd0, zd0),
                 scalar_grad_3d(seed, px1, py0, pz0, xd1, yd0, zd0), xs)
    xf10 = slerp(scalar_grad_3d(seed, px0, py1, pz0, xd0, yd1, zd0),
                 scalar_grad_3d(seed, px1, py1, pz0, xd1, yd1, zd0), xs)
    xf01 = slerp(scalar_grad_3d(seed, px0, py0, pz1, xd0, yd0, zd1),
                 scalar_grad_3d(seed, px1, py0, pz1, xd1, yd0, zd1), xs)
    xf11 = slerp(scalar_grad_3d(seed, px0, py1, pz1, xd0, yd1, zd1),
                 scalar_grad_3d(seed, px1, py1, pz1, xd1, yd1, zd1), xs)
    yf0 = slerp(xf00, xf10, ys)
    yf1 = slerp(xf01, xf11, ys)
    return f32(slerp(yf0, yf1, zs) * f32(0.964921414852142333984375))


def scalar_noise_3d(noise_type, fractal_type, seed, frequency, octaves, lacunarity, gain, x, y, z):
    freq = f32(frequency)
    sx = f32(f32(x) * freq)
    sy = f32(f32(y) * freq)
    sz = f32(f32(z) * freq)
    if noise_type == "simplex":
        r3 = f32(2.0 / 3.0)
        r = f32(f32(f32(sx + sy) + sz) * r3)
        sx = f32(r - sx)
        sy = f32(r - sy)
        sz = f32(r - sz)
    single = scalar_perlin_3d_transformed if noise_type == "perlin" else scalar_simplex_3d_transformed
    if octaves <= 1 or fractal_type == "none":
        return single(seed, sx, sy, sz)
    abs_gain = abs(gain)
    amp_iter = abs_gain
    amp_total = 1.0
    for _ in range(1, octaves):
        amp_total = f32(amp_total + amp_iter)
        amp_iter = f32(amp_iter * abs_gain)
    amp = f32(1.0 / amp_total)
    total = 0.0
    cur_seed = as_signed(seed)
    lac = f32(lacunarity)
    gain_f = f32(gain)
    for _ in range(octaves):
        n = single(cur_seed, sx, sy, sz)
        if fractal_type == "fbm":
            total = f32(total + f32(n * amp))
        elif fractal_type == "ridged":
            abs_n = abs(n)
            total = f32(total + f32(f32(f32(abs_n * -2.0) + 1.0) * amp))
        elif fractal_type == "pingpong":
            t = f32(f32(n + 1.0) * 2.0)
            t = f32(t - f32(int(f32(t * 0.5)) * 2))
            pp = t if t < 1.0 else f32(2.0 - t)
            total = f32(total + f32(f32(f32(pp - 0.5) * 2.0) * amp))
        cur_seed = i32_add(cur_seed, 1)
        sx = f32(sx * lac)
        sy = f32(sy * lac)
        sz = f32(sz * lac)
        amp = f32(amp * gain_f)
    return total


def main_pure_python():
    print("numpy ausente: executando validacao compacta em Python puro")
    side = 32
    y_min = 4
    y_max = 96
    sea_level = 48
    config = {
        "world_floor": 4,
        "maximum_depth": 80,
        "minimum_roof": 8,
        "sea_margin": 3,
        "water_guard_radius": 4,
        "entrance_frequency": 0.008,
        "entrance_start": 0.45,
        "entrance_full": 0.65,
    }
    layers = [
        {
            "kind": "tunnel", "noise_type": "simplex", "fractal_type": "none", "octaves": 1,
            "lacunarity": 2.0, "gain": 0.5, "seed_offset": 101, "frequency": 0.03,
            "vertical_stretch": 1.6, "threshold": 0.28, "deep_widening": 0.04,
            "depth_min": 0, "depth_max": 80, "altitude_min": 4, "altitude_max": 92,
        },
        {
            "kind": "cavern", "noise_type": "perlin", "fractal_type": "fbm", "octaves": 2,
            "lacunarity": 2.0, "gain": 0.5, "seed_offset": 202, "frequency": 0.04,
            "vertical_stretch": 1.2, "threshold": 0.72, "deep_widening": 0.06,
            "depth_min": 14, "depth_max": 80, "altitude_min": 6, "altitude_max": 64,
        },
        {
            "kind": "fissure", "noise_type": "simplex", "fractal_type": "ridged", "octaves": 2,
            "lacunarity": 2.0, "gain": 0.5, "seed_offset": 303, "frequency": 0.035,
            "vertical_stretch": 0.35, "threshold": 0.14, "deep_widening": 0.02,
            "depth_min": 10, "depth_max": 70, "altitude_min": 8, "altitude_max": 80,
        },
    ]

    def run_window(ox, oz, w, width_scale):
        heights = {}
        wet = set()
        for dz in range(w):
            for dx in range(w):
                wx, wz = ox + dx, oz + dz
                h = max(40, min(88, 72 + int(12.0 * scalar_simplex_2d(SEEDS[0] + 501, 0.02, wx, wz))))
                heights[(wx, wz)] = h
                if h < sea_level or abs(scalar_simplex_2d(SEEDS[0] + 503, 0.015, wx, wz)) < 0.04:
                    wet.add((wx, wz))
        carved = set()
        roof_map = {}
        for dz in range(w):
            for dx in range(w):
                wx, wz = ox + dx, oz + dz
                h = heights[(wx, wz)]
                en = scalar_simplex_2d(tunnel_seed(SEEDS[0], 2), config["entrance_frequency"], wx, wz)
                t = max(0.0, min(1.0, (en - config["entrance_start"]) / (config["entrance_full"] - config["entrance_start"])))
                opening = t * t * (3.0 - 2.0 * t)
                roof = math.ceil(config["minimum_roof"] * (1.0 - opening))
                roof_map[(wx, wz)] = roof
                if h <= sea_level + config["sea_margin"]:
                    continue
                blocked = any(
                    (wx + gx, wz + gz) in wet
                    for gx in range(-config["water_guard_radius"], config["water_guard_radius"] + 1)
                    for gz in range(-config["water_guard_radius"], config["water_guard_radius"] + 1)
                )
                if blocked:
                    continue
                for wy in range(y_min, min(y_max, h + 1)):
                    depth = h - wy
                    if depth < roof or depth > config["maximum_depth"] or wy < config["world_floor"]:
                        continue
                    for idx, layer in enumerate(layers):
                        if not (layer["depth_min"] <= depth <= layer["depth_max"]):
                            continue
                        if not (layer["altitude_min"] <= wy <= layer["altitude_max"]):
                            continue
                        lseed = as_signed(SEEDS[0] ^ layer["seed_offset"] ^ ((idx + 1) * 0x9E3779B9 & UINT32_MASK))
                        span = max(1, layer["depth_max"] - layer["depth_min"])
                        dt = max(0.0, min(1.0, (depth - layer["depth_min"]) / span))
                        th = (layer["threshold"] + layer["deep_widening"] * dt) * width_scale
                        sy = wy * layer["vertical_stretch"]
                        n0 = scalar_noise_3d(layer["noise_type"], layer["fractal_type"], lseed,
                                             layer["frequency"], layer["octaves"], layer["lacunarity"], layer["gain"], wx, sy, wz)
                        if layer["kind"] == "tunnel":
                            if abs(n0) > th:
                                continue
                            n1 = scalar_noise_3d(layer["noise_type"], layer["fractal_type"], as_signed(lseed ^ 0x5BD1E995),
                                                 layer["frequency"], layer["octaves"], layer["lacunarity"], layer["gain"], wx, sy, wz)
                            if abs(n1) <= th:
                                carved.add((wx, wy, wz))
                                break
                        elif layer["kind"] == "cavern":
                            if n0 > (1.0 - th):
                                carved.add((wx, wy, wz))
                                break
                        elif layer["kind"] == "fissure":
                            if abs(n0) <= th:
                                carved.add((wx, wy, wz))
                                break
        return heights, wet, roof_map, carved

    heights, wet, roof_map, narrow = run_window(0, 0, side, 0.7)
    _, _, _, base = run_window(0, 0, side, 1.0)
    _, _, _, wide = run_window(0, 0, side, 1.4)
    _, _, _, shifted = run_window(8, 8, side - 8, 1.0)

    under_water = sum(1 for wx, _, wz in base if (wx, wz) in wet)
    thin_roof = sum(1 for wx, wy, wz in base if heights[(wx, wz)] - wy < min(roof_map[(wx, wz)], config["minimum_roof"]))
    below_floor = sum(1 for _, wy, _ in base if wy < config["world_floor"])
    inner_a = {(wx, wy, wz) for wx, wy, wz in base if 12 <= wx < 24 and 12 <= wz < 24}
    inner_b = {(wx, wy, wz) for wx, wy, wz in shifted if 12 <= wx < 24 and 12 <= wz < 24}

    ok = [
        check("camadas: nenhuma caverna sob agua", under_water == 0),
        check("camadas: teto minimo respeitado fora das entradas", thin_roof == 0),
        check("camadas: piso world_floor respeitado", below_floor == 0),
        check(
            f"camadas: width_scale modula volume monotonicamente ({len(narrow)} < {len(base)} < {len(wide)})",
            len(narrow) < len(base) < len(wide),
        ),
        check("camadas: deterministico independente da janela/ordem de chunk", inner_a == inner_b),
    ]

    pts = [
        (0.0, 0.0, 0.0),
        (12.5, 34.25, -7.75),
        (-43.0, 88.0, 19.5),
        (101.3, 17.8, 250.1),
    ]
    print("referencias_3d:")
    for x, y, z in pts:
        s_val = scalar_noise_3d("simplex", "none", 13388, 0.0125, 1, 2.0, 0.5, x, y, z)
        p_val = scalar_noise_3d("perlin", "none", 13388, 0.025, 1, 2.0, 0.5, x, y, z)
        fbm_val = scalar_noise_3d("simplex", "fbm", 13388, 0.015, 3, 2.0, 0.5, x, y, z)
        rid_val = scalar_noise_3d("perlin", "ridged", 13388, 0.02, 3, 2.0, 0.5, x, y, z)
        pp_val = scalar_noise_3d("simplex", "pingpong", 13388, 0.015, 2, 2.0, 0.5, x, y, z)
        print(
            f"  pt=({x}, {y}, {z}) simplex={s_val:.8f} perlin={p_val:.8f} "
            f"fbm={fbm_val:.8f} ridged={rid_val:.8f} pingpong={pp_val:.8f}"
        )
    return 0 if all(ok) else 1


def main():
    if np is None:
        return main_pure_python()
    results = []
    measures = {seed: measure(seed) for seed in SEEDS}
    for seed, values in measures.items():
        print(
            f"semente {seed}: volume {values['share']:.1%}, "
            f"em grupos grandes {values['in_large_groups']:.0%}, "
            f"piso com altura livre {values['walkable']:.0%}, colunas de entrada {values['entrances']}"
        )
    average = sum(values["share"] for values in measures.values()) / len(measures)
    results.append(check(f"volume medio entre 4% e 8% ({average:.1%})", 0.04 <= average <= 0.08))
    results.append(check("nenhuma caverna sob agua", all(value["under_water"] == 0 for value in measures.values())))
    results.append(check("teto minimo respeitado", all(value["thin_roof"] == 0 for value in measures.values())))
    results.append(check(
        "mais de 80% do volume em cavernas ligadas",
        all(value["in_large_groups"] > 0.8 for value in measures.values()),
    ))
    results.append(check(
        "mais da metade do piso tem altura para andar",
        all(value["walkable"] > 0.5 for value in measures.values()),
    ))
    results.append(check(
        "entradas em pelo menos 3 das 5 sementes",
        sum(value["entrances"] > 0 for value in measures.values()) >= 3,
    ))
    whole = generate_caves(SEEDS[0], (-32, -32), 96)[5]
    part = generate_caves(SEEDS[0], (0, 0), 64)[5]
    inner = slice(16, 48)
    results.append(check(
        "mesmo resultado em qualquer ordem de chunk",
        np.array_equal(whole[48:80, 48:80], part[inner, inner]),
    ))
    results.append(test_layered_caves())
    print_reference_samples()
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
