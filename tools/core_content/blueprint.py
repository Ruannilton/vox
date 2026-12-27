import math
import random
import zlib
from typing import Callable

from output import write_json

AIR = "core:air"
SYMBOLS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789!#$%&*+-=?@^_~|<>()[]{}:;,/"
CLOCKWISE = {"norte": "leste", "leste": "sul", "sul": "oeste", "oeste": "norte", "x": "z", "z": "x"}
FACE_CLOCKWISE = {"north": "east", "east": "south", "south": "west", "west": "north"}
LEVEL_GROUND = {"mode": "level", "max_fill": 5, "max_cut": 4, "margin": 3}


def turned_name(block: str) -> str:
    stem, separator, suffix = block.rpartition("_")
    return f"{stem}_{CLOCKWISE[suffix]}" if separator and suffix in CLOCKWISE else block


class Blueprint:
    def __init__(self, width: int, height: int, depth: int, seed: str = "") -> None:
        self.size = (width, height, depth)
        self.cells: dict[tuple[int, int, int], str] = {}
        self.random = random.Random(zlib.crc32(seed.encode()))

    def inside(self, x: int, y: int, z: int) -> bool:
        return 0 <= x < self.size[0] and 0 <= y < self.size[1] and 0 <= z < self.size[2]

    def get(self, x: int, y: int, z: int) -> str | None:
        return self.cells.get((x, y, z))

    def put(self, x: int, y: int, z: int, block: str) -> None:
        if self.inside(x, y, z):
            self.cells[(x, y, z)] = block

    def remove(self, x: int, y: int, z: int) -> None:
        self.cells.pop((x, y, z), None)

    def box(self, low: tuple[int, int, int], high: tuple[int, int, int], block: str | None) -> None:
        for x in range(low[0], high[0] + 1):
            for y in range(low[1], high[1] + 1):
                for z in range(low[2], high[2] + 1):
                    if block is None:
                        self.remove(x, y, z)
                    else:
                        self.put(x, y, z, block)

    def disc(self, center: tuple[float, float], radius: float, y: int, block: str | None, inner: float = -1.0) -> None:
        for x in range(self.size[0]):
            for z in range(self.size[2]):
                distance = math.hypot(x - center[0], z - center[1])
                if inner < distance <= radius:
                    if block is None:
                        self.remove(x, y, z)
                    else:
                        self.put(x, y, z, block)

    def ball(self, center: tuple[float, float, float], radii: tuple[float, float, float], block: str, keep: bool = True) -> None:
        for x in range(self.size[0]):
            for y in range(self.size[1]):
                for z in range(self.size[2]):
                    offsets = [(value - middle) / radius for value, middle, radius in zip((x, y, z), center, radii)]
                    if sum(offset * offset for offset in offsets) <= 1.0 + self.random.uniform(-0.12, 0.05) and not (keep and (x, y, z) in self.cells):
                        self.put(x, y, z, block)

    def place(self, y: int, blocks: dict[str, list[tuple[int, int]]]) -> None:
        for block, positions in blocks.items():
            for x, z in positions:
                self.put(x, y, z, block)

    def replace(self, block: str, alternatives: list[str], chance: float) -> None:
        for position, current in sorted(self.cells.items()):
            if current == block and self.random.random() < chance:
                self.cells[position] = self.random.choice(alternatives)

    def scatter(self, blocks: list[str], chance: float, y: int, accepts: Callable[[str], bool]) -> None:
        for x in range(self.size[0]):
            for z in range(self.size[2]):
                below = self.get(x, y - 1, z)
                if below and accepts(below) and self.get(x, y, z) is None and self.random.random() < chance:
                    self.put(x, y, z, self.random.choice(blocks))

    def paste(self, other: "Blueprint", offset: tuple[int, int, int]) -> None:
        for (x, y, z), block in other.cells.items():
            self.put(x + offset[0], y + offset[1], z + offset[2], block)

    def settle(self, ground: str) -> None:
        for column in {(x, z) for x, _, z in self.cells}:
            if (column[0], 0, column[1]) not in self.cells:
                self.cells[(column[0], 0, column[1])] = ground

    def turned(self, quarter_turns: int) -> "Blueprint":
        current = self
        for _ in range(quarter_turns % 4):
            width, height, depth = current.size
            following = Blueprint(depth, height, width)
            following.cells = {(depth - 1 - z, y, x): turned_name(block) for (x, y, z), block in current.cells.items()}
            current = following
        return current

    def slice(self, low: tuple[int, int, int], size: tuple[int, int, int]) -> "Blueprint":
        part = Blueprint(*size)
        for (x, y, z), block in self.cells.items():
            part.put(x - low[0], y - low[1], z - low[2], block)
        return part

    def trimmed(self) -> "Blueprint":
        low = [min(position[axis] for position in self.cells) for axis in (0, 2)]
        high = [max(position[axis] for position in self.cells) for axis in range(3)]
        return self.slice((low[0], 0, low[1]), (high[0] - low[0] + 1, high[1] + 1, high[2] - low[1] + 1))

    def write(self, name: str, **fields) -> None:
        width, height, depth = self.size
        symbols = {block: SYMBOLS[index] for index, block in enumerate(sorted(set(self.cells.values())))}
        layers = [["".join(symbols[self.cells[(x, y, z)]] if (x, y, z) in self.cells else "." for x in range(width)) for z in range(depth)] for y in range(height)]
        write_json(f"structures/{name}.json", {
            "name": name, "kind": "static", "random_yaw": False, "size": [width, height, depth], "anchor_offset": [-(width // 2), 0, -(depth // 2)],
            **fields, "palette": {".": AIR} | {symbol: block for block, symbol in symbols.items()}, "layers_y": layers,
        })
