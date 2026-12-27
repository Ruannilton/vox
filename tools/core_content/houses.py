from dataclasses import dataclass

from blueprint import Blueprint

GROUND_BLOCKS = ("grama", "musgo_denso", "chao_de_folhas", "terra_fertil", "grama_nevada")


@dataclass(frozen=True)
class Theme:
    name: str
    wood: str
    stone: str
    roof: str
    plaster: str
    timber: str
    cloth: str
    ground: str
    log: str
    leaves: str
    flowers: tuple[str, ...]
    vine: str = "roseira_trepadeira"

    @property
    def plank(self) -> str:
        return f"tabuas_{self.wood}"

    @property
    def rock(self) -> str:
        return f"pedra_{self.stone}"

    @property
    def brick(self) -> str:
        return f"tijolo_{self.stone}"


def roof_along_x(plan: Blueprint, theme: Theme, low: tuple[int, int], high: tuple[int, int], eave: int) -> int:
    (left, back), (right, front) = low, high
    step = 0
    while back - 1 + step < front + 1 - step:
        for x in range(left - 1, right + 2):
            plan.put(x, eave + step, back - 1 + step, f"telhado_{theme.roof}_sul")
            plan.put(x, eave + step, front + 1 - step, f"telhado_{theme.roof}_norte")
        for x in (left, right):
            for z in range(back + step, front + 1 - step):
                plan.put(x, eave + step, z, theme.timber if step else theme.plank)
        step += 1
    if back - 1 + step == front + 1 - step:
        for x in range(left - 1, right + 2):
            plan.put(x, eave + step, back - 1 + step, f"cumeeira_{theme.roof}_x")
        step += 1
    return eave + step


def shell(plan: Blueprint, theme: Theme, low: tuple[int, int], high: tuple[int, int], height: int, floor: int = 0, wall: str | None = None) -> int:
    (left, back), (right, front) = low, high
    plan.box((left, floor, back), (right, floor, front), theme.plank)
    for x in range(left, right + 1):
        for z in range(back, front + 1):
            on_x, on_z = x in (left, right), z in (back, front)
            if not (on_x or on_z):
                continue
            plan.put(x, floor, z, theme.rock)
            for y in range(floor + 1, floor + height + 1):
                if on_x and on_z:
                    block = theme.plank
                elif y == floor + 1:
                    block = theme.rock
                else:
                    block = wall or (theme.timber if (x + z) % 3 == 0 or y == floor + height else theme.plaster)
                plan.put(x, y, z, block)
    return roof_along_x(plan, theme, low, high, floor + height)


def door(plan: Blueprint, theme: Theme, x: int, z: int, direction: str = "sul", floor: int = 0) -> None:
    plan.put(x, floor + 1, z, f"porta_{theme.wood}_baixo_{direction}")
    plan.put(x, floor + 2, z, f"porta_{theme.wood}_cima_{direction}")


def window(plan: Blueprint, theme: Theme, x: int, y: int, z: int, axis: str, outside: tuple[int, int] | None = None) -> None:
    plan.put(x, y, z, f"janela_{theme.wood}_acesa_{axis}")
    if outside:
        plan.put(x + outside[0], y - 1, z + outside[1], f"floreira_{axis}")


def hearth(plan: Blueprint, x: int, z: int, facing: str, top: int, floor: int = 0) -> None:
    plan.put(x, floor + 1, z, f"lareira_{facing}")
    plan.box((x, floor + 2, z), (x, top - 1, z), "tijolo_creme")
    plan.put(x, top, z, "chamine")


def bed(plan: Blueprint, theme: Theme, x: int, z: int, floor: int = 0) -> None:
    plan.put(x, floor + 1, z, f"cama_{theme.cloth}_cabeceira_norte")
    plan.put(x, floor + 1, z + 1, f"cama_{theme.cloth}_pes")


def path_to_edge(plan: Blueprint, x: int, z: int, width: int = 1) -> None:
    plan.box((x, 0, z), (x + width - 1, 0, plan.size[2] - 1), "trilha_batida")


def garden(plan: Blueprint, theme: Theme, chance: float) -> None:
    for x in range(plan.size[0]):
        for z in range(plan.size[2]):
            if plan.get(x, 0, z) is None:
                plan.put(x, 0, z, theme.ground)
    plan.scatter([*theme.flowers, "short_grass"], chance, 1, lambda block: block in GROUND_BLOCKS)
    plan.replace(theme.rock, ["pedra_musgosa", theme.brick], 0.16)


def cottage(theme: Theme, seed: str = "") -> Blueprint:
    plan = Blueprint(13, 11, 13, f"chale{theme.name}{seed}")
    top = shell(plan, theme, (2, 2), (10, 8), 3)
    door(plan, theme, 6, 8)
    for x in (4, 8):
        window(plan, theme, x, 2, 8, "x", (0, 1))
        window(plan, theme, x, 2, 2, "x")
    window(plan, theme, 10, 2, 5, "z", (1, 0))
    hearth(plan, 3, 5, "leste", top)
    bed(plan, theme, 9, 3)
    plan.place(1, {"estante": [(3, 3), (4, 3)], "barril": [(3, 7)], "mesa": [(6, 5)], "cadeira_norte": [(6, 6)], "cadeira_sul": [(6, 4)], f"tapete_{theme.cloth}": [(5, 5), (7, 5), (8, 5), (8, 4)], "cesto_de_frutas": [(9, 7)], "vaso": [(7, 3)]})
    plan.put(6, 2, 5, "velas")
    path_to_edge(plan, 6, 9)
    plan.place(1, {f"poste_{theme.wood}": [(4, 11)], "varal_x": [(10, 11), (11, 11)], "barril": [(1, 9)]})
    plan.put(4, 2, 11, "lanterna")
    plan.put(10, 3, 3, theme.vine)
    garden(plan, theme, 0.35)
    return plan


def woodcutter_cabin(theme: Theme, seed: str = "") -> Blueprint:
    plan = Blueprint(13, 11, 13, f"lenhador{theme.name}{seed}")
    top = shell(plan, theme, (3, 2), (9, 8), 3, wall=theme.log)
    door(plan, theme, 6, 8)
    window(plan, theme, 4, 2, 8, "x", (0, 1))
    window(plan, theme, 8, 2, 8, "x", (0, 1))
    window(plan, theme, 9, 2, 5, "z")
    hearth(plan, 4, 5, "leste", top)
    bed(plan, theme, 8, 3)
    plan.place(1, {"barril": [(4, 3), (5, 3)], "mesa": [(6, 5)], "cadeira_norte": [(6, 6)], f"tapete_{theme.cloth}": [(7, 5), (5, 5)], "estante": [(8, 7)], "cesto_de_frutas": [(4, 7)]})
    plan.put(6, 2, 5, "velas")
    path_to_edge(plan, 6, 9)
    for y, positions in ((1, [(1, 3), (1, 4), (1, 5), (1, 6), (0, 3), (0, 4), (0, 5), (0, 6)]), (2, [(1, 4), (1, 5), (0, 4), (0, 5)])):
        plan.place(y, {theme.log: positions})
    plan.place(1, {theme.log: [(10, 10)], f"cerca_{theme.wood}_x": [(9, 12), (10, 12), (11, 12)], f"poste_{theme.wood}": [(4, 10)]})
    plan.put(4, 2, 10, "lanterna")
    garden(plan, theme, 0.25)
    plan.scatter(["folhas_caidas", "gravetos", "brown_mushroom"], 0.18, 1, lambda block: block in GROUND_BLOCKS)
    return plan


def beekeeper_house(theme: Theme, seed: str = "") -> Blueprint:
    plan = Blueprint(14, 11, 14, f"apicultor{theme.name}{seed}")
    plan.paste(cottage(theme, seed), (0, 0, 0))
    hives = [(1, 11), (3, 12), (9, 12), (11, 10), (12, 4)]
    for x, z in hives:
        plan.put(x, 1, z, f"laje_{theme.wood}")
        plan.put(x, 2, z, "colmeia_de_palha")
    path_to_edge(plan, 6, 9)
    garden(plan, theme, 0.75)
    return plan


def mushroom_house(theme: Theme, seed: str = "") -> Blueprint:
    plan = Blueprint(13, 13, 13, f"cogumelo{theme.name}{seed}")
    center = (6, 6)
    cap = "chapeu_marrom" if theme.name in ("pinhal", "serra", "outono") else "chapeu_vermelho"
    plan.disc(center, 4.3, 0, theme.plank)
    for y in range(1, 5):
        plan.disc(center, 4.3, y, "haste_de_cogumelo", 3.3)
    for level, (radius, inner) in enumerate(((6.4, 4.4), (6.2, 4.6), (5.4, 3.2), (3.9, -1.0))):
        plan.disc(center, radius, 4 + level, cap, inner)
    plan.disc(center, 4.3, 4, "haste_de_cogumelo", 3.3)
    door(plan, theme, 6, 10)
    for x, z, axis in ((2, 6, "z"), (10, 6, "z"), (6, 2, "x")):
        plan.put(x, 2, z, f"janela_{theme.wood}_acesa_{axis}")
    hearth(plan, 4, 4, "sul", 9)
    bed(plan, theme, 8, 4)
    plan.place(1, {"mesa": [(5, 7)], "cadeira_oeste": [(6, 7)], "estante": [(8, 8)], f"tapete_{theme.cloth}": [(6, 6), (7, 6), (6, 5)], "cesto_de_frutas": [(4, 8)], "vaso": [(6, 3)], "barril": [(9, 6)]})
    plan.put(5, 2, 7, "pote_de_vagalumes")
    path_to_edge(plan, 6, 11)
    plan.place(1, {"cogumelo_lampada": [(4, 12), (8, 12)], "floreira_x": [(4, 11), (8, 11)]})
    garden(plan, theme, 0.3)
    plan.scatter(["red_mushroom", "cogumelo_mel", "cogumelo_lilas"], 0.2, 1, lambda block: block in GROUND_BLOCKS)
    return plan


def spiral_stairs(plan: Blueprint, theme: Theme, center: tuple[int, int], top: int) -> None:
    x, z = center[0] - 2, center[1] - 2
    direction = 3
    moves = ((1, 0, "leste"), (0, -1, "norte"), (-1, 0, "oeste"), (0, 1, "sul"))
    y = 1
    while y <= top:
        step_x, step_z, name = moves[direction]
        at_corner = abs(x + step_x - center[0]) > 2 or abs(z + step_z - center[1]) > 2
        if at_corner:
            direction = (direction + 1) % 4
            step_x, step_z, name = moves[direction]
        plan.put(x, y, z, f"escada_{theme.wood}_{name}")
        for clearance in range(1, 4):
            if y + clearance <= top + 1:
                plan.remove(x, y + clearance, z)
        x, z, y = x + step_x, z + step_z, y + 1


def great_trunk(plan: Blueprint, theme: Theme, center: tuple[int, int], height: int) -> None:
    plan.box((center[0] - 1, 0, center[1] - 1), (center[0] + 1, height, center[1] + 1), theme.log)
    for offset in (-2, 2):
        plan.put(center[0] + offset, 0, center[1], theme.log)
        plan.put(center[0], 0, center[1] + offset, theme.log)


def tree_house(theme: Theme, seed: str = "", radius: float = 6.4, canopy: bool = True) -> Blueprint:
    size = int(radius) * 2 + 1
    middle = size // 2
    plan = Blueprint(size, 21, size, f"arvore{theme.name}{seed}")
    platform = 8
    great_trunk(plan, theme, (middle, middle), 18)
    plan.disc((middle, middle), radius, platform, theme.plank, 1.5)
    for x in range(size):
        for z in range(size):
            distance = ((x - middle) ** 2 + (z - middle) ** 2) ** 0.5
            if radius - 1.0 < distance <= radius:
                plan.put(x, platform + 1, z, f"cerca_{theme.wood}_{'x' if abs(z - middle) > abs(x - middle) else 'z'}")
    spiral_stairs(plan, theme, (middle, middle), platform)
    low, high = (middle - 4, middle - 4), (middle + 4, middle - 1)
    for x in range(low[0], high[0] + 1):
        for z in range(low[1], high[1] + 1):
            on_edge = x in (low[0], high[0]) or z in (low[1], high[1])
            if on_edge and abs(x - middle) > 1:
                for y in range(platform + 1, platform + 4):
                    plan.put(x, y, z, theme.plank if x in (low[0], high[0]) else theme.plaster)
            elif z == low[1]:
                for y in range(platform + 1, platform + 4):
                    plan.put(x, y, z, theme.timber)
            if plan.get(x, platform + 4, z) != theme.log:
                plan.put(x, platform + 4, z, theme.roof)
    door(plan, theme, middle + 3, middle - 1, "sul", platform)
    door(plan, theme, middle - 3, middle - 1, "sul", platform)
    window(plan, theme, middle + 4, platform + 2, middle - 3, "z")
    window(plan, theme, middle - 4, platform + 2, middle - 3, "z")
    bed(plan, theme, middle + 3, middle - 3, platform)
    plan.place(platform + 1, {"mesa": [(middle - 3, middle - 3)], "estante": [(middle - 2, middle - 3)], "vaso": [(middle + 2, middle - 3)], "cesto_de_frutas": [(middle - 2, middle + 4)], f"tapete_{theme.cloth}": [(middle + 2, middle - 2), (middle - 2, middle - 2)], "cadeira_oeste": [(middle + 4, middle + 2)]})
    plan.place(platform + 2, {"pote_de_vagalumes": [(middle - 3, middle - 3)]})
    plan.place(platform - 1, {"lanterna_suspensa": [(middle + 3, middle + 3), (middle - 3, middle - 3)]})
    if canopy:
        plan.ball((middle, 17, middle), (radius, 4.2, radius), theme.leaves)
        for x, z in ((middle + 5, middle), (middle - 5, middle + 1), (middle + 1, middle + 5)):
            bottom = next((y for y in range(platform + 3, 20) if plan.get(x, y, z) == theme.leaves), None)
            if bottom:
                plan.put(x, bottom - 1, z, "glicinia")
                plan.put(x, bottom - 2, z, "glicinia")
    garden(plan, theme, 0.3)
    return plan


def windmill(theme: Theme, seed: str = "") -> Blueprint:
    plan = Blueprint(13, 19, 13, f"moinho{theme.name}{seed}")
    center = (6, 5)
    plan.disc(center, 4.3, 0, theme.plank)
    for y in range(0, 13):
        radius = 4.3 if y < 4 else 3.7 if y < 9 else 3.2
        plan.disc(center, radius, y, theme.rock if y < 3 else theme.plaster, radius - 1.05)
        if y in (4, 8, 12):
            plan.disc(center, radius, y, theme.plank)
    for floor in (0, 4):
        for step in range(4):
            plan.put(8, floor + 1 + step, 7 - step, f"escada_{theme.wood}_norte")
        plan.box((8, floor + 4, 5), (8, floor + 4, 7), None)
    for level, radius in enumerate((3.9, 2.9, 1.9, 0.9)):
        plan.disc(center, radius, 13 + level, theme.roof)
    door(plan, theme, 6, 9)
    for y in (6, 10):
        for x, z, axis in ((2 if y == 6 else 3, 5, "z"), (10 if y == 6 else 9, 5, "z"), (6, 1 if y == 6 else 2, "x")):
            plan.put(x, y, z, f"janela_{theme.wood}_acesa_{axis}")
    plan.place(1, {"barril": [(4, 4), (4, 5)], "mesa": [(5, 3)], "cesto_de_frutas": [(4, 6)], f"tapete_{theme.cloth}": [(6, 6), (6, 7)]})
    bed(plan, theme, 5, 4, 4)
    plan.place(5, {"estante": [(6, 2)], "vaso": [(4, 6)]})
    plan.place(9, {"mesa": [(5, 4)], "barril": [(6, 3)]})
    hub = 11
    plan.put(6, hub, 9, f"pilar_{theme.wood}")
    plan.put(6, hub, 10, theme.plank)
    for distance in range(1, 6):
        for x, y in ((6 + distance, hub + distance), (6 - distance, hub - distance), (6 + distance, hub - distance), (6 - distance, hub + distance)):
            plan.put(x, y, 10, theme.plank)
            if distance > 1:
                plan.put(x - (1 if x > 6 else -1), y, 10, f"cerca_{theme.wood}_x")
    path_to_edge(plan, 6, 10)
    plan.place(1, {"lanterna": [(4, 11)], f"cerca_{theme.wood}_x": [(0, 12), (1, 12), (2, 12), (10, 12), (11, 12), (12, 12)]})
    garden(plan, theme, 0.3)
    return plan


def greenhouse(theme: Theme, seed: str = "") -> Blueprint:
    plan = Blueprint(11, 9, 13, f"estufa{theme.name}{seed}")
    left, right, back, front = 1, 9, 1, 10
    plan.box((left, 0, back), (right, 0, front), theme.rock)
    for x in range(left, right + 1):
        for z in range(back, front + 1):
            on_x, on_z = x in (left, right), z in (back, front)
            if not (on_x or on_z):
                continue
            plan.put(x, 1, z, theme.rock)
            for y in range(2, 5):
                plan.put(x, y, z, f"pilar_{theme.wood}" if on_x and on_z or (x + z) % 4 == 0 else f"janela_{theme.wood}_{'z' if on_x else 'x'}")
    for step in range(4):
        for z in range(back, front + 1):
            for x in (left + step, right - step):
                plan.put(x, 5 + step // 2, z, f"laje_{theme.wood}" if z % 3 == 0 else f"janela_{theme.wood}_z")
    for z in range(back, front + 1):
        plan.put(5, 7, z, theme.plank if z in (back, front) else f"laje_{theme.wood}")
    for z in (back, front):
        plan.box((left + 1, 5, z), (right - 1, 5, z), f"janela_{theme.wood}_x")
        plan.box((left + 2, 6, z), (right - 2, 6, z), f"janela_{theme.wood}_x")
    door(plan, theme, 5, front)
    crops = ("morango", "ervas", "cenoura", "repolho")
    for index, x in enumerate((2, 3, 7, 8)):
        for z in range(2, 9):
            plan.put(x, 0, z, "canteiro")
            plan.put(x, 1, z, f"{crops[index]}_{plan.random.randint(1, 4)}")
    plan.box((4, 0, 2), (6, 0, 9), "trilha_batida")
    plan.place(1, {"mesa": [(5, 2)], "barril": [(2, 9)], "cesto_de_frutas": [(8, 9)], "vaso": [(4, 9), (6, 9)], "cadeira_norte": [(5, 3)]})
    plan.place(6, {"lanterna_suspensa": [(5, 4), (5, 7)]})
    path_to_edge(plan, 5, front + 1)
    garden(plan, theme, 0.45)
    return plan


def fisher_hut(theme: Theme, seed: str = "") -> Blueprint:
    plan = Blueprint(13, 17, 13, f"pescador{theme.name}{seed}")
    deck = 6
    plan.box((1, deck, 1), (11, deck, 11), theme.plank)
    for x in (1, 6, 11):
        for z in (1, 6, 11):
            plan.box((x, 0, z), (x, deck - 1, z), theme.log)
    top = shell(plan, theme, (3, 2), (9, 7), 3, deck)
    door(plan, theme, 6, 7, "sul", deck)
    window(plan, theme, 4, deck + 2, 7, "x")
    window(plan, theme, 8, deck + 2, 7, "x")
    window(plan, theme, 9, deck + 2, 4, "z")
    hearth(plan, 4, 5, "leste", top, deck)
    bed(plan, theme, 8, 3, deck)
    plan.place(deck + 1, {"mesa": [(6, 4)], "cadeira_norte": [(6, 5)], "estante": [(4, 3)], "barril": [(4, 6), (2, 9), (2, 10)], f"tapete_{theme.cloth}": [(7, 5), (7, 4)], "cesto_de_frutas": [(8, 6)], "vaso": [(10, 9)], "varal_x": [(8, 10), (9, 10)]})
    plan.put(6, deck + 2, 4, "velas")
    for x in range(1, 12):
        plan.put(x, deck + 1, 1, f"cerca_{theme.wood}_x")
        if x not in (5, 6, 7):
            plan.put(x, deck + 1, 11, f"cerca_{theme.wood}_x")
    for z in range(2, 11):
        for x in (1, 11):
            plan.put(x, deck + 1, z, f"cerca_{theme.wood}_z")
    plan.put(4, deck + 2, 11, "lanterna")
    plan.put(8, deck + 2, 11, "lanterna")
    for step in range(5):
        plan.put(7 + step, deck - step, 12, f"escada_{theme.wood}_oeste")
    plan.put(6, deck, 12, theme.plank)
    return plan
