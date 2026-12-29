import math
import random
import sys
from dataclasses import dataclass, field

CHUNK_SIZE = 32
ORE_CELL_SIZE = 16
CELLS_PER_CHUNK_AXIS = CHUNK_SIZE // ORE_CELL_SIZE
UINT32_MASK = 0xFFFFFFFF

BLOCK_AIR = 0
BLOCK_WATER = 1
BLOCK_STONE = 2
BLOCK_DEEPSLATE = 3
BLOCK_LAVA = 4
BLOCK_IRON_ORE = 10
BLOCK_DEEPSLATE_IRON_ORE = 11
BLOCK_DIAMOND_ORE = 12
BLOCK_EMERALD_ORE = 13
BLOCK_COAL_ORE = 14
BLOCK_SULFUR_ORE = 15
BLOCK_HIGH_PRI_ORE = 20
BLOCK_LOW_PRI_ORE = 21

FACE_OFFSETS_6 = (
    (1, 0, 0), (-1, 0, 0),
    (0, 1, 0), (0, -1, 0),
    (0, 0, 1), (0, 0, -1),
)


def wang_hash(value):
    value &= UINT32_MASK
    value = ((value ^ 61) ^ (value >> 16)) & UINT32_MASK
    value = (value + (value << 3)) & UINT32_MASK
    value = (value ^ (value >> 4)) & UINT32_MASK
    value = (value * 0x27D4EB2D) & UINT32_MASK
    value = (value ^ (value >> 15)) & UINT32_MASK
    return value


def hash_combine(*values):
    state = 0x9E3779B9
    for item in values:
        state = wang_hash(state ^ (int(item) & UINT32_MASK))
    return state


def hash_unit(value):
    return (value & 0x00FFFFFF) / 16777216.0


def floor_div(value, divisor):
    return value // divisor


@dataclass(frozen=True)
class ProximityRule:
    blocks: frozenset[int]
    radius: int


@dataclass(frozen=True)
class OreRule:
    name: str
    default_block: int
    host_blocks: frozenset[int]
    replace_map: dict[int, int] = field(default_factory=dict)
    altitude_min: int = 0
    altitude_max: int = 256
    depth_min: int = 0
    depth_max: int = 256
    distribution: str = "uniform"
    peak: int = 32
    veins_per_chunk: float = 8.0
    chance: float = 1.0
    vein_size_min: int = 4
    vein_size_max: int = 8
    vein_shape: str = "cluster"
    air_exposure: str = "any"
    air_exposure_discard_chance: float = 0.0
    biome_chances: dict[int, float] = field(default_factory=dict)
    avoid_blocks: tuple[ProximityRule, ...] = ()
    near_blocks: tuple[ProximityRule, ...] = ()
    priority: int = 0


def make_test_world_column_fn(surface_height=100):
    def sample_base_block(world_x, world_y, world_z):
        if world_y > surface_height:
            return BLOCK_AIR
        if 40 <= world_y <= 46 and (world_x % 14 in (0, 1, 2, 3)) and (world_z % 14 in (0, 1, 2, 3)):
            return BLOCK_AIR
        if 20 <= world_y <= 24 and 8 <= world_x % 32 <= 12 and 8 <= world_z % 32 <= 12:
            return BLOCK_WATER
        if world_y == 16 and 20 <= world_x % 32 <= 22 and 20 <= world_z % 32 <= 22:
            return BLOCK_LAVA
        if world_y < 32:
            return BLOCK_DEEPSLATE
        return BLOCK_STONE

    def sample_biome(world_x, world_y, world_z):
        return 0 if world_x < 0 else 1

    return surface_height, sample_base_block, sample_biome


def is_adjacent_to_air(world_x, world_y, world_z, block_getter):
    for dx, dy, dz in FACE_OFFSETS_6:
        if block_getter(world_x + dx, world_y + dy, world_z + dz) == BLOCK_AIR:
            return True
    return False


def has_block_in_radius(world_x, world_y, world_z, targets, radius, block_getter):
    radius_sq = radius * radius
    for dz in range(-radius, radius + 1):
        for dy in range(-radius, radius + 1):
            for dx in range(-radius, radius + 1):
                if dx * dx + dy * dy + dz * dz > radius_sq:
                    continue
                if dx == 0 and dy == 0 and dz == 0:
                    continue
                if block_getter(world_x + dx, world_y + dy, world_z + dz) in targets:
                    return True
    return False


def generate_vein_offsets(anchor_hash, size, shape):
    offsets = [(0, 0, 0)]
    if size <= 1:
        return offsets
    seen = {(0, 0, 0)}
    max_radius = 7
    if shape == "cluster":
        cx, cy, cz = 0, 0, 0
        step = 0
        while len(offsets) < size and step < size * 8:
            direction = hash_combine(anchor_hash, step, 0xC105) % 6
            dx, dy, dz = FACE_OFFSETS_6[direction]
            nx, ny, nz = cx + dx, cy + dy, cz + dz
            if max(abs(nx), abs(ny), abs(nz)) <= max_radius:
                cx, cy, cz = nx, ny, nz
                if (cx, cy, cz) not in seen:
                    seen.add((cx, cy, cz))
                    offsets.append((cx, cy, cz))
            step += 1
    elif shape == "ellipsoid":
        radius_xz = max(1, int(round((size * 0.35) ** (1.0 / 3.0) * 1.4)))
        radius_y = max(1, int(round(radius_xz * 0.8)))
        candidates = []
        for dz in range(-radius_xz, radius_xz + 1):
            for dy in range(-radius_y, radius_y + 1):
                for dx in range(-radius_xz, radius_xz + 1):
                    d = (dx / radius_xz) ** 2 + (dy / radius_y) ** 2 + (dz / radius_xz) ** 2
                    if d <= 1.0:
                        score = d + hash_unit(hash_combine(anchor_hash, dx, dy, dz)) * 0.35
                        candidates.append((score, (dx, dy, dz)))
        candidates.sort(key=lambda item: item[0])
        for _, coord in candidates[:size]:
            if coord not in seen:
                seen.add(coord)
                offsets.append(coord)
    elif shape == "sheet":
        radius = min(max_radius, max(1, int(math.sqrt(size))))
        candidates = []
        for dz in range(-radius, radius + 1):
            for dx in range(-radius, radius + 1):
                dy = int(round((hash_unit(hash_combine(anchor_hash, dx, dz)) - 0.5) * 1.2))
                dist = dx * dx + dz * dz
                if dist <= radius * radius + 1:
                    score = dist + hash_unit(hash_combine(anchor_hash, dx, dy, dz, 0x5EED)) * 1.5
                    candidates.append((score, (dx, dy, dz)))
        candidates.sort(key=lambda item: item[0])
        for _, coord in candidates[:size]:
            if coord not in seen:
                seen.add(coord)
                offsets.append(coord)
    elif shape == "scattered":
        attempts = 0
        while len(offsets) < size and attempts < size * 10:
            dx = (hash_combine(anchor_hash, attempts, 1) % 9) - 4
            dy = (hash_combine(anchor_hash, attempts, 2) % 7) - 3
            dz = (hash_combine(anchor_hash, attempts, 3) % 9) - 4
            if (dx, dy, dz) not in seen:
                seen.add((dx, dy, dz))
                offsets.append((dx, dy, dz))
            attempts += 1
    else:
        raise ValueError(f"formato de veio desconhecido: {shape}")
    return offsets


def evaluate_chunk_ores(seed, chunk_coord, rules, surface_height, sample_base_block, sample_biome):
    ox = chunk_coord[0] * CHUNK_SIZE
    oy = chunk_coord[1] * CHUNK_SIZE
    oz = chunk_coord[2] * CHUNK_SIZE
    chunk = {}
    for lz in range(CHUNK_SIZE):
        for ly in range(CHUNK_SIZE):
            for lx in range(CHUNK_SIZE):
                chunk[(lx, ly, lz)] = sample_base_block(ox + lx, oy + ly, oz + lz)

    def block_getter(wx, wy, wz):
        lx, ly, lz = wx - ox, wy - oy, wz - oz
        if 0 <= lx < CHUNK_SIZE and 0 <= ly < CHUNK_SIZE and 0 <= lz < CHUNK_SIZE:
            return chunk[(lx, ly, lz)]
        return sample_base_block(wx, wy, wz)

    ordered_rules = sorted(rules, key=lambda rule: (-rule.priority, rule.name))
    base_cell_x = chunk_coord[0] * CELLS_PER_CHUNK_AXIS
    base_cell_y = chunk_coord[1] * CELLS_PER_CHUNK_AXIS
    base_cell_z = chunk_coord[2] * CELLS_PER_CHUNK_AXIS

    for rule in ordered_rules:
        rule_hash = hash_combine(*[ord(ch) for ch in rule.name])
        for cz in range(base_cell_z - 1, base_cell_z + CELLS_PER_CHUNK_AXIS + 1):
            for cy in range(base_cell_y - 1, base_cell_y + CELLS_PER_CHUNK_AXIS + 1):
                for cx in range(base_cell_x - 1, base_cell_x + CELLS_PER_CHUNK_AXIS + 1):
                    cell_seed = hash_combine(seed, rule_hash, cx, cy, cz)
                    cell_biome = sample_biome(cx * ORE_CELL_SIZE + 8, cy * ORE_CELL_SIZE + 8, cz * ORE_CELL_SIZE + 8)
                    biome_mult = rule.biome_chances.get(cell_biome, 1.0)
                    if biome_mult <= 0.0:
                        continue
                    expected = (rule.veins_per_chunk / 8.0) * biome_mult
                    vein_count = int(expected)
                    if hash_unit(hash_combine(cell_seed, 0xBEEF)) < (expected - vein_count):
                        vein_count += 1
                    for vein_idx in range(vein_count):
                        vein_seed = hash_combine(cell_seed, vein_idx, 0x7A11)
                        if rule.chance < 1.0 and hash_unit(hash_combine(vein_seed, 1)) >= rule.chance:
                            continue
                        ax = cx * ORE_CELL_SIZE + (hash_combine(vein_seed, 2) % ORE_CELL_SIZE)
                        ay = cy * ORE_CELL_SIZE + (hash_combine(vein_seed, 3) % ORE_CELL_SIZE)
                        az = cz * ORE_CELL_SIZE + (hash_combine(vein_seed, 4) % ORE_CELL_SIZE)
                        if not (rule.altitude_min <= ay <= rule.altitude_max):
                            continue
                        depth = surface_height - ay
                        if not (rule.depth_min <= depth <= rule.depth_max):
                            continue
                        if rule.distribution == "triangular":
                            span = max(
                                abs(rule.peak - rule.altitude_min),
                                abs(rule.altitude_max - rule.peak),
                                1,
                            )
                            accept = max(0.0, 1.0 - abs(ay - rule.peak) / span)
                            if hash_unit(hash_combine(vein_seed, 5)) >= accept:
                                continue
                        size_span = max(1, rule.vein_size_max - rule.vein_size_min + 1)
                        vein_size = rule.vein_size_min + (hash_combine(vein_seed, 6) % size_span)
                        offsets = generate_vein_offsets(vein_seed, vein_size, rule.vein_shape)
                        for idx, (dx, dy, dz) in enumerate(offsets):
                            wx, wy, wz = ax + dx, ay + dy, az + dz
                            lx, ly, lz = wx - ox, wy - oy, wz - oz
                            if not (0 <= lx < CHUNK_SIZE and 0 <= ly < CHUNK_SIZE and 0 <= lz < CHUNK_SIZE):
                                continue
                            if not (rule.altitude_min <= wy <= rule.altitude_max):
                                continue
                            v_depth = surface_height - wy
                            if not (rule.depth_min <= v_depth <= rule.depth_max):
                                continue
                            host = chunk[(lx, ly, lz)]
                            if host not in rule.host_blocks:
                                continue
                            exposed = is_adjacent_to_air(wx, wy, wz, block_getter)
                            if rule.air_exposure == "avoid" and exposed:
                                continue
                            if rule.air_exposure == "require" and not exposed:
                                continue
                            if exposed and rule.air_exposure_discard_chance > 0.0:
                                if hash_unit(hash_combine(vein_seed, idx, 0xA1B2)) < rule.air_exposure_discard_chance:
                                    continue
                            if any(
                                has_block_in_radius(wx, wy, wz, prox.blocks, prox.radius, block_getter)
                                for prox in rule.avoid_blocks
                            ):
                                continue
                            if any(
                                not has_block_in_radius(wx, wy, wz, prox.blocks, prox.radius, block_getter)
                                for prox in rule.near_blocks
                            ):
                                continue
                            chunk[(lx, ly, lz)] = rule.replace_map.get(host, rule.default_block)
    return chunk


def check(name, condition):
    print(f"{'OK  ' if condition else 'FALHA'} {name}")
    return bool(condition)


def main():
    seed = 13388
    surface_height, sample_base_block, sample_biome = make_test_world_column_fn(100)
    hosts = frozenset({BLOCK_STONE, BLOCK_DEEPSLATE})

    iron_rule = OreRule(
        name="iron",
        default_block=BLOCK_IRON_ORE,
        host_blocks=hosts,
        replace_map={BLOCK_STONE: BLOCK_IRON_ORE, BLOCK_DEEPSLATE: BLOCK_DEEPSLATE_IRON_ORE},
        altitude_min=10,
        altitude_max=80,
        distribution="triangular",
        peak=42,
        veins_per_chunk=14.0,
        vein_size_min=5,
        vein_size_max=9,
        vein_shape="cluster",
        priority=10,
    )
    diamond_rule = OreRule(
        name="diamond",
        default_block=BLOCK_DIAMOND_ORE,
        host_blocks=hosts,
        altitude_min=4,
        altitude_max=30,
        depth_min=70,
        depth_max=100,
        veins_per_chunk=16.0,
        vein_size_min=3,
        vein_size_max=6,
        vein_shape="ellipsoid",
        air_exposure="avoid",
        avoid_blocks=(ProximityRule(frozenset({BLOCK_WATER}), 2),),
        priority=20,
    )
    coal_rule = OreRule(
        name="coal",
        default_block=BLOCK_COAL_ORE,
        host_blocks=hosts,
        altitude_min=30,
        altitude_max=90,
        veins_per_chunk=12.0,
        vein_size_min=6,
        vein_size_max=10,
        vein_shape="sheet",
        air_exposure="require",
        biome_chances={0: 0.0, 1: 2.0},
        priority=5,
    )
    sulfur_rule = OreRule(
        name="sulfur",
        default_block=BLOCK_SULFUR_ORE,
        host_blocks=hosts,
        altitude_min=8,
        altitude_max=28,
        veins_per_chunk=40.0,
        vein_size_min=3,
        vein_size_max=6,
        vein_shape="scattered",
        near_blocks=(ProximityRule(frozenset({BLOCK_LAVA}), 4),),
        priority=15,
    )
    high_pri = OreRule(
        name="high_pri",
        default_block=BLOCK_HIGH_PRI_ORE,
        host_blocks=hosts,
        altitude_min=48,
        altitude_max=60,
        veins_per_chunk=64.0,
        vein_size_min=20,
        vein_size_max=20,
        vein_shape="cluster",
        priority=100,
    )
    low_pri = OreRule(
        name="low_pri",
        default_block=BLOCK_LOW_PRI_ORE,
        host_blocks=hosts,
        altitude_min=48,
        altitude_max=60,
        veins_per_chunk=64.0,
        vein_size_min=20,
        vein_size_max=20,
        vein_shape="cluster",
        priority=1,
    )

    rules = [iron_rule, diamond_rule, coal_rule, sulfur_rule]
    coords = [(cx, cy, cz) for cz in (-1, 0, 1) for cy in (0, 1, 2) for cx in (-1, 0, 1)]
    rng = random.Random(42)
    shuffled = coords[:]
    rng.shuffle(shuffled)
    orders = [coords, list(reversed(coords)), shuffled]
    runs = []
    for order in orders:
        result = {}
        for coord in order:
            result[coord] = evaluate_chunk_ores(seed, coord, rules, surface_height, sample_base_block, sample_biome)
        runs.append(result)

    results = [
        check("determinismo em 3 ordens de carregamento de chunk", runs[0] == runs[1] == runs[2]),
    ]

    iron_ok = True
    iron_count = 0
    deepslate_iron_count = 0
    diamond_ok = True
    diamond_count = 0
    coal_biome0 = 0
    coal_biome1 = 0
    coal_air_ok = True
    sulfur_ok = True
    sulfur_count = 0

    world_blocks = runs[0]
    for (cx, cy, cz), chunk in world_blocks.items():
        ox, oy, oz = cx * CHUNK_SIZE, cy * CHUNK_SIZE, cz * CHUNK_SIZE

        def base_at(wx, wy, wz):
            return sample_base_block(wx, wy, wz)

        for (lx, ly, lz), block in chunk.items():
            wx, wy, wz = ox + lx, oy + ly, oz + lz
            if block in (BLOCK_IRON_ORE, BLOCK_DEEPSLATE_IRON_ORE):
                if not (iron_rule.altitude_min <= wy <= iron_rule.altitude_max):
                    iron_ok = False
                if block == BLOCK_IRON_ORE:
                    iron_count += 1
                else:
                    deepslate_iron_count += 1
            elif block == BLOCK_DIAMOND_ORE:
                diamond_count += 1
                if not (diamond_rule.altitude_min <= wy <= diamond_rule.altitude_max):
                    diamond_ok = False
                if is_adjacent_to_air(wx, wy, wz, base_at):
                    diamond_ok = False
                if has_block_in_radius(wx, wy, wz, frozenset({BLOCK_WATER}), 2, base_at):
                    diamond_ok = False
            elif block == BLOCK_COAL_ORE:
                if sample_biome(wx, wy, wz) == 0:
                    coal_biome0 += 1
                else:
                    coal_biome1 += 1
                if not is_adjacent_to_air(wx, wy, wz, base_at):
                    coal_air_ok = False
            elif block == BLOCK_SULFUR_ORE:
                sulfur_count += 1
                if not has_block_in_radius(wx, wy, wz, frozenset({BLOCK_LAVA}), 4, base_at):
                    sulfur_ok = False

    results.append(check(f"iron/replace_map gerado (stone={iron_count}, deepslate={deepslate_iron_count})",
                         iron_ok and iron_count > 0 and deepslate_iron_count > 0))
    results.append(check(f"diamond respeita altitude, air_exposure=avoid e avoid_blocks(water) (n={diamond_count})",
                         diamond_ok and diamond_count > 0))
    results.append(check(f"coal respeita biome_chances (b0={coal_biome0}, b1={coal_biome1}) e air_exposure=require",
                         coal_biome0 == 0 and coal_biome1 > 0 and coal_air_ok))
    results.append(check(f"sulfur respeita near_blocks(lava) (n={sulfur_count})",
                         sulfur_ok and sulfur_count > 0))

    pri_high_only = evaluate_chunk_ores(seed, (0, 1, 0), [high_pri], surface_height, sample_base_block, sample_biome)
    pri_low_only = evaluate_chunk_ores(seed, (0, 1, 0), [low_pri], surface_height, sample_base_block, sample_biome)
    pri_a = evaluate_chunk_ores(seed, (0, 1, 0), [high_pri, low_pri], surface_height, sample_base_block, sample_biome)
    pri_b = evaluate_chunk_ores(seed, (0, 1, 0), [low_pri, high_pri], surface_height, sample_base_block, sample_biome)
    results.append(check("prioridade vence independentemente da ordem das regras", pri_a == pri_b))
    overlap_positions = [
        coord for coord, block in pri_high_only.items()
        if block == BLOCK_HIGH_PRI_ORE and pri_low_only[coord] == BLOCK_LOW_PRI_ORE
    ]
    all_high_kept = all(
        pri_a[coord] == BLOCK_HIGH_PRI_ORE
        for coord, block in pri_high_only.items()
        if block == BLOCK_HIGH_PRI_ORE
    )
    high_wins_overlaps = all(pri_a[coord] == BLOCK_HIGH_PRI_ORE for coord in overlap_positions)
    results.append(check(
        f"regra mais prioritaria vence todos os conflitos (overlaps={len(overlap_positions)}, high_kept={all_high_kept})",
        all_high_kept and high_wins_overlaps and len(overlap_positions) > 0,
    ))

    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
