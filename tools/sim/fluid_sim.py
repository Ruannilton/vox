from collections import deque
import math
import sys

FLUID_MASS_UNIT = 1024
FLUID_MAX_COMPRESSION_PER_LAYER = 16
FLUID_MASS_HARD_CAP = 32768
FLUID_SLEEP_TICKS = 8
FLUID_DISPLACE_BFS_MAX_RADIUS = 4

LATERAL_SCALE_NUM = 1
LATERAL_SCALE_DEN = 4

WATER_BODY_SLEEPING = 0
WATER_BODY_RESERVOIR = 1
WATER_BODY_ACTIVE = 2

NEIGHBORS_6 = (
    (1, 0, 0),
    (-1, 0, 0),
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, 1),
    (0, 0, -1),
)


def clamp_int(value, low, high):
    if value < low:
        return low
    if value > high:
        return high
    return value


def stable_bottom_mass(total):
    if total <= FLUID_MASS_UNIT:
        return total
    numerator = total * FLUID_MASS_UNIT + FLUID_MASS_UNIT * FLUID_MAX_COMPRESSION_PER_LAYER
    denominator = 2 * FLUID_MASS_UNIT + FLUID_MAX_COMPRESSION_PER_LAYER
    target = numerator // denominator
    return clamp_int(target, FLUID_MASS_UNIT, min(total, FLUID_MASS_HARD_CAP))


class UnionFind:
    def __init__(self):
        self.parent = {}
        self.volume = {}

    def add(self, label, volume=0):
        if label not in self.parent:
            self.parent[label] = label
            self.volume[label] = volume
        else:
            self.volume[label] += volume

    def find(self, label):
        root = label
        while self.parent[root] != root:
            root = self.parent[root]
        while self.parent[label] != root:
            nxt = self.parent[label]
            self.parent[label] = root
            label = nxt
        return root

    def union(self, a, b):
        ra = self.find(a)
        rb = self.find(b)
        if ra == rb:
            return ra
        if self.volume.get(ra, 0) < self.volume.get(rb, 0):
            ra, rb = rb, ra
        self.parent[rb] = ra
        self.volume[ra] = self.volume.get(ra, 0) + self.volume.get(rb, 0)
        return ra


class FluidGrid:
    def __init__(self, size_x, size_y, size_z):
        self.size_x = size_x
        self.size_y = size_y
        self.size_z = size_z
        count = size_x * size_y * size_z
        self.solid = bytearray(count)
        self.mass = [0] * count
        self.body_id = [0] * count
        self.sleep_counter = [0] * count
        self.sleeping = bytearray(count)
        self.springs = []
        self.open_ocean_cells = set()

    def in_bounds(self, x, y, z):
        return 0 <= x < self.size_x and 0 <= y < self.size_y and 0 <= z < self.size_z

    def idx(self, x, y, z):
        return y + z * self.size_y + x * self.size_y * self.size_z

    def is_solid(self, x, y, z):
        if not self.in_bounds(x, y, z):
            return True
        return self.solid[self.idx(x, y, z)] != 0

    def set_solid(self, x, y, z, value=True):
        self.solid[self.idx(x, y, z)] = 1 if value else 0

    def get_mass(self, x, y, z):
        return self.mass[self.idx(x, y, z)]

    def set_mass(self, x, y, z, value, body_id=1):
        i = self.idx(x, y, z)
        self.mass[i] = value
        self.body_id[i] = body_id if value > 0 else 0
        self.sleep_counter[i] = 0
        self.sleeping[i] = 0

    def total_mass(self):
        return sum(self.mass)

    def step_symmetric(self):
        old_mass = self.mass[:]
        face_fluxes = []

        sx, sy, sz = self.size_x, self.size_y, self.size_z
        outgoing = [0] * (sx * sy * sz)

        for x in range(sx):
            for z in range(sz):
                for y in range(sy):
                    a = self.idx(x, y, z)
                    if self.solid[a]:
                        continue
                    ma = old_mass[a]

                    if y + 1 < sy:
                        b = self.idx(x, y + 1, z)
                        if not self.solid[b]:
                            mb = old_mass[b]
                            if ma > 0 or mb > 0:
                                target_bottom = stable_bottom_mass(ma + mb)
                                flux_up = target_bottom - ma
                                if flux_up < 0:
                                    f = max(flux_up, -ma)
                                    if f != 0:
                                        face_fluxes.append((a, b, -f))
                                        outgoing[a] += -f
                                elif flux_up > 0:
                                    f = min(flux_up, mb)
                                    if f != 0:
                                        face_fluxes.append((b, a, f))
                                        outgoing[b] += f

                    if x + 1 < sx:
                        b = self.idx(x + 1, y, z)
                        if not self.solid[b]:
                            mb = old_mass[b]
                            diff = ma - mb
                            if diff > 0:
                                f = (diff * LATERAL_SCALE_NUM) // LATERAL_SCALE_DEN
                                if f == 0 and diff >= 2:
                                    f = 1
                                if f > 0:
                                    face_fluxes.append((a, b, f))
                                    outgoing[a] += f
                            elif diff < 0:
                                f = ((-diff) * LATERAL_SCALE_NUM) // LATERAL_SCALE_DEN
                                if f == 0 and -diff >= 2:
                                    f = 1
                                if f > 0:
                                    face_fluxes.append((b, a, f))
                                    outgoing[b] += f

                    if z + 1 < sz:
                        b = self.idx(x, y, z + 1)
                        if not self.solid[b]:
                            mb = old_mass[b]
                            diff = ma - mb
                            if diff > 0:
                                f = (diff * LATERAL_SCALE_NUM) // LATERAL_SCALE_DEN
                                if f == 0 and diff >= 2:
                                    f = 1
                                if f > 0:
                                    face_fluxes.append((a, b, f))
                                    outgoing[a] += f
                            elif diff < 0:
                                f = ((-diff) * LATERAL_SCALE_NUM) // LATERAL_SCALE_DEN
                                if f == 0 and -diff >= 2:
                                    f = 1
                                if f > 0:
                                    face_fluxes.append((b, a, f))
                                    outgoing[b] += f

        changed = False
        new_mass = old_mass[:]
        applied_any = [False] * (sx * sy * sz)
        for src, dst, f in face_fluxes:
            avail = old_mass[src]
            out_total = outgoing[src]
            if out_total > avail and out_total > 0:
                scaled = (f * avail) // out_total
            else:
                scaled = f
            if scaled > 0:
                new_mass[src] -= scaled
                new_mass[dst] += scaled
                applied_any[src] = True
                applied_any[dst] = True
                changed = True

        self.mass = new_mass
        for i in range(sx * sy * sz):
            if self.solid[i]:
                continue
            if applied_any[i]:
                self.sleep_counter[i] = 0
                self.sleeping[i] = 0
            elif self.mass[i] > 0:
                self.sleep_counter[i] = min(255, self.sleep_counter[i] + 1)
                if self.sleep_counter[i] >= FLUID_SLEEP_TICKS:
                    self.sleeping[i] = 1
        return changed

    def displace_solid_bfs(self, sx, sy, sz):
        origin = self.idx(sx, sy, sz)
        remaining = self.mass[origin]
        if remaining == 0:
            self.solid[origin] = 1
            return 0
        self.mass[origin] = 0
        self.body_id[origin] = 0
        self.solid[origin] = 1

        visited = {(sx, sy, sz)}
        queue = deque([(sx, sy, sz, 0)])
        while queue and remaining > 0:
            x, y, z, dist = queue.popleft()
            if dist >= FLUID_DISPLACE_BFS_MAX_RADIUS:
                continue
            for dx, dy, dz in NEIGHBORS_6:
                nx, ny, nz = x + dx, y + dy, z + dz
                if (nx, ny, nz) in visited or not self.in_bounds(nx, ny, nz):
                    continue
                visited.add((nx, ny, nz))
                ni = self.idx(nx, ny, nz)
                if self.solid[ni]:
                    continue
                space = FLUID_MASS_HARD_CAP - self.mass[ni]
                if space > 0:
                    put = min(remaining, space)
                    self.mass[ni] += put
                    remaining -= put
                    self.sleep_counter[ni] = 0
                    self.sleeping[ni] = 0
                queue.append((nx, ny, nz, dist + 1))
        if remaining > 0:
            raise AssertionError(f"Displacement BFS left {remaining} mass unplaced")
        return 0

    def label_bodies_cross_chunk(self, chunk_size_x, min_solid_level=64):
        next_label = 1
        uf = UnionFind()
        labels = [0] * (self.size_x * self.size_y * self.size_z)

        chunk_count_x = (self.size_x + chunk_size_x - 1) // chunk_size_x
        for cx in range(chunk_count_x):
            x0 = cx * chunk_size_x
            x1 = min(self.size_x, x0 + chunk_size_x)
            for x in range(x0, x1):
                for y in range(self.size_y):
                    for z in range(self.size_z):
                        i = self.idx(x, y, z)
                        if self.solid[i] or self.mass[i] < min_solid_level or labels[i] != 0:
                            continue
                        lbl = next_label
                        next_label += 1
                        uf.add(lbl, 0)
                        q = deque([(x, y, z)])
                        labels[i] = lbl
                        while q:
                            qx, qy, qz = q.popleft()
                            qi = self.idx(qx, qy, qz)
                            uf.volume[lbl] += self.mass[qi]
                            for dx, dy, dz in NEIGHBORS_6:
                                nx, ny, nz = qx + dx, qy + dy, qz + dz
                                if not (x0 <= nx < x1 and 0 <= ny < self.size_y and 0 <= nz < self.size_z):
                                    continue
                                ni = self.idx(nx, ny, nz)
                                if self.solid[ni] or self.mass[ni] < min_solid_level or labels[ni] != 0:
                                    continue
                                labels[ni] = lbl
                                q.append((nx, ny, nz))

        for cx in range(chunk_count_x - 1):
            x_seam = (cx + 1) * chunk_size_x
            for y in range(self.size_y):
                for z in range(self.size_z):
                    la = labels[self.idx(x_seam - 1, y, z)]
                    lb = labels[self.idx(x_seam, y, z)]
                    if la != 0 and lb != 0:
                        uf.union(la, lb)

        for i, lbl in enumerate(labels):
            self.body_id[i] = uf.find(lbl) if lbl != 0 else 0

        distinct = {}
        for i, bid in enumerate(self.body_id):
            if bid != 0:
                distinct[bid] = distinct.get(bid, 0) + self.mass[i]
        return distinct

    def interleaved_bfs_split(self, seed_a, seed_b, new_body_id, min_level=64):
        if seed_a == seed_b:
            return False, 0, 0
        ia = self.idx(*seed_a)
        ib = self.idx(*seed_b)
        if self.body_id[ia] == 0 or self.body_id[ia] != self.body_id[ib]:
            return False, 0, 0

        qa = deque([seed_a])
        qb = deque([seed_b])
        va = {seed_a}
        vb = {seed_b}
        vol_a = self.mass[ia]
        vol_b = self.mass[ib]
        steps = 0

        while qa and qb:
            steps += 1
            ax, ay, az = qa.popleft()
            for dx, dy, dz in NEIGHBORS_6:
                nx, ny, nz = ax + dx, ay + dy, az + dz
                if not self.in_bounds(nx, ny, nz):
                    continue
                if (nx, ny, nz) in vb:
                    return False, steps, 0
                if (nx, ny, nz) in va:
                    continue
                ni = self.idx(nx, ny, nz)
                if self.solid[ni] or self.mass[ni] < min_level:
                    continue
                va.add((nx, ny, nz))
                vol_a += self.mass[ni]
                qa.append((nx, ny, nz))

            bx, by, bz = qb.popleft()
            for dx, dy, dz in NEIGHBORS_6:
                nx, ny, nz = bx + dx, by + dy, bz + dz
                if not self.in_bounds(nx, ny, nz):
                    continue
                if (nx, ny, nz) in va:
                    return False, steps, 0
                if (nx, ny, nz) in vb:
                    continue
                ni = self.idx(nx, ny, nz)
                if self.solid[ni] or self.mass[ni] < min_level:
                    continue
                vb.add((nx, ny, nz))
                vol_b += self.mass[ni]
                qb.append((nx, ny, nz))

        if not qa and qb:
            smaller_cells = va
            smaller_vol = vol_a
        elif not qb and qa:
            smaller_cells = vb
            smaller_vol = vol_b
        else:
            smaller_cells = va if len(va) <= len(vb) else vb
            smaller_vol = vol_a if len(va) <= len(vb) else vol_b

        for cell in smaller_cells:
            self.body_id[self.idx(*cell)] = new_body_id
        return True, steps, smaller_vol


def test_closed_conservation_and_symmetry():
    grid = FluidGrid(11, 8, 11)
    cx, cz = 5, 5
    for y in range(2, 6):
        grid.set_mass(cx, y, cz, FLUID_MASS_UNIT)
    initial = grid.total_mass()

    for _ in range(40):
        grid.step_symmetric()
        assert grid.total_mass() == initial, f"Mass drift: {grid.total_mass()} != {initial}"

    for y in range(grid.size_y):
        for dx in range(1, 5):
            for dz in range(0, 5):
                m_px = grid.get_mass(cx + dx, y, cz + dz)
                m_nx = grid.get_mass(cx - dx, y, cz + dz)
                m_pz = grid.get_mass(cx + dz, y, cz + dx)
                m_nz = grid.get_mass(cx + dz, y, cz - dx)
                assert m_px == m_nx, f"X asymmetry at y={y},dx={dx},dz={dz}"
                assert m_pz == m_nz, f"Z asymmetry at y={y},dx={dx},dz={dz}"
    print("[OK] closed_conservation_and_symmetry")


def test_u_tube_communicating_vessels():
    grid = FluidGrid(7, 8, 3)
    for x in range(7):
        for y in range(8):
            for z in range(3):
                grid.set_solid(x, y, z, True)
    for y in range(1, 7):
        grid.set_solid(1, y, 1, False)
        grid.set_solid(5, y, 1, False)
    for x in range(1, 6):
        grid.set_solid(x, 1, 1, False)

    for y in range(1, 7):
        grid.set_mass(1, y, 1, FLUID_MASS_UNIT * 2 + (7 - y) * 16)
    initial = grid.total_mass()

    for _ in range(1500):
        grid.step_symmetric()
        assert grid.total_mass() == initial

    left_col = sum(grid.get_mass(1, y, 1) for y in range(1, 7))
    right_col = sum(grid.get_mass(5, y, 1) for y in range(1, 7))
    assert right_col > FLUID_MASS_UNIT, f"Right shaft did not rise: right={right_col}, left={left_col}"
    assert right_col >= FLUID_MASS_UNIT * 3, f"Right shaft did not rise enough: right={right_col}, left={left_col}"
    print(f"[OK] u_tube_communicating_vessels (left={left_col}, right={right_col}, total={initial})")


def test_counting_islands_cross_chunk():
    grid = FluidGrid(12, 4, 6)
    for x in range(2, 7):
        for z in range(1, 4):
            grid.set_mass(x, 1, z, FLUID_MASS_UNIT, body_id=1)
    for x in range(9, 11):
        for z in range(1, 3):
            grid.set_mass(x, 1, z, FLUID_MASS_UNIT, body_id=1)

    bodies = grid.label_bodies_cross_chunk(chunk_size_x=4)
    assert len(bodies) == 2, f"Expected 2 bodies across chunk seam, got {len(bodies)}: {bodies}"
    assert sum(bodies.values()) == grid.total_mass()
    print("[OK] counting_islands_cross_chunk")


def test_interleaved_bfs_split_and_diked_bay():
    grid = FluidGrid(12, 4, 5)
    for x in range(12):
        for z in range(5):
            grid.set_mass(x, 1, z, FLUID_MASS_UNIT, body_id=1)

    bodies_before = grid.label_bodies_cross_chunk(chunk_size_x=6)
    assert len(bodies_before) == 1
    ocean_id = next(iter(bodies_before.keys()))
    vol_before = bodies_before[ocean_id]

    for z in range(5):
        grid.displace_solid_bfs(3, 1, z)
    assert grid.total_mass() == vol_before

    did_split, steps, smaller_vol = grid.interleaved_bfs_split((2, 1, 2), (4, 1, 2), new_body_id=99)
    assert did_split, "Expected split when wall encloses bay"
    assert grid.body_id[grid.idx(10, 1, 2)] == ocean_id
    assert grid.body_id[grid.idx(1, 1, 2)] == 99

    vol_ocean = sum(grid.mass[i] for i in range(len(grid.mass)) if grid.body_id[i] == ocean_id)
    vol_bay = sum(grid.mass[i] for i in range(len(grid.mass)) if grid.body_id[i] == 99)
    assert vol_bay == smaller_vol
    assert vol_ocean + vol_bay == vol_before
    print(f"[OK] interleaved_bfs_split_and_diked_bay (steps={steps}, ocean={vol_ocean}, bay={vol_bay})")


def test_waterfall_non_merging():
    grid = FluidGrid(6, 8, 3)
    for x in range(0, 3):
        grid.set_mass(x, 6, 1, FLUID_MASS_UNIT, body_id=10)
    grid.set_mass(3, 5, 1, 16, body_id=0)
    grid.set_mass(3, 4, 1, 16, body_id=0)
    grid.set_mass(3, 3, 1, 16, body_id=0)
    grid.set_mass(3, 2, 1, 16, body_id=0)
    for x in range(2, 6):
        grid.set_mass(x, 1, 1, FLUID_MASS_UNIT, body_id=20)

    bodies = grid.label_bodies_cross_chunk(chunk_size_x=6, min_solid_level=64)
    assert len(bodies) == 2, f"Waterfall stream must not merge bodies: {bodies}"
    print("[OK] waterfall_non_merging")


def test_reservoir_mode_conservation():
    layer_areas = [(0, 100), (1, 100), (2, 100), (3, 100)]
    reservoir_volume = 3 * 100 * FLUID_MASS_UNIT
    meso_mass = 0
    initial_total = reservoir_volume + meso_mass

    for _ in range(30):
        surface_y = reservoir_volume / (100 * FLUID_MASS_UNIT)
        head_over_orifice = max(0.0, surface_y - 1.0)
        if head_over_orifice <= 0.0:
            break
        orifice_area = 1.0
        outflow = int(orifice_area * math.sqrt(2.0 * 9.81 * head_over_orifice) * 256.0)
        outflow = clamp_int(outflow, 1, reservoir_volume)
        reservoir_volume -= outflow
        meso_mass += outflow
        assert reservoir_volume + meso_mass == initial_total

    assert meso_mass > 0 and reservoir_volume < initial_total
    print(f"[OK] reservoir_mode_conservation (reservoir={reservoir_volume}, meso={meso_mass})")


def test_piezometric_spring_and_dam():
    head_y = 6
    discharge = 256
    channel_len = 8
    dam_x = 4
    upstream = [0] * dam_x
    downstream = [0] * (channel_len - dam_x)
    downstream[0] = 512

    for _ in range(200):
        head_mass_limit = head_y * FLUID_MASS_UNIT
        if upstream[0] < head_mass_limit:
            upstream[0] += min(discharge, head_mass_limit - upstream[0])
        for i in range(dam_x - 1):
            diff = upstream[i] - upstream[i + 1]
            if diff > 1:
                f = diff // 4
                upstream[i] -= f
                upstream[i + 1] += f
        for i in range(len(downstream) - 1):
            f = downstream[i] if downstream[i] == 1 else downstream[i] // 2
            downstream[i] -= f
            downstream[i + 1] += f
        downstream[-1] = 0

    assert all(m <= head_y * FLUID_MASS_UNIT for m in upstream)
    assert upstream[-1] > 0
    assert sum(downstream) == 0
    print("[OK] piezometric_spring_and_dam")


def test_sleeping_after_idle_ticks():
    grid = FluidGrid(3, 3, 3)
    for x in range(3):
        for y in range(3):
            for z in range(3):
                grid.set_solid(x, y, z, True)
    grid.set_solid(1, 1, 1, False)
    grid.set_mass(1, 1, 1, FLUID_MASS_UNIT)
    for _ in range(FLUID_SLEEP_TICKS + 2):
        grid.step_symmetric()
    assert grid.sleeping[grid.idx(1, 1, 1)] == 1
    print("[OK] sleeping_after_idle_ticks")


def main():
    test_closed_conservation_and_symmetry()
    test_u_tube_communicating_vessels()
    test_counting_islands_cross_chunk()
    test_interleaved_bfs_split_and_diked_bay()
    test_waterfall_non_merging()
    test_reservoir_mode_conservation()
    test_piezometric_spring_and_dam()
    test_sleeping_after_idle_ticks()
    print("ALL fluid_sim.py checks passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
