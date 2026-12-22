import heapq
from typing import Dict, List, Optional, Tuple

AIR = 0
SOLID = 1
UNKNOWN = 2


def astar_3d(
    grid: Dict[Tuple[int, int, int], int],
    start: Tuple[int, int, int],
    goal: Tuple[int, int, int],
    max_step_up: int = 1,
    max_safe_drop: int = 3,
    clearance_height: int = 2,
) -> Optional[List[Tuple[int, int, int]]]:
    def state(pos: Tuple[int, int, int]) -> int:
        return grid.get(pos, UNKNOWN)

    def standable(feet: Tuple[int, int, int]) -> bool:
        x, y, z = feet
        if state((x, y - 1, z)) != SOLID:
            return False
        return all(state((x, y + dy, z)) == AIR for dy in range(clearance_height))

    def heuristic(a: Tuple[int, int, int], b: Tuple[int, int, int]) -> int:
        return abs(a[0] - b[0]) + abs(a[1] - b[1]) + abs(a[2] - b[2])

    open_heap = [(heuristic(start, goal), start)]
    came_from: Dict[Tuple[int, int, int], Tuple[int, int, int]] = {}
    g_score = {start: 0}

    while open_heap:
        _, current = heapq.heappop(open_heap)
        if current == goal:
            path = [current]
            while current in came_from:
                current = came_from[current]
                path.append(current)
            path.reverse()
            return path

        cx, cy, cz = current
        for dx, dz in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            nx, nz = cx + dx, cz + dz
            chosen = None
            for dy in range(max_step_up, -max_safe_drop - 1, -1):
                cand = (nx, cy + dy, nz)
                if standable(cand):
                    chosen = cand
                    break
            if chosen is None:
                continue
            tentative_g = g_score[current] + 10 + abs(chosen[1] - cy) * 3
            if tentative_g < g_score.get(chosen, 10**9):
                came_from[chosen] = current
                g_score[chosen] = tentative_g
                heapq.heappush(open_heap, (tentative_g + heuristic(chosen, goal) * 10, chosen))
    return None


def edge_safe(
    grid: Dict[Tuple[int, int, int], int],
    x: int,
    feet_y: int,
    z: int,
    max_safe_drop: int = 3,
) -> bool:
    for drop in range(1, max_safe_drop + 2):
        cell = grid.get((x, feet_y - drop, z), UNKNOWN)
        if cell == UNKNOWN:
            return False
        if cell == SOLID:
            return True
    return False


def main() -> None:
    grid: Dict[Tuple[int, int, int], int] = {}
    for x in range(8):
        for z in range(8):
            grid[(x, 0, z)] = SOLID
            for y in range(1, 6):
                grid[(x, y, z)] = AIR

    grid[(3, 1, 2)] = SOLID
    path = astar_3d(grid, (1, 1, 2), (3, 2, 2))
    assert path is not None and path[-1] == (3, 2, 2), f"esperado rota subindo 1 bloco, obtido {path}"

    assert astar_3d(grid, (1, 1, 2), (10, 1, 2)) is None, "unknown deve bloquear rota"

    assert edge_safe(grid, 2, 1, 2, 3) is True
    assert edge_safe(grid, 9, 1, 2, 3) is False
    grid[(2, 0, 2)] = AIR
    assert edge_safe(grid, 2, 1, 2, 3) is False

    reservations: Dict[Tuple[int, int, int], Tuple[int, int]] = {}
    voxel = (2, 1, 2)
    reservations[voxel] = (1, 10)
    assert reservations[voxel][0] == 1 and 5 < reservations[voxel][1]
    assert 10 >= reservations[voxel][1]

    print("mob_ai_sim: OK")


if __name__ == "__main__":
    main()
