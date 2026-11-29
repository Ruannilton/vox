import sys

HEAVY_QUEUE_CAPACITY = 131072
HEAVY_DISPATCH_STRIDE_X = 32768


def write_heavy_indirect_dispatch(item_count: int) -> tuple[int, int, int]:
    if item_count == 0:
        return (0, 1, 1)
    if item_count <= HEAVY_DISPATCH_STRIDE_X:
        return (item_count, 1, 1)
    groups_y = (item_count + HEAVY_DISPATCH_STRIDE_X - 1) // HEAVY_DISPATCH_STRIDE_X
    return (HEAVY_DISPATCH_STRIDE_X, groups_y, 1)


def simulate_mesh_dispatch(total_count: int, phase1_count: int, mesh_pass_phase: int) -> list[int]:
    clamped_total = min(total_count, HEAVY_QUEUE_CAPACITY)
    phase2_count = clamped_total - phase1_count if clamped_total > phase1_count else 0

    if mesh_pass_phase == 0:
        gx, gy, gz = write_heavy_indirect_dispatch(clamped_total)
        limit = clamped_total
        base = 0
    else:
        gx, gy, gz = write_heavy_indirect_dispatch(phase2_count)
        limit = phase2_count
        base = phase1_count

    assert gx <= 65535 and gy <= 65535 and gz == 1, f"Invalid dispatch dims: {(gx, gy, gz)}"
    emitted = []
    for y in range(gy):
        for x in range(gx):
            dispatch_index = y * HEAVY_DISPATCH_STRIDE_X + x
            if dispatch_index >= limit:
                continue
            emitted.append(base + dispatch_index)
    return emitted


def run_tests() -> None:
    for count in (0, 1, 16384, 32768, 32769, 40800, 65535, 65536, 131072, 150000):
        emitted = simulate_mesh_dispatch(count, count, 0)
        expected = min(count, HEAVY_QUEUE_CAPACITY)
        assert emitted == list(range(expected)), f"Phase 0 mismatch for count={count}"

    # Phase 1 + Phase 2 Hi-Z split above 32768 items
    phase1_count = 35000
    total_count = 72000
    p1_emitted = simulate_mesh_dispatch(phase1_count, phase1_count, 0)
    p2_emitted = simulate_mesh_dispatch(total_count, phase1_count, 1)
    full_emitted = simulate_mesh_dispatch(total_count, phase1_count, 0)
    assert p1_emitted == list(range(35000))
    assert p2_emitted == list(range(35000, 72000))
    assert full_emitted == list(range(72000))

    # Typical horizon scene: 80 surface chunks * ~102 grass blocks * 5 meshlets = 40800
    horizon_items = 80 * 102 * 5
    assert horizon_items > 16384
    assert horizon_items <= HEAVY_QUEUE_CAPACITY
    print(f"heavy_queue_sim OK: capacity={HEAVY_QUEUE_CAPACITY}, stride_x={HEAVY_DISPATCH_STRIDE_X}, horizon_items={horizon_items}")


if __name__ == "__main__":
    run_tests()
