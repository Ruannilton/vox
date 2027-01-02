import json
import re
import sys
from pathlib import Path

CORE_PREFIX = "core:"
BUILTIN_MESHES = ("builtin:",)
STRUCTURE_LIMITS = {"static": (32, 64, 32), "wfc": (128, 64, 128)}
OPPOSITE_FACES = (("east", "west"), ("south", "north"), ("up", "down"))


def load_folder(folder: Path) -> dict[str, dict]:
    contents = {}
    for path in sorted(folder.glob("*.json")):
        content = json.loads(path.read_text(encoding="utf-8"))
        contents[content.get("name", path.stem)] = content
    return contents


def local(name: str) -> str:
    return name.removeprefix(CORE_PREFIX)


def texture_names(texture: str | dict | None) -> list[str]:
    if isinstance(texture, str):
        return [texture]
    if not texture:
        return []
    if "sheet" in texture:
        return [texture["sheet"]]
    return [name for face in texture.values() for name in texture_names(face)]


class Checker:
    def __init__(self, core: Path) -> None:
        self.core = core
        self.problems: list[str] = []
        self.blocks = load_folder(core / "blocks")
        self.structures = load_folder(core / "structures")
        self.biomes = load_folder(core / "biomes")
        self.vegetation = load_folder(core / "vegetation")
        self.ores = load_folder(core / "ores") if (core / "ores").is_dir() else {}
        self.mobs = {name: content for name, content in load_folder(core / "mobs").items()}
        self.effects = {path.stem for path in (core / "particles").glob("*.json")}
        self.textures = {path.relative_to(core / "textures").with_suffix("").as_posix() for path in (core / "textures").rglob("*.png")}
        self.block_tags = {tag for block in self.blocks.values() for tag in block.get("tags", [])}

    def expect(self, condition: bool, message: str) -> None:
        if not condition:
            self.problems.append(message)

    def expect_block(self, name: str, owner: str) -> None:
        if name.startswith("#"):
            self.expect(name[1:] in self.block_tags, f"{owner}: tag de bloco '{name}' sem nenhum bloco")
        else:
            self.expect(local(name) == "air" or local(name) in self.blocks, f"{owner}: bloco '{name}' nao existe")

    def expect_biomes(self, names: list[str], owner: str) -> None:
        for name in names:
            self.expect(local(name) in self.biomes, f"{owner}: bioma '{name}' nao existe")

    def check_blocks(self) -> None:
        for name, block in self.blocks.items():
            owner = f"bloco {name}"
            for reference in texture_names(block.get("texture")):
                self.expect(reference in self.textures, f"{owner}: textura '{reference}' nao existe")
            mesh = block.get("mesh")
            if isinstance(mesh, str) and not mesh.startswith(BUILTIN_MESHES):
                self.expect((self.core / mesh).exists(), f"{owner}: malha '{mesh}' nao existe")
            for ticker in block.get("random_tickers", []):
                for key in ("next_block", "block"):
                    if key in ticker:
                        self.expect_block(ticker[key], owner)
                if "structure" in ticker:
                    self.expect(local(ticker["structure"]) in self.structures, f"{owner}: estrutura '{ticker['structure']}' nao existe")
            self.check_particles(block, owner)

    def check_particles(self, content: dict, owner: str) -> None:
        for emitter in content.get("particles", []):
            self.expect(emitter["effect"] in self.effects, f"{owner}: efeito '{emitter['effect']}' nao existe")

    def check_biomes(self) -> None:
        for name, biome in self.biomes.items():
            owner = f"bioma {name}"
            for key in ("surface_block", "subsurface_block", "deep_block"):
                self.expect_block(biome[key], owner)
            for key in ("floor_block", "wall_block", "ceiling_block"):
                if key in biome and biome[key]:
                    self.expect_block(biome[key], owner)
            if "surface_biomes" in biome:
                self.expect_biomes(biome["surface_biomes"], owner)
            totals = {"standard": 0, "large": 0}
            for entry in biome.get("structures", []):
                structure = self.structures.get(local(entry["structure"]))
                self.expect(structure is not None, f"{owner}: estrutura '{entry['structure']}' nao existe")
                if structure:
                    totals["large" if structure["kind"] == "wfc" else "standard"] += entry["chance_per_mille"]
            for tier, total in totals.items():
                self.expect(total <= 1000, f"{owner}: chances {tier} somam {total}")
            self.check_particles(biome, owner)

    def check_structures(self) -> None:
        for name, structure in self.structures.items():
            owner = f"estrutura {name}"
            for ticker in structure.get("random_tickers", []):
                if "mob_species" in ticker:
                    self.expect(local(ticker["mob_species"]) in self.mobs, f"{owner}: especie '{ticker['mob_species']}' nao existe")
            for block in structure.get("palette", {}).values():
                self.expect_block(block, owner)
            if structure["kind"] == "static":
                self.check_static(structure, owner)
            elif structure["kind"] == "wfc":
                self.check_area(structure, owner)

    def check_static(self, structure: dict, owner: str) -> None:
        width, height, depth = structure["size"]
        self.expect(all(size <= limit for size, limit in zip((width, height, depth), STRUCTURE_LIMITS["static"])), f"{owner}: maior que o limite")
        layers = structure["layers_y"]
        shaped = len(layers) == height and all(len(layer) == depth and all(len(row) == width for row in layer) for layer in layers)
        self.expect(shaped, f"{owner}: camadas nao batem com o tamanho")

    def check_area(self, area: dict, owner: str) -> None:
        extents = [size * count for size, count in zip(area["piece_size"], area["grid"])]
        self.expect(all(size <= limit for size, limit in zip(extents, STRUCTURE_LIMITS["wfc"])), f"{owner}: maior que o limite")
        labels = {side: {piece["faces"][side] for piece in area["pieces"]} for pair in OPPOSITE_FACES for side in pair}
        for piece in area["pieces"]:
            reference = piece.get("structure")
            if reference:
                part = self.structures.get(local(reference))
                self.expect(part is not None, f"{owner}: peca '{reference}' nao existe")
                self.expect(part is None or part["size"] == area["piece_size"], f"{owner}: peca '{reference}' tem outro tamanho")
        if any(piece["allow_rotation"] for piece in area["pieces"]):
            horizontal = set().union(*(labels[side] for side in ("east", "west", "south", "north")))
            labels |= dict.fromkeys(("east", "west", "south", "north"), horizontal)
        for first, second in OPPOSITE_FACES:
            for side, other in ((first, second), (second, first)):
                for label in labels[side] - labels[other] - set(area["border"].get(side, [])):
                    self.expect(False, f"{owner}: rotulo '{label}' em {side} nao encaixa em nada")

    def check_vegetation(self) -> None:
        for name, plant in self.vegetation.items():
            owner = f"vegetacao {name}"
            self.expect_biomes(plant.get("biomes", []), owner)
            if "block" in plant:
                self.expect_block(plant["block"], owner)
            if "structure" in plant:
                self.expect(local(plant["structure"]) in self.structures, f"{owner}: estrutura '{plant['structure']}' nao existe")
            for soil in plant.get("soil", []):
                self.expect_block(soil, owner)
            self.expect_soil_in_biomes(plant, owner)

    def expect_soil_in_biomes(self, rule: dict, owner: str) -> None:
        soils = rule.get("soil", [])
        for biome_name in rule.get("biomes", []) if soils else []:
            surface = local(self.biomes.get(local(biome_name), {}).get("surface_block", "air"))
            surface_tags = self.blocks.get(surface, {}).get("tags", [])
            accepted = any(soil[1:] in surface_tags if soil.startswith("#") else local(soil) == surface for soil in soils)
            self.expect(accepted, f"{owner}: o chao de '{biome_name}' ('{surface}') nao e aceito por {soils}")

    def check_mobs(self) -> None:
        for name, mob in self.mobs.items():
            owner = f"mob {name}"
            rig_path = self.core / "mobs" / "rigs" / f"{local(mob['rig'])}.rig.json"
            if rig_path.exists():
                clips = {clip["name"] for clip in json.loads(rig_path.read_text(encoding="utf-8"))["animations"]}
                for clip in mob.get("animation_map", {}).values():
                    self.expect(clip in clips, f"{owner}: animacao '{clip}' nao existe no modelo")
            for rule in mob.get("spawn", []):
                self.expect_biomes(rule.get("biomes", []), owner)
                if rule.get("layer") not in ("cave", "water"):
                    self.expect_soil_in_biomes(rule, owner)
                for soil in rule.get("soil", []):
                    self.expect_block(soil, owner)
            self.check_particles(mob, owner)

    def check_ores(self) -> None:
        for name, ore in self.ores.items():
            owner = f"minerio {name}"
            self.expect_block(ore["block"], owner)
            for host in ore.get("host_blocks", []):
                self.expect_block(host, owner)
            for entry in ore.get("replace_map", []):
                self.expect_block(entry["host"], owner)
                self.expect_block(entry["block"], owner)
            self.expect_biomes(ore.get("biomes", []), owner)
            self.expect_biomes([entry["biome"] for entry in ore.get("biome_chances", [])], owner)
            for key in ("avoid_blocks", "near_blocks"):
                for entry in ore.get(key, []):
                    if "block" in entry and entry["block"]:
                        block_name = local(entry["block"])
                        if block_name not in ("air", "water"):
                            self.expect_block(entry["block"], owner)
                    if "tag" in entry and entry["tag"]:
                        tag_name = entry["tag"] if entry["tag"].startswith("#") else f"#{entry['tag']}"
                        self.expect_block(tag_name, owner)

    def check_sounds(self) -> None:
        folder = self.core / "sounds"
        if not folder.is_dir():
            return
        names = {kind: {path.relative_to(folder / kind).with_suffix("").as_posix() for path in (folder / kind).rglob("*") if path.is_file()} for kind in ("patches", "assets")}
        for path in sorted(folder.rglob("*.json")):
            owner = path.relative_to(self.core).as_posix()
            content = json.loads(path.read_text(encoding="utf-8"))
            for layer in content.get("layers", []):
                for field, kind in (("patch", "patches"), ("asset", "assets")):
                    if field in layer:
                        self.expect(local(layer[field]) in names[kind], f"{owner}: {field} '{layer[field]}' nao existe")
            for name in content.get("blocks", []):
                self.expect_block(name, owner)
            if content.get("event", "").startswith("block."):
                for name in content.get("targets", []):
                    self.expect_block(name, owner)
            if content.get("event", "").startswith("mob."):
                for name in content.get("targets", []):
                    self.expect(local(name) in self.mobs, f"{owner}: mob '{name}' nao existe")
            condition = content.get("match", {})
            self.expect_biomes(condition.get("biomes", []), owner)
            for name in condition.get("structures", []):
                self.expect(local(name) in self.structures, f"{owner}: estrutura '{name}' nao existe")
        self.check_credits(folder)

    def check_credits(self, folder: Path) -> None:
        credits_path = folder / "CREDITOS.md"
        lines = credits_path.read_text(encoding="utf-8").splitlines() if credits_path.exists() else []
        credited = {}
        for line in lines:
            cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
            if len(cells) >= 4 and (file := re.fullmatch(r"`(.+\.ogg)`", cells[0])):
                credited[file.group(1)] = all(cells[1:4])
        for path in sorted((folder / "assets").rglob("*")):
            if path.is_file():
                name = path.relative_to(folder / "assets").as_posix()
                self.expect(credited.pop(name, False), f"som {name}: falta origem, autor ou licenca em CREDITOS.md")
        for name in credited:
            self.expect(False, f"CREDITOS.md: o som '{name}' nao existe")

    def check_order(self) -> None:
        order = json.loads((self.core / "mod.json").read_text(encoding="utf-8"))["block_order"]
        self.expect(len(order) == len(set(order)), "mod.json: block_order tem nomes repetidos")
        for name in order:
            self.expect(name in self.blocks, f"mod.json: bloco '{name}' nao existe")


def find_problems(core: Path) -> list[str]:
    checker = Checker(core)
    checker.check_blocks()
    checker.check_biomes()
    checker.check_structures()
    checker.check_vegetation()
    checker.check_ores()
    checker.check_mobs()
    checker.check_sounds()
    checker.check_order()
    return checker.problems


def main() -> int:
    problems = find_problems(Path(__file__).resolve().parents[2] / "mods" / "core")
    for problem in problems:
        print(problem)
    print(f"{len(problems)} problemas")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
