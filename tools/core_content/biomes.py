from dataclasses import dataclass, field

from flora_names import *
from output import remove_file, write_json

SEA_LEVEL = 128
HEIGHT_SCALE = 128
OBSOLETE_BIOMES = ["planicies", "planicies 2", "pantano", "deserto", "montanhoso", "gelado", "Ice", "oceano"]
NIGHT = {"from": 0.8, "to": 0.22}
DAY = {"from": 0.3, "to": 0.74}


@dataclass
class Biome:
    name: str
    climate: tuple[float, float]
    ideal_height: float
    height_weight: float
    surface: str
    subsurface: str
    deep: str
    depth: int
    relief: tuple[float, float]
    grass: list[float]
    foliage: list[float]
    water: list[float]
    sky: list[float]
    fog: tuple[list[float], float, int]
    particles: list[tuple[str, float, dict | None]] = field(default_factory=list)
    structures: list[tuple[str, int]] = field(default_factory=list)
    wind: tuple[float, float] = (1.0, 0.35)


BIOMES = [
    Biome(PRADO, (0.03, -0.08), 0.14, 0.9, "grama", "terra", "pedra", 8, (2.2, 0.018), [1.12, 1.05, 0.85], [1.08, 1.04, 0.88], [1, 1, 1], [1, 1, 1], ([0.74, 0.79, 0.74], 0.007, 11), [("polen", 0.24, DAY), ("brilho_de_fada", 0.05, NIGHT)], wind=(1.1, 0.4)),
    Biome(ANTIGO, (-0.2, 0.35), 0.2, 0.8, "grama", "terra_fertil", "pedra", 12, (3.0, 0.022), [0.8, 0.98, 0.8], [0.82, 0.98, 0.82], [0.92, 1, 0.98], [0.98, 1, 0.98], ([0.62, 0.72, 0.66], 0.013, 13), [("esporos", 0.1, None), ("folhas", 0.12, None), ("brilho_de_fada", 0.12, NIGHT)], wind=(0.5, 0.25)),
    Biome(BETULAS, (-0.04, 0.09), 0.12, 0.8, "grama", "terra", "pedra", 8, (2.6, 0.02), [1.05, 1.08, 0.82], [1.08, 1.08, 0.8], [1, 1, 1], [1, 1, 1], ([0.76, 0.8, 0.74], 0.007, 10), [("polen", 0.18, DAY), ("folhas", 0.1, None)], wind=(0.8, 0.35)),
    Biome(CEREJEIRAS, (0.01, 0.67), 0.26, 0.8, "grama", "terra", "pedra", 8, (3.0, 0.018), [1.02, 1.06, 0.9], [1.0, 1.04, 0.92], [1.0, 0.98, 1.05], [1.05, 0.98, 1.02], ([0.87, 0.77, 0.8], 0.01, 12), [("petalas", 0.4, None), ("brilho_de_fada", 0.08, NIGHT)], wind=(0.9, 0.5)),
    Biome(OUTONAL, (-0.37, 0.59), 0.18, 0.8, "chao_de_folhas", "terra_fertil", "pedra", 8, (3.0, 0.022), [1.25, 0.95, 0.6], [1.3, 0.88, 0.55], [0.98, 0.98, 0.94], [1.08, 1, 0.94], ([0.83, 0.74, 0.62], 0.01, 12), [("folhas", 0.45, None)], wind=(1.15, 0.6)),
    Biome(FADAS, (-0.03, 0.07), 0.11, 1.2, "musgo_denso", "terra_fertil", "pedra", 8, (1.4, 0.02), [0.9, 1.08, 0.98], [0.9, 1.06, 1.0], [0.9, 1.02, 1.1], [1.02, 0.98, 1.08], ([0.76, 0.75, 0.86], 0.016, 9), [("brilho_de_fada", 0.4, None), ("petalas", 0.12, None)], wind=(0.45, 0.2)),
    Biome(COGUMELOS, (-0.03, 0.83), 0.0, 1.2, "mycelium", "terra_fertil", "pedra", 8, (2.4, 0.02), [0.82, 0.88, 0.98], [0.84, 0.9, 0.98], [0.92, 0.94, 1.06], [0.98, 0.96, 1.06], ([0.66, 0.63, 0.75], 0.018, 10), [("esporos", 0.55, None), ("brilho_de_fada", 0.15, NIGHT)], wind=(0.4, 0.2)),
    Biome(PINHAL, (-0.55, 0.46), 0.45, 0.8, "podzol", "terra", "pedra", 8, (3.4, 0.022), [0.78, 0.95, 0.92], [0.78, 0.95, 0.9], [0.92, 1, 1.03], [1, 1.01, 1.01], ([0.72, 0.8, 0.84], 0.024, 16), [("folhas", 0.05, None)], wind=(0.9, 0.45)),
    Biome(POMAR, (0.36, 0.21), 0.53, 1.1, "grama", "terra_fertil", "pedra", 10, (5.0, 0.014), [1.15, 1.05, 0.78], [1.06, 1.04, 0.84], [1, 1, 1], [1.02, 1, 0.98], ([0.82, 0.8, 0.7], 0.006, 12), [("polen", 0.22, DAY), ("petalas", 0.06, None)], wind=(1.0, 0.35)),
    Biome(LAVANDA, (0.09, -0.52), 0.0, 0.8, "grama", "terra", "pedra", 7, (2.8, 0.017), [1.02, 0.98, 0.98], [1.0, 0.98, 0.96], [1, 0.99, 1.04], [1.03, 0.98, 1.05], ([0.77, 0.73, 0.84], 0.009, 11), [("polen", 0.26, DAY)], wind=(1.3, 0.45)),
    Biome(PANTANO, (0.2, 0.86), 0.13, 1.3, "lama_do_pantano", "terra", "terra", 8, (1.6, 0.03), [0.78, 0.82, 0.6], [0.8, 0.86, 0.6], [0.85, 0.88, 0.64], [1.05, 1.02, 0.9], ([0.6, 0.68, 0.57], 0.024, 9), [("esporos", 0.3, None), ("brilho_de_fada", 0.06, NIGHT)], wind=(0.45, 0.2)),
    Biome(SAVANA, (0.68, -0.37), 0.23, 0.8, "grama", "terra", "pedra", 7, (2.4, 0.013), [1.38, 1.08, 0.58], [1.22, 1.06, 0.66], [1, 1.01, 0.94], [1.12, 1.02, 0.92], ([0.88, 0.78, 0.6], 0.005, 12), [("polen", 0.12, DAY)], wind=(1.3, 0.35)),
    Biome(DESERTO, (0.54, -0.54), 0.17, 0.8, "sand", "sand", "sand", 6, (4.0, 0.024), [1.4, 1.08, 0.62], [1.3, 1.05, 0.68], [0.95, 1.04, 0.94], [1.2, 1.03, 0.9], ([0.92, 0.8, 0.66], 0.003, 12), [("polen", 0.05, DAY)], wind=(1.5, 0.6)),
    Biome(SERRA, (-0.19, -0.24), 0.39, 1.6, "musgo_denso", "pedra_musgosa", "pedra", 3, (5.0, 0.028), [0.85, 0.98, 0.88], [0.85, 0.97, 0.88], [0.9, 1, 1.05], [1, 1, 1], ([0.7, 0.78, 0.82], 0.01, 18), [], wind=(1.7, 0.65)),
    Biome(VALE, (-0.83, -0.4), 0.22, 0.9, "grama_nevada", "terra", "pedra", 5, (2.8, 0.02), [0.78, 0.95, 1.05], [0.78, 0.95, 1], [0.88, 1.02, 1.08], [1.08, 1.03, 1], ([0.8, 0.87, 0.95], 0.009, 16), [], wind=(1.4, 0.55)),
    Biome(GELEIRA, (-0.93, -0.15), 0.46, 0.9, "ice", "packed_ice", "blue_ice", 6, (3.2, 0.025), [0.75, 0.95, 1.15], [0.75, 0.95, 1.1], [0.85, 1.05, 1.12], [1.1, 1.04, 1], ([0.82, 0.89, 0.97], 0.006, 22), [], wind=(1.9, 0.7)),
    Biome(PRAIA, (0.35, 0.23), 0.0, 5.0, "areia_de_conchas", "sand", "sandstone", 5, (0.9, 0.03), [1.12, 1.05, 0.8], [1.08, 1.05, 0.84], [0.95, 1.05, 1.05], [1.04, 1.01, 1], ([0.8, 0.86, 0.88], 0.004, 9), [], wind=(1.5, 0.4)),
    Biome(MAR, (0.0, 0.0), -0.53, 1.5, "gravel", "gravel", "gravel", 6, (0.0, 0.0), [1, 1, 0.95], [1, 1, 0.95], [0.9, 1.04, 1.04], [0.95, 1, 1.02], ([0.66, 0.76, 0.84], 0.005, 14), [], wind=(1.8, 0.45)),
]


def write_biome(biome: Biome, structures: list[dict]) -> None:
    base_height = SEA_LEVEL + HEIGHT_SCALE * biome.ideal_height
    amplitude, frequency = biome.relief
    layers = [] if amplitude == 0 else [
        {"name": "Ondulacao", "amplitude": amplitude, "frequency": frequency, "octaves": 2, "type": "simplex", "op": "add"},
        {"name": "Detalhe", "amplitude": round(amplitude * 0.35, 2), "frequency": round(frequency * 3, 3), "octaves": 2, "type": "perlin", "op": "add"},
    ]
    color, density, thickness = biome.fog
    content = {
        "name": biome.name, "climate": {"temperature": biome.climate[0], "humidity": biome.climate[1]},
        "base_height": round(base_height, 1), "ideal_height": biome.ideal_height, "height_weight": biome.height_weight,
        "surface_block": biome.surface, "subsurface_block": biome.subsurface, "deep_block": biome.deep, "subsurface_depth": biome.depth,
        "layers": layers, "structures": structures,
        "atmosphere": {
            "grass": biome.grass, "foliage": biome.foliage, "water": biome.water, "sky": biome.sky,
            "fog": {"color": color, "density": density, "base": round(max(base_height, SEA_LEVEL + 2)), "height": thickness},
            "wind": {"strength": biome.wind[0], "gustiness": biome.wind[1]},
        },
        "particles": [{"effect": effect, "density": amount} | ({"time_of_day": hours} if hours else {}) for effect, amount, hours in biome.particles],
    }
    write_json(f"biomes/{biome.name}.json", content)


def write_underground_biomes() -> None:
    underground = [
        {
            "name": "gruta_de_musgo",
            "underground": True,
            "depth": {"min": 0, "max": 95},
            "altitude": {"min": 20, "max": 220},
            "climate": {"temperature": 0.4, "humidity": 0.6, "weirdness": 0.0},
            "surface_block": "moss_block",
            "floor_block": "moss_block",
            "subsurface_block": "rooted_dirt",
            "deep_block": "pedra",
            "wall_block": "pedra_musgosa",
            "ceiling_block": "moss_block",
            "floor_depth": 2,
            "cave_modifier": {"width_scale": 1.15, "carving": True},
            "atmosphere": {
                "grass": [0.85, 1.05, 0.85],
                "foliage": [0.85, 1.05, 0.85],
                "water": [0.85, 1.0, 0.95],
                "sky": [0.7, 0.8, 0.72],
                "fog": {"color": [0.22, 0.34, 0.24], "density": 0.022, "base": 80, "height": 28},
            },
            "particles": [{"effect": "esporos", "density": 0.35}, {"effect": "vagalume", "density": 0.12}],
            "layers": [],
        },
        {
            "name": "gruta_de_cristal",
            "underground": True,
            "depth": {"min": 25, "max": 145},
            "altitude": {"min": 10, "max": 140},
            "climate": {"temperature": -0.35, "humidity": -0.25, "weirdness": 0.55},
            "surface_block": "calcite",
            "floor_block": "calcite",
            "subsurface_block": "smooth_basalt",
            "deep_block": "diorite",
            "wall_block": "calcite",
            "ceiling_block": "amethyst_block",
            "floor_depth": 1,
            "cave_modifier": {"width_scale": 1.3, "carving": True},
            "atmosphere": {
                "grass": [0.9, 0.88, 1.08],
                "foliage": [0.9, 0.88, 1.08],
                "water": [0.88, 0.9, 1.08],
                "sky": [0.78, 0.72, 0.95],
                "fog": {"color": [0.3, 0.24, 0.45], "density": 0.02, "base": 64, "height": 32},
            },
            "particles": [{"effect": "brilho_de_fada", "density": 0.3}],
            "layers": [],
        },
        {
            "name": "abismo_de_ardosia",
            "underground": True,
            "depth": {"min": 65, "max": 160},
            "altitude": {"min": 4, "max": 72},
            "climate": {"temperature": -0.5, "humidity": 0.1, "weirdness": -0.4},
            "surface_block": "deepslate",
            "floor_block": "deepslate",
            "subsurface_block": "tuff",
            "deep_block": "deepslate",
            "wall_block": "deepslate",
            "ceiling_block": "deepslate",
            "floor_depth": 2,
            "cave_modifier": {"width_scale": 1.25, "carving": True},
            "atmosphere": {
                "grass": [0.72, 0.78, 0.86],
                "foliage": [0.72, 0.78, 0.86],
                "water": [0.7, 0.78, 0.88],
                "sky": [0.55, 0.6, 0.7],
                "fog": {"color": [0.14, 0.16, 0.22], "density": 0.028, "base": 40, "height": 28},
            },
            "particles": [{"effect": "esporos", "density": 0.1}],
            "layers": [],
        },
        {
            "name": "caverna_de_estalactites",
            "underground": True,
            "depth": {"min": 10, "max": 125},
            "altitude": {"min": 16, "max": 200},
            "climate": {"temperature": 0.05, "humidity": -0.45, "weirdness": -0.1},
            "surface_block": "dripstone_block",
            "floor_block": "dripstone_block",
            "subsurface_block": "tuff",
            "deep_block": "pedra",
            "wall_block": "dripstone_block",
            "ceiling_block": "dripstone_block",
            "floor_depth": 1,
            "cave_modifier": {"width_scale": 1.1, "carving": True},
            "atmosphere": {
                "grass": [0.98, 0.92, 0.82],
                "foliage": [0.98, 0.92, 0.82],
                "water": [0.92, 0.9, 0.84],
                "sky": [0.85, 0.78, 0.7],
                "fog": {"color": [0.34, 0.29, 0.24], "density": 0.018, "base": 72, "height": 26},
            },
            "particles": [],
            "layers": [],
        },
        {
            "name": "gruta_vulcanica",
            "underground": True,
            "depth": {"min": 75, "max": 160},
            "altitude": {"min": 4, "max": 56},
            "climate": {"temperature": 0.8, "humidity": -0.5, "weirdness": 0.35},
            "surface_block": "basalt",
            "floor_block": "basalt",
            "subsurface_block": "blackstone",
            "deep_block": "blackstone",
            "wall_block": "basalt",
            "ceiling_block": "magma_block",
            "floor_depth": 2,
            "cave_modifier": {"width_scale": 1.35, "carving": True},
            "atmosphere": {
                "grass": [1.05, 0.78, 0.65],
                "foliage": [1.05, 0.78, 0.65],
                "water": [0.9, 0.72, 0.65],
                "sky": [0.9, 0.58, 0.45],
                "fog": {"color": [0.38, 0.19, 0.14], "density": 0.03, "base": 32, "height": 26},
            },
            "particles": [{"effect": "fumaca", "density": 0.45}],
            "layers": [],
        },
    ]
    for biome in underground:
        write_json(f"biomes/{biome['name']}.json", biome)


def write_biomes(structures_by_biome: dict[str, list[dict]]) -> None:
    for name in OBSOLETE_BIOMES:
        remove_file(f"biomes/{name}.json")
    for biome in BIOMES:
        write_biome(biome, structures_by_biome.get(biome.name, []))
    write_underground_biomes()
