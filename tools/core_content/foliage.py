import json
from dataclasses import dataclass

import palette
from foliage_meshes import write_foliage_meshes
from foliage_sprites import (
    Sprite, branches, canes, climbing_strands, crop_ears, fern_frond, flower_atlas, gourd_atlas, grass_tuft,
    leaf_cluster, leafy_bush, leafy_rosette, mushroom_atlas, needle_cluster, root_tops, sapling, spike_flowers,
)
from output import CORE_DIRECTORY, merge_into_block

LEAF_GREENS = ["#21401B", "#2F5B23", "#42782D", "#5C963A", "#82B551"]
BRIGHT_GREENS = ["#2C5A1C", "#3E7A26", "#559934", "#74B548", "#9CCF69"]
DEEP_GREENS = ["#16351A", "#1F4A22", "#2C642C", "#417F3A", "#62A054"]
OLIVE_GREENS = ["#3A4019", "#525A22", "#6E7830", "#8C9744", "#AFB964"]
BIRCH_GREENS = ["#3A4F22", "#516C2D", "#6C8B3C", "#8BA953", "#B0C877"]
SPRUCE_GREENS = ["#1B3227", "#274637", "#365E49", "#4C7A5E", "#6F9A7C"]
MEADOW_GREENS = ["#33541F", "#446C25", "#57852E", "#6C9D3A", "#8BB54F"]
WATER_GREENS = ["#1F4A3D", "#2D6650", "#458768", "#6BA783", "#9CC9A5"]
WHITES = ["#A9AEA6", "#CBCFC6", "#E1E4DC", "#F1F3ED", "#FFFFFF"]
TULIP_REDS = ["#8E1F1B", "#B92D25", "#DB463A", "#EF735C", "#F9A890"]
ORANGES = ["#8F3F10", "#BD5A18", "#E27B28", "#F4A24B", "#FBCB85"]
SKY_BLUES = ["#1C5B93", "#2A7FC0", "#3F9FE0", "#73C0F2", "#B4E0FB"]
CORAL_PINKS = ["#8C2F63", "#B44482", "#D864A3", "#EB90C1", "#F8C2DE"]
CORAL_PURPLES = ["#5B1670", "#7E2298", "#A235BE", "#C25FD9", "#E09CEE"]
CORAL_REDS = ["#6E1420", "#961F2C", "#BF303B", "#DC5557", "#F08D85"]
CORAL_YELLOWS = ["#8A6A16", "#B48F20", "#DAB732", "#F0D559", "#FBEE9C"]
CORAL_BLUES = ["#19306E", "#24479B", "#3463C8", "#5D8AE4", "#9CBBF4"]
TEALS = ["#0E4F4B", "#14706A", "#1C938A", "#35B5A8", "#7ADBCD"]
CRIMSONS = ["#4A0D18", "#6E1523", "#951F30", "#BD3644", "#DD6A6E"]
DARK_PETALS = ["#15120F", "#231E1A", "#342D27", "#4A4038", "#655A4F"]
TUFTED = {"foliage": {"tufts": True, "soft_light": True}, "cull_neighbors": True}


@dataclass
class Look:
    mesh: str
    sprite: Sprite
    scattered: bool = True
    soft: bool = True


def foliage_path(name: str) -> str:
    return f"foliage/{name}"


def canopy_sprites() -> dict[str, Sprite]:
    def cluster(name: str, shades: list[str], accents: list[str] | None = None, count: int = 0, **shape) -> Sprite:
        return leaf_cluster(name, shades, accents, count, **shape)

    small = {"leaf_length": 7.5, "leaf_width": 5.0}
    long = {"leaf_length": 11.0, "leaf_width": 4.4}
    return {
        "oak_leaves": cluster("oak_leaves", LEAF_GREENS),
        "acacia_leaves": cluster("acacia_leaves", OLIVE_GREENS, **small),
        "azalea_leaves": cluster("azalea_leaves", BRIGHT_GREENS, **small),
        "birch_leaves": cluster("birch_leaves", BIRCH_GREENS, **small),
        "cherry_leaves": cluster("cherry_leaves", palette.BLOSSOMS, **small),
        "dark_oak_leaves": cluster("dark_oak_leaves", DEEP_GREENS),
        "flowering_azalea_leaves": cluster("flowering_azalea_leaves", BRIGHT_GREENS, palette.BLOSSOMS, 7, **small),
        "jungle_leaves": cluster("jungle_leaves", DEEP_GREENS[1:] + BRIGHT_GREENS[4:], **long),
        "mangrove_leaves": cluster("mangrove_leaves", OLIVE_GREENS, **long),
        "orange_poplar_leaves": cluster("orange_poplar_leaves", ORANGES, **small),
        "pale_oak_leaves": cluster("pale_oak_leaves", ["#5C6259", "#777E73", "#949B8F", "#B1B7AB", "#CFD3C9"]),
        "red_poplar_leaves": cluster("red_poplar_leaves", palette.AUTUMN_REDS, **small),
        "yellow_poplar_leaves": cluster("yellow_poplar_leaves", palette.AUTUMN_GOLDS, **small),
        "spruce_leaves": needle_cluster("spruce_leaves", SPRUCE_GREENS),
        "folhas_cerejeira": cluster("folhas_cerejeira", palette.BLOSSOMS, **small),
        "folhas_macieira": cluster("folhas_macieira", palette.FRESH_GREENS),
        "folhas_mae": cluster("folhas_mae", LEAF_GREENS[1:] + ["#A6CF74"]),
        "folhas_mae_luminosas": cluster("folhas_mae_luminosas", LEAF_GREENS[1:] + ["#A6CF74"], palette.GOLDS, 7),
        "folhas_baoba": cluster("folhas_baoba", OLIVE_GREENS[1:] + palette.STRAWS[4:], **long),
        "folhas_abeto_nevado": needle_cluster("folhas_abeto_nevado", ["#3E5F57", "#6F8C86", "#BBCDCA", "#DCE8E8", "#F6FAFB"]),
        "galho_macieira": cluster("galho_macieira", palette.FRESH_GREENS),
        "galho_macieira_florido": cluster("galho_macieira_florido", palette.FRESH_GREENS, palette.BLOSSOMS, 8),
        "galho_macieira_com_frutos": cluster("galho_macieira_com_frutos", palette.FRESH_GREENS, palette.MUSHROOM_REDS, 6),
    }


def flower_looks() -> dict[str, Look]:
    fresh, forest = MEADOW_GREENS, palette.FOREST_GREENS
    gold, cream = palette.GOLDS[3], palette.CREAMS[4]
    blooms = {
        "oxeye_daisy": ("daisy", WHITES, gold, fresh), "azure_bluet": ("daisy", WHITES, palette.GOLDS[4], fresh), "edelvais": ("daisy", WHITES, gold, palette.MOSS_GREENS),
        "primula": ("daisy", palette.GOLDS, palette.HONEYS[2], fresh), "violeta": ("daisy", palette.LAVENDERS, palette.GOLDS[4], fresh), "blue_orchid": ("daisy", SKY_BLUES, cream, fresh),
        "flor_do_deserto": ("daisy", palette.OLD_ROSES, gold, palette.MOSS_GREENS), "cornflower": ("ball", palette.TWILIGHT_BLUES, cream, fresh),
        "dandelion": ("ball", palette.GOLDS, gold, fresh), "golden_dandelion": ("ball", palette.AUTUMN_GOLDS, gold, palette.HONEYS), "allium": ("ball", palette.LAVENDERS, gold, fresh),
        "cravo_do_mar": ("ball", palette.OLD_ROSES, cream, palette.MOSS_GREENS), "flor_da_lua": ("ball", ["#7D86B5", "#9BA5CF", "#BDC7E6", "#DEE5F7", "#F9FBFF"], palette.GOLDS[4], forest),
        "wither_rose": ("ball", DARK_PETALS, DARK_PETALS[0], DARK_PETALS), "poppy": ("cup", TULIP_REDS, gold, fresh), "red_tulip": ("cup", TULIP_REDS, gold, fresh),
        "orange_tulip": ("cup", ORANGES, gold, fresh), "pink_tulip": ("cup", palette.BLOSSOMS, gold, fresh), "white_tulip": ("cup", WHITES, gold, fresh),
        "papoula_do_deserto": ("cup", ORANGES, palette.CLAY_REDS[2], palette.MOSS_GREENS), "iris": ("cup", palette.LAVENDERS, gold, fresh), "genciana": ("cup", palette.TWILIGHT_BLUES, cream, forest),
        "closed_eyeblossom": ("cup", palette.STONE_GREYS, cream, palette.STONE_GREYS), "cactus_flower": ("cup", palette.CHERRIES, gold, MEADOW_GREENS),
        "campanula": ("bell", palette.TWILIGHT_BLUES, gold, fresh), "lily_of_the_valley": ("bell", WHITES, gold, BRIGHT_GREENS), "floco_da_neve": ("bell", WHITES, gold, fresh),
    }
    looks = {
        name: Look("flor" if head in ("daisy", "ball") else "flor_em_taca", flower_atlas(name, head, petals, heart, greens))
        for name, (head, petals, heart, greens) in blooms.items()
    }
    looks["sunflower"] = Look("flor_alta", flower_atlas("sunflower", "ball", palette.GOLDS, palette.WALNUTS[2], fresh))
    looks["lavanda"] = Look("touceira", spike_flowers("lavanda", palette.LAVENDERS, MEADOW_GREENS))
    looks["urze"] = Look("touceira_baixa", spike_flowers("urze", palette.OLD_ROSES, palette.MOSS_GREENS, 6, 0.65))
    looks["dedaleira"] = Look("touceira_alta", spike_flowers("dedaleira", palette.BLOSSOMS, palette.FOREST_GREENS, 3, 0.6))
    looks["torchflower"] = Look("touceira", spike_flowers("torchflower", ORANGES, TEALS, 4, 0.4))
    return looks


def shrub_looks() -> dict[str, Look]:
    return {
        "bush": Look("arbusto", leafy_bush("bush", LEAF_GREENS)),
        "lilac": Look("arbusto", leafy_bush("lilac", LEAF_GREENS, palette.LAVENDERS, 9)),
        "peony": Look("arbusto", leafy_bush("peony", DEEP_GREENS, palette.BLOSSOMS, 8)),
        "rose_bush": Look("arbusto", leafy_bush("rose_bush", DEEP_GREENS, TULIP_REDS, 8)),
        "rosa_de_inverno": Look("arbusto_baixo", leafy_bush("rosa_de_inverno", palette.FOREST_GREENS, palette.OLD_ROSES, 7)),
        "red_shrub": Look("arbusto_baixo", leafy_bush("red_shrub", CRIMSONS)),
        "sweet_berry_bush": Look("arbusto_baixo", leafy_bush("sweet_berry_bush", DEEP_GREENS, palette.MUSHROOM_REDS, 5)),
        "amoreira": Look("arbusto", leafy_bush("amoreira", LEAF_GREENS)),
        "amoreira_com_frutos": Look("arbusto", leafy_bush("amoreira_com_frutos", LEAF_GREENS, palette.LAVENDERS, 9)),
        "mirtilo": Look("arbusto_baixo", leafy_bush("mirtilo", palette.FOREST_GREENS)),
        "mirtilo_com_frutos": Look("arbusto_baixo", leafy_bush("mirtilo_com_frutos", palette.FOREST_GREENS, palette.TWILIGHT_BLUES, 9)),
        "salvia_do_deserto": Look("arbusto_baixo", leafy_bush("salvia_do_deserto", ["#4F5B4B", "#66745F", "#84927A", "#A5B099", "#C6CDB8"], palette.LAVENDERS, 7)),
        "anemona_rosa": Look("arbusto_baixo", leafy_bush("anemona_rosa", palette.OLD_ROSES, palette.BLOSSOMS, 7)),
        "brain_coral": Look("arbusto_baixo", leafy_bush("brain_coral", CORAL_PINKS)),
        "dead_brain_coral": Look("arbusto_baixo", leafy_bush("dead_brain_coral", palette.STONE_GREYS)),
        "dead_bush": Look("touceira", branches("dead_bush", palette.HONEYS, 2.4)),
    }


def grass_looks() -> dict[str, Look]:
    frost = ["#7E97A3", "#9FB4BD", "#BFD0D6", "#DCE7EA", "#F4F9FA"]
    sea = ["#5E6B4A", "#7A875E", "#9AA578", "#BCC39A", "#DADDBF"]
    agave = ["#3F5F57", "#557A6E", "#729788", "#96B5A4", "#BFD3C4"]
    return {
        "short_grass": Look("touceira_baixa", grass_tuft("short_grass", MEADOW_GREENS, 29, 9)),
        "tall_grass": Look("touceira_alta", grass_tuft("tall_grass", MEADOW_GREENS, 31, 9)),
        "short_dry_grass": Look("touceira_baixa", grass_tuft("short_dry_grass", palette.STRAWS, 28, 8)),
        "tall_dry_grass": Look("touceira_alta", grass_tuft("tall_dry_grass", palette.STRAWS, 31, 8)),
        "capim_dourado": Look("touceira_alta", grass_tuft("capim_dourado", palette.STRAWS, 31, 8, 2.8, palette.CREAMS[2:])),
        "capim_do_mar": Look("touceira", grass_tuft("capim_do_mar", sea, 30, 8)),
        "capim_gelado": Look("touceira_baixa", grass_tuft("capim_gelado", frost, 29, 8)),
        "aveia_da_praia": Look("touceira_alta", grass_tuft("aveia_da_praia", palette.STRAWS, 31, 6, 2.6, palette.HONEYS[3:])),
        "agave": Look("touceira_baixa", grass_tuft("agave", agave, 31, 5, 7.0)),
        "taboa": Look("touceira_alta", grass_tuft("taboa", palette.MOSS_GREENS, 31, 6, 3.4, palette.WALNUTS[1:3])),
        "alga_marinha": Look("touceira", grass_tuft("alga_marinha", WATER_GREENS, 30, 7, 4.0)),
        "nether_sprouts": Look("touceira_baixa", grass_tuft("nether_sprouts", TEALS, 22, 8)),
        "crimson_roots": Look("touceira", grass_tuft("crimson_roots", CRIMSONS, 27, 7)),
        "warped_roots": Look("touceira", grass_tuft("warped_roots", TEALS, 28, 7)),
        "flor_murcha": Look("touceira_baixa", grass_tuft("flor_murcha", palette.BARKS[1:] + palette.STRAWS[:1], 24, 6, 2.6)),
        "fern": Look("samambaia", fern_frond("fern", LEAF_GREENS)),
        "large_fern": Look("samambaia_alta", fern_frond("large_fern", LEAF_GREENS)),
        "samambaia_dourada": Look("samambaia", fern_frond("samambaia_dourada", palette.AUTUMN_GOLDS)),
    }


def mushroom_looks() -> dict[str, Look]:
    caps = {
        "brown_mushroom": (palette.MUSHROOM_BROWNS, False), "red_mushroom": (palette.MUSHROOM_REDS, True), "cogumelo_mel": (palette.HONEYS, False),
        "cogumelo_lilas": (palette.LAVENDERS, True), "cogumelo_luminoso": (palette.GLOW_CYANS, True), "crimson_fungus": (CRIMSONS, True), "warped_fungus": (TEALS, True),
    }
    return {name: Look("cogumelo", mushroom_atlas(name, cap, palette.CREAMS, spots), soft=False) for name, (cap, spots) in caps.items()}


def coral_looks() -> dict[str, Look]:
    corals = {"bubble": CORAL_PURPLES, "fire": CORAL_REDS, "horn": CORAL_YELLOWS, "tube": CORAL_BLUES}
    looks = {}
    for kind, shades in corals.items():
        thickness = 5.0 if kind in ("bubble", "tube") else 3.4
        looks[f"{kind}_coral"] = Look("touceira", branches(f"{kind}_coral", shades, thickness, tips=shades))
        looks[f"dead_{kind}_coral"] = Look("touceira", branches(f"dead_{kind}_coral", palette.STONE_GREYS, thickness))
    return looks


def column_looks() -> dict[str, Look]:
    strands = {
        "glicinia": (LEAF_GREENS, palette.LAVENDERS), "roseira_trepadeira": (LEAF_GREENS, palette.OLD_ROSES), "barba_de_velho": (palette.MOSS_GREENS, None),
        "cave_vines": (LEAF_GREENS, palette.GOLDS), "cave_vines_plant": (LEAF_GREENS, None), "cipo_luminoso": (LEAF_GREENS, palette.GOLDS),
        "pale_hanging_moss": (palette.STONE_GREYS, None), "hanging_roots": (palette.CLAY_REDS, None), "twisting_vines": (TEALS, None), "twisting_vines_plant": (TEALS, None),
        "weeping_vines": (CRIMSONS, None), "weeping_vines_plant": (CRIMSONS, None), "kelp": (WATER_GREENS, None), "kelp_plant": (WATER_GREENS, None),
    }
    looks = {}
    for name, (shades, accents) in strands.items():
        is_kelp = name.startswith("kelp")
        looks[name] = Look("coluna", climbing_strands(name, shades, accents, 2 if is_kelp else 4, 10.0 if is_kelp else 6.0), scattered=False)
    reeds = canes("sugar_cane", BIRCH_GREENS, MEADOW_GREENS)
    looks["cana"] = Look("coluna", reeds, scattered=False)
    looks["sugar_cane"] = Look("coluna", reeds, scattered=False)
    return looks


def sapling_looks() -> dict[str, Look]:
    bark = palette.BARKS
    kinds = {
        "oak_sapling": (LEAF_GREENS, False, None), "birch_sapling": (BIRCH_GREENS, False, None), "spruce_sapling": (SPRUCE_GREENS, True, None), "jungle_sapling": (DEEP_GREENS, False, None),
        "acacia_sapling": (OLIVE_GREENS, False, None), "dark_oak_sapling": (DEEP_GREENS, False, None), "cherry_sapling": (palette.BLOSSOMS, False, None),
        "pale_oak_sapling": (palette.STONE_GREYS, False, None), "poplar_sapling": (palette.AUTUMN_GOLDS, False, None), "bamboo_sapling": (BIRCH_GREENS, True, None),
        "muda_abeto_nevado": (["#6F8C86", "#94ACA6", "#BBCDCA", "#DCE8E8", "#F6FAFB"], True, None), "muda_alamo_laranja": (ORANGES, False, None),
        "muda_alamo_vermelho": (palette.AUTUMN_REDS, False, None), "muda_arbusto_seco": (palette.MOSS_GREENS, False, None), "muda_azaleia": (BRIGHT_GREENS, False, palette.BLOSSOMS),
        "muda_baoba": (OLIVE_GREENS, False, None), "muda_carvalho": (LEAF_GREENS, False, None), "muda_carvalho_antigo": (DEEP_GREENS, False, None),
        "muda_carvalho_mae": (LEAF_GREENS, False, palette.GOLDS), "muda_cerejeira_chorona": (palette.BLOSSOMS, False, None), "muda_macieira": (palette.FRESH_GREENS, False, palette.MUSHROOM_REDS),
        "muda_mangue": (OLIVE_GREENS, False, None), "muda_palmeira": (BRIGHT_GREENS, False, None), "muda_pinheiro_alto": (SPRUCE_GREENS, True, None),
        "muda_pinheiro_do_vento": (SPRUCE_GREENS, True, None), "muda_retorcida": (palette.BARKS, False, None), "muda_salgueiro": (palette.MOSS_GREENS, False, None),
    }
    looks = {name: Look("muda", sapling(name, shades, bark, conifer, accents)) for name, (shades, conifer, accents) in kinds.items()}
    for name, cap in (("muda_cogumelo_vermelho", palette.MUSHROOM_REDS), ("muda_cogumelo_marrom", palette.MUSHROOM_BROWNS), ("muda_cogumelo_luminoso", palette.GLOW_CYANS)):
        looks[name] = Look("cogumelo", mushroom_atlas(name, cap, palette.CREAMS, True), soft=False)
    return looks


def crop_looks() -> dict[str, Look]:
    greens = MEADOW_GREENS
    looks = {"torchflower_crop": Look("touceira_baixa", grass_tuft("torchflower_crop", TEALS, 20, 5))}
    for stage in range(1, 5):
        ripe = stage == 4
        height = (11, 17, 24, 30)[stage - 1]
        looks[f"trigo_{stage}"] = Look("lavoura", crop_ears(f"trigo_{stage}", palette.STRAWS if ripe else greens, palette.STRAWS, height, ripe), scattered=False)
        looks[f"ervas_{stage}"] = Look("touceira_baixa", spike_flowers(f"ervas_{stage}", palette.LAVENDERS, greens) if ripe else grass_tuft(f"ervas_{stage}", greens, height, 7), scattered=False)
        looks[f"cenoura_{stage}"] = Look("touceira_baixa", root_tops(f"cenoura_{stage}", BRIGHT_GREENS, height, ORANGES if ripe else None), scattered=False)
        looks[f"repolho_{stage}"] = Look("arbusto_baixo", leafy_rosette(f"repolho_{stage}", palette.FRESH_GREENS if ripe else greens), scattered=False)
        looks[f"morango_{stage}"] = Look("arbusto_baixo", leafy_rosette(f"morango_{stage}", greens, palette.MUSHROOM_REDS if ripe else None), scattered=False)
        pumpkin = gourd_atlas(f"abobora_{stage}", ORANGES if ripe else BIRCH_GREENS, greens)
        looks[f"abobora_{stage}"] = Look("abobora_grande" if ripe else "abobora_pequena", pumpkin, scattered=False) if stage > 2 else Look("arbusto_baixo", leafy_rosette(f"abobora_{stage}", greens), scattered=False)
    for crop in ("repolho", "morango", "abobora"):
        looks[f"{crop}_1"].mesh = "touceira_baixa"
    return looks


def sprout_looks() -> dict[str, Look]:
    sprout = leafy_rosette("broto", BRIGHT_GREENS)
    names = [path.stem for path in sorted((CORE_DIRECTORY / "blocks").glob("broto_*.json"))]
    return {name: Look("touceira_baixa", sprout) for name in names}


def write_canopies() -> None:
    for name, sprite in canopy_sprites().items():
        sprite.save()
        merge_into_block(name, TUFTED)
    merge_into_block("leaves", TUFTED)


def write_ground_patches() -> None:
    for name in ("trevo", "hera", "musgo_rasteiro", "convolvulo_da_praia"):
        merge_into_block(name, {"mesh": "meshes/tapete_vivo.json", "foliage": {"scatter": False, "soft_light": True}})


def write_plant_looks() -> None:
    looks = flower_looks() | shrub_looks() | grass_looks() | mushroom_looks() | coral_looks() | column_looks() | sapling_looks() | crop_looks() | sprout_looks()
    for name, look in looks.items():
        texture = foliage_path(look.sprite.name)
        look.sprite.save(texture)
        merge_into_block(name, {
            "mesh": f"meshes/{look.mesh}.json", "texture": texture, "solid": False, "transparent": True, "cast_shadows": False,
            "foliage": {"scatter": look.scattered, "soft_light": look.soft},
        })


def discard_replaced_textures() -> None:
    referenced = set()
    for folder in ("blocks", "particles", "ui", "structures", "mobs"):
        for path in (CORE_DIRECTORY / folder).rglob("*.json"):
            referenced |= texture_names(json.loads(path.read_text(encoding="utf-8")))
    for path in (CORE_DIRECTORY / "textures" / "plants").glob("*.png"):
        if f"plants/{path.stem}" not in referenced:
            path.unlink()


def texture_names(value: object) -> set[str]:
    if isinstance(value, str):
        return {value}
    if isinstance(value, dict):
        return set().union(*(texture_names(item) for item in value.values())) if value else set()
    if isinstance(value, list):
        return set().union(*(texture_names(item) for item in value)) if value else set()
    return set()


def write_foliage() -> None:
    write_foliage_meshes()
    write_canopies()
    write_ground_patches()
    write_plant_looks()
    discard_replaced_textures()
