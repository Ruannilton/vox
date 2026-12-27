import json
from dataclasses import dataclass
from pathlib import Path

from areas import Area
from blueprint import Blueprint

LAYOUTS = json.loads(Path(__file__).with_name("dungeon_layouts.json").read_text(encoding="utf-8"))
ROOM = (8, 6, 8)
FLOORS = 5
ENTRANCE_LAYER = 4
CORNERS = ((1, 1), (6, 1), (1, 6), (6, 6))


@dataclass(frozen=True)
class DungeonTheme:
    name: str
    wall: str
    worn_wall: str
    mossy_wall: str
    accent: str
    floor: str
    light: str
    corners: tuple[str, ...]
    hanging: str | None
    treasure: tuple[str, ...]


THEMES = [
    DungeonTheme("masmorra", "tijolo_musgosa", "pedra_musgosa", "musgo_denso", "tijolo_ardosia", "pedra_musgosa", "lanterna", ("cobweb", "fern", "vaso", "barril", "hera"), "hera", ("cristal_suave", "estante", "vaso")),
    DungeonTheme("labirinto_das_raizes", "tronco_mae", "terra_fertil", "musgo_denso", "tronco_macieira", "musgo_denso", "cogumelo_lampada", ("cogumelo_lilas", "cogumelo_luminoso", "fern", "musgo_rasteiro", "ninho"), "barba_de_velho", ("cristal_suave", "muda_carvalho_mae", "cogumelo_lampada")),
    DungeonTheme("gruta_de_cristal", "pedra_ardosia", "tijolo_ardosia", "pedra_ardosia", "tijolo_ardosia", "tijolo_ardosia", "cristal_suave", ("cristal_suave", "seixos", "cogumelo_luminoso", "musgo_rasteiro"), None, ("cristal_suave", "cristal_suave", "cristal_suave")),
    DungeonTheme("cripta_do_jardim", "tijolo_creme", "pedra_creme", "tijolo_musgosa", "pedra_creme", "tijolo_creme", "velas", ("vaso", "petalas_caidas", "flor_da_lua", "rose_bush", "cobweb"), "roseira_trepadeira", ("cristal_suave", "estante", "vaso")),
]


def room(theme: DungeonTheme, layout: str, name: str) -> Blueprint:
    plan = Blueprint(*ROOM, f"{theme.name}{name}")
    blocks = {"#": theme.wall, "%": theme.worn_wall, "&": theme.mossy_wall, "@": theme.accent, "_": theme.floor, "*": theme.light}
    for y, layer in enumerate(LAYOUTS[layout]):
        for z, row in enumerate(layer):
            for x, symbol in enumerate(row):
                if symbol != ".":
                    plan.put(x, y, z, blocks[symbol])
    if "escada" in name or name == "entrada":
        return plan
    for x, z in CORNERS:
        if plan.get(x, 0, z) and plan.get(x, 1, z) is None and plan.random.random() < 0.55:
            plan.put(x, 1, z, plan.random.choice(theme.corners))
        if theme.hanging and plan.get(x, 5, z) and plan.get(x, 4, z) is None and plan.random.random() < 0.6:
            plan.put(x, 4, z, theme.hanging)
    return plan


def treasure_room(theme: DungeonTheme) -> Blueprint:
    plan = room(theme, "cela", "tesouro")
    for x, z in ((1, 3), (1, 4)):
        plan.put(x, 1, z, theme.accent)
    first, second, third = theme.treasure
    plan.put(1, 2, 3, first)
    plan.put(1, 2, 4, "cristal_suave")
    plan.put(1, 1, 2, second)
    plan.put(1, 1, 5, third)
    for x, z in ((6, 1), (6, 6)):
        plan.put(x, 1, z, theme.light)
    return plan


def write_dungeon(theme: DungeonTheme) -> None:
    area = Area(theme.name, ROOM, (12, FLOORS, 12), "rocha")
    door, hall, stair = "porta", "salao", "escada"
    area.add(None, {}, 40)
    area.add(None, dict.fromkeys(("north", "south", "east", "west", "up"), "ceu"), 40)
    pieces = [
        ("corredor", {"east": door, "west": door}, 24, True, {}),
        ("curva", {"east": door, "south": door}, 14, True, {}),
        ("bifurcacao", {"east": door, "west": door, "south": door}, 8, True, {}),
        ("cruzamento", {"east": door, "west": door, "south": door, "north": door}, 3, False, {}),
        ("sala", {"east": door, "west": door, "south": door, "north": door}, 10, False, {"min_count": 3}),
        ("cela", {"east": door}, 8, True, {}),
        ("salao_canto", {"east": hall, "south": hall}, 4, True, {}),
        ("salao_lado", {"east": hall, "west": hall, "south": hall, "north": door}, 4, True, {}),
        ("escada_base", {"east": door, "up": stair}, 3, True, {"min_count": 2}),
        ("escada_topo", {"east": door, "down": stair}, 3, True, {}),
    ]
    for name, openings, weight, rotates, rules in pieces:
        room(theme, name, name).write(f"{theme.name}_{name}", anchor_offset=[-4, 0, -4])
        area.add(f"{theme.name}_{name}", openings, weight, allow_rotation=rotates, terrain="buried", **rules)
    treasure_room(theme).write(f"{theme.name}_tesouro", anchor_offset=[-4, 0, -4])
    area.add(f"{theme.name}_tesouro", {"east": door}, 6, allow_rotation=True, terrain="buried", min_count=1, max_count=2, layers=[0, 1])
    room(theme, "entrada", "entrada").write(f"{theme.name}_entrada", anchor_offset=[-4, 0, -4])
    area.add(f"{theme.name}_entrada", {side: "ceu" for side in ("north", "south", "east", "west", "up")} | {"down": stair}, 1, allow_rotation=True, terrain="surface", min_count=1, max_count=1)
    sides = {side: ["rocha", "ceu"] for side in ("east", "west", "south", "north")}
    area.write([door, hall, stair], sides | {"up": ["ceu"], "down": ["rocha"]}, -ENTRANCE_LAYER * ROOM[1], oriented=[stair], tags=["ruin"], weathering=True)


def write_dungeons() -> None:
    for theme in THEMES:
        write_dungeon(theme)
