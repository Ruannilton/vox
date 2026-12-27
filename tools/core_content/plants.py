from dataclasses import dataclass, field

import palette
import textures
from blocks import (
    SAND_BELOW, SOIL_BELOW, SOLID_ABOVE, SOLID_BELOW, BlockSet, growth, light, needs, spread, stage,
)
from flora_names import *
from output import read_json, write_json

GLOWING = {"emission": [0.3, 0.8, 0.75], "light": light([0.55, 0.95, 0.9], 0.9, 4.0, 0.5, pulse=0.25)}
MOONLIGHT = {"emission": [0.55, 0.6, 0.85]}
WATER_DEPTH_ONE = {"min": 1, "max": 1}


@dataclass
class Plant:
    name: str
    biomes: list[str]
    density: float
    tags: list[str]
    texture: textures.Canvas | None = None
    mesh: str | None = None
    ground: dict = field(default_factory=lambda: SOIL_BELOW)
    soil: list[str] = field(default_factory=lambda: ["#soil"])
    spread_seconds: float = 900.0
    life_seconds: float = 3900.0
    neighbors: int = 4
    group: tuple[int, int, float] = (10, 40, 0.05)
    extra: dict = field(default_factory=dict)
    vegetation: dict = field(default_factory=dict)


def new_plants() -> list[Plant]:
    flower = ["flower", "nectar"]
    greens, fresh, forest = palette.MOSS_GREENS, palette.FRESH_GREENS, palette.FOREST_GREENS
    shore = {"water_distance": {"max": 4}, "priority": 30}
    return [
        Plant("lavanda", [LAVANDA, POMAR, PRADO], 0.3, flower, textures.spikes("plants/lavanda", palette.LAVENDERS, greens, [(3, 4), (7, 2), (11, 4), (14, 6)], 7), group=(22, 44, 0.02)),
        Plant("urze", [LAVANDA, SERRA, PINHAL], 0.22, flower, textures.spikes("plants/urze", palette.OLD_ROSES, greens, [(2, 7), (5, 5), (8, 6), (11, 4), (14, 7)], 6), group=(16, 40, 0.03)),
        Plant("campanula", [ANTIGO, FADAS, BETULAS], 0.16, flower, textures.flower("plants/campanula", "bell", palette.TWILIGHT_BLUES, palette.GOLDS[3], fresh, [(4, 6), (9, 3), (13, 7)]), group=(14, 44, 0.04)),
        Plant("dedaleira", [ANTIGO, CEREJEIRAS, SERRA], 0.08, flower, textures.spikes("plants/dedaleira", palette.BLOSSOMS, forest, [(5, 2), (11, 4)], 9)),
        Plant("trevo", [PRADO, POMAR, FADAS, BETULAS], 0.14, ["edible_grass", "nectar"], textures.flat_patch("plants/trevo", fresh, 0.52, palette.CREAMS, 4), mesh="rasteira", neighbors=8, group=(12, 28, 0.03)),
        Plant("iris", [PANTANO, CEREJEIRAS, PRADO, ANTIGO], 0.3, flower, textures.flower("plants/iris", "cup", palette.LAVENDERS, palette.GOLDS[3], fresh, [(4, 5), (10, 3)]), vegetation=shore),
        Plant("hera", [ANTIGO, SERRA, CEREJEIRAS], 0.06, ["vine"], textures.flat_patch("plants/hera", forest, 0.6), mesh="rasteira", neighbors=8),
        Plant("musgo_rasteiro", [ANTIGO, SERRA, PANTANO, COGUMELOS, PINHAL], 0.2, ["edible_grass"], textures.flat_patch("plants/musgo_rasteiro", greens, 0.62), mesh="rasteira", ground=SOLID_BELOW, neighbors=9, group=(12, 30, 0.05)),
        Plant("cogumelo_luminoso", [COGUMELOS, FADAS, PANTANO], 0.05, ["mushroom"], textures.mushroom("plants/cogumelo_luminoso", palette.GLOW_CYANS, palette.CREAMS, [(4, 9, 3), (10, 6, 4)], True), neighbors=3, life_seconds=1800.0, extra=GLOWING),
        Plant("cogumelo_mel", [OUTONAL, COGUMELOS, ANTIGO, PINHAL], 0.06, ["mushroom"], textures.mushroom("plants/cogumelo_mel", palette.HONEYS, palette.CREAMS, [(3, 9, 2), (7, 6, 3), (12, 10, 2)], False), neighbors=3, life_seconds=1800.0),
        Plant("cogumelo_lilas", [COGUMELOS, FADAS, CEREJEIRAS], 0.05, ["mushroom"], textures.mushroom("plants/cogumelo_lilas", palette.LAVENDERS, palette.CREAMS, [(6, 7, 4), (12, 11, 2)], True), neighbors=3, life_seconds=1800.0),
        Plant("amoreira", [ANTIGO, POMAR, OUTONAL, PINHAL], 0.03, ["shrub"], textures.shrub("plants/amoreira", forest, None, 0), spread_seconds=1800.0, life_seconds=14400.0, extra={"grows_into": "amoreira_com_frutos"}),
        Plant("mirtilo", [PINHAL, SERRA, LAVANDA, VALE], 0.03, ["shrub"], textures.shrub("plants/mirtilo", palette.TWILIGHT_BLUES[:1] + forest[1:], None, 0, 10), spread_seconds=1800.0, life_seconds=14400.0, extra={"grows_into": "mirtilo_com_frutos"}),
        Plant("flor_da_lua", [FADAS, ANTIGO, COGUMELOS], 0.03, flower, textures.flower("plants/flor_da_lua", "ball", ["#7D86B5", "#9BA5CF", "#BDC7E6", "#DEE5F7", "#F9FBFF"], palette.GOLDS[4], forest, [(5, 6), (11, 4)]), extra=MOONLIGHT),
        Plant("samambaia_dourada", [OUTONAL, SAVANA], 0.12, ["edible_grass"], textures.tuft("plants/samambaia_dourada", palette.AUTUMN_GOLDS, 13, 8)),
        Plant("capim_dourado", [SAVANA, OUTONAL], 0.4, ["edible_grass"], textures.tuft("plants/capim_dourado", palette.STRAWS, 14, 11), neighbors=9, group=(26, 34, 0.12)),
        Plant("capim_do_mar", [PRAIA], 0.2, ["edible_grass"], textures.tuft("plants/capim_do_mar", ["#5E6B4A", "#7A875E", "#9AA578", "#BCC39A", "#DADDBF"], 13, 8), ground=SAND_BELOW, soil=["#sand"], neighbors=5),
        Plant("cravo_do_mar", [PRAIA], 0.08, flower, textures.flower("plants/cravo_do_mar", "ball", palette.OLD_ROSES, palette.CREAMS[4], greens, [(4, 9), (9, 7), (13, 10)]), ground=SAND_BELOW, soil=["#sand"]),
        Plant("convolvulo_da_praia", [PRAIA], 0.07, flower, textures.flat_patch("plants/convolvulo_da_praia", greens, 0.42, palette.BLOSSOMS, 5), mesh="rasteira", ground=SAND_BELOW, soil=["#sand"]),
        Plant("aveia_da_praia", [PRAIA], 0.1, ["edible_grass"], textures.tuft("plants/aveia_da_praia", palette.STRAWS, 15, 7, palette.HONEYS[3:]), ground=SAND_BELOW, soil=["#sand"]),
        Plant("flor_do_deserto", [DESERTO], 0.12, flower, textures.flower("plants/flor_do_deserto", "daisy", palette.OLD_ROSES, palette.GOLDS[3], greens, [(4, 9), (11, 7)]), ground=SAND_BELOW, soil=["#sand"], group=(18, 48, 0.02)),
        Plant("papoula_do_deserto", [DESERTO, SAVANA], 0.1, flower, textures.flower("plants/papoula_do_deserto", "cup", palette.GOLDS, palette.CLAY_REDS[2], greens, [(5, 7), (12, 9)]), ground={"any": [SOIL_BELOW, SAND_BELOW]}, soil=["#sand", "#soil"], group=(18, 48, 0.02)),
        Plant("agave", [DESERTO], 0.02, ["shrub"], textures.tuft("plants/agave", ["#3F5F57", "#557A6E", "#729788", "#96B5A4", "#BFD3C4"], 11, 6), ground=SAND_BELOW, soil=["#sand"], life_seconds=14400.0, spread_seconds=2400.0),
        Plant("salvia_do_deserto", [DESERTO, SAVANA], 0.06, ["shrub", "nectar"], textures.shrub("plants/salvia_do_deserto", ["#4F5B4B", "#66745F", "#84927A", "#A5B099", "#C6CDB8"], palette.LAVENDERS, 5, 11), ground={"any": [SOIL_BELOW, SAND_BELOW]}, soil=["#sand", "#soil"], life_seconds=14400.0),
        Plant("edelvais", [SERRA, VALE], 0.08, flower, textures.flower("plants/edelvais", "daisy", ["#A9AEA6", "#C5C9C0", "#DDE0D8", "#EDEFE9", "#FBFBF7"], palette.GOLDS[3], greens, [(4, 9), (10, 8)])),
        Plant("genciana", [SERRA, VALE, PINHAL], 0.07, flower, textures.flower("plants/genciana", "cup", palette.TWILIGHT_BLUES, palette.CREAMS[4], forest, [(5, 9), (11, 7)])),
        Plant("floco_da_neve", [VALE, PINHAL], 0.12, flower, textures.flower("plants/floco_da_neve", "bell", ["#A9BBC4", "#C6D3DA", "#DDE7EB", "#F0F5F7", "#FFFFFF"], palette.GOLDS[3], fresh, [(4, 8), (8, 5), (12, 8)])),
        Plant("rosa_de_inverno", [VALE], 0.04, flower, textures.shrub("plants/rosa_de_inverno", forest, palette.OLD_ROSES, 6), life_seconds=14400.0),
        Plant("capim_gelado", [VALE], 0.2, ["edible_grass"], textures.tuft("plants/capim_gelado", ["#7E97A3", "#9FB4BD", "#BFD0D6", "#DCE7EA", "#F4F9FA"], 9, 8), neighbors=7),
        Plant("taboa", [PANTANO, PRADO, ANTIGO, OUTONAL], 0.3, ["aquatic_plant"], textures.tuft("plants/taboa", greens, 15, 6, palette.WALNUTS[2:4]), vegetation=shore),
        Plant("violeta", [BETULAS, ANTIGO, CEREJEIRAS, FADAS], 0.14, flower, textures.flower("plants/violeta", "daisy", palette.LAVENDERS, palette.GOLDS[4], fresh, [(3, 10), (8, 9), (13, 11)])),
        Plant("primula", [BETULAS, PRADO, POMAR], 0.12, flower, textures.flower("plants/primula", "daisy", palette.GOLDS, palette.HONEYS[2], fresh, [(4, 9), (9, 7), (13, 10)])),
        Plant("folhas_caidas", [OUTONAL, ANTIGO, BETULAS], 0.24, ["litter"], textures.flat_patch("plants/folhas_caidas", palette.AUTUMN_REDS, 0.42, palette.AUTUMN_GOLDS, 6), mesh="rasteira", ground=SOLID_BELOW, spread_seconds=0.0, life_seconds=0.0, group=(20, 30, 0.1)),
        Plant("petalas_caidas", [CEREJEIRAS, FADAS], 0.28, ["litter"], textures.flat_patch("plants/petalas_caidas", palette.BLOSSOMS, 0.4), mesh="rasteira", ground=SOLID_BELOW, spread_seconds=0.0, life_seconds=0.0, group=(20, 28, 0.1)),
        Plant("gravetos", [ANTIGO, PINHAL, OUTONAL, BETULAS, PANTANO], 0.03, ["litter"], textures.flat_patch("plants/gravetos", palette.BARKS, 0.3), mesh="rasteira", ground=SOLID_BELOW, spread_seconds=0.0, life_seconds=0.0),
        Plant("seixos", [SERRA, PRAIA, LAVANDA, SAVANA], 0.03, ["litter"], textures.flat_patch("plants/seixos", palette.STONE_GREYS, 0.3), mesh="rasteira", ground=SOLID_BELOW, soil=["#soil", "#sand"], spread_seconds=0.0, life_seconds=0.0),
        Plant("conchas", [PRAIA], 0.05, ["litter"], textures.flat_patch("plants/conchas", palette.CREAMS, 0.12, palette.OLD_ROSES, 5), mesh="rasteira", ground=SOLID_BELOW, soil=["#sand"], spread_seconds=0.0, life_seconds=0.0),
        Plant("alga_marinha", [MAR], 0.35, ["aquatic_plant", "edible_grass"], textures.tuft("plants/alga_marinha", ["#1F4A3D", "#2D6650", "#458768", "#6BA783", "#9CC9A5"], 14, 9), soil=["gravel", "sand", "areia_de_conchas"], ground=SOLID_BELOW, spread_seconds=0.0, life_seconds=0.0, vegetation={"water_depth": {"min": 2, "max": 26}}, group=(24, 40, 0.05)),
        Plant("anemona_rosa", [MAR], 0.04, ["aquatic_plant"], textures.shrub("plants/anemona_rosa", palette.OLD_ROSES, palette.BLOSSOMS, 6, 10), soil=["gravel", "sand"], ground=SOLID_BELOW, spread_seconds=0.0, life_seconds=0.0, vegetation={"water_depth": {"min": 3, "max": 30}}),
        Plant("nenufar", [PANTANO, PRADO, CEREJEIRAS, ANTIGO, FADAS], 0.3, ["aquatic_plant"], textures.lily_pad("plants/nenufar", False), mesh="nenufar", soil=[], ground=SOLID_BELOW, spread_seconds=0.0, life_seconds=0.0, vegetation={"water_depth": WATER_DEPTH_ONE}),
        Plant("nenufar_florido", [PANTANO, CEREJEIRAS, FADAS], 0.12, ["aquatic_plant", "flower", "nectar"], textures.lily_pad("plants/nenufar_florido", True), mesh="nenufar", soil=[], ground=SOLID_BELOW, spread_seconds=0.0, life_seconds=0.0, vegetation={"water_depth": WATER_DEPTH_ONE}),
    ]


EXISTING_PLANT_BIOMES = {
    "azure_bluet": [PRADO, POMAR, BETULAS], "blue_orchid": [PANTANO, FADAS], "bush": [PRADO, POMAR, ANTIGO, SAVANA, OUTONAL],
    "brown_mushroom": [ANTIGO, COGUMELOS, PANTANO, OUTONAL], "red_mushroom": [ANTIGO, COGUMELOS, BETULAS],
    "cana": [PRADO, ANTIGO, DESERTO, PANTANO, SAVANA, POMAR, BETULAS, OUTONAL], "cornflower": [PRADO, POMAR, LAVANDA],
    "dandelion": [PRADO, POMAR, BETULAS], "dead_bush": [DESERTO, SAVANA], "fern": [ANTIGO, PINHAL, CEREJEIRAS, SERRA, OUTONAL, COGUMELOS],
    "lily_of_the_valley": [ANTIGO, FADAS, BETULAS], "oxeye_daisy": [PRADO, POMAR, LAVANDA], "poppy": [PRADO, POMAR, SAVANA],
    "short_dry_grass": [SAVANA, DESERTO, LAVANDA], "short_grass": [*MILD, PANTANO, SERRA, PINHAL], "cacto": [DESERTO],
    "brain_coral": [MAR], "bubble_coral": [MAR], "fire_coral": [MAR], "horn_coral": [MAR], "tube_coral": [MAR], "kelp": [MAR],
}
ANY_SOIL = ["#soil"]
SOIL_OR_SAND = ["#soil", "#sand"]
EXISTING_PLANT_SOILS = {
    **dict.fromkeys(("azure_bluet", "blue_orchid", "bush", "brown_mushroom", "red_mushroom", "cornflower", "dandelion", "fern", "lily_of_the_valley", "oxeye_daisy", "poppy", "short_grass"), ANY_SOIL),
    **dict.fromkeys(("dead_bush", "short_dry_grass"), SOIL_OR_SAND),
}
FORGOTTEN_FLOWERS = {
    "lilac": ([BETULAS, ANTIGO, FADAS], 0.03), "peony": ([CEREJEIRAS, PRADO], 0.05), "rose_bush": ([ANTIGO, POMAR, CEREJEIRAS], 0.03),
    "sunflower": ([PRADO, POMAR, SAVANA], 0.04), "red_tulip": ([PRADO, POMAR], 0.07), "orange_tulip": ([PRADO, OUTONAL], 0.06),
    "pink_tulip": ([PRADO, CEREJEIRAS], 0.07), "white_tulip": ([PRADO, BETULAS], 0.06), "allium": ([PRADO, LAVANDA], 0.07),
    "large_fern": ([ANTIGO, PINHAL, COGUMELOS], 0.08), "torchflower": ([FADAS, SAVANA], 0.02), "tall_grass": ([PRADO, SAVANA, POMAR], 0.1),
}
CROPS = {
    "trigo": (palette.STRAWS, "ear", 13), "cenoura": (palette.CLAY_REDS, "dot", 8), "abobora": (palette.AUTUMN_GOLDS, "ball", 9),
    "repolho": (palette.FRESH_GREENS, "ball", 7), "morango": (palette.MUSHROOM_REDS, "dot", 7), "ervas": (palette.LAVENDERS, "ear", 10),
}
CROP_STAGES = 4


def write_plant_block(blocks: BlockSet, plant: Plant) -> None:
    plant.texture.save()
    extra = dict(plant.extra)
    fruiting = extra.pop("grows_into", None)
    tickers = []
    if plant.spread_seconds:
        tickers.append(spread(plant.spread_seconds, 3, plant.neighbors))
    if plant.life_seconds:
        tickers.append(stage("flor_murcha", plant.life_seconds))
    if fruiting:
        tickers += growth(fruiting, 900.0)
    fields = {"tags": plant.tags, **needs(plant.ground), **extra}
    if tickers:
        fields["random_tickers"] = tickers
    texture = plant.texture.name
    if "edible_grass" in plant.tags and plant.name in ("trevo", "musgo_rasteiro"):
        fields["biome_tint"] = {"kind": "grass"}
    if plant.mesh:
        blocks.shaped(plant.name, plant.mesh, texture, blocking=False, transparent=True, cast_shadows=False, **fields)
    else:
        blocks.cross(plant.name, texture, **fields)


def write_plant_vegetation(plant: Plant) -> None:
    radius, distance, outside = plant.group
    entry = {
        "name": plant.name, "block": plant.name, "tags": ["rasteira"], "biomes": plant.biomes, "density": plant.density,
        "group": {"radius": radius, "distance": distance, "outside": outside},
    }
    if plant.soil:
        entry["soil"] = plant.soil
    write_json(f"vegetation/{plant.name}.json", entry | plant.vegetation)


def write_fruit_shrubs(blocks: BlockSet) -> None:
    for name, fruit in (("amoreira", palette.LAVENDERS), ("mirtilo", palette.TWILIGHT_BLUES)):
        texture = textures.shrub(f"plants/{name}_com_frutos", palette.FOREST_GREENS, fruit, 9, 13 if name == "amoreira" else 10)
        texture.save()
        blocks.cross(f"{name}_com_frutos", texture.name, tags=["shrub", "edible_fruit"], random_tickers=[stage(name, 2700.0)], **needs(SOIL_BELOW))


def write_crops(blocks: BlockSet) -> None:
    for crop, (fruit, shape, height) in CROPS.items():
        for index in range(1, CROP_STAGES + 1):
            ripe = index == CROP_STAGES
            texture = textures.crop_rows(f"plants/{crop}_{index}", palette.FRESH_GREENS, max(3, height * index // CROP_STAGES), fruit if ripe else None, shape)
            texture.save()
            fields = {"tags": ["crop"] + (["edible_fruit"] if ripe else [])}
            if not ripe:
                fields["random_tickers"] = growth(f"{crop}_{index + 1}", 160.0)
            blocks.shaped(f"{crop}_{index}", "cultivo", texture.name, blocking=False, transparent=True, cast_shadows=False, **fields, **needs(SOIL_BELOW))


def write_shared_plants(blocks: BlockSet) -> None:
    textures.tuft("plants/flor_murcha", palette.BARKS[1:] + palette.STRAWS[:1], 9, 6).save()
    blocks.cross("flor_murcha", "plants/flor_murcha", tags=["litter"], random_tickers=[stage("air", 240.0)], **needs(SOLID_BELOW))
    sprout = textures.Canvas("plants/broto")
    for column in (4, 8, 12):
        textures.stem(sprout, column, 11, palette.FRESH_GREENS)
        textures.leaf_pair(sprout, column, 13, 2, palette.FRESH_GREENS)
    sprout.save()
    textures.hanging("plants/glicinia", palette.FOREST_GREENS, palette.LAVENDERS).save()
    textures.hanging("plants/barba_de_velho", palette.MOSS_GREENS).save()
    textures.hanging("plants/roseira_trepadeira", palette.FOREST_GREENS, palette.OLD_ROSES).save()
    held = {"any": [SOLID_ABOVE, {"block_at_offset": [0, 1, 0], "tag": "vine"}, {"block_at_offset": [0, 1, 0], "tag": "leaves"}]}
    for name, tags in (("glicinia", ["vine", "nectar"]), ("barba_de_velho", ["vine"]), ("roseira_trepadeira", ["vine", "nectar", "flower"])):
        blocks.cross(name, f"plants/{name}", tags=tags, **needs(held))


def write_sprouts(blocks: BlockSet, plants: list[Plant]) -> None:
    for plant in plants:
        if "flower" in plant.tags and plant.spread_seconds and not plant.mesh:
            blocks.cross(f"broto_{plant.name}", "plants/broto", tags=["sprout"], random_tickers=growth(plant.name, 270.0), **needs(plant.ground))


def update_existing_vegetation() -> None:
    for name, biomes in EXISTING_PLANT_BIOMES.items():
        entry = read_json(f"vegetation/{name}.json")
        entry["biomes"] = biomes
        entry.pop("altitude", None)
        entry["soil"] = EXISTING_PLANT_SOILS.get(name, entry.get("soil", []))
        if not entry["soil"]:
            entry.pop("soil")
        write_json(f"vegetation/{name}.json", entry)
    for name, (biomes, density) in FORGOTTEN_FLOWERS.items():
        write_json(f"vegetation/{name}.json", {
            "name": name, "block": name, "tags": ["rasteira"], "biomes": biomes, "density": density, "soil": ["#soil"],
            "group": {"radius": 9, "distance": 46, "outside": 0.02},
        })


def write_plants(blocks: BlockSet) -> None:
    plants = new_plants()
    write_shared_plants(blocks)
    for plant in plants:
        write_plant_block(blocks, plant)
        write_plant_vegetation(plant)
    write_sprouts(blocks, plants)
    write_fruit_shrubs(blocks)
    write_crops(blocks)
    update_existing_vegetation()
