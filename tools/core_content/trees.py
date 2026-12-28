from dataclasses import dataclass, field

import palette
import textures
from blocks import FERTILE_BELOW, SAND_BELOW, SOIL_BELOW, SOLID_BELOW, BlockSet, light, needs, stage
from flora_names import *
from output import merge_into_block, read_json, write_json

BROADLEAF, CONIFER, WILLOW, ACACIA, BIRCH, WINDSWEPT, PALM, GNARLED, MUSHROOM, BAOBAB, MOTHER_OAK, POPLAR = range(12)
SAPLING_SECONDS = 1800.0
SAPLING_LIFE_SECONDS = 9000.0
SEED_SECONDS = 3600.0
MAXIMUM_REACH = 15


@dataclass
class Tree:
    name: str
    biomes: list[str]
    density: float
    spacing: int
    sapling: str
    params: dict | None = None
    blocks: dict[str, str] = field(default_factory=dict)
    sapling_colors: tuple = (palette.FRESH_GREENS, palette.BARKS, None)
    on_sand: bool = False
    seed_seconds: float = SEED_SECONDS
    group: tuple[int, int, float] | None = (40, 120, 0.12)
    ages: bool = False
    slope: float = 1.6


def shape(style: int, height: tuple[int, int], leaves: int, radius: tuple[int, int] = (1, 1), branches: tuple[int, int] = (3, 6), reach: int = 10, **extra) -> dict:
    return {
        "tree_style": style, "min_height": height[0], "max_height": height[1], "leaf_cluster_radius": leaves,
        "min_trunk_radius": radius[0], "max_trunk_radius": radius[1], "min_branches": branches[0], "max_branches": branches[1],
        "max_offset_xz": reach, "max_offset_y": min(height[1] + 8, 34), **extra,
    }


NEW_TREES = [
    Tree("cerejeira", [CEREJEIRAS, FADAS], 0.007, 9, "cherry_sapling", shape(BROADLEAF, (6, 11), 3, (1, 2), (4, 7), 11, canopy_start_frac=0.4, sub_branch_chance=0.5, root_chance=0.3), {"log": "tronco_cerejeira", "leaves": "folhas_cerejeira"}, ages=True),
    Tree("cerejeira_chorona", [CEREJEIRAS], 0.002, 14, "muda_cerejeira_chorona", shape(WILLOW, (8, 12), 3, (1, 2), (5, 8), 13, canopy_start_frac=0.55, root_chance=0.4, vine_length=5, vine_chance=0.4), {"log": "tronco_cerejeira", "leaves": "folhas_cerejeira"}, (palette.BLOSSOMS, palette.CHERRIES, None)),
    Tree("alamo_amarelo", [OUTONAL], 0.006, 7, "poplar_sapling", shape(POPLAR, (13, 21), 3, reach=6, canopy_start_frac=0.2), {"log": "poplar_log", "leaves": "yellow_poplar_leaves"}, ages=True),
    Tree("alamo_laranja", [OUTONAL], 0.006, 7, "muda_alamo_laranja", shape(POPLAR, (12, 19), 3, reach=6, canopy_start_frac=0.2), {"log": "poplar_log", "leaves": "orange_poplar_leaves"}, (palette.AUTUMN_REDS, palette.BARKS, None)),
    Tree("alamo_vermelho", [OUTONAL], 0.004, 8, "muda_alamo_vermelho", shape(BROADLEAF, (8, 13), 3, (1, 2), (4, 6), 11, canopy_start_frac=0.4), {"log": "poplar_log", "leaves": "red_poplar_leaves"}, (palette.AUTUMN_REDS[:1] + palette.AUTUMN_REDS[:4], palette.BARKS, None)),
    Tree("macieira", [POMAR, PRADO], 0.004, 10, "muda_macieira", shape(BROADLEAF, (5, 7), 3, (1, 1), (3, 5), 8, canopy_start_frac=0.45, accent_chance=0.12), {"log": "tronco_macieira", "leaves": "folhas_macieira", "accent": "galho_macieira_com_frutos"}, (palette.FRESH_GREENS, palette.BARKS, palette.MUSHROOM_REDS), ages=True),
    Tree("azaleia", [CEREJEIRAS, FADAS, ANTIGO], 0.002, 9, "muda_azaleia", shape(BROADLEAF, (4, 5), 2, (1, 1), (2, 4), 7, canopy_start_frac=0.4, accent_chance=0.4), {"log": "oak_log", "leaves": "azalea_leaves", "accent": "flowering_azalea_leaves"}, (palette.FOREST_GREENS, palette.BARKS, palette.BLOSSOMS)),
    Tree("carvalho_palido", [FADAS, BETULAS], 0.0015, 14, "pale_oak_sapling", shape(BROADLEAF, (10, 15), 3, (2, 2), (5, 8), 13, canopy_start_frac=0.42, vine_length=4, root_chance=0.8), {"log": "pale_oak_log", "leaves": "pale_oak_leaves"}),
    Tree("carvalho_mae", [ANTIGO], 0.00012, 32, "muda_carvalho_mae", shape(MOTHER_OAK, (20, 25), 5, (3, 3), (9, 12), 15, canopy_start_frac=0.42, vine_length=6, vine_chance=0.12, use_vine_block=1, accent_chance=0.015), {"log": "tronco_mae", "leaves": "folhas_mae", "vines": "barba_de_velho", "accent": "folhas_mae_luminosas"}, (palette.FOREST_GREENS, palette.WALNUTS, palette.GOLDS), seed_seconds=7200.0, group=None, slope=1.0),
    Tree("baoba", [SAVANA], 0.0006, 26, "muda_baoba", shape(BAOBAB, (9, 14), 3, (3, 3), (5, 8), 14), {"log": "tronco_baoba", "leaves": "folhas_baoba"}, (palette.MOSS_GREENS, palette.CLAY_REDS, None), group=None),
    Tree("abeto_nevado", [VALE, PINHAL], 0.005, 9, "muda_abeto_nevado", shape(CONIFER, (12, 20), 4, (1, 2), (3, 6), 9, canopy_start_frac=0.2, root_chance=0.3, tier_spacing=2.8), {"log": "spruce_log", "leaves": "folhas_abeto_nevado"}, (["#6F8C86", "#94ACA6", "#BBCDCA", "#DCE8E8", "#F6FAFB"], palette.BARKS, None), ages=True),
    Tree("cogumelo_gigante_vermelho", [COGUMELOS], 0.004, 10, "muda_cogumelo_vermelho", shape(MUSHROOM, (6, 12), 4, (1, 1), reach=8, canopy_start_frac=0.45), {"log": "haste_de_cogumelo", "leaves": "chapeu_vermelho"}, (palette.MUSHROOM_REDS, palette.CREAMS, None)),
    Tree("cogumelo_gigante_marrom", [COGUMELOS], 0.004, 11, "muda_cogumelo_marrom", shape(MUSHROOM, (5, 9), 5, (1, 2), reach=9, canopy_start_frac=0.25), {"log": "haste_de_cogumelo", "leaves": "chapeu_marrom"}, (palette.MUSHROOM_BROWNS, palette.CREAMS, None)),
    Tree("cogumelo_gigante_luminoso", [COGUMELOS, FADAS], 0.0012, 16, "muda_cogumelo_luminoso", shape(MUSHROOM, (9, 15), 4, (1, 1), reach=8, canopy_start_frac=0.5), {"log": "haste_de_cogumelo", "leaves": "chapeu_luminoso"}, (palette.GLOW_CYANS, palette.CREAMS, None)),
]
EXISTING_TREES = [
    Tree("bushy_oak", [PRADO, ANTIGO, POMAR], 0.005, 10, "oak_sapling", ages=True),
    Tree("procedural_tree", [ANTIGO, PRADO], 0.006, 11, "muda_carvalho"),
    Tree("ancient_oak", [ANTIGO], 0.0008, 28, "muda_carvalho_antigo", group=None, seed_seconds=5400.0),
    Tree("slender_birch", [BETULAS], 0.009, 7, "birch_sapling", ages=True),
    Tree("spruce_pine", [PINHAL], 0.008, 9, "spruce_sapling", ages=True),
    Tree("tall_taiga_pine", [PINHAL, SERRA], 0.003, 12, "muda_pinheiro_alto"),
    Tree("alpine_windswept", [SERRA, VALE], 0.0015, 16, "muda_pinheiro_do_vento", slope=2.5),
    Tree("savanna_acacia", [SAVANA], 0.002, 15, "acacia_sapling"),
    Tree("desert_scrub_tree", [DESERTO, SAVANA], 0.0008, 20, "muda_arbusto_seco", on_sand=True),
    Tree("dead_gnarled_tree", [PANTANO, DESERTO, LAVANDA], 0.0005, 22, "muda_retorcida", on_sand=True, group=None),
    Tree("oasis_palm", [PRAIA, DESERTO], 0.004, 9, "muda_palmeira", on_sand=True),
    Tree("swamp_willow", [PANTANO], 0.003, 13, "muda_salgueiro"),
    Tree("swamp_mangrove", [PANTANO], 0.002, 14, "muda_mangue"),
]


def rounded_extents(params: dict) -> list[int]:
    side = int(params["max_offset_xz"]) * 2 + 1
    return [side, int(params["max_offset_y"]) + 5, side]


def aged_params(params: dict, factor: float) -> dict:
    aged = dict(params)
    for key in ("min_height", "max_height"):
        aged[key] = float(min(max(round(params[key] * factor), 4), 30))
    aged["leaf_cluster_radius"] = float(min(max(round(params["leaf_cluster_radius"] * (0.75 if factor < 1 else 1.25)), 2), 6))
    aged["max_offset_y"] = float(min(aged["max_height"] + 8, 34))
    aged["max_offset_xz"] = float(min(params["max_offset_xz"] + (2 if factor > 1 else 0), MAXIMUM_REACH))
    if factor > 1:
        aged["max_trunk_radius"] = float(min(params.get("max_trunk_radius", 1) + 1, 3))
        aged["min_trunk_radius"] = float(min(params.get("min_trunk_radius", 1) + 1, 3))
        aged["root_chance"] = 1.0
    return aged


def structure_of(tree: Tree) -> dict:
    if tree.params is None:
        structure = read_json(f"structures/{tree.name}.json")
    else:
        structure = {
            "name": tree.name, "kind": "procedural", "handler": "procedural_tree", "random_yaw": True, "events": [],
            "anchor_offset": [0, 0, 0], "palette": {key: f"core:{block}" for key, block in tree.blocks.items()},
            "params": {key: float(value) for key, value in tree.params.items()},
        }
    structure["tags"] = ["tree"]
    structure["max_extents"] = rounded_extents(structure["params"]) if tree.params else structure["max_extents"]
    structure["random_tickers"] = [{
        "ticker": "vox:structure_seed_dispersal", "sapling_block": f"core:{tree.sapling}",
        "min_radius": 6, "max_radius": 15, "min_spacing_tag": "tree", "mean_interval_seconds": tree.seed_seconds,
    }]
    return structure


def write_age_variants(structure: dict) -> list[tuple[str, float]]:
    variants = []
    for suffix, factor, share in (("jovem", 0.6, 0.45), ("ancia", 1.3, 0.12)):
        name = f"{structure['name']}_{suffix}"
        params = aged_params(structure["params"], factor)
        write_json(f"structures/{name}.json", structure | {"name": name, "params": params, "max_extents": rounded_extents(params)})
        variants.append((name, share))
    return variants


def write_tree_vegetation(tree: Tree, structure_name: str, share: float) -> None:
    entry = {
        "name": structure_name, "structure": structure_name, "tags": ["arvore"], "biomes": tree.biomes,
        "density": round(tree.density * share, 6), "spacing": tree.spacing, "soil": ["#soil", "#sand"] if tree.on_sand else ["#soil"],
        "slope": {"max": tree.slope}, "avoid": [{"tag": "arvore", "radius": min(tree.spacing, 14)}],
    }
    if tree.group:
        radius, distance, outside = tree.group
        entry["group"] = {"radius": radius, "distance": distance, "outside": outside}
    if tree.spacing >= 26:
        entry["priority"] = 200
    write_json(f"vegetation/{structure_name}.json", entry)


def write_sapling(blocks: BlockSet, tree: Tree) -> None:
    ground = {"any": [SOIL_BELOW, SAND_BELOW]} if tree.on_sand else SOIL_BELOW
    grow = {"ticker": "vox:sapling_growth", "structure": f"core:{tree.name}", "replaceable_tag": "leaves"}
    tickers = [
        grow | {"mean_interval_seconds": SAPLING_SECONDS},
        grow | {"mean_interval_seconds": SAPLING_SECONDS * 3, "condition": FERTILE_BELOW},
        stage("flor_murcha", SAPLING_LIFE_SECONDS),
    ]
    if not tree.sapling.startswith("muda_"):
        merge_into_block(tree.sapling, {"tags": ["sapling"], "random_tickers": tickers, **needs(ground)})
        return
    greens, trunk, accents = tree.sapling_colors
    textures.sapling(f"plants/{tree.sapling}", greens, trunk, accents).save()
    blocks.cross(tree.sapling, f"plants/{tree.sapling}", tags=["sapling"], random_tickers=tickers, **needs(ground))


def write_log(blocks: BlockSet, name: str, bark: list[str], wood: list[str]) -> None:
    textures.bark(name, bark).save()
    textures.log_top(f"{name}_topo", bark, wood).save()
    blocks.cube(name, {"sides": name, "top": f"{name}_topo", "bottom": f"{name}_topo"}, tags=["log", "flammable"])


def write_leaves(blocks: BlockSet, name: str, shades: list[str], accents: list[str] | None = None, count: int = 0, tags: tuple = (), **fields) -> None:
    textures.leaves(name, shades, accents, count).save()
    blocks.cube(name, name, transparent=True, cast_shadows=False, tags=["leaves", *tags], **fields)


def falling(effect: str, rate: float) -> list[dict]:
    return [{"effect": effect, "rate": rate, "offset": [0, -0.7, 0], "area": [0.9, 0.1, 0.9]}]


def write_tree_blocks(blocks: BlockSet) -> None:
    write_log(blocks, "tronco_cerejeira", palette.CHERRIES[:1] + palette.WALNUTS[1:], palette.CHERRIES)
    write_log(blocks, "tronco_macieira", palette.BARKS, palette.HONEYS)
    write_log(blocks, "tronco_mae", palette.WALNUTS, palette.HONEYS)
    write_log(blocks, "tronco_baoba", ["#6B5648", "#806A5A", "#96806E", "#AC9684", "#C3AF9D"], palette.BIRCHES)
    write_leaves(blocks, "folhas_cerejeira", palette.BLOSSOMS, tags=("nectar",), particles=falling("petalas", 0.06))
    write_leaves(blocks, "folhas_macieira", palette.FRESH_GREENS)
    write_leaves(blocks, "folhas_mae", palette.MOSS_GREENS, particles=falling("folhas", 0.012))
    write_leaves(blocks, "folhas_mae_luminosas", palette.MOSS_GREENS, palette.GOLDS, 7, emission=[0.7, 0.6, 0.25], light=light([1.0, 0.88, 0.5], 1.0, 6.0, 0.5, pulse=0.2))
    write_leaves(blocks, "folhas_baoba", palette.MOSS_GREENS[1:] + palette.STRAWS[4:])
    write_leaves(blocks, "folhas_abeto_nevado", ["#3E5F57", "#6F8C86", "#BBCDCA", "#DCE8E8", "#F6FAFB"])
    bough, bloom_bough, fruit_bough = "galho_macieira", "galho_macieira_florido", "galho_macieira_com_frutos"
    write_leaves(blocks, bough, palette.FRESH_GREENS[:4] + palette.FRESH_GREENS[3:4], random_tickers=[stage(bloom_bough, 900.0)])
    write_leaves(blocks, bloom_bough, palette.FRESH_GREENS, palette.BLOSSOMS, 9, ("nectar",), random_tickers=[stage(fruit_bough, 900.0)], particles=falling("petalas", 0.04))
    write_leaves(blocks, fruit_bough, palette.FRESH_GREENS, palette.MUSHROOM_REDS, 6, ("edible_fruit",), random_tickers=[stage(bough, 2400.0)])
    write_mushroom_blocks(blocks)


def write_mushroom_blocks(blocks: BlockSet) -> None:
    textures.bark("haste_de_cogumelo", palette.CREAMS, 0.2).save()
    blocks.cube("haste_de_cogumelo", "haste_de_cogumelo", tags=["log"])
    for name, shades, spots, extra in (
        ("chapeu_vermelho", palette.MUSHROOM_REDS, 5, {}),
        ("chapeu_marrom", palette.MUSHROOM_BROWNS, 0, {}),
        ("chapeu_luminoso", palette.GLOW_CYANS, 4, {"emission": [0.18, 0.5, 0.46]}),
    ):
        textures.leaves(name, shades, palette.CREAMS, spots, 0.0).save()
        blocks.cube(name, name, tags=["leaves"], wind={"style": "none"}, **extra)


def write_trees(blocks: BlockSet) -> None:
    write_tree_blocks(blocks)
    for tree in [*EXISTING_TREES, *NEW_TREES]:
        structure = structure_of(tree)
        write_json(f"structures/{tree.name}.json", structure)
        write_tree_vegetation(tree, tree.name, 0.6 if tree.ages else 1.0)
        if tree.ages:
            for name, share in write_age_variants(structure):
                write_tree_vegetation(tree, name, share)
        write_sapling(blocks, tree)
