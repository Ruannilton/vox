import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from output import CORE_DIRECTORY, GENERATED_FILES, write_json, written_paths

CORE = "core:"
DAY = {"from": 0.24, "to": 0.76}
NIGHT = {"from": 0.79, "to": 0.21}
PLANT_TAGS = {"leaves", "flower", "sapling", "crop", "sprout", "vine", "shrub", "mushroom", "aquatic_plant", "plant", "litter"}
WOOD_NAMES = ("mel", "betula", "cerejeira", "nogueira")
WOOD_PREFIXES = ("tabuas_", "escada_", "laje_", "poste_", "pilar_", "cerca_", "portao_", "porta_", "janela_")
PLANT_WORDS = ("capim_", "_fungus", "bush", "cactus", "aveia_", "_roots", "fern", "_grass", "eyeblossom", "copa_seca", "shrub", "_sprouts", "palha", "sapling", "vines", "wart_block", "sugar_cane", "torchflower", "flor_", "hanging_moss", "samambaia", "trevo", "musgo_rasteiro", "dandelion", "wither_rose", "floreira")
FAMILY_WORDS = (
    ("neve", ("snow", "nevada", "powder_snow")),
    ("tecido", ("wool", "tapete", "cama_", "almofada", "cobweb", "sponge")),
    ("vidro", ("glass", "ice", "crystal", "cristal", "amethyst", "ametista", "froglight", "sea_lantern", "glowstone", "lamp", "lanterna", "luminaria")),
    ("metal", ("copper_block", "copper_bulb", "copper_grate", "cut_copper", "exposed_copper", "weathered_copper", "oxidized_copper", "chiseled_copper", "iron_block", "gold_block", "netherite_block", "lodestone")),
    ("areia", ("gravel", "powder", "areia", "seixos", "conchas", "soul_sand", "soul_soil", "suspicious_sand")),
    ("terra", ("dirt", "terra", "grama", "mud", "lama", "moss_block", "musgo_denso", "podzol", "mycelium", "nylium", "clay", "canteiro", "chao_de_folhas", "trilha", "hay_block")),
    ("madeira", ("_log", "_wood", "_planks", "_stem", "_hyphae", "barrel", "barril", "bookshelf", "cadeira", "mesa", "loom", "jukebox", "note_block", "beehive", "bee_nest", "tronco", "bamboo_mosaic", "bamboo_planks", "estante", "bau", "gravetos", "creaking_heart", "enxaimel")),
)
NOT_FAMILY = ("terracotta", "sandstone", "dispenser", "packed_ice_bricks", "vegetal")

FAMILIES = {
    "pedra": {
        "modes": [(310, 0.05, 0.8), (720, 0.035, 0.5), (1480, 0.02, 0.3)],
        "transient": (0.7, 0.015, 5200),
        "step": ("white", 3200, 180, 0.07),
        "material": (0.03, 0.03, 350, 0.92),
    },
    "madeira": {
        "modes": [(170, 0.09, 1.0), (390, 0.06, 0.55), (820, 0.03, 0.25)],
        "transient": (0.45, 0.012, 3200),
        "step": ("pink", 1500, 90, 0.09),
        "material": (0.12, 0.18, 1100, 0.7),
    },
    "terra": {
        "modes": [(95, 0.05, 0.8), (180, 0.035, 0.35)],
        "transient": (0.8, 0.05, 1300),
        "step": ("pink", 1700, 120, 0.12),
        "material": (0.35, 0.04, 320, 0.45),
    },
    "areia": {
        "modes": [(120, 0.03, 0.4)],
        "transient": (0.9, 0.08, 4200),
        "step": ("white", 5200, 700, 0.14),
        "material": (0.4, 0.05, 420, 0.4),
    },
    "neve": {
        "modes": [(140, 0.03, 0.3)],
        "transient": (0.8, 0.09, 2600),
        "step": ("white", 3400, 900, 0.16),
        "material": (0.7, 0.1, 500, 0.2),
    },
    "vidro": {
        "modes": [(1240, 0.16, 0.6), (2310, 0.12, 0.45), (3870, 0.08, 0.3), (5520, 0.05, 0.2)],
        "transient": (0.35, 0.008, 9000),
        "step": ("white", 6200, 900, 0.05),
        "material": (0.04, 0.35, 3200, 0.9),
    },
    "metal": {
        "modes": [(420, 0.35, 0.6), (1130, 0.28, 0.45), (2190, 0.2, 0.3), (3470, 0.12, 0.2)],
        "transient": (0.4, 0.008, 8000),
        "step": ("white", 4200, 400, 0.05),
        "material": (0.02, 0.05, 700, 0.96),
    },
    "tecido": {
        "modes": [(90, 0.03, 0.4)],
        "transient": (0.5, 0.05, 900),
        "step": ("pink", 800, 80, 0.1),
        "material": (0.75, 0.35, 900, 0.15),
    },
    "planta": {
        "modes": [(260, 0.02, 0.15)],
        "transient": (0.7, 0.09, 6500),
        "step": ("white", 6000, 1200, 0.14),
        "material": (0.3, 0.75, 3800, 0.25),
    },
}

STEP_SAMPLES = {
    "pedra": ("pedra", 6),
    "madeira": ("madeira", 3),
    "terra": ("areia", 6),
    "areia": ("areia", 6),
    "planta": ("folhas", 2),
}
WOODS = [("ambiente/floresta", 0.45, {}), ("ambiente/passaros", 0.3, {"interval_seconds": [14, 45], "time_of_day": DAY})]
SURFACE_LAYERS = {
    "bosque_antigo": WOODS + [("voz_coruja", 0.25, {"interval_seconds": [25, 80], "time_of_day": NIGHT})],
    "bosque_de_betulas": WOODS + [("folhagem", 0.05, {"wind": 1.0})],
    "bosque_de_cerejeiras": WOODS + [("sino_de_vento", 0.1, {"interval_seconds": [18, 60], "wind": 0.5})],
    "bosque_outonal": WOODS + [("folhagem", 0.09, {"pitch": 0.75, "wind": 1.0})],
    "floresta_de_cogumelos": WOODS + [("esporos", 0.12, {})],
    "clareira_das_fadas": WOODS + [("voz_encantado", 0.18, {"interval_seconds": [12, 40]})],
    "pinhal_nevoento": [("vento", 0.35, {"pitch": 0.7, "wind": 1.0}), ("voz_coruja", 0.3, {"interval_seconds": [15, 55]})],
    "charneca_de_lavanda": [("voz_inseto", 0.12, {"interval_seconds": [6, 18], "time_of_day": DAY}), ("folhagem", 0.05, {"wind": 1.0})],
    "colinas_do_pomar": [("ambiente/passaros", 0.35, {"interval_seconds": [9, 30], "time_of_day": DAY}), ("voz_inseto", 0.08, {"interval_seconds": [10, 30], "time_of_day": DAY})],
    "prado_florido": [("ambiente/passaros", 0.3, {"interval_seconds": [12, 38], "time_of_day": DAY}), ("voz_inseto", 0.14, {"interval_seconds": [5, 16], "time_of_day": DAY})],
    "deserto_florido": [("areia_ao_vento", 0.18, {"wind": 1.0}), ("cigarras", 0.05, {"time_of_day": DAY})],
    "savana_dourada": [("cigarras", 0.09, {"time_of_day": DAY}), ("folhagem", 0.07, {"pitch": 1.2, "wind": 1.0})],
    "geleira_azul": [("assobio", 0.22, {"pitch": 0.8, "wind": 1.0}), ("gelo_estalando", 0.35, {"interval_seconds": [12, 50]})],
    "vale_nevado": [("vento", 0.3, {"pitch": 1.3, "wind": 1.0}), ("voz_canideo", 0.12, {"interval_seconds": [50, 160], "time_of_day": NIGHT})],
    "serra_musgosa": [("assobio", 0.14, {"wind": 1.0}), ("voz_ave", 0.12, {"pitch": 0.7, "interval_seconds": [20, 60], "time_of_day": DAY})],
    "pantano_dos_salgueiros": [("voz_sapo", 0.28, {"interval_seconds": [2, 9]}), ("grilos", 0.08, {"pitch": 0.85}), ("gota", 0.12, {"interval_seconds": [5, 15]})],
    "praia_das_conchas": [("ondas", 0.5, {}), ("voz_ave", 0.16, {"pitch": 0.6, "interval_seconds": [10, 35], "time_of_day": DAY})],
    "mar_de_algas": [("ondas", 0.6, {"pitch": 0.75})],
}
CAVE_LAYERS = {
    "abismo_de_ardosia": [("rumor", 0.35, {"pitch": 0.6}), ("ambiente/caverna", 0.3, {"interval_seconds": [60, 160]})],
    "caverna_de_estalactites": [("gota", 0.35, {"interval_seconds": [1, 4], "pitch_jitter": 0.35})],
    "gruta_de_cristal": [("sino_de_vento", 0.16, {"pitch": 1.4, "interval_seconds": [7, 26], "pitch_jitter": 0.3})],
    "gruta_de_musgo": [("agua_corrente", 0.1, {"pitch": 0.8}), ("esporos", 0.12, {})],
    "gruta_vulcanica": [("magma", 0.4, {}), ("rumor", 0.35, {"pitch": 0.8})],
}
STRUCTURE_LAYERS = {
    "masmorra": [("correntes", 0.25, {"interval_seconds": [15, 55]}), ("rumor", 0.3, {"pitch": 0.7})],
    "cripta_do_jardim": [("assobio", 0.12, {"pitch": 0.6}), ("ambiente/caverna", 0.25, {"interval_seconds": [50, 130]})],
    "gruta_de_cristal": [("sino_de_vento", 0.2, {"pitch": 1.2, "interval_seconds": [5, 18], "pitch_jitter": 0.3})],
    "labirinto_das_raizes": [("madeira_rangendo", 0.35, {"interval_seconds": [9, 32]}), ("esporos", 0.1, {})],
    "castelo_engolido": [("madeira_rangendo", 0.25, {"pitch": 0.8, "interval_seconds": [14, 45]}), ("vento", 0.2, {"pitch": 0.6})],
    "castelo_das_roseiras": [("assobio", 0.1, {"pitch": 0.75, "wind": 1.0}), ("sino_de_vento", 0.08, {"pitch": 0.7, "interval_seconds": [20, 70]})],
}

MOB_VOICES = {
    "ave": (["passaro_azul", "passaro_canoro", "gaivota", "falcao"], (9, [0.05, 0.16], [2200, 4600], 0.05, 0.5, 0.7), 40),
    "coruja": (["coruja"], (3, [0.22, 0.38], [330, 420], 0.12, -0.2, 1.1), 44),
    "ave_do_chao": (["galinha", "pato"], (7, [0.06, 0.12], [520, 900], 0.35, -0.4, 0.6), 24),
    "inseto": (["abelha", "libelula", "vagalume"], (90, [0.02, 0.05], [180, 260], 0.2, 0.0, 1.2), 12),
    "sapo": (["sapo"], (16, [0.03, 0.06], [240, 420], 0.3, 0.3, 0.5), 28),
    "canideo": (["lobo", "raposa", "raposa_branca", "feneco"], (5, [0.12, 0.22], [320, 620], 0.3, -0.6, 0.5), 40),
    "herbivoro": (["vaca", "ovelha", "ovelha_escura", "cabra_montes", "alce", "veado", "antilope"], (14, [0.12, 0.25], [150, 260], 0.18, -0.25, 0.8), 32),
    "pequeno": (["camundongo", "esquilo", "coelho", "coelho_branco", "ourico", "morcego"], (12, [0.02, 0.05], [3200, 5600], 0.1, 0.4, 0.3), 14),
    "gato": (["gato"], (6, [0.18, 0.3], [480, 760], 0.08, 0.5, 0.45), 22),
    "encantado": (["fada", "espirito_da_floresta", "gnomo", "gnoma", "cogumelinho"], (8, [0.12, 0.3], [900, 1900], 0.0, 0.2, 0.9), 22),
}


def family_of(name: str, block: dict) -> str:
    if any(word in name for word in NOT_FAMILY):
        return "pedra"
    if name.startswith(WOOD_PREFIXES) and any(f"_{wood}" in name for wood in WOOD_NAMES) or name.startswith("escada_de_mao"):
        return "madeira"
    if set(block.get("tags", [])) & PLANT_TAGS or block.get("kind") in ("foliage", "grass"):
        return "planta"
    is_dead_coral = name.startswith("dead_") and name.endswith("_coral")
    if is_dead_coral or any(word in name for word in PLANT_WORDS):
        return "planta"
    if name in ("sand", "red_sand"):
        return "areia"
    for family, words in FAMILY_WORDS:
        if any(word in name for word in words):
            return family
    return "pedra"


def blocks_by_family() -> dict[str, list[str]]:
    families: dict[str, list[str]] = {family: [] for family in FAMILIES}
    for path in sorted((CORE_DIRECTORY / "blocks").glob("*.json")):
        block = json.loads(path.read_text(encoding="utf-8"))
        name = block.get("name", path.stem).removeprefix(CORE)
        families[family_of(name, block)].append(CORE + name)
    return families


def write_patch(name: str, content: dict) -> None:
    write_json(f"sounds/patches/{name}.json", content)


def write_event(name: str, event: str, layers: list[dict], **settings: object) -> None:
    write_json(f"sounds/{name}.json", {"event": event, "layers": layers, **settings})


def patch(name: str, gain: float = 1.0, pitch: float = 1.0) -> dict:
    return {"patch": CORE + name, "gain": gain, "pitch": pitch}


def asset(name: str) -> dict:
    return {"asset": CORE + name}


def step_layers(family: str) -> dict:
    if family not in STEP_SAMPLES:
        return {"layers": [patch(f"passo_{family}", 0.55), patch(f"impacto_{family}", 0.18)], "selection": "all"}
    name, count = STEP_SAMPLES[family]
    return {"layers": [asset(f"passos/{name}_{index}") for index in range(1, count + 1)], "selection": "random"}


def write_block_sounds() -> None:
    members = blocks_by_family()
    for family, traits in FAMILIES.items():
        gain, seconds, lowpass = traits["transient"]
        write_patch(
            f"impacto_{family}",
            {
                "kind": "modal",
                "modes": [{"frequency": frequency, "decay_seconds": decay, "gain": level} for frequency, decay, level in traits["modes"]],
                "transient_gain": gain,
                "transient_seconds": seconds,
                "transient_lowpass_hz": lowpass,
            },
        )
        color, lowpass, highpass, duration = traits["step"]
        write_patch(
            f"passo_{family}",
            {"kind": "noise", "color": color, "lowpass_hz": lowpass, "highpass_hz": highpass, "attack_seconds": 0.004, "duration_seconds": duration},
        )
        targets = {} if family == "pedra" else {"targets": members[family]}
        impact, step = f"impacto_{family}", f"passo_{family}"
        write_event(f"blocos/{family}_passo", "block.step", **step_layers(family), **targets, gain=0.5, gain_jitter=0.2, pitch_jitter=0.12, priority=70, radius=20)
        write_event(f"blocos/{family}_quebra", "block.break", [patch(impact), patch("detritos", 0.5), patch(step, 0.6)], **targets, selection="all", gain=0.9, gain_jitter=0.1, pitch_jitter=0.1, priority=120, radius=40)
        write_event(f"blocos/{family}_coloca", "block.place", [patch(impact, 0.8, 0.85), patch(step, 0.3)], **targets, selection="all", gain=0.7, gain_jitter=0.1, pitch_jitter=0.08, priority=110, radius=32)
        write_event(f"blocos/{family}_golpe", "block.hit", [patch(impact, 0.6, 1.15)], **targets, gain=0.6, pitch_jitter=0.1, cooldown_ms=60, priority=90, radius=28)
        absorption, transmission, lowpass, reflectivity = traits["material"]
        write_json(
            f"sounds/materials/{family}.json",
            {"blocks": members[family], "absorption": absorption, "transmission": transmission, "lowpass_hz": lowpass, "reflectivity": reflectivity},
        )
    write_patch("detritos", {"kind": "granular", "grains_per_second": 60, "grain_seconds": [0.004, 0.02], "frequency_hz": [400, 2600], "noise": 0.8, "duration_seconds": 0.22})
    write_patch("desabamento", {"kind": "noise", "color": "brown", "lowpass_hz": 500, "attack_seconds": 0.02, "duration_seconds": 0.7})
    write_event("blocos/desabamento", "block.collapse", [patch("desabamento"), patch("detritos", 0.8, 0.6)], selection="all", gain=0.9, pitch_jitter=0.15, priority=130, radius=56)


def write_mob_sounds() -> None:
    for voice, (species, traits, radius) in MOB_VOICES.items():
        rate, seconds, frequency, noise, glide, duration = traits
        write_patch(
            f"voz_{voice}",
            {"kind": "granular", "grains_per_second": rate, "grain_seconds": seconds, "frequency_hz": frequency, "noise": noise, "glide": glide, "duration_seconds": duration},
        )
        targets = [CORE + name for name in species]
        common = {"targets": targets, "category": "mobs", "pitch_jitter": 0.12, "gain_jitter": 0.15, "radius": radius}
        write_event(f"mobs/{voice}_ambiente", "mob.action.ambient", [patch(f"voz_{voice}")], **common, gain=0.45, priority=40)
        write_event(f"mobs/{voice}_dor", "mob.action.hurt", [patch(f"voz_{voice}", 1.0, 1.35)], **common, gain=0.7, cooldown_ms=250, priority=100)
        write_event(f"mobs/{voice}_morte", "mob.action.death", [patch(f"voz_{voice}", 1.0, 0.7)], **common, gain=0.7, priority=110)
    write_event("mobs/passo", "mob.action.walk", [patch("passo_terra", 0.5)], category="mobs", gain=0.35, gain_jitter=0.2, pitch_jitter=0.15, priority=20, radius=16)
    write_event("mobs/pastar", "mob.action.graze", [patch("passo_planta", 0.6)], category="mobs", gain=0.35, pitch_jitter=0.2, cooldown_ms=300, priority=20, radius=12)
    write_event("mobs/ataque", "mob.action.attack", [patch("impacto_terra"), patch("passo_tecido", 0.6)], selection="all", category="mobs", gain=0.8, pitch_jitter=0.1, priority=105, radius=28)


def write_world_sounds() -> None:
    write_patch("respingo", {"kind": "granular", "grains_per_second": 90, "grain_seconds": [0.01, 0.05], "frequency_hz": [350, 1800], "noise": 0.55, "glide": 0.6, "duration_seconds": 0.45})
    write_patch("agua_corrente", {"kind": "granular", "grains_per_second": 140, "grain_seconds": [0.01, 0.04], "frequency_hz": [300, 1500], "noise": 0.6, "glide": 0.4})
    write_patch("submerso", {"kind": "noise", "color": "brown", "lowpass_hz": 260, "modulation_hz": 0.2, "modulation_depth": 0.4})
    write_patch("vento", {"kind": "noise", "color": "pink", "lowpass_hz": 620, "highpass_hz": 60, "modulation_hz": 0.13, "modulation_depth": 0.55})
    write_patch("rajada", {"kind": "noise", "color": "pink", "lowpass_hz": 900, "highpass_hz": 90, "attack_seconds": 0.7, "duration_seconds": 2.6})
    write_patch("folhagem", {"kind": "granular", "grains_per_second": 170, "grain_seconds": [0.004, 0.02], "frequency_hz": [2400, 6800], "noise": 0.95})
    write_patch("assobio", {"kind": "noise", "color": "white", "lowpass_hz": 900, "highpass_hz": 520, "modulation_hz": 0.35, "modulation_depth": 0.6})
    write_patch("grilos", {"kind": "granular", "grains_per_second": 22, "grain_seconds": [0.02, 0.04], "frequency_hz": [4200, 4700], "noise": 0.02})
    write_patch("gota", {"kind": "modal", "modes": [{"frequency": 980, "decay_seconds": 0.09, "gain": 0.7}, {"frequency": 1720, "decay_seconds": 0.05, "gain": 0.4}]})
    write_patch("rumor", {"kind": "noise", "color": "brown", "lowpass_hz": 140, "modulation_hz": 0.07, "modulation_depth": 0.5})
    write_patch("clique", {"kind": "modal", "modes": [{"frequency": 880, "decay_seconds": 0.03, "gain": 0.6}, {"frequency": 1760, "decay_seconds": 0.02, "gain": 0.3}]})
    for action, gain, pitch in (("enter", 0.9, 1.0), ("exit", 0.6, 1.25), ("submerge", 0.7, 0.75), ("emerge", 0.6, 1.1)):
        write_event(f"agua/{action}", f"fluid.{action}", [patch("respingo", 1.0, pitch)], gain=gain, pitch_jitter=0.1, cooldown_ms=200, priority=115, radius=32)
    write_event("agua/corrente", "fluid.flow", [patch("agua_corrente")], category="ambience", gain=0.45, radius=26)
    write_event("vento/rajada", "wind.gust", [patch("rajada")], category="ambience", gain=0.5, gain_jitter=0.2, pitch_jitter=0.15, cooldown_ms=5000, priority=60)
    write_event("vento/folhagem", "wind.foliage_rustle", [patch("folhagem")], category="ambience", gain=0.3, radius=20)
    write_event("vento/assobio", "wind.aperture_whistle", [patch("assobio")], category="ambience", gain=0.35, radius=20)
    write_event("interface/acao", "ui.action", [patch("clique")], category="ui", gain=0.4, priority=140)


def write_zones() -> None:
    write_json(
        "sounds/zones/superficie.json",
        {
            "match": {"underground": False, "underwater": False},
            "layers": [
                {"patch": CORE + "vento", "gain": 0.35, "wind": 1.0},
                {"patch": CORE + "grilos", "gain": 0.05, "time_of_day": NIGHT},
                {"patch": CORE + "voz_ave", "gain": 0.12, "pitch_jitter": 0.25, "interval_seconds": [6, 20], "time_of_day": DAY},
            ],
        },
    )
    write_json(
        "sounds/zones/subterraneo.json",
        {
            "match": {"underground": True, "underwater": False},
            "priority": 10,
            "fade_seconds": 5,
            "layers": [
                {"patch": CORE + "rumor", "gain": 0.3},
                {"patch": CORE + "gota", "gain": 0.2, "pitch_jitter": 0.3, "interval_seconds": [3, 11]},
                {"asset": CORE + "ambiente/caverna", "gain": 0.35, "pitch_jitter": 0.08, "interval_seconds": [80, 220]},
            ],
        },
    )
    write_json(
        "sounds/zones/submerso.json",
        {"match": {"underwater": True}, "priority": 20, "fade_seconds": 0.6, "layers": [{"patch": CORE + "submerso", "gain": 0.6}]},
    )


def zone_layer(name: str, gain: float, settings: dict) -> dict:
    kind = "asset" if name.startswith("ambiente/") else "patch"
    jitter = {"pitch_jitter": 0.15} if "interval_seconds" in settings else {}
    return {kind: CORE + name, "gain": gain, **jitter, **settings}


def write_place_zones() -> None:
    write_patch("sino_de_vento", {"kind": "modal", "modes": [{"frequency": 1180, "decay_seconds": 1.6, "gain": 0.5}, {"frequency": 1770, "decay_seconds": 1.1, "gain": 0.3}, {"frequency": 2960, "decay_seconds": 0.7, "gain": 0.2}]})
    write_patch("esporos", {"kind": "granular", "grains_per_second": 5, "grain_seconds": [0.08, 0.2], "frequency_hz": [500, 1300], "noise": 0.05, "glide": 0.6})
    write_patch("areia_ao_vento", {"kind": "noise", "color": "white", "lowpass_hz": 5200, "highpass_hz": 1800, "modulation_hz": 0.21, "modulation_depth": 0.8})
    write_patch("cigarras", {"kind": "granular", "grains_per_second": 60, "grain_seconds": [0.01, 0.03], "frequency_hz": [5200, 6100], "noise": 0.15})
    write_patch("ondas", {"kind": "noise", "color": "pink", "lowpass_hz": 1500, "highpass_hz": 70, "modulation_hz": 0.11, "modulation_depth": 0.9})
    write_patch("gelo_estalando", {"kind": "modal", "modes": [{"frequency": 640, "decay_seconds": 0.25, "gain": 0.6}, {"frequency": 1530, "decay_seconds": 0.12, "gain": 0.4}], "transient_gain": 0.8, "transient_seconds": 0.03, "transient_lowpass_hz": 7000})
    write_patch("magma", {"kind": "granular", "grains_per_second": 9, "grain_seconds": [0.08, 0.25], "frequency_hz": [45, 160], "noise": 0.35, "glide": 0.7})
    write_patch("correntes", {"kind": "granular", "grains_per_second": 26, "grain_seconds": [0.01, 0.05], "frequency_hz": [1700, 4200], "noise": 0.25, "duration_seconds": 0.8})
    write_patch("madeira_rangendo", {"kind": "granular", "grains_per_second": 45, "grain_seconds": [0.01, 0.03], "frequency_hz": [140, 330], "noise": 0.3, "glide": 0.4, "duration_seconds": 0.9})
    for is_underground, biomes in ((False, SURFACE_LAYERS), (True, CAVE_LAYERS)):
        for biome, layers in biomes.items():
            write_json(
                f"sounds/zones/biomas/{biome}.json",
                {
                    "match": {"biomes": [CORE + biome], "underground": is_underground, "underwater": False},
                    "priority": 15 if is_underground else 5,
                    "blend": "add",
                    "fade_seconds": 5,
                    "layers": [zone_layer(*layer) for layer in layers],
                },
            )
    names = sorted(path.stem for path in (CORE_DIRECTORY / "structures").glob("*.json"))
    for structure, layers in STRUCTURE_LAYERS.items():
        members = [CORE + name for name in names if name == structure or name.startswith(structure + "_")]
        write_json(
            f"sounds/zones/estruturas/{structure}.json",
            {"match": {"structures": members, "underwater": False}, "priority": 18, "blend": "add", "layers": [zone_layer(*layer) for layer in layers]},
        )


def write_sounds() -> None:
    write_block_sounds()
    write_mob_sounds()
    write_world_sounds()
    write_zones()
    write_place_zones()


def main() -> int:
    write_sounds()
    known = GENERATED_FILES.read_text(encoding="utf-8").splitlines()
    others = {path for path in known if not path.startswith("sounds/")}
    GENERATED_FILES.write_text("\n".join(sorted(others | written_paths)) + "\n", encoding="utf-8", newline="\n")
    for family, members in blocks_by_family().items():
        print(f"{family}: {len(members)} blocos")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
