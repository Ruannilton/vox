from areas import Area
from blueprint import Blueprint
from houses import Theme, beekeeper_house, cottage, garden, great_trunk, greenhouse, mushroom_house, spiral_stairs, tree_house, windmill, woodcutter_cabin

PLOT = 16
STREET = (6, 9)
VILLAGE_FIT = {"mode": "level", "max_fill": 14, "max_cut": 10, "margin": 6}
DECK = 8


def street_piece(theme: Theme, height: int, exits: tuple[str, ...], seed: str) -> Blueprint:
    plan = Blueprint(PLOT, height, PLOT, seed)
    low, high = STREET
    plan.box((low, 0, low), (high, 0, high), "trilha_batida")
    spans = {"north": ((low, 0, 0), (high, 0, low)), "south": ((low, 0, high), (high, 0, 15)), "east": ((high, 0, low), (15, 0, high)), "west": ((0, 0, low), (low, 0, high))}
    for side in exits:
        plan.box(*spans[side], "trilha_batida")
    for x, z in ((5, 5), (10, 10)):
        plan.put(x, 1, z, f"poste_{theme.wood}")
        plan.put(x, 2, z, f"poste_{theme.wood}")
        plan.put(x, 3, z, "lanterna")
    plan.replace("trilha_batida", [theme.rock], 0.12)
    garden(plan, theme, 0.3)
    return plan


def square(theme: Theme, height: int, seed: str) -> Blueprint:
    plan = Blueprint(PLOT, height, PLOT, seed)
    plan.box((1, 0, 1), (14, 0, 14), "trilha_batida")
    plan.box((6, 0, 0), (9, 0, 15), "trilha_batida")
    plan.box((0, 0, 6), (15, 0, 9), "trilha_batida")
    plan.box((6, 0, 6), (9, 1, 9), theme.brick)
    plan.box((7, 1, 7), (8, 1, 8), "cristal_suave")
    for x in (6, 9):
        for z in (6, 9):
            plan.box((x, 2, z), (x, 3, z), f"poste_{theme.wood}")
    for x in range(5, 11):
        for z in range(5, 11):
            plan.put(x, 4, z, theme.roof if 5 < x < 10 and 5 < z < 10 else f"laje_{theme.roof}")
    plan.box((7, 5, 7), (8, 5, 8), theme.roof)
    plan.place(3, {"lanterna_suspensa": [(7, 7), (8, 8)]})
    for x, z in ((3, 3), (12, 3), (3, 12), (12, 12)):
        plan.put(x, 0, z, "terra_fertil")
        plan.box((x, 1, z), (x, 3, z), theme.log)
        for level, radius in ((3, 1.9), (4, 1.9), (5, 1.0)):
            for offset_x in range(-1, 2):
                for offset_z in range(-1, 2):
                    if (offset_x or offset_z or level > 3) and abs(offset_x) + abs(offset_z) <= radius:
                        plan.put(x + offset_x, level, z + offset_z, theme.leaves)
    plan.place(1, {"mesa": [(2, 7), (13, 8)], "cesto_de_frutas": [(2, 5), (13, 10)], "barril": [(13, 5), (2, 10)], "cadeira_leste": [(1, 7)], "cadeira_oeste": [(14, 8)], "vaso": [(5, 2), (10, 2), (5, 13), (10, 13)]})
    garden(plan, theme, 0.4)
    return plan


def kitchen_garden(theme: Theme, height: int, seed: str, fenced: bool = True) -> Blueprint:
    plan = Blueprint(PLOT, height, PLOT, seed)
    plan.box((6, 0, 2), (9, 0, 15), "trilha_batida")
    crops = ("trigo", "cenoura", "repolho", "abobora", "morango", "ervas")
    for index, x in enumerate((2, 3, 5, 10, 12, 13)):
        for z in range(3, 13):
            plan.put(x, 0, z, "canteiro")
            plan.put(x, 1, z, f"{crops[index]}_{plan.random.randint(1, 4)}")
    if fenced:
        for position in range(1, 15):
            plan.put(position, 1, 1, f"cerca_{theme.wood}_x")
            plan.put(1, 1, position, f"cerca_{theme.wood}_z")
            plan.put(14, 1, position, f"cerca_{theme.wood}_z")
            if position not in range(6, 10):
                plan.put(position, 1, 14, f"cerca_{theme.wood}_x")
    plan.place(1, {"barril": [(6, 2)], "cesto_de_frutas": [(8, 2), (9, 2)], "colmeia_de_palha": [(7, 2)]})
    plan.put(4, 2, 1, "lanterna")
    garden(plan, theme, 0.35)
    return plan


def house_plot(theme: Theme, height: int, house: Blueprint, seed: str) -> Blueprint:
    plan = Blueprint(PLOT, height, PLOT, seed)
    offset = ((PLOT - house.size[0]) // 2 + 1, 0, PLOT - 2 - house.size[2])
    plan.paste(house, offset)
    plan.box((6, 0, 13), (9, 0, 15), "trilha_batida")
    plan.box((6, 1, 14), (9, 1, 15), None)
    garden(plan, theme, 0.3)
    return plan


def write_ground_village(name: str, theme: Theme, height: int, houses: list[tuple[str, Blueprint, int, int]], garden_count: int) -> None:
    area = Area(name, (PLOT, height, PLOT), (6, 1, 6), "campo")
    street = "rua"
    area.add(None, {}, 60)
    area.add("praca", {"north": street, "south": street, "east": street, "west": street}, 4, square(theme, height, f"{name}praca"), 1, min_count=1, max_count=1)
    area.add("rua_reta", {"north": street, "south": street}, 16, street_piece(theme, height, ("north", "south"), f"{name}reta"), 2)
    area.add("rua_curva", {"east": street, "south": street}, 10, street_piece(theme, height, ("east", "south"), f"{name}curva"), 4)
    area.add("rua_bifurcacao", {"east": street, "south": street, "west": street}, 9, street_piece(theme, height, ("east", "south", "west"), f"{name}bifurcacao"), 4)
    area.add("horta", {"south": street}, 8, kitchen_garden(theme, height, f"{name}horta"), 4, max_count=garden_count)
    for house_name, house, weight, maximum in houses:
        area.add(house_name, {"south": street}, weight, house_plot(theme, height, house, f"{name}{house_name}"), 4, max_count=maximum)
    closed = {side: ["campo"] for side in ("east", "west", "south", "north", "up", "down")}
    area.write([street], closed, terrain_fit=VILLAGE_FIT, tags=["home"])


def bridge(theme: Theme, height: int, exits: tuple[str, ...], seed: str) -> Blueprint:
    plan = Blueprint(PLOT, height, PLOT, seed)
    low, high = STREET
    spans = {"north": ((low, DECK, 0), (high, DECK, low)), "south": ((low, DECK, high), (high, DECK, 15)), "east": ((high, DECK, low), (15, DECK, high)), "west": ((0, DECK, low), (low, DECK, high))}
    plan.box((low, DECK, low), (high, DECK, high), theme.plank)
    for side in exits:
        plan.box(*spans[side], theme.plank)
    for x in range(PLOT):
        for z in range(PLOT):
            if plan.get(x, DECK, z) is None:
                continue
            open_x = plan.get(x - 1, DECK, z) is None and x > 0 or plan.get(x + 1, DECK, z) is None and x < 15
            open_z = plan.get(x, DECK, z - 1) is None and z > 0 or plan.get(x, DECK, z + 1) is None and z < 15
            if open_x or open_z:
                plan.put(x, DECK + 1, z, f"cerca_{theme.wood}_{'z' if open_x else 'x'}")
    for x, z in ((low, low), (high, high)):
        plan.box((x, 0, z), (x, DECK - 1, z), theme.log)
        plan.put(x, DECK + 2, z, "lanterna")
    for x, z in ((high, low), (low, high)):
        plan.put(x, DECK - 1, z, "luminaria_de_papel")
        plan.put(x, DECK - 2, z, "glicinia")
    garden(plan, theme, 0.35)
    return plan


def canopy_plot(theme: Theme, height: int, seed: str, exits: tuple[str, ...], with_house: bool) -> Blueprint:
    plan = Blueprint(PLOT, height, PLOT, seed)
    if with_house:
        plan.paste(tree_house(theme, seed), (1, 0, 1))
    else:
        great_trunk(plan, theme, (7, 7), 18)
        plan.disc((7, 7), 6.4, DECK, theme.plank, 1.5)
        spiral_stairs(plan, theme, (7, 7), DECK)
        for x in range(PLOT):
            for z in range(PLOT):
                if 5.4 < ((x - 7) ** 2 + (z - 7) ** 2) ** 0.5 <= 6.4:
                    plan.put(x, DECK + 1, z, f"cerca_{theme.wood}_{'x' if abs(z - 7) > abs(x - 7) else 'z'}")
        plan.place(DECK + 1, {"mesa": [(3, 5), (11, 9)], "cesto_de_frutas": [(4, 4)], "barril": [(10, 11), (11, 10)], "vaso": [(4, 11)], "cadeira_oeste": [(4, 5)], "cadeira_leste": [(10, 9)]})
        plan.ball((7, 17, 7), (6.6, 4.0, 6.6), theme.leaves)
    openings = {"south": ((6, 12), (9, 15)), "north": ((6, 0), (9, 2)), "east": ((12, 6), (15, 9)), "west": ((0, 6), (2, 9))}
    for side in exits:
        (left, back), (right, front) = openings[side]
        plan.box((left, DECK, back), (right, DECK, front), theme.plank)
        plan.box((left, DECK + 1, back), (right, DECK + 3, front), None)
    garden(plan, theme, 0.35)
    return plan


def write_canopy_village(name: str, theme: Theme) -> None:
    height = 22
    area = Area(name, (PLOT, height, PLOT), (5, 1, 5), "campo")
    link = "ponte"
    every = ("north", "east", "south", "west")
    area.add(None, {}, 50)
    area.add("mirante", dict.fromkeys(every, link), 4, canopy_plot(theme, height, f"{name}mirante", every, False), 1, min_count=1, max_count=1)
    area.add("ponte_reta", {"north": link, "south": link}, 14, bridge(theme, height, ("north", "south"), f"{name}reta"), 2)
    area.add("ponte_curva", {"east": link, "south": link}, 9, bridge(theme, height, ("east", "south"), f"{name}curva"), 4)
    area.add("ponte_bifurcacao", {"east": link, "south": link, "west": link}, 8, bridge(theme, height, ("east", "south", "west"), f"{name}bifurcacao"), 4)
    area.add("casa", {"south": link}, 12, canopy_plot(theme, height, f"{name}casa", ("south",), True), 4, max_count=3)
    closed = {side: ["campo"] for side in ("east", "west", "south", "north", "up", "down")}
    area.write([link], closed, terrain_fit=VILLAGE_FIT, tags=["home"])


def write_villages(meadow: Theme, forest: Theme, fairy: Theme) -> None:
    write_ground_village("aldeia_do_prado", meadow, 20, [
        ("chale", cottage(meadow, "a"), 12, 3), ("chale_antigo", cottage(meadow, "b"), 9, 2), ("apicultor", beekeeper_house(meadow, "v"), 5, 1),
        ("moinho", windmill(meadow, "v"), 4, 1), ("estufa", greenhouse(meadow, "v"), 5, 1),
    ], 3)
    write_ground_village("vila_dos_gnomos", fairy, 14, [
        ("cogumelo", mushroom_house(fairy, "a"), 12, 3), ("cogumelo_velho", mushroom_house(fairy, "b"), 9, 2),
        ("lenhador", woodcutter_cabin(fairy, "v"), 5, 1), ("estufa", greenhouse(fairy, "v"), 5, 1),
    ], 3)
    write_canopy_village("aldeia_da_copa", forest)
