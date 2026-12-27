import math

from blueprint import Blueprint
from houses import GROUND_BLOCKS, Theme, garden


def ring(center: float, radius: float, count: int) -> list[tuple[int, int]]:
    return [(round(center + radius * math.cos(2 * math.pi * index / count)), round(center + radius * math.sin(2 * math.pi * index / count))) for index in range(count)]


def mushroom_circle(theme: Theme) -> Blueprint:
    plan = Blueprint(11, 4, 11, f"circulo_cogumelos{theme.name}")
    plan.disc((5, 5), 5.2, 0, "musgo_denso")
    kinds = ["red_mushroom", "cogumelo_luminoso", "cogumelo_lilas", "cogumelo_mel"]
    for index, (x, z) in enumerate(ring(5, 4, 14)):
        plan.put(x, 1, z, kinds[index % len(kinds)])
    plan.put(5, 1, 5, "cogumelo_lampada")
    plan.scatter(["trevo", "violeta", "flor_da_lua"], 0.3, 1, lambda block: block == "musgo_denso")
    return plan


def stone_circle(theme: Theme) -> Blueprint:
    plan = Blueprint(15, 7, 15, f"circulo_pedras{theme.name}")
    plan.disc((7, 7), 7.3, 0, theme.ground)
    plan.disc((7, 7), 2.3, 0, theme.rock)
    pillars = ring(7, 6, 8)
    for index, (x, z) in enumerate(pillars):
        height = plan.random.randint(3, 5)
        plan.box((x, 0, z), (x, height, z), theme.rock)
        if index % 3 == 0:
            plan.put(x, height + 1, z, "musgo_rasteiro")
    plan.put(7, 1, 7, theme.brick)
    plan.put(7, 2, 7, "cristal_suave")
    plan.replace(theme.rock, ["pedra_musgosa"], 0.3)
    garden(plan, theme, 0.3)
    return plan


def wishing_well(theme: Theme) -> Blueprint:
    plan = Blueprint(9, 7, 9, f"poco{theme.name}")
    plan.disc((4, 4), 4.2, 0, "trilha_batida")
    plan.box((3, 0, 3), (5, 1, 5), theme.brick)
    plan.put(4, 1, 4, "cristal_suave")
    plan.put(4, 0, 4, theme.rock)
    for x in (3, 5):
        plan.box((x, 2, 4), (x, 3, 4), f"poste_{theme.wood}")
    for x in range(2, 7):
        plan.put(x, 4, 3, f"telhado_{theme.roof}_sul")
        plan.put(x, 5, 4, f"cumeeira_{theme.roof}_x")
        plan.put(x, 4, 5, f"telhado_{theme.roof}_norte")
        plan.put(x, 4, 4, theme.plank)
    plan.put(4, 3, 4, "lanterna_suspensa")
    plan.place(1, {"floreira_x": [(3, 6), (5, 6)], "vaso": [(2, 2), (6, 2)]})
    garden(plan, theme, 0.4)
    return plan


def forest_shrine(theme: Theme) -> Blueprint:
    plan = Blueprint(13, 9, 13, f"santuario{theme.name}")
    plan.disc((6, 6), 6.2, 0, "musgo_denso")
    plan.disc((6, 6), 4.2, 0, theme.brick)
    plan.disc((6, 6), 2.4, 1, f"laje_{theme.stone}")
    for x, z in ring(6, 4, 6):
        plan.box((x, 1, z), (x, 4, z), f"pilar_{theme.stone}")
        plan.put(x, 5, z, theme.brick)
        plan.put(x, 4, z, theme.brick)
    plan.disc((6, 6), 4.5, 5, theme.brick, 3.4)
    plan.disc((6, 6), 4.5, 6, "folhas_mae", 2.6)
    plan.box((6, 1, 6), (6, 2, 6), "tronco_mae")
    plan.put(6, 3, 6, "folhas_mae_luminosas")
    plan.place(1, {"velas": [(4, 6), (8, 6)], "vaso": [(5, 8), (7, 8)], "flor_da_lua": [(1, 5), (11, 7)]})
    for x, z in ring(6, 4, 6)[::2]:
        plan.put(x, 1, z + 1, "hera")
    plan.scatter(["violeta", "campanula", "trevo", "fern"], 0.4, 1, lambda block: block == "musgo_denso")
    return plan


def flower_arch(theme: Theme) -> Blueprint:
    plan = Blueprint(7, 7, 9, f"arco{theme.name}")
    plan.box((2, 0, 0), (4, 0, 8), "trilha_batida")
    for z in (2, 4, 6):
        for x in (1, 5):
            plan.box((x, 1, z), (x, 3, z), f"pilar_{theme.wood}")
        for x, y in ((1, 4), (5, 4), (2, 5), (3, 5), (4, 5)):
            plan.put(x, y, z, "folhas_cerejeira" if (x + z) % 4 else theme.leaves)
        for x in (2, 4):
            plan.put(x, 4, z, "glicinia")
    for z in (3, 5):
        for x in (2, 3, 4):
            plan.put(x, 5, z, f"laje_{theme.wood}")
        plan.put(3, 4, z, "lanterna_suspensa")
    garden(plan, theme, 0.7)
    return plan


def stone_bridge(theme: Theme) -> Blueprint:
    plan = Blueprint(9, 7, 17, f"ponte{theme.name}")
    plan.box((0, 0, 5), (8, 0, 11), "gravel")
    plan.scatter(["seixos", "iris", "taboa"], 0.25, 1, lambda block: block == "gravel")
    heights = [0, 1, 2, 3, 3, 3, 3, 3, 3, 3, 3, 3, 2, 1, 0]
    for index, height in enumerate(heights):
        z = index + 1
        for x in range(2, 7):
            if height == 0:
                plan.put(x, 0, z, "trilha_batida")
                continue
            sloped = height < 3
            block = f"escada_{theme.stone}_{'sul' if z < 8 else 'norte'}" if sloped else theme.brick
            for y in range(0 if z < 6 or z > 10 else height, height):
                plan.put(x, y, z, theme.rock)
            plan.put(x, height, z, block)
            if x in (2, 6):
                plan.put(x, height, z, theme.brick)
                plan.put(x, height + 1, z, f"muro_{theme.stone}_z")
    for z in (5, 11):
        for x in (2, 6):
            plan.put(x, 5, z, "lanterna")
    plan.replace(theme.rock, ["pedra_musgosa"], 0.4)
    garden(plan, theme, 0.35)
    return plan


def bandstand(theme: Theme) -> Blueprint:
    plan = Blueprint(13, 10, 13, f"coreto{theme.name}")
    center = (6, 6)
    plan.disc(center, 6.2, 0, "trilha_batida", 4.4)
    plan.disc(center, 4.4, 0, theme.rock)
    plan.disc(center, 4.4, 1, theme.plank)
    for x, z in ring(6, 4, 8):
        plan.box((x, 2, z), (x, 4, z), f"pilar_{theme.wood}")
    for x in range(13):
        for z in range(13):
            if 3.4 < math.hypot(x - 6, z - 6) <= 4.4 and plan.get(x, 2, z) is None and not (x in (5, 6, 7) and z > 6):
                plan.put(x, 2, z, f"cerca_{theme.wood}_{'x' if abs(z - 6) > abs(x - 6) else 'z'}")
    for level, radius in enumerate((5.2, 4.0, 2.6, 1.2)):
        plan.disc(center, radius, 5 + level, theme.roof)
    for x in (5, 6, 7):
        plan.put(x, 1, 11, f"escada_{theme.wood}_norte")
    plan.place(2, {"vaso": [(4, 4), (8, 4)], "cadeira_sul": [(5, 3), (7, 3)], f"tapete_{theme.cloth}": [(6, 6), (5, 6), (7, 6), (6, 5), (6, 7)]})
    plan.put(6, 4, 6, "luminaria_de_papel")
    garden(plan, theme, 0.4)
    return plan


def abandoned_cart(theme: Theme) -> Blueprint:
    plan = Blueprint(9, 6, 8, f"carroca{theme.name}")
    plan.box((0, 0, 3), (8, 0, 5), "trilha_batida")
    plan.box((2, 2, 2), (6, 2, 5), theme.plank)
    for x in range(2, 7):
        plan.put(x, 3, 2, f"cerca_{theme.wood}_x")
        if x != 4:
            plan.put(x, 3, 5, f"cerca_{theme.wood}_x")
    for x in (2, 6):
        for z in (1, 6):
            plan.put(x, 1, z, theme.log)
        plan.put(x, 1, 3, f"poste_{theme.wood}")
    plan.box((7, 1, 3), (8, 1, 3), f"cerca_{theme.wood}_x")
    plan.place(3, {"cesto_de_frutas": [(3, 3)], "barril": [(5, 3), (5, 4)], "vaso": [(3, 4)]})
    plan.place(1, {"cesto_de_frutas": [(4, 7)], "hera": [(1, 2), (7, 5)]})
    garden(plan, theme, 0.45)
    return plan


def wild_hive(theme: Theme) -> Blueprint:
    plan = Blueprint(9, 11, 9, f"colmeia{theme.name}")
    plan.box((4, 0, 4), (4, 7, 4), theme.log)
    plan.box((5, 5, 4), (6, 5, 4), theme.log)
    plan.ball((4, 8, 4), (3.6, 2.4, 3.6), theme.leaves)
    plan.put(6, 4, 4, "colmeia_de_palha")
    plan.put(3, 5, 4, "colmeia_de_palha")
    garden(plan, theme, 0.75)
    return plan


def ruined_tower(theme: Theme) -> Blueprint:
    plan = Blueprint(13, 17, 13, f"torre{theme.name}")
    center = (6, 6)
    plan.disc(center, 4.4, 0, "tijolo_musgosa")
    for x in range(13):
        for z in range(13):
            distance = math.hypot(x - 6, z - 6)
            if 3.4 < distance <= 4.5:
                height = round(9 + 4 * math.sin(math.atan2(z - 6, x - 6) + 0.8) + plan.random.uniform(-1.2, 1.2))
                for y in range(1, height + 1):
                    plan.put(x, y, z, "tijolo_musgosa" if (y + x) % 4 else "pedra_musgosa")
            elif distance <= 3.4 and x < 7:
                plan.put(x, 5, z, "tabuas_nogueira")
    plan.box((6, 1, 10), (6, 2, 10), None)
    for y in (3, 7):
        plan.remove(2, y, 6)
        plan.remove(10, y, 6)
    for step in range(5):
        plan.put(7, 1 + step, 8 - step, "escada_musgosa_norte")
    plan.place(1, {"barril": [(4, 4)], "tronco_musgoso": [(9, 6)], "cobweb": [(4, 8)], "fern": [(5, 6)], "cristal_suave": [(5, 3)]})
    plan.place(6, {"ninho": [(4, 5)], "cobweb": [(3, 7)], "estante": [(5, 3)]})
    for x, z in ((11, 8), (1, 9), (10, 11), (2, 2)):
        plan.put(x, 1, z, "pedra_musgosa")
    garden(plan, theme, 0.4)
    plan.scatter(["hera", "musgo_rasteiro"], 0.6, 1, lambda block: block == "tijolo_musgosa")
    return plan


def hollow_tree(theme: Theme) -> Blueprint:
    plan = Blueprint(15, 18, 15, f"oca{theme.name}")
    center = (7, 7)
    plan.disc(center, 4.2, 0, "musgo_denso")
    for y in range(0, 11):
        radius = 4.2 if y < 2 else 3.4
        plan.disc(center, radius, y, theme.log, radius - 1.1)
    plan.disc(center, 3.4, 10, theme.log)
    plan.box((6, 1, 10), (8, 3, 11), None)
    for x, z in ((2, 3), (12, 4), (3, 12), (12, 11)):
        plan.put(x, 0, z, theme.log)
        plan.put(x, 1, z, theme.log)
    plan.ball((7, 13, 7), (6.9, 4.0, 6.9), theme.leaves)
    plan.place(1, {"ninho": [(7, 6)], "cogumelo_lampada": [(5, 7), (9, 7)], "cogumelo_mel": [(6, 5), (8, 5)], "cesto_de_frutas": [(7, 5)]})
    for x, z in ((6, 11), (8, 11)):
        plan.put(x, 4, z, "hera")
    garden(plan, theme, 0.4)
    plan.scatter(["fern", "cogumelo_lilas", "trevo"], 0.2, 1, lambda block: block in GROUND_BLOCKS)
    return plan


def campsite(theme: Theme) -> Blueprint:
    plan = Blueprint(13, 6, 11, f"acampamento{theme.name}")
    plan.disc((8, 5), 2.6, 0, "trilha_batida")
    plan.put(8, 1, 5, "lareira_oeste")
    for x, z in ((7, 4), (9, 6), (7, 6), (9, 4)):
        plan.put(x, 1, z, f"laje_{theme.stone}")
    plan.box((11, 1, 4), (11, 1, 6), theme.log)
    plan.box((7, 1, 2), (9, 1, 2), theme.log)
    for z in range(3, 8):
        for step in range(3):
            plan.put(step, 1 + step, z, "telhado_palha_leste")
            plan.put(5 - step, 1 + step, z, "telhado_palha_oeste")
    plan.box((1, 0, 3), (4, 0, 7), "tabuas_nogueira")
    bed_position = (2, 4)
    plan.put(bed_position[0], 1, bed_position[1], f"cama_{theme.cloth}_cabeceira_norte")
    plan.put(bed_position[0], 1, bed_position[1] + 1, f"cama_{theme.cloth}_pes")
    plan.place(1, {"lanterna": [(3, 6)], "cesto_de_frutas": [(3, 4)], "barril": [(6, 9)], "varal_x": [(8, 9), (9, 9)]})
    garden(plan, theme, 0.25)
    return plan


LANDMARKS = {
    "circulo_de_cogumelos": mushroom_circle, "circulo_de_pedras": stone_circle, "poco_dos_desejos": wishing_well, "santuario_da_floresta": forest_shrine,
    "arco_florido": flower_arch, "ponte_de_pedra": stone_bridge, "coreto": bandstand, "carroca_abandonada": abandoned_cart, "colmeia_silvestre": wild_hive,
    "torre_de_vigia": ruined_tower, "arvore_oca": hollow_tree, "acampamento": campsite,
}
