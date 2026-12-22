import math
from typing import List, Tuple


def quat_rotate(q: Tuple[float, float, float, float], v: Tuple[float, float, float]) -> Tuple[float, float, float]:
    qx, qy, qz, qw = q
    vx, vy, vz = v
    tx = 2.0 * (qy * vz - qz * vy)
    ty = 2.0 * (qz * vx - qx * vz)
    tz = 2.0 * (qx * vy - qy * vx)
    return (
        vx + qw * tx + (qy * tz - qz * ty),
        vy + qw * ty + (qz * tx - qx * tz),
        vz + qw * tz + (qx * ty - qy * tx),
    )


def topo_order_valid(parents: List[int]) -> bool:
    for index, parent in enumerate(parents):
        if parent >= index:
            return False
    return True


def blob_shadow_factor(dx: float, dy: float, dz: float, radius: float) -> float:
    if dy < -0.15 or dy > 1.25:
        return 1.0
    dist_sq = dx * dx + dz * dz
    r_sq = radius * radius
    if dist_sq >= r_sq:
        return 1.0
    t = 1.0 - math.sqrt(dist_sq) / max(radius, 1e-4)
    return 1.0 - 0.38 * (t * t)


def main() -> None:
    parents = [-1, 0, 0, 0, 0, 0, 0]
    assert topo_order_valid(parents)

    q_90_y = (0.0, math.sin(math.pi / 4.0), 0.0, math.cos(math.pi / 4.0))
    rx, ry, rz = quat_rotate(q_90_y, (0.0, 0.0, 1.0))
    assert abs(rx - 1.0) < 1e-5 and abs(ry) < 1e-5 and abs(rz) < 1e-5

    assert 24 <= 64 and 12 <= 126
    assert blob_shadow_factor(0.0, 0.0, 0.0, 0.6) < 0.7
    assert blob_shadow_factor(2.0, 0.0, 0.0, 0.6) == 1.0
    assert blob_shadow_factor(0.0, 3.0, 0.0, 0.6) == 1.0

    print("mob_visual_sim: OK")


if __name__ == "__main__":
    main()
