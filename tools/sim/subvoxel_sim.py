import math
import random

SUBVOXEL_GRID_DIM = 16
SUBVOXEL_CELL_COUNT = 16 * 16 * 16
SUBVOXEL_OCCUPANCY_WORDS = SUBVOXEL_CELL_COUNT // 32
SUBVOXEL_ALPHA_WORDS = SUBVOXEL_CELL_COUNT // 8
SUBVOXEL_ALPHA_OPAQUE = 15
SUBVOXEL_HEADER_FLAG_HAS_OPAQUE = 1 << 24
SUBVOXEL_HEADER_FLAG_HAS_TRANSLUCENT = 1 << 25
DDA_MAX_STEPS = 48
AXIS_EPSILON = 1e-7
STEP_EPSILON = 1e-5


def linear_index(x: int, y: int, z: int) -> int:
    return x | (z << 4) | (y << 8)


def coarse_index(x: int, y: int, z: int) -> int:
    return (x >> 2) | ((z >> 2) << 2) | ((y >> 2) << 4)


def pack_rgb565_srgb(red: int, green: int, blue: int) -> int:
    return ((red >> 3) << 11) | ((green >> 2) << 5) | (blue >> 3)


def srgb_to_linear(channel: float) -> float:
    if channel <= 0.04045:
        return channel / 12.92
    return ((channel + 0.055) / 1.055) ** 2.4


def unpack_rgb565_srgb_to_linear(packed: int) -> tuple[float, float, float]:
    r = ((packed >> 11) & 0x1F) / 31.0
    g = ((packed >> 5) & 0x3F) / 63.0
    b = (packed & 0x1F) / 31.0
    return (srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b))


class SubvoxelSlot:
    def __init__(self) -> None:
        self.coarse_mask = [0, 0]
        self.packed_bounds_and_flags = 0
        self.occupied_count = 0
        self.occupancy = [0] * SUBVOXEL_OCCUPANCY_WORDS
        self.color_rgb565 = [0] * SUBVOXEL_CELL_COUNT
        self.alpha4 = [0] * SUBVOXEL_ALPHA_WORDS

    def set_voxel(self, x: int, y: int, z: int, rgb565: int, alpha4: int) -> None:
        idx = linear_index(x, y, z)
        if alpha4 == 0:
            self.occupancy[idx >> 5] &= ~(1 << (idx & 31))
            self.color_rgb565[idx] = 0
            shift = (idx & 7) * 4
            self.alpha4[idx >> 3] &= ~(0xF << shift)
            return
        self.occupancy[idx >> 5] |= 1 << (idx & 31)
        self.color_rgb565[idx] = rgb565 & 0xFFFF
        shift = (idx & 7) * 4
        clamped = min(alpha4, SUBVOXEL_ALPHA_OPAQUE)
        self.alpha4[idx >> 3] = (self.alpha4[idx >> 3] & ~(0xF << shift)) | (clamped << shift)

    def is_occupied(self, x: int, y: int, z: int) -> bool:
        if not (0 <= x < 16 and 0 <= y < 16 and 0 <= z < 16):
            return False
        idx = linear_index(x, y, z)
        return ((self.occupancy[idx >> 5] >> (idx & 31)) & 1) != 0

    def read_alpha4(self, x: int, y: int, z: int) -> int:
        idx = linear_index(x, y, z)
        return (self.alpha4[idx >> 3] >> ((idx & 7) * 4)) & 0xF

    def read_color(self, x: int, y: int, z: int) -> int:
        return self.color_rgb565[linear_index(x, y, z)]

    def is_coarse_occupied(self, cx: int, cy: int, cz: int) -> bool:
        if not (0 <= cx < 4 and 0 <= cy < 4 and 0 <= cz < 4):
            return False
        cidx = cx | (cz << 2) | (cy << 4)
        return ((self.coarse_mask[cidx >> 5] >> (cidx & 31)) & 1) != 0

    def rebuild_header(self) -> None:
        self.coarse_mask = [0, 0]
        self.occupied_count = 0
        min_x, min_y, min_z = 16, 16, 16
        max_x, max_y, max_z = 0, 0, 0
        flags = 0
        for y in range(16):
            for z in range(16):
                for x in range(16):
                    if not self.is_occupied(x, y, z):
                        continue
                    cidx = coarse_index(x, y, z)
                    self.coarse_mask[cidx >> 5] |= 1 << (cidx & 31)
                    self.occupied_count += 1
                    min_x = min(min_x, x)
                    min_y = min(min_y, y)
                    min_z = min(min_z, z)
                    max_x = max(max_x, x)
                    max_y = max(max_y, y)
                    max_z = max(max_z, z)
                    alpha = self.read_alpha4(x, y, z)
                    if alpha == SUBVOXEL_ALPHA_OPAQUE:
                        flags |= SUBVOXEL_HEADER_FLAG_HAS_OPAQUE
                    elif alpha > 0:
                        flags |= SUBVOXEL_HEADER_FLAG_HAS_TRANSLUCENT
        if self.occupied_count == 0:
            self.packed_bounds_and_flags = 0
        else:
            self.packed_bounds_and_flags = (
                min_x
                | (min_y << 4)
                | (min_z << 8)
                | (max_x << 12)
                | (max_y << 16)
                | (max_z << 20)
                | flags
            )


def _row_u16(occupancy: list[int], y: int, z: int) -> int:
    word = occupancy[(y << 3) | (z >> 1)]
    return (word & 0xFFFF) if (z & 1) == 0 else ((word >> 16) & 0xFFFF)


def extract_surface_subvoxels_16(occupancy: list[int]) -> list[tuple[int, int, int]]:
    surface = []
    for y in range(16):
        for z in range(16):
            row = _row_u16(occupancy, y, z)
            if row == 0:
                continue
            ex_neg = row & ~((row << 1) & 0xFFFF)
            ex_pos = row & ~(row >> 1)
            ez_neg = row if z == 0 else row & ~_row_u16(occupancy, y, z - 1)
            ez_pos = row if z == 15 else row & ~_row_u16(occupancy, y, z + 1)
            ey_neg = row if y == 0 else row & ~_row_u16(occupancy, y - 1, z)
            ey_pos = row if y == 15 else row & ~_row_u16(occupancy, y + 1, z)
            mask = ex_neg | ex_pos | ez_neg | ez_pos | ey_neg | ey_pos
            while mask:
                lsb = mask & -mask
                x = lsb.bit_length() - 1
                surface.append((x, y, z))
                mask ^= lsb
    return surface


def _intersect_aabb(
    origin: tuple[float, float, float],
    direction: tuple[float, float, float],
    bmin: tuple[float, float, float],
    bmax: tuple[float, float, float],
) -> tuple[bool, float, float, int]:
    t_enter = -1e30
    t_exit = 1e30
    entry_axis = -1
    for axis in range(3):
        d = direction[axis]
        if abs(d) < AXIS_EPSILON:
            if origin[axis] < bmin[axis] or origin[axis] > bmax[axis]:
                return (False, 0.0, 0.0, -1)
        else:
            inv = 1.0 / d
            t0 = (bmin[axis] - origin[axis]) * inv
            t1 = (bmax[axis] - origin[axis]) * inv
            if t0 > t1:
                t0, t1 = t1, t0
            if t0 > t_enter:
                t_enter = t0
                entry_axis = axis
            if t1 < t_exit:
                t_exit = t1
            if t_enter > t_exit:
                return (False, 0.0, 0.0, -1)
    return (True, t_enter, t_exit, entry_axis)


def _safe_dir(direction: tuple[float, float, float]) -> tuple[float, float, float]:
    return tuple(
        (AXIS_EPSILON if d >= 0.0 else -AXIS_EPSILON) if abs(d) < AXIS_EPSILON else d
        for d in direction
    )


def dda_opaque_2level(
    slot: SubvoxelSlot,
    ray_origin: tuple[float, float, float],
    ray_dir: tuple[float, float, float],
    t_min: float = 0.0,
    t_max: float = 10.0,
):
    d = _safe_dir(ray_dir)
    ok, t_enter, t_exit, entry_axis = _intersect_aabb(ray_origin, d, (0.0, 0.0, 0.0), (1.0, 1.0, 1.0))
    if not ok:
        return None
    t_start = max(t_enter, t_min)
    t_limit = min(t_exit, t_max)
    if t_start >= t_limit:
        return None

    grid_origin = tuple(ray_origin[i] * 16.0 for i in range(3))
    inv_dir = tuple(1.0 / (d[i] * 16.0) for i in range(3))
    step_sign = tuple(1 if d[i] >= 0.0 else -1 for i in range(3))
    step_pos = tuple(1.0 if s > 0 else 0.0 for s in step_sign)
    t_delta = tuple(abs(inv_dir[i]) for i in range(3))

    t = t_start
    pos = tuple(grid_origin[i] + d[i] * 16.0 * (t + STEP_EPSILON) for i in range(3))
    cell = [max(0, min(15, int(math.floor(pos[i])))) for i in range(3)]
    t_axis = [(cell[i] + step_pos[i] - grid_origin[i]) * inv_dir[i] for i in range(3)]
    axis_hit = entry_axis if t_enter > t_min else -1

    for _ in range(DDA_MAX_STEPS):
        if t >= t_limit:
            break
        cx, cy, cz = cell[0] >> 2, cell[1] >> 2, cell[2] >> 2
        if not slot.is_coarse_occupied(cx, cy, cz):
            coarse_bound = [((cell[i] >> 2) + (1 if step_sign[i] > 0 else 0)) * 4 for i in range(3)]
            t_c = [(coarse_bound[i] - grid_origin[i]) * inv_dir[i] for i in range(3)]
            adv = 0 if t_c[0] <= t_c[1] and t_c[0] <= t_c[2] else (1 if t_c[1] <= t_c[2] else 2)
            t = t_c[adv]
            if t >= t_limit:
                break
            axis_hit = adv
            pos = tuple(grid_origin[i] + d[i] * 16.0 * (t + STEP_EPSILON) for i in range(3))
            cell = [max(0, min(15, int(math.floor(pos[i])))) for i in range(3)]
            t_axis = [(cell[i] + step_pos[i] - grid_origin[i]) * inv_dir[i] for i in range(3)]
            continue

        if slot.is_occupied(cell[0], cell[1], cell[2]) and slot.read_alpha4(cell[0], cell[1], cell[2]) == SUBVOXEL_ALPHA_OPAQUE:
            t_hit = t_start if axis_hit < 0 else t
            if t_hit >= t_limit:
                return None
            normal = [0.0, 0.0, 0.0]
            if axis_hit < 0:
                mags = [abs(d[0]), abs(d[1]), abs(d[2])]
                dom = mags.index(max(mags))
                normal[dom] = -float(step_sign[dom])
            else:
                normal[axis_hit] = -float(step_sign[axis_hit])
            rgb = unpack_rgb565_srgb_to_linear(slot.read_color(cell[0], cell[1], cell[2]))
            return (t_hit, tuple(normal), tuple(cell), rgb)

        adv = 0 if t_axis[0] <= t_axis[1] and t_axis[0] <= t_axis[2] else (1 if t_axis[1] <= t_axis[2] else 2)
        t = t_axis[adv]
        t_axis[adv] += t_delta[adv]
        cell[adv] += step_sign[adv]
        axis_hit = adv
        if cell[adv] < 0 or cell[adv] >= 16:
            break
    return None


def brute_force_opaque(
    slot: SubvoxelSlot,
    ray_origin: tuple[float, float, float],
    ray_dir: tuple[float, float, float],
    t_min: float = 0.0,
    t_max: float = 10.0,
):
    best = None
    for y in range(16):
        for z in range(16):
            for x in range(16):
                if not slot.is_occupied(x, y, z) or slot.read_alpha4(x, y, z) != SUBVOXEL_ALPHA_OPAQUE:
                    continue
                bmin = (x / 16.0, y / 16.0, z / 16.0)
                bmax = ((x + 1) / 16.0, (y + 1) / 16.0, (z + 1) / 16.0)
                ok, t0, t1, axis = _intersect_aabb(ray_origin, ray_dir, bmin, bmax)
                if not ok or t1 <= t_min:
                    continue
                t_hit = max(t0, t_min)
                if t_hit >= t_max:
                    continue
                if best is None or t_hit < best[0]:
                    rgb = unpack_rgb565_srgb_to_linear(slot.read_color(x, y, z))
                    best = (t_hit, axis, (x, y, z), rgb)
    return best


def dda_translucent_front_to_back(
    slot: SubvoxelSlot,
    ray_origin: tuple[float, float, float],
    ray_dir: tuple[float, float, float],
    t_min: float,
    t_opaque_limit: float,
) -> tuple[tuple[float, float, float], float]:
    hits = []
    for y in range(16):
        for z in range(16):
            for x in range(16):
                if not slot.is_occupied(x, y, z):
                    continue
                alpha = slot.read_alpha4(x, y, z)
                if not (1 <= alpha <= 14):
                    continue
                bmin = (x / 16.0, y / 16.0, z / 16.0)
                bmax = ((x + 1) / 16.0, (y + 1) / 16.0, (z + 1) / 16.0)
                ok, t0, t1, _ = _intersect_aabb(ray_origin, ray_dir, bmin, bmax)
                if not ok or t1 <= t_min:
                    continue
                t_hit = max(t0, t_min)
                if t_hit < t_opaque_limit:
                    hits.append((t_hit, unpack_rgb565_srgb_to_linear(slot.read_color(x, y, z)), alpha / 15.0))
    hits.sort(key=lambda item: item[0])
    accum = [0.0, 0.0, 0.0]
    transmittance = 1.0
    for _, rgb, a in hits:
        for i in range(3):
            accum[i] += transmittance * a * rgb[i]
        transmittance *= (1.0 - a)
    return (tuple(accum), 1.0 - transmittance)


def _normalize(v: tuple[float, float, float]) -> tuple[float, float, float]:
    length = math.sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
    return (v[0] / length, v[1] / length, v[2] / length)


def build_plant_filament_slot() -> SubvoxelSlot:
    slot = SubvoxelSlot()
    stem_color = pack_rgb565_srgb(60, 140, 48)
    tip_color = pack_rgb565_srgb(120, 220, 96)
    for y in range(12):
        slot.set_voxel(8, y, 8, stem_color, SUBVOXEL_ALPHA_OPAQUE)
    for step in range(4):
        slot.set_voxel(8 + step, 6 + step, 8, stem_color, SUBVOXEL_ALPHA_OPAQUE)
        slot.set_voxel(8 - step, 5 + step, 8, stem_color, SUBVOXEL_ALPHA_OPAQUE)
        slot.set_voxel(8, 7 + step, 8 + step, tip_color, 8)
        slot.set_voxel(8, 7 + step, 8 - step, tip_color, 8)
    slot.rebuild_header()
    return slot


def test_rgb565_conversion() -> None:
    assert unpack_rgb565_srgb_to_linear(pack_rgb565_srgb(0, 0, 0)) == (0.0, 0.0, 0.0)
    white = unpack_rgb565_srgb_to_linear(pack_rgb565_srgb(255, 255, 255))
    assert all(abs(c - 1.0) < 1e-6 for c in white)
    mid = unpack_rgb565_srgb_to_linear(pack_rgb565_srgb(128, 128, 128))
    assert 0.18 < mid[1] < 0.25


def test_surface_extraction() -> None:
    empty = SubvoxelSlot()
    assert len(extract_surface_subvoxels_16(empty.occupancy)) == 0

    full = SubvoxelSlot()
    for y in range(16):
        for z in range(16):
            for x in range(16):
                full.set_voxel(x, y, z, 0xFFFF, 15)
    assert len(extract_surface_subvoxels_16(full.occupancy)) == 16**3 - 14**3

    checker = SubvoxelSlot()
    for y in range(16):
        for z in range(16):
            for x in range(16):
                if (x + y + z) % 2 == 0:
                    checker.set_voxel(x, y, z, 0xFFFF, 15)
    assert len(extract_surface_subvoxels_16(checker.occupancy)) == 2048


def test_dda_parity() -> None:
    rng = random.Random(42)
    slot = build_plant_filament_slot()
    matched = 0
    for _ in range(200):
        ox = rng.uniform(-1.5, 2.5)
        oy = rng.uniform(-1.5, 2.5)
        oz = rng.uniform(-1.5, 2.5)
        tx = rng.uniform(0.0, 1.0)
        ty = rng.uniform(0.0, 1.0)
        tz = rng.uniform(0.0, 1.0)
        d = _normalize((tx - ox, ty - oy, tz - oz))
        dda_hit = dda_opaque_2level(slot, (ox, oy, oz), d)
        bf_hit = brute_force_opaque(slot, (ox, oy, oz), d)
        if dda_hit is None and bf_hit is None:
            matched += 1
        elif dda_hit is not None and bf_hit is not None:
            assert dda_hit[2] == bf_hit[2], f"cell mismatch: {dda_hit} vs {bf_hit}"
            assert abs(dda_hit[0] - bf_hit[0]) < 1e-3, f"t mismatch: {dda_hit} vs {bf_hit}"
            matched += 1
        else:
            raise AssertionError(f"hit/miss mismatch: origin={(ox, oy, oz)} d={d} dda={dda_hit} bf={bf_hit}")

    origin_inside = (0.52, 0.52, 0.2)
    hit_inside = dda_opaque_2level(slot, origin_inside, (0.0, 0.0, 1.0))
    assert hit_inside is not None and hit_inside[2] == (8, 8, 8)
    assert matched == 200


def test_translucent_front_to_back() -> None:
    slot = build_plant_filament_slot()
    origin = (0.53, 0.47, 0.2)
    direction = (0.0, 0.0, 1.0)
    color_full, alpha_full = dda_translucent_front_to_back(slot, origin, direction, 0.0, 10.0)
    color_cut, alpha_cut = dda_translucent_front_to_back(slot, origin, direction, 0.0, 0.05)
    assert alpha_full > 0.0
    assert alpha_cut == 0.0
    assert color_cut == (0.0, 0.0, 0.0)
    assert all(c >= 0.0 for c in color_full)


def main() -> int:
    test_rgb565_conversion()
    test_surface_extraction()
    test_dda_parity()
    test_translucent_front_to_back()
    print("subvoxel_sim: OK (rgb565, surface 16^3, DDA 2-level vs brute-force, WBOIT front-to-back)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
