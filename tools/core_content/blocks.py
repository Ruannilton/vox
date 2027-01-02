import palette
import textures
from meshes import AXES, DIRECTIONS
from output import merge_into_block, read_json, write_json

WOODS = {
    "mel": palette.HONEYS,
    "betula": palette.BIRCHES,
    "cerejeira": palette.CHERRIES,
    "nogueira": palette.WALNUTS,
}
STONES = {
    "musgosa": palette.STONE_GREYS,
    "creme": palette.CREAM_STONES,
    "ardosia": palette.SLATES,
}
ROOFS = {
    "palha": palette.STRAWS,
    "telha_rosa": palette.CLAY_REDS,
    "telha_musgo": palette.MOSS_GREENS,
    "telha_azul": palette.TWILIGHT_BLUES,
}
CLOTHS = {
    "rosa": (palette.OLD_ROSES, palette.CREAMS),
    "lavanda": (palette.LAVENDERS, palette.CREAMS),
    "musgo": (palette.MOSS_GREENS, palette.STRAWS),
    "crepusculo": (palette.TWILIGHT_BLUES, palette.GOLDS),
}
SOIL_BELOW = {"block_at_offset": [0, -1, 0], "tag": "soil"}
FERTILE_BELOW = {"block_at_offset": [0, -1, 0], "tag": "fertile_soil"}
SAND_BELOW = {"block_at_offset": [0, -1, 0], "tag": "sand"}
SOLID_BELOW = {"is_solid_at_offset": [0, -1, 0]}
SOLID_ABOVE = {"is_solid_at_offset": [0, 1, 0]}

EXISTING_TAGS = {
    "soil": ["grama", "terra", "dirt", "podzol", "moss_block", "rooted_dirt", "coarse_dirt", "mud", "mycelium", "pale_moss_block"],
    "fertile_soil": ["podzol", "moss_block", "rooted_dirt"],
    "sand": ["sand", "red_sand"],
    "log": ["oak_log", "acacia_log", "birch_log", "dark_oak_log", "jungle_log", "mangrove_log", "pale_oak_log", "poplar_log", "spruce_log", "cherry_wood"],
    "leaves": ["oak_leaves", "acacia_leaves", "azalea_leaves", "birch_leaves", "cherry_leaves", "dark_oak_leaves", "flowering_azalea_leaves", "jungle_leaves", "mangrove_leaves", "orange_poplar_leaves", "pale_oak_leaves", "red_poplar_leaves", "spruce_leaves", "yellow_poplar_leaves", "leaves"],
    "sapling": ["oak_sapling", "acacia_sapling", "birch_sapling", "cherry_sapling", "dark_oak_sapling", "jungle_sapling", "pale_oak_sapling", "poplar_sapling", "spruce_sapling"],
    "flower": ["allium", "azure_bluet", "blue_orchid", "cornflower", "dandelion", "lilac", "lily_of_the_valley", "orange_tulip", "oxeye_daisy", "peony", "pink_tulip", "poppy", "red_tulip", "rose_bush", "sunflower", "torchflower", "white_tulip"],
    "nectar": ["allium", "azure_bluet", "blue_orchid", "cornflower", "dandelion", "lilac", "lily_of_the_valley", "orange_tulip", "oxeye_daisy", "peony", "pink_tulip", "poppy", "red_tulip", "rose_bush", "sunflower", "torchflower", "white_tulip", "flowering_azalea_leaves"],
    "mushroom": ["brown_mushroom", "red_mushroom"],
    "aquatic_plant": ["kelp", "kelp_plant", "brain_coral", "bubble_coral", "fire_coral", "horn_coral", "tube_coral"],
    "vine": ["cave_vines", "cave_vines_plant", "weeping_vines", "weeping_vines_plant", "pale_hanging_moss", "hanging_roots", "cipo_luminoso"],
    "edible_grass": ["grama", "short_grass", "tall_grass", "fern", "large_fern", "short_dry_grass", "tall_dry_grass"],
    "edible_fruit": ["sweet_berry_bush"],
    "flammable": ["hay_block", "oak_planks", "birch_planks", "cherry_planks", "dark_oak_planks", "spruce_planks", "bookshelf"],
    "ruin_stone": ["mossy_cobblestone", "mossy_stone_bricks", "cracked_stone_bricks", "stone_bricks", "cobblestone", "chiseled_stone_bricks"],
    "natural_stone": ["pedra", "stone", "deepslate", "tuff", "andesite", "diorite", "granite", "basalt", "blackstone", "calcite", "dripstone_block"],
    "ore": [
        "coal_ore", "deepslate_coal_ore",
        "copper_ore", "deepslate_copper_ore",
        "iron_ore", "deepslate_iron_ore",
        "gold_ore", "deepslate_gold_ore",
        "lapis_ore", "deepslate_lapis_ore",
        "redstone_ore", "deepslate_redstone_ore",
        "diamond_ore", "deepslate_diamond_ore",
        "emerald_ore", "deepslate_emerald_ore",
        "amethyst_block", "sulfur",
    ],
}
EXISTING_WINDS = {
    "blade": ["dead_bush", "red_shrub", "crimson_roots", "warped_roots", "nether_sprouts", "golden_dandelion", "closed_eyeblossom", "wither_rose", "torchflower_crop", "bamboo_sapling", "sweet_berry_bush", "bush", "taboa", "flor_murcha"],
}
OLD_FLOWER_SPREAD_SECONDS = 900.0
OLD_FLOWER_LIFE_SECONDS = 3900.0


class BlockSet:
    def __init__(self) -> None:
        self.names: list[str] = []

    def add(self, name: str, mesh, texture, **fields) -> None:
        block = {"name": name, "mesh": mesh, "texture": texture, **fields}
        write_json(f"blocks/{name}.json", block)
        self.names.append(name)

    def cube(self, name: str, texture, **fields) -> None:
        self.add(name, "builtin:cube", texture, **fields)

    def shaped(self, name: str, mesh: str, texture, blocking: bool = True, **fields) -> None:
        physics = {"physics": {"blocking": True}} if blocking else {}
        self.add(name, f"meshes/{mesh}.json", texture, solid=False, **physics, **fields)

    def cross(self, name: str, texture: str, **fields) -> None:
        self.add(name, "builtin:cross", texture, transparent=True, solid=False, cast_shadows=False, **fields)


def light(color: list[float], intensity: float, reach: float, height: float, flicker: float = 0.0, pulse: float = 0.0) -> dict:
    definition = {
        "type": "point", "color": color, "intensity": intensity, "range": reach,
        "offset": [0.5, height, 0.5], "softness": 0.4, "cast_shadows": True,
    }
    if flicker:
        definition |= {"flicker": flicker, "flicker_hz": 2.0}
    if pulse:
        definition |= {"pulse": pulse, "pulse_hz": 0.25, "cast_shadows": False}
    return definition


def needs(condition: dict) -> dict:
    return {"placement_rules": condition, "support_rules": {"condition": condition, "on_lost": "break"}}


def stage(next_block: str, seconds: float, condition: dict | None = None) -> dict:
    ticker = {"ticker": "vox:stage_transform", "next_block": f"core:{next_block}", "mean_interval_seconds": seconds}
    return ticker | ({"condition": condition} if condition else {})


def growth(next_block: str, seconds: float) -> list[dict]:
    return [stage(next_block, seconds), stage(next_block, seconds * 3, FERTILE_BELOW)]


def spread(seconds: float, radius: int = 3, neighbors: int = 4) -> dict:
    return {"ticker": "vox:block_spread", "radius": radius, "max_neighbors_in_radius": neighbors, "mean_interval_seconds": seconds}


def write_wood_family(blocks: BlockSet, wood: str, shades: list[str]) -> None:
    plank = f"tabuas_{wood}"
    textures.planks(plank, shades).save()
    burns = {"tags": ["flammable"]}
    blocks.cube(plank, plank, **burns)
    for direction in DIRECTIONS:
        blocks.shaped(f"escada_{wood}_{direction}", f"escada_{direction}", plank, **burns)
    blocks.shaped(f"laje_{wood}", "laje", plank, **burns)
    blocks.shaped(f"poste_{wood}", "poste", plank, **burns)
    blocks.shaped(f"pilar_{wood}", "pilar", plank, **burns)
    for axis in AXES:
        blocks.shaped(f"cerca_{wood}_{axis}", f"cerca_{axis}", plank, **burns)
        blocks.shaped(f"portao_{wood}_{axis}", f"portao_{axis}", plank, blocking=False, **burns)
    write_door(blocks, wood, shades)
    for lit in (False, True):
        texture = f"janela_{wood}{'_acesa' if lit else ''}"
        textures.window(texture, shades, lit).save()
        glow = {"emission": [0.9, 0.62, 0.28], "light": light([1.0, 0.76, 0.42], 1.6, 6.0, 0.5)} if lit else {"transparent": True}
        for axis in AXES:
            blocks.shaped(f"{texture}_{axis}", f"vidraca_{axis}", texture, **glow)


def write_door(blocks: BlockSet, wood: str, shades: list[str]) -> None:
    lower = textures.planks(f"porta_{wood}_baixo", shades)
    upper = textures.planks(f"porta_{wood}_cima", shades)
    for canvas, frame_row in ((lower, 15), (upper, 0)):
        for index in range(16):
            for column in (0, 1, 14, 15):
                canvas.put(column, index, shades[1 + column % 2])
            canvas.put(index, frame_row, shades[1])
    for offset in ((7, 4), (8, 4), (6, 5), (9, 5), (7, 6), (8, 6), (7, 5), (8, 5)):
        upper.put(offset[0], offset[1], palette.GOLDS[3])
    for row in range(1, 4):
        lower.put(12, row, palette.IRONS[1])
    lower.save()
    upper.save()
    for part in ("baixo", "cima"):
        for direction in DIRECTIONS:
            blocks.shaped(f"porta_{wood}_{part}_{direction}", f"porta_{direction}", f"porta_{wood}_{part}", blocking=False, tags=["flammable"])


def write_stone_family(blocks: BlockSet, stone: str, shades: list[str]) -> None:
    brick = f"tijolo_{stone}"
    canvas = textures.bricks(brick, shades, shades[0])
    if stone == "musgosa":
        canvas = textures.with_moss(canvas, palette.MOSS_GREENS, True, 3)
    canvas.save()
    textures.rubble(f"pedra_{stone}", shades, palette.MOSS_GREENS if stone == "musgosa" else None).save()
    tags = {"tags": ["ruin_stone"]} if stone == "musgosa" else {}
    blocks.cube(brick, brick, **tags)
    blocks.cube(f"pedra_{stone}", f"pedra_{stone}", **tags)
    for direction in DIRECTIONS:
        blocks.shaped(f"escada_{stone}_{direction}", f"escada_{direction}", brick, **tags)
    blocks.shaped(f"laje_{stone}", "laje", brick, **tags)
    blocks.shaped(f"pilar_{stone}", "pilar", brick, **tags)
    for axis in AXES:
        blocks.shaped(f"muro_{stone}_{axis}", f"muro_{axis}", f"pedra_{stone}", **tags)


def write_roofs(blocks: BlockSet) -> None:
    for roof, shades in ROOFS.items():
        (textures.thatch if roof == "palha" else textures.roof_tiles)(roof, shades).save()
        tags = {"tags": ["flammable"]} if roof == "palha" else {}
        blocks.cube(roof, roof, **tags)
        blocks.shaped(f"laje_{roof}", "laje", roof, **tags)
        for direction in DIRECTIONS:
            blocks.shaped(f"telhado_{roof}_{direction}", f"telhado_{direction}", roof, **tags)
        for axis in AXES:
            blocks.shaped(f"cumeeira_{roof}_{axis}", f"cumeeira_{axis}", roof, **tags)


def write_walls(blocks: BlockSet) -> None:
    textures.grainy("reboco_creme", palette.CREAMS[2:], 0.8).save()
    textures.grainy("reboco_rosa", palette.OLD_ROSES[3:] + [palette.CREAMS[4]], 0.8).save()
    textures.grainy("reboco_lavanda", palette.LAVENDERS[3:] + [palette.CREAMS[4]], 0.8).save()
    for name in ("reboco_creme", "reboco_rosa", "reboco_lavanda"):
        blocks.cube(name, name)
    for name, diagonal, cross in (("enxaimel", False, False), ("enxaimel_diagonal", True, False), ("enxaimel_cruzado", True, True)):
        textures.overlay_beams(name, palette.CREAMS[2:], palette.WALNUTS, diagonal, cross).save()
        blocks.cube(name, name, tags=["flammable"])


def write_furniture(blocks: BlockSet) -> None:
    hearth = textures.bricks("lareira_frente", palette.CLAY_REDS, palette.CREAMS[1])
    hearth.rectangle(3, 5, 12, 15, "#1B1512")
    flames = textures.flames(hearth, "lareira_frente", range(4, 12), 15, 10, 8, [palette.MUSHROOM_REDS[2], palette.MUSHROOM_REDS[3], *palette.GOLDS[2:]])
    fireplace = textures.Sheet("lareira_frente", flames, 4)
    fireplace.save()
    textures.bricks("lareira_lado", palette.CLAY_REDS, palette.CREAMS[1]).save()
    fire = {"emission": [0.05, 0.02, 0.005], "light": light([1.0, 0.66, 0.32], 3.0, 9.0, 0.5, flicker=0.2)}
    faces = {"norte": "front", "sul": "front", "leste": "right", "oeste": "left"}
    faces["norte"] = "back"
    for direction in DIRECTIONS:
        sides = {face: "lareira_lado" for face in ("top", "bottom", "front", "back", "left", "right")}
        sides[faces[direction]] = fireplace.reference(110)
        blocks.cube(f"lareira_{direction}", sides, **fire)
    blocks.shaped("chamine", "pilar", "lareira_lado", particles=[{"effect": "fumaca", "rate": 0.8, "offset": [0, 0.6, 0], "area": [0.2, 0.1, 0.2]}])
    textures.planks("mesa", palette.HONEYS).save()
    blocks.shaped("mesa", "mesa", "mesa", tags=["flammable"])
    for direction in DIRECTIONS:
        blocks.shaped(f"cadeira_{direction}", f"cadeira_{direction}", "mesa", tags=["flammable"])
    write_bookcase(blocks)
    textures.grainy("travesseiro", palette.CREAMS[3:], 0.6).save()
    for name, (shades, accent) in CLOTHS.items():
        textures.cloth(f"tecido_{name}", shades, accent).save()
        blocks.shaped(f"tapete_{name}", "tapete", f"tecido_{name}", blocking=False, tags=["flammable"])
        bedding = {"top": f"tecido_{name}", "sides": "tabuas_mel", "bottom": "tabuas_mel"}
        blocks.shaped(f"cama_{name}_pes", "cama_pes", bedding, tags=["flammable", "shelter"])
        for direction in DIRECTIONS:
            blocks.shaped(f"cama_{name}_cabeceira_{direction}", f"cama_cabeceira_{direction}", {"top": "travesseiro", "sides": "tabuas_mel", "bottom": "tabuas_mel"}, tags=["flammable", "shelter"])
    write_containers(blocks)


def write_bookcase(blocks: BlockSet) -> None:
    shelf = textures.planks("estante", palette.WALNUTS)
    spines = [palette.OLD_ROSES[1], palette.MOSS_GREENS[2], palette.TWILIGHT_BLUES[2], palette.GOLDS[1], palette.LAVENDERS[2], palette.CREAMS[2]]
    for top in (1, 9):
        shelf.rectangle(1, top, 14, top + 5, palette.WALNUTS[0])
        for column in range(1, 15):
            if shelf.chance(0.88):
                shelf.rectangle(column, top + shelf.integer(0, 2), column, top + 5, shelf.pick(spines))
    shelf.save()
    blocks.cube("estante", {"sides": "estante", "top": "tabuas_nogueira", "bottom": "tabuas_nogueira"}, tags=["flammable"])


def pot_texture(name: str, flowers: list[list[str]], pot: list[str]) -> None:
    canvas = textures.Canvas(name)
    canvas.rectangle(0, 9, 15, 15, pot[2])
    for column in range(16):
        canvas.put(column, 9, pot[4])
        canvas.put(column, 15, pot[1])
    for index, column in enumerate((3, 8, 12)):
        textures.stem(canvas, column, 5, palette.FRESH_GREENS)
        textures.leaf_pair(canvas, column, 8, 2, palette.FRESH_GREENS)
        textures.bloom(canvas, column, 3 + index % 2, "ball", flowers[index % len(flowers)], palette.GOLDS[3])
    for row in range(9, 16):
        for column in range(16):
            canvas.put(column, row, pot[1 if row == 15 else 4 if row == 9 else 2 + (column + row) % 2])
    canvas.save()


def write_containers(blocks: BlockSet) -> None:
    textures.grainy("terra_de_vaso", palette.SOILS, 0.8).save()
    pot_texture("vaso", [palette.OLD_ROSES, palette.LAVENDERS], palette.CLAY_REDS)
    pot_texture("floreira", [palette.BLOSSOMS, palette.GOLDS, palette.LAVENDERS], palette.HONEYS)
    planted = {"transparent": True, "tags": ["nectar"]}
    blocks.shaped("vaso", "vaso", {"sides": "vaso", "top": "terra_de_vaso", "bottom": "terra_de_vaso"}, blocking=False, **planted)
    for axis in AXES:
        blocks.shaped(f"floreira_{axis}", f"floreira_{axis}", {"sides": "floreira", "top": "terra_de_vaso", "bottom": "terra_de_vaso"}, **planted)
    line = textures.Canvas("varal")
    line.rectangle(0, 1, 15, 1, palette.BARKS[3])
    for left, shades in ((1, palette.CREAMS), (6, palette.OLD_ROSES), (11, palette.TWILIGHT_BLUES)):
        for row in range(2, 11 + left % 3):
            for column in range(left, left + 4):
                line.put(column, row, shades[3 if (column - left) % 3 else 2])
    line.save()
    for axis in AXES:
        blocks.shaped(f"varal_{axis}", f"varal_{axis}", "varal", blocking=False, transparent=True)
    cask = textures.bark("barril", palette.HONEYS, 0.25)
    for row in (2, 3, 12, 13):
        for column in range(16):
            cask.put(column, row, palette.IRONS[2 + row % 2])
    cask.save()
    textures.log_top("barril_tampa", palette.IRONS, palette.HONEYS).save()
    blocks.shaped("barril", "barril", {"sides": "barril", "top": "barril_tampa", "bottom": "barril_tampa"}, tags=["flammable"])
    textures.thatch("cesto", palette.STRAWS).save()
    fruits = textures.leaves("cesto_frutas", palette.WALNUTS, palette.MUSHROOM_REDS, 14, 0.0)
    fruits.save()
    blocks.shaped("cesto_de_frutas", "cesto", {"sides": "cesto", "top": "cesto_frutas", "bottom": "cesto"}, tags=["flammable", "edible_fruit"])
    ladder = textures.Canvas("escada_de_mao")
    for row in range(16):
        for column in (2, 3, 12, 13):
            ladder.put(column, row, palette.HONEYS[1 + column % 2])
        if row % 4 == 1:
            ladder.rectangle(2, row, 13, row, palette.HONEYS[3])
    ladder.save()
    for direction in DIRECTIONS:
        blocks.shaped(f"escada_de_mao_{direction}", f"escada_de_mao_{direction}", "escada_de_mao", blocking=False, transparent=True)
    comb = textures.bricks("colmeia", palette.HONEYS, palette.GOLDS[1], 4, 4)
    comb.rectangle(6, 9, 9, 11, palette.WALNUTS[0])
    comb.save()
    blocks.shaped("colmeia_de_palha", "barril", {"sides": "colmeia", "top": "palha", "bottom": "tabuas_mel"}, tags=["shelter", "nectar"], particles=[{"effect": "polen", "rate": 0.2, "area": [1.2, 0.8, 1.2]}])
    textures.thatch("ninho", palette.BARKS).save()
    blocks.shaped("ninho", "ninho", "ninho", tags=["shelter"])


def write_lights(blocks: BlockSet) -> None:
    lantern = textures.bordered("lanterna", palette.GOLDS[2:], palette.IRONS[1])
    for index in range(16):
        for column in (5, 10):
            lantern.put(column, index, palette.IRONS[2])
    lantern.save()
    textures.grainy("ferro_escuro", palette.IRONS[:3], 0.8).save()
    warm = [1.0, 0.76, 0.44]
    metal = {"sides": "lanterna", "top": "ferro_escuro", "bottom": "ferro_escuro"}
    blocks.shaped("lanterna", "lanterna", metal, blocking=False, emission=[1.0, 0.7, 0.32], light=light(warm, 3.0, 10.0, 0.35, flicker=0.05))
    blocks.shaped("lanterna_suspensa", "lanterna_suspensa", metal, blocking=False, emission=[1.0, 0.7, 0.32], light=light(warm, 3.0, 10.0, 0.45, flicker=0.05))
    wax = textures.grainy("vela", palette.CREAMS[2:], 0.7)
    for column in range(16):
        wax.put(column, 6, palette.GOLDS[4])
        wax.put(column, 7, palette.GOLDS[3])
        wax.put(column, 10, palette.GOLDS[4])
    wax.save()
    blocks.shaped("velas", "velas", "vela", blocking=False, emission=[0.7, 0.45, 0.2], light=light([1.0, 0.68, 0.34], 1.8, 6.0, 0.6, flicker=0.18))
    paper = textures.cloth("luminaria_de_papel", palette.CREAMS, palette.OLD_ROSES)
    paper.save()
    blocks.shaped("luminaria_de_papel", "luminaria", "luminaria_de_papel", blocking=False, emission=[0.95, 0.7, 0.45], light=light([1.0, 0.8, 0.56], 2.4, 9.0, 0.5))
    cap = textures.grainy("cogumelo_lampada", palette.GLOW_CYANS[1:], 0.9)
    for _ in range(5):
        textures.bloom(cap, cap.integer(1, 13), cap.integer(1, 13), "dot", palette.CREAMS, palette.CREAMS[4])
    cap.save()
    blocks.shaped("cogumelo_lampada", "cogumelo_lampada", "cogumelo_lampada", blocking=False, emission=[0.25, 0.75, 0.68], light=light([0.5, 0.95, 0.86], 2.2, 9.0, 0.65, pulse=0.15), tags=["mushroom"])
    jar = textures.grainy("pote_de_vagalumes", [palette.TWILIGHT_BLUES[1], palette.TWILIGHT_BLUES[2], palette.FOREST_GREENS[2]], 0.6)
    for _ in range(9):
        jar.put(jar.integer(4, 11), jar.integer(6, 14), palette.GOLDS[4])
    jar.save()
    blocks.shaped("pote_de_vagalumes", "pote", {"sides": "pote_de_vagalumes", "top": "tabuas_mel", "bottom": "pote_de_vagalumes"}, blocking=False, emission=[0.55, 0.6, 0.2], light=light([0.85, 1.0, 0.45], 1.8, 7.0, 0.4, pulse=0.35))
    crystal = textures.Canvas("cristal_suave")
    for column, top in ((4, 8), (7, 2), (8, 3), (11, 7), (6, 5), (9, 6)):
        for row in range(top, 16):
            crystal.put(column, row, palette.CRYSTALS[min(1 + (row - top) % 4, 4)])
            crystal.put(column + 1, row, palette.CRYSTALS[2 + (row % 2)])
    crystal.save()
    blocks.cross("cristal_suave", "cristal_suave", emission=[0.5, 0.42, 0.85], light=light([0.76, 0.68, 1.0], 2.2, 9.0, 0.5, pulse=0.2), **needs(SOLID_BELOW))


def write_soils(blocks: BlockSet) -> None:
    textures.grainy("terra_fertil", palette.SOILS[:4], 1.1).save()
    blocks.cube("terra_fertil", "terra_fertil", tags=["soil", "fertile_soil"])
    textures.rubble("musgo_denso", palette.MOSS_GREENS, None, 14).save()
    blocks.cube("musgo_denso", "musgo_denso", tags=["soil", "fertile_soil"], biome_tint={"kind": "grass"})
    litter = textures.leaves("chao_de_folhas", palette.SOILS, palette.AUTUMN_REDS, 9, 0.0)
    for _ in range(9):
        litter.put(litter.integer(0, 15), litter.integer(0, 15), litter.pick(palette.AUTUMN_GOLDS[2:]))
    litter.save()
    side = textures.with_moss(textures.grainy("chao_de_folhas_lado", palette.SOILS[1:], 0.9), palette.AUTUMN_REDS, True, 3)
    side.save()
    blocks.cube("chao_de_folhas", {"top": "chao_de_folhas", "sides": "chao_de_folhas_lado", "bottom": "terra_fertil"}, tags=["soil", "fertile_soil"])
    textures.rubble("trilha_batida", palette.SOILS[1:] + [palette.STRAWS[1]], None, 11).save()
    blocks.cube("trilha_batida", {"top": "trilha_batida", "sides": "terra_fertil", "bottom": "terra_fertil"}, tags=["soil"])
    textures.grainy("lama_do_pantano", palette.MUDS, 0.9).save()
    blocks.cube("lama_do_pantano", "lama_do_pantano", tags=["soil", "fertile_soil"])
    bed = textures.grainy("canteiro", palette.SOILS[:4], 0.8)
    for row in (1, 5, 9, 13):
        for column in range(16):
            bed.put(column, row, palette.SOILS[0])
            bed.put(column, row + 1, palette.SOILS[3])
    bed.save()
    blocks.cube("canteiro", {"top": "canteiro", "sides": "terra_fertil", "bottom": "terra_fertil"}, tags=["soil", "fertile_soil"])
    textures.grainy("grama_nevada", ["#D8E2EA", "#E6EEF3", "#F2F7FA", "#FBFDFE"], 0.8).save()
    textures.with_moss(textures.grainy("grama_nevada_lado", palette.SOILS[1:], 0.9), ["#D8E2EA", "#E6EEF3", "#F2F7FA", "#F7FAFC", "#FBFDFE"], True, 5).save()
    blocks.cube("grama_nevada", {"top": "grama_nevada", "sides": "grama_nevada_lado", "bottom": "terra_fertil"}, tags=["soil"])
    shells = textures.grainy("areia_de_conchas", ["#D9C6A0", "#E5D5B2", "#EFE2C6", "#F6EDD8"], 0.8)
    for _ in range(5):
        textures.bloom(shells, shells.integer(1, 13), shells.integer(1, 13), "dot", palette.OLD_ROSES, palette.CREAMS[4])
    shells.save()
    textures.grainy("areia_clara", ["#D9C6A0", "#E5D5B2", "#EFE2C6", "#F6EDD8"], 0.8).save()
    blocks.cube("areia_de_conchas", {"top": "areia_de_conchas", "sides": "areia_clara", "bottom": "areia_clara"}, tags=["sand"])


def write_dead_wood(blocks: BlockSet) -> None:
    textures.bark("tronco_seco", palette.PALE_BARKS, 0.35).save()
    textures.log_top("tronco_seco_topo", palette.PALE_BARKS, palette.BIRCHES).save()
    textures.with_moss(textures.bark("tronco_musgoso", palette.BARKS), palette.MOSS_GREENS, True, 6).save()
    textures.log_top("tronco_musgoso_topo", palette.MOSS_GREENS, palette.WALNUTS).save()
    blocks.cube("tronco_seco", {"sides": "tronco_seco", "top": "tronco_seco_topo", "bottom": "tronco_seco_topo"}, tags=["dead_log", "flammable"], random_tickers=[stage("tronco_musgoso", 5400.0)])
    textures.leaves("copa_seca", palette.AUTUMN_GOLDS[:2] + palette.STRAWS[:3], None, 0, 0.3).save()
    blocks.cube("copa_seca", "copa_seca", transparent=True, cast_shadows=False, random_tickers=[stage("air", 45.0)], particles=[{"effect": "folhas", "rate": 0.1, "offset": [0, -0.7, 0], "area": [0.9, 0.1, 0.9]}])
    blocks.cube("tronco_musgoso", {"sides": "tronco_musgoso", "top": "tronco_musgoso_topo", "bottom": "tronco_musgoso_topo"}, tags=["dead_log", "shelter"], random_tickers=[stage("air", 10800.0)])


def retag_existing_blocks() -> None:
    tags_by_block: dict[str, list[str]] = {}
    for tag, names in EXISTING_TAGS.items():
        for name in names:
            tags_by_block.setdefault(name, []).append(tag)
    for name, tags in tags_by_block.items():
        changes: dict = {"tags": tags}
        if "flower" in tags:
            changes |= needs(SOIL_BELOW)
            changes["random_tickers"] = [spread(OLD_FLOWER_SPREAD_SECONDS), stage("flor_murcha", OLD_FLOWER_LIFE_SECONDS)]
        if "mushroom" in tags:
            changes |= needs({"any": [SOLID_BELOW]})
            changes["random_tickers"] = [spread(900.0, 3, 3), stage("flor_murcha", 1800.0)]
        merge_into_block(name, changes)
    for style, names in EXISTING_WINDS.items():
        for name in names:
            merge_into_block(name, {"wind": {"style": style}})


def append_block_order(names: list[str], previous_names: set[str]) -> None:
    manifest = read_json("mod.json")
    kept = [name for name in manifest["block_order"] if name not in previous_names or name in names]
    known = set(kept)
    manifest["block_order"] = kept + [name for name in names if name not in known]
    manifest["version"] = "2.0.0"
    write_json("mod.json", manifest)


def write_building_blocks() -> BlockSet:
    blocks = BlockSet()
    write_soils(blocks)
    for wood, shades in WOODS.items():
        write_wood_family(blocks, wood, shades)
    for stone, shades in STONES.items():
        write_stone_family(blocks, stone, shades)
    write_roofs(blocks)
    write_walls(blocks)
    write_furniture(blocks)
    write_lights(blocks)
    write_dead_wood(blocks)
    return blocks
