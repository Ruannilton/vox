from blueprint import AIR, FACE_CLOCKWISE, Blueprint
from output import write_json

HORIZONTAL = ("north", "east", "south", "west")


def turned_faces(faces: dict[str, str], quarter_turns: int) -> dict[str, str]:
    result = dict(faces)
    for _ in range(quarter_turns % 4):
        result = {FACE_CLOCKWISE.get(side, side): label for side, label in result.items()}
    return result


class Area:
    def __init__(self, name: str, piece_size: tuple[int, int, int], grid: tuple[int, int, int], closed: str) -> None:
        self.name = name
        self.piece_size = piece_size
        self.grid = grid
        self.closed = closed
        self.pieces: list[dict] = []

    def faces(self, openings: dict[str, str]) -> dict[str, str]:
        return {side: openings.get(side, self.closed) for side in (*HORIZONTAL, "up", "down")}

    def add(self, name: str | None, openings: dict[str, str], weight: int, plan: Blueprint | None = None, orientations: int = 1, **rules) -> None:
        if plan is None:
            piece = {"weight": weight, "allow_rotation": False, "faces": self.faces(openings), **rules}
            if name:
                piece["structure"] = name
            self.pieces.append(piece)
            return
        for turn in range(orientations):
            piece_name = f"{self.name}_{name}" + (f"_{turn + 1}" if orientations > 1 else "")
            plan.turned(turn).write(piece_name, anchor_offset=[-(self.piece_size[0] // 2), 0, -(self.piece_size[2] // 2)])
            self.pieces.append({"structure": piece_name, "weight": weight, "allow_rotation": False, "terrain": "surface", "faces": turned_faces(self.faces(openings), turn), **rules})

    def write(self, passages: list[str], border: dict[str, list[str]], anchor_height: int = 0, **fields) -> None:
        extents = [size * count for size, count in zip(self.piece_size, self.grid)]
        write_json(f"structures/{self.name}.json", {
            "name": self.name, "kind": "wfc", "random_yaw": False, "events": [],
            "anchor_offset": [-(extents[0] // 2), anchor_height, -(extents[2] // 2)],
            "piece_size": list(self.piece_size), "grid": list(self.grid), "carve_air": True, "max_attempts": 48,
            **fields, "border": border, "passages": passages, "pieces": self.pieces,
        })


def complete_with_air(plan: Blueprint) -> Blueprint:
    for x in range(plan.size[0]):
        for y in range(plan.size[1]):
            for z in range(plan.size[2]):
                plan.cells.setdefault((x, y, z), AIR)
    return plan
