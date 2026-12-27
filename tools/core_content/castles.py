import math

from areas import Area
from blueprint import Blueprint
from houses import Theme, bed, door, garden

PIECE = (16, 36, 16)
GRID = 5
SPAN = PIECE[0] * GRID
FIRST_WALL, LAST_WALL = 6, SPAN - 7
CENTER = SPAN // 2
CASTLE_FIT = {"mode": "level", "max_fill": 16, "max_cut": 12, "margin": 8}
KEEP_LOW, KEEP_HIGH = (26, 12), (53, 31)


def crenellate(plan: Blueprint, block: str, y: int, positions: list[tuple[int, int]]) -> None:
    for index, (x, z) in enumerate(positions):
        if index % 2 == 0:
            plan.put(x, y, z, block)


def curtain_walls(plan: Blueprint, theme: Theme) -> None:
    height = 9
    for offset in range(3):
        for along in range(FIRST_WALL, LAST_WALL + 1):
            for x, z in ((along, FIRST_WALL + offset), (along, LAST_WALL - offset), (FIRST_WALL + offset, along), (LAST_WALL - offset, along)):
                plan.box((x, 0, z), (x, height - 1 if offset == 1 else height, z), theme.brick)
                if offset == 1:
                    plan.put(x, height, z, theme.plank)
    edge = range(FIRST_WALL, LAST_WALL + 1)
    for line in ([(value, FIRST_WALL) for value in edge], [(value, LAST_WALL) for value in edge], [(FIRST_WALL, value) for value in edge], [(LAST_WALL, value) for value in edge]):
        crenellate(plan, theme.brick, height + 1, line)
    for along in range(FIRST_WALL + 8, LAST_WALL - 6, 10):
        for x, z in ((along, FIRST_WALL + 3), (along, LAST_WALL - 3), (FIRST_WALL + 3, along), (LAST_WALL - 3, along)):
            plan.put(x, 4, z, "lanterna")
            plan.put(x, 3, z, f"pilar_{theme.stone}")
            plan.put(x, 2, z, f"pilar_{theme.stone}")
            plan.put(x, 1, z, f"pilar_{theme.stone}")
    for step in range(height):
        plan.box((FIRST_WALL + 3, 0, 24 + step), (FIRST_WALL + 4, step, 24 + step), theme.brick)
        plan.box((FIRST_WALL + 3, step + 1, 24 + step), (FIRST_WALL + 4, step + 1, 24 + step), f"escada_{theme.stone}_sul")
    plan.box((FIRST_WALL + 2, height + 1, 24 + height), (FIRST_WALL + 4, height + 1, 24 + height), None)
    plan.box((FIRST_WALL + 3, 0, 24 + height), (FIRST_WALL + 4, height, 24 + height), theme.brick)
    plan.box((FIRST_WALL + 2, height + 1, 24 + height - 1), (FIRST_WALL + 2, height + 3, 24 + height + 1), None)


def tower(plan: Blueprint, theme: Theme, center: tuple[int, int], radius: float, height: int, entrance: tuple[int, int]) -> None:
    plan.disc(center, radius, 0, theme.brick)
    for y in range(1, height + 1):
        plan.disc(center, radius - 1.2, y, None)
        plan.disc(center, radius, y, theme.rock if y < 3 else theme.brick, radius - 1.2)
    for floor in (9, height):
        plan.disc(center, radius - 1.2, floor, theme.plank)
    plan.disc(center, radius + 0.9, height, theme.brick, radius - 0.4)
    level, narrowing = height + 1, radius + 0.7
    while narrowing > 0.4:
        plan.disc(center, narrowing, level, theme.roof)
        narrowing -= 0.72
        level += 1
    plan.put(center[0], level, center[1], f"poste_{theme.wood}")
    inner = round(radius) - 2
    corners = [(-inner, -inner), (inner, -inner), (inner, inner), (-inner, inner)]
    ring = []
    for index, corner in enumerate(corners):
        following = corners[(index + 1) % 4]
        step = [(following[axis] > corner[axis]) - (following[axis] < corner[axis]) for axis in (0, 1)]
        name = {(1, 0): "leste", (-1, 0): "oeste", (0, 1): "sul", (0, -1): "norte"}[tuple(step)]
        ring += [(corner[0] + step[0] * distance, corner[1] + step[1] * distance, name) for distance in range(2 * inner)]
    for y in range(1, height + 1):
        x, z, name = ring[(y - 1) % len(ring)]
        plan.put(center[0] + x, y, center[1] + z, f"escada_{theme.stone}_{name}")
        for clearance in range(1, 4):
            plan.remove(center[0] + x, y + clearance, center[1] + z) if y + clearance <= height else None
    for y in (5, 12):
        for x, z, axis in ((round(radius), 0, "z"), (-round(radius), 0, "z"), (0, round(radius), "x"), (0, -round(radius), "x")):
            if y < height and plan.get(center[0] + x, y, center[1] + z):
                plan.put(center[0] + x, y, center[1] + z, f"janela_{theme.wood}_acesa_{axis}")
    for distance in range(round(radius) - 1, round(radius) + 2):
        for y in (1, 2):
            plan.remove(center[0] + entrance[0] * distance, y, center[1] + entrance[1] * distance)
        for y in (10, 11):
            plan.remove(center[0] + entrance[0] * distance, y, center[1] + 2 * entrance[1])


def gatehouse(plan: Blueprint, theme: Theme) -> None:
    low, high = CENTER - 6, CENTER + 5
    plan.box((low, 0, LAST_WALL - 5), (high, 13, LAST_WALL + 2), theme.brick)
    plan.box((low + 1, 10, LAST_WALL - 4), (high - 1, 12, LAST_WALL + 1), None)
    plan.box((CENTER - 2, 1, LAST_WALL - 5), (CENTER + 1, 5, LAST_WALL + 2), None)
    plan.box((CENTER - 1, 6, LAST_WALL - 5), (CENTER, 6, LAST_WALL + 2), None)
    plan.box((CENTER - 2, 0, LAST_WALL - 5), (CENTER + 1, 0, SPAN - 1), "trilha_batida")
    crenellate(plan, theme.brick, 14, [(x, LAST_WALL + 2) for x in range(low, high + 1)])
    crenellate(plan, theme.brick, 14, [(x, LAST_WALL - 5) for x in range(low, high + 1)])
    for x in (low + 1, high - 1):
        plan.put(x, 4, LAST_WALL + 3, "lanterna")
        plan.box((x, 1, LAST_WALL + 3), (x, 3, LAST_WALL + 3), f"pilar_{theme.stone}")
        plan.box((x, 10, LAST_WALL - 1), (x, 11, LAST_WALL - 1), None)
    for x in (low, high):
        plan.box((x, 10, LAST_WALL - 1), (x, 11, LAST_WALL - 1), None)
    for x in range(CENTER - 2, CENTER + 2):
        plan.put(x, 5, LAST_WALL + 2, f"cerca_{theme.wood}_x")


def keep(plan: Blueprint, theme: Theme) -> None:
    (left, back), (right, front) = KEEP_LOW, KEEP_HIGH
    ceiling = 12
    plan.box((left, 0, back), (right, 0, front), theme.plank)
    for y in range(0, ceiling + 1):
        for x in range(left, right + 1):
            for z in range(back, front + 1):
                if x in (left, right) or z in (back, front):
                    corner = x in (left, right) and z in (back, front)
                    plan.put(x, y, z, theme.rock if y < 2 or corner else theme.timber if y == ceiling else theme.brick)
    for x in range(left + 4, right - 2, 5):
        for z in (back, front):
            if abs(x - CENTER) > 3 or z == back:
                for y in range(3, 7):
                    plan.put(x, y, z, f"janela_{theme.wood}_acesa_x")
        for z in (back + 5, front - 5):
            plan.box((x, 1, z), (x, ceiling - 1, z), f"pilar_{theme.stone}")
            plan.put(x, ceiling, z, theme.plank)
    for z in range(back + 4, front - 2, 5):
        for x in (left, right):
            for y in range(3, 7):
                plan.put(x, y, z, f"janela_{theme.wood}_acesa_z")
    plan.box((CENTER - 1, 1, front), (CENTER, 4, front), None)
    for x in (CENTER - 2, CENTER + 1):
        plan.box((x, 1, front + 1), (x, 4, front + 1), f"pilar_{theme.stone}")
        plan.put(x, 5, front + 1, "lanterna")
    step = 0
    while back - 1 + step < front + 1 - step:
        for x in range(left - 1, right + 2):
            plan.put(x, ceiling + step, back - 1 + step, f"telhado_{theme.roof}_sul")
            plan.put(x, ceiling + step, front + 1 - step, f"telhado_{theme.roof}_norte")
        for x in (left, right):
            plan.box((x, ceiling + step, back + step), (x, ceiling + step, front - step), theme.timber)
        step += 1
    furnish_hall(plan, theme)


def furnish_hall(plan: Blueprint, theme: Theme) -> None:
    (left, back), (right, front) = KEEP_LOW, KEEP_HIGH
    middle = (back + front) // 2
    for z in range(back + 6, front):
        for x in (CENTER - 1, CENTER):
            plan.put(x, 1, z, f"tapete_{theme.cloth}")
    plan.box((CENTER - 4, 1, back + 1), (CENTER + 3, 1, back + 3), theme.brick)
    for x in (CENTER - 1, CENTER):
        plan.put(x, 2, back + 2, "cadeira_sul")
        plan.put(x, 1, back + 4, f"escada_{theme.stone}_norte")
        plan.put(x, 1, back + 5, f"tapete_{theme.cloth}")
    for x in (CENTER - 3, CENTER + 2):
        plan.put(x, 2, back + 2, "vaso")
        plan.put(x, 2, back + 1, "luminaria_de_papel")
    for side in (-7, 5):
        for z in range(middle - 3, middle + 4):
            for x in (CENTER + side, CENTER + side + 1):
                plan.put(x, 1, z, "mesa")
            plan.put(CENTER + side - 1, 1, z, "cadeira_leste")
            plan.put(CENTER + side + 2, 1, z, "cadeira_oeste")
        plan.put(CENTER + side, 2, middle, "velas")
        plan.put(CENTER + side + 1, 2, middle - 2, "cesto_de_frutas")
        plan.put(CENTER + side, 2, middle + 2, "vaso")
    for z in (middle - 1, middle, middle + 1):
        plan.put(left + 1, 1, z, "lareira_leste")
        plan.box((left + 1, 2, z), (left + 1, 4, z), "tijolo_creme")
        plan.put(right - 1, 1, z, "estante")
        plan.put(right - 1, 2, z, "estante")
    for x in (left + 2, right - 2):
        for z in (back + 2, front - 2):
            plan.put(x, 1, z, "barril")
            plan.put(x, 1, z + 1, "cesto_de_frutas")
    for x in range(left + 6, right - 4, 8):
        plan.put(x, 11, middle, "lanterna_suspensa")
        plan.put(x, 12, middle, theme.plank)


def quarters(plan: Blueprint, theme: Theme, low: tuple[int, int], high: tuple[int, int]) -> None:
    (left, back), (right, front) = low, high
    plan.box((left, 0, back), (right, 0, front), theme.plank)
    for x in range(left, right + 1):
        for z in range(back, front + 1):
            if x in (left, right) or z in (back, front):
                for y in range(1, 5):
                    plan.put(x, y, z, theme.rock if y == 1 else theme.timber if y == 4 or (x + z) % 4 == 0 else theme.plaster)
    for x in range(left - 1, right + 2):
        for step in range((front - back) // 2 + 2):
            if back - 1 + step < front + 1 - step:
                plan.put(x, 4 + step, back - 1 + step, f"telhado_{theme.roof}_sul")
                plan.put(x, 4 + step, front + 1 - step, f"telhado_{theme.roof}_norte")
                if x in (left, right):
                    plan.box((x, 4 + step, back + step), (x, 4 + step, front - step), theme.timber)
            elif back - 1 + step == front + 1 - step:
                plan.put(x, 4 + step, back - 1 + step, f"cumeeira_{theme.roof}_x")
    door(plan, theme, (left + right) // 2, front)
    for x in (left + 2, right - 2):
        plan.put(x, 2, front, f"janela_{theme.wood}_acesa_x")
        plan.put(x, 1, front + 1, "floreira_x")
    for x in (left + 1, right - 1):
        bed(plan, theme, x, back + 1)
    plan.place(1, {"estante": [(left + 3, back + 1)], "mesa": [((left + right) // 2, back + 2)], "barril": [(left + 1, front - 1)], "cesto_de_frutas": [(right - 1, front - 1)], "vaso": [(right - 3, back + 1)]})
    plan.put((left + right) // 2, 2, back + 2, "velas")


def courtyard(plan: Blueprint, theme: Theme, version: int) -> None:
    middle = (CENTER - 0.5, 39.5)
    plan.disc(middle, 7.6, 0, "trilha_batida")
    plan.box((CENTER - 2, 0, KEEP_HIGH[1] + 1), (CENTER + 1, 0, LAST_WALL - 5), "trilha_batida")
    if version == 0:
        plan.disc(middle, 3.4, 0, theme.brick)
        plan.disc(middle, 3.4, 1, f"laje_{theme.stone}", 2.4)
        plan.disc(middle, 1.0, 1, theme.brick)
        plan.disc(middle, 1.0, 2, "cristal_suave")
    elif version == 1:
        plan.disc(middle, 3.0, 0, "terra_fertil")
        plan.box((CENTER - 1, 1, 39), (CENTER, 6, 40), "tronco_cerejeira")
        plan.ball((CENTER - 0.5, 8, 39.5), (4.6, 3.0, 4.6), "folhas_cerejeira")
    else:
        for x, z in ((CENTER - 5, 36), (CENTER + 3, 36), (CENTER - 5, 42), (CENTER + 3, 42)):
            plan.place(1, {"mesa": [(x, z), (x + 1, z)], "cesto_de_frutas": [(x, z + 1)], "barril": [(x + 1, z + 1)]})
            for post_x in (x - 1, x + 2):
                plan.box((post_x, 1, z), (post_x, 3, z), f"poste_{theme.wood}")
            plan.box((x - 1, 4, z - 1), (x + 2, 4, z + 1), "laje_telha_rosa")


def rose_garden(plan: Blueprint, theme: Theme, low: tuple[int, int], high: tuple[int, int], version: int) -> None:
    (left, back), (right, front) = low, high
    roses = ("rose_bush", "peony", "lilac") if version == 0 else ("lavanda", "allium", "campanula")
    for x in range(left, right + 1):
        for z in range(back, front + 1):
            on_path = (x - left) % 5 == 2 or (z - back) % 7 == 3
            plan.put(x, 0, z, "trilha_batida" if on_path else "canteiro")
            if not on_path and plan.random.random() < 0.82:
                plan.put(x, 1, z, roses[(x // 5 + z // 7) % len(roses)])
    for z in range(back + 3, front, 7):
        for x in range(left + 2, right, 5):
            for post in (x - 1, x + 1):
                plan.box((post, 1, z), (post, 3, z), f"pilar_{theme.wood}")
            for beam in (x - 1, x, x + 1):
                plan.put(beam, 4, z, "folhas_cerejeira" if version == 0 else theme.leaves)
            plan.put(x, 3, z, "roseira_trepadeira" if version == 0 else "glicinia")


def kitchen_beds(plan: Blueprint, low: tuple[int, int], high: tuple[int, int]) -> None:
    crops = ("trigo", "abobora", "repolho", "morango", "ervas", "cenoura")
    for x in range(low[0], high[0] + 1):
        for z in range(low[1], high[1] + 1):
            if (z - low[1]) % 4 == 3:
                plan.put(x, 0, z, "trilha_batida")
                continue
            plan.put(x, 0, z, "canteiro")
            plan.put(x, 1, z, f"{crops[(z - low[1]) // 4 % len(crops)]}_{plan.random.randint(1, 4)}")


def castle(theme: Theme, seed: str, courtyard_version: int = 0, garden_version: int = 0) -> Blueprint:
    plan = Blueprint(SPAN, PIECE[1], SPAN, seed)
    curtain_walls(plan, theme)
    plan.box((9, 0, 9), (SPAN - 10, 0, SPAN - 10), theme.ground)
    keep(plan, theme)
    courtyard(plan, theme, courtyard_version)
    rose_garden(plan, theme, (13, 44), (27, 62), garden_version)
    quarters(plan, theme, (57, 34), (66, 41))
    quarters(plan, theme, (57, 48), (66, 55))
    kitchen_beds(plan, (54, 60), (66, 66))
    for z in (43, 57):
        plan.box((CENTER + 1, 0, z), (61, 0, z), "trilha_batida")
    gatehouse(plan, theme)
    low, high = FIRST_WALL + 2, LAST_WALL - 2
    for center, entrance in (((low, low), (1, 0)), ((high, low), (-1, 0)), ((low, high), (1, 0)), ((high, high), (-1, 0))):
        tower(plan, theme, center, 5.4, 18, entrance)
    for x in range(12, SPAN - 12, 6):
        for y in range(5, 9):
            if plan.get(x, y, LAST_WALL + 1) is None and plan.get(x, 9, LAST_WALL):
                plan.put(x, y, LAST_WALL + 1, theme.vine)
    garden(plan, theme, 0.24)
    return plan


def overgrow(plan: Blueprint, theme: Theme) -> Blueprint:
    phases = (0.7, 2.9, 4.4)
    for x in range(SPAN):
        for z in range(SPAN):
            wave = math.sin(x * 0.16 + phases[0]) + math.sin(z * 0.13 + phases[1]) + math.sin((x + z) * 0.09 + phases[2])
            limit = max(1, round(8.0 + 3.6 * wave + plan.random.uniform(-1.3, 1.3)))
            for y in range(limit, plan.size[1]):
                plan.remove(x, y, z)
    fragile = ("janela", "porta", "lanterna", "luminaria", "velas", "vaso", "floreira", "tapete", "cama", "cesto", "varal", "trigo", "abobora", "repolho", "morango", "ervas", "cenoura")
    for position, block in sorted(plan.cells.items()):
        if block.startswith(fragile) and plan.random.random() < 0.88:
            plan.cells.pop(position)
        elif block.startswith("telhado") and plan.random.random() < 0.6:
            plan.cells.pop(position)
        elif block in ("canteiro", "trilha_batida") and plan.random.random() < 0.5:
            plan.cells[position] = theme.ground
        elif block.startswith("lareira"):
            plan.cells[position] = theme.brick
    plan.replace(theme.brick, ["pedra_musgosa", "musgo_denso"], 0.2)
    for x, z in ((40, 22), (20, 52), (61, 45), (34, 45), (15, 20), (66, 63)):
        height = 7 + (x + z) % 6
        plan.box((x, 0, z), (x, height, z), theme.log)
        plan.ball((x, height + 1, z), (4.4, 3.0, 4.4), theme.leaves)
    for (x, y, z), block in sorted(plan.cells.items()):
        if y < 1 or block not in (theme.brick, theme.rock, "musgo_denso"):
            continue
        if plan.get(x, y + 1, z) is None and plan.random.random() < 0.35:
            plan.put(x, y + 1, z, plan.random.choice(["musgo_rasteiro", "hera", "fern"]))
    plan.settle(theme.ground)
    plan.scatter(["fern", "violeta", "cogumelo_mel", "hera", "tronco_musgoso", "dedaleira", "short_grass"], 0.3, 1, lambda block: block in (theme.ground, theme.plank, "musgo_denso"))
    return plan


def seam_faces(column: int, row: int) -> dict[str, str]:
    return {
        "west": f"costura_x{column}_{row}" if column else "fora", "east": f"costura_x{column + 1}_{row}" if column < GRID - 1 else "fora",
        "north": f"costura_z{column}_{row}" if row else "fora", "south": f"costura_z{column}_{row + 1}" if row < GRID - 1 else "fora",
    }


def write_castle(name: str, versions: list[Blueprint], shared_changes: dict[tuple[int, int], int], **fields) -> None:
    area = Area(name, PIECE, (GRID, 1, GRID), "fora")
    for column in range(GRID):
        for row in range(GRID):
            for version in range(shared_changes.get((column, row), 1)):
                piece = versions[version].slice((column * PIECE[0], 0, row * PIECE[2]), PIECE)
                rules = {} if (column, row) in shared_changes else {"min_count": 1}
                area.add(f"{column}{row}" + (f"_{version + 1}" if version else ""), seam_faces(column, row), 10, piece, 1, max_count=1, **rules)
    passages = sorted({label for piece in area.pieces for label in piece["faces"].values() if label != "fora"})
    area.write(passages, {side: ["fora"] for side in ("east", "west", "south", "north", "up", "down")}, terrain_fit=CASTLE_FIT, **fields)


def write_castles(roses: Theme, forest: Theme) -> None:
    inhabited = [castle(roses, "roseiras", version, version % 2) for version in range(3)]
    write_castle("castelo_das_roseiras", inhabited, {(2, 2): 3, (1, 3): 2}, tags=["home"])
    ruins = [overgrow(castle(forest, f"engolido{version}"), forest) for version in range(2)]
    write_castle("castelo_engolido", ruins, {(1, 2): 2, (2, 2): 2, (2, 3): 2, (3, 3): 2}, tags=["ruin"], weathering=True)
