from dataclasses import dataclass
from typing import Dict, List, Optional, Tuple

GUARD_ALLOW = 0
GUARD_DENY = 1
GUARD_REPLACE = 2
GUARD_PLACE_AND_BREAK = 3

MAX_NEIGHBOR_CASCADE_DEPTH = 4


@dataclass
class BlockDef:
    name: str
    solid: bool
    tags: List[str]


class MiniWorld:
    def __init__(self) -> None:
        self.blocks: Dict[Tuple[int, int, int], int] = {}
        self.defs: Dict[int, BlockDef] = {
            0: BlockDef("core:air", False, []),
            1: BlockDef("core:terra", True, ["soil"]),
            2: BlockDef("core:pedra", True, ["stone"]),
            3: BlockDef("core:sapling", False, ["plant"]),
            4: BlockDef("core:cactus", True, ["cactus"]),
        }

    def get(self, coord: Tuple[int, int, int]) -> int:
        return self.blocks.get(coord, 0)

    def has_tag(self, block_id: int, tag: str) -> bool:
        return tag in self.defs[block_id].tags

    def check_placement_soil(self, coord: Tuple[int, int, int], block_id: int) -> bool:
        if block_id == 3:
            below = self.get((coord[0], coord[1] - 1, coord[2]))
            return self.has_tag(below, "soil")
        return True

    def place_with_guard(
        self,
        coord: Tuple[int, int, int],
        block_id: int,
        guard_fn=None,
    ) -> str:
        if not self.check_placement_soil(coord, block_id):
            return "denied_by_rule"
        verdict = (GUARD_ALLOW, 0) if guard_fn is None else guard_fn(coord, block_id)
        action, replacement = verdict
        if action == GUARD_DENY:
            return "denied_by_guard"
        if action == GUARD_REPLACE:
            self.blocks[coord] = replacement
            return "replaced"
        if action == GUARD_PLACE_AND_BREAK:
            self.blocks[coord] = 0
            return "placed_and_broken"
        self.blocks[coord] = block_id
        return "placed"

    def break_with_support_cascade(self, coord: Tuple[int, int, int]) -> Tuple[int, int]:
        self.blocks[coord] = 0
        queue = [coord]
        depth = 0
        collapsed = 0
        deferred = 0
        while queue:
            if depth >= MAX_NEIGHBOR_CASCADE_DEPTH:
                deferred += len(queue)
                break
            next_queue = []
            for cx, cy, cz in queue:
                above = (cx, cy + 1, cz)
                above_id = self.get(above)
                if above_id in (3, 4):
                    below_id = self.get((cx, cy, cz))
                    if above_id == 3 and not self.has_tag(below_id, "soil"):
                        self.blocks[above] = 0
                        collapsed += 1
                        next_queue.append(above)
                    elif above_id == 4 and below_id != 4 and not self.has_tag(below_id, "soil"):
                        self.blocks[above] = 0
                        collapsed += 1
                        next_queue.append(above)
            queue = next_queue
            depth += 1
        return collapsed, deferred


def run_tests() -> None:
    world = MiniWorld()
    world.blocks[(5, 5, 5)] = 1
    world.blocks[(6, 5, 5)] = 2

    assert world.place_with_guard((6, 6, 5), 3) == "denied_by_rule"
    assert world.get((6, 6, 5)) == 0
    assert world.place_with_guard((5, 6, 5), 3) == "placed"
    assert world.get((5, 6, 5)) == 3

    assert world.place_with_guard((5, 7, 5), 2, lambda _c, _b: (GUARD_DENY, 0)) == "denied_by_guard"
    assert world.place_with_guard((5, 7, 5), 2, lambda _c, _b: (GUARD_REPLACE, 1)) == "replaced"
    assert world.get((5, 7, 5)) == 1
    assert (
        world.place_with_guard((5, 8, 5), 2, lambda _c, _b: (GUARD_PLACE_AND_BREAK, 0))
        == "placed_and_broken"
    )
    assert world.get((5, 8, 5)) == 0

    for y in range(6, 13):
        world.blocks[(10, y, 10)] = 4
    collapsed, deferred = world.break_with_support_cascade((10, 5, 10))
    assert collapsed == MAX_NEIGHBOR_CASCADE_DEPTH
    assert deferred == 1

    print("placement_rules_sim: OK")


if __name__ == "__main__":
    run_tests()
