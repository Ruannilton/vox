import argparse
import json
from pathlib import Path

from PIL import Image

SKIPPED_BLOCK_NAMES = {
    "air",
    "cave_air",
    "void_air",
    "barrier",
    "light",
    "structure_void",
    "water",
    "lava",
}
PREFERRED_VARIANT_PROPERTIES = {"axis=y", "facing=north", "lit=false"}
CROSS_PARENTS = {"block/cross", "block/tinted_cross"}
CUBE_ALL_PARENTS = {"block/cube_all", "block/leaves"}
CUBE_COLUMN_PARENTS = {"block/cube_column", "block/cube_column_horizontal"}
CUBE_BOTTOM_TOP_PARENTS = {"block/cube_bottom_top"}
ORIENTABLE_PARENTS = {"block/orientable", "block/orientable_with_bottom"}
MOD_VERSION = "0.1.0"
MOD_DISPLAY_NAME = "Minecraft (Basic)"
MOD_IDENTIFIER = "minecraft"


def strip_namespace(reference):
    return reference.split(":", 1)[1] if ":" in reference else reference


def find_minecraft_root(root_directory):
    for candidate in (
        root_directory / "assets" / "minecraft",
        root_directory / "minecraft",
        root_directory,
    ):
        if (candidate / "blockstates").is_dir():
            return candidate
    raise FileNotFoundError(f"Pasta blockstates/ não encontrada em {root_directory}")


def pick_model_reference(blockstate):
    variants = blockstate.get("variants")
    if not variants:
        return None
    if "" in variants:
        entry = variants[""]
    else:
        best_key = max(
            variants,
            key=lambda key: sum(
                1 for token in key.split(",") if token in PREFERRED_VARIANT_PROPERTIES
            ),
        )
        entry = variants[best_key]
    if isinstance(entry, list):
        if not entry:
            return None
        entry = entry[0]
    return entry.get("model")


def resolve_model(models_directory, model_reference):
    chain = []
    current = strip_namespace(model_reference)
    visited = set()

    while current and current not in visited:
        visited.add(current)
        model_path = models_directory / f"{current}.json"
        if not model_path.is_file():
            chain.append((current, {}))
            break
        data = json.loads(model_path.read_text(encoding="utf-8"))
        chain.append((current, data))
        parent = data.get("parent")
        current = strip_namespace(parent) if parent else None

    parents = {name for name, _ in chain}
    raw_textures = {}
    for _, data in reversed(chain):
        raw_textures.update(data.get("textures", {}))

    resolved_textures = {}
    for key, value in raw_textures.items():
        hops = set()
        while isinstance(value, str) and value.startswith("#"):
            target = value[1:]
            if target in hops or target not in raw_textures:
                value = None
                break
            hops.add(target)
            value = raw_textures[target]
        if isinstance(value, str) and not value.startswith("#"):
            resolved_textures[key] = strip_namespace(value)

    return parents, resolved_textures


def export_texture(textures_input, textures_output, texture_reference, resolution, cache):
    if texture_reference in cache:
        return cache[texture_reference]

    source_path = textures_input / f"{strip_namespace(texture_reference)}.png"
    if not source_path.is_file():
        return None

    image = Image.open(source_path).convert("RGBA")
    width, height = image.size
    if width != height:
        side = min(width, height)
        image = image.crop((0, 0, side, side))
    if image.size != (resolution, resolution):
        image = image.resize((resolution, resolution), Image.Resampling.NEAREST)

    has_alpha = image.getchannel("A").getextrema()[0] < 255
    stem = strip_namespace(texture_reference).replace("/", "_")
    if stem.startswith("block_"):
        stem = stem[len("block_"):]

    image.save(textures_output / f"{stem}.png", format="PNG")
    result = (f"{MOD_IDENTIFIER}:{stem}", has_alpha)
    cache[texture_reference] = result
    return result


def map_basic_block(parents, textures, export):
    if parents & CROSS_PARENTS:
        cross = export(textures.get("cross"))
        if cross:
            return "builtin:cross", cross[0], True, False

    if parents & CUBE_ALL_PARENTS:
        everything = export(textures.get("all"))
        if everything:
            return "builtin:cube", everything[0], everything[1], True

    if parents & CUBE_COLUMN_PARENTS:
        end = export(textures.get("end"))
        side = export(textures.get("side"))
        if end and side:
            return (
                "builtin:cube",
                {"top": end[0], "bottom": end[0], "sides": side[0]},
                end[1] or side[1],
                True,
            )

    if parents & CUBE_BOTTOM_TOP_PARENTS:
        top = export(textures.get("top"))
        bottom = export(textures.get("bottom"))
        side = export(textures.get("side"))
        if top and bottom and side:
            return (
                "builtin:cube",
                {"top": top[0], "bottom": bottom[0], "sides": side[0]},
                top[1] or bottom[1] or side[1],
                True,
            )

    if parents & ORIENTABLE_PARENTS:
        top = export(textures.get("top"))
        front = export(textures.get("front"))
        side = export(textures.get("side"))
        bottom = export(textures.get("bottom")) or top
        if top and bottom and front and side:
            return (
                "builtin:cube",
                {
                    "top": top[0],
                    "bottom": bottom[0],
                    "front": front[0],
                    "sides": side[0],
                },
                top[1] or bottom[1] or front[1] or side[1],
                True,
            )

    return None


def transpile(assets_directory, output_directory, resolution):
    minecraft_root = find_minecraft_root(assets_directory)
    blocks_output = output_directory / "blocks"
    textures_output = output_directory / "textures"
    blocks_output.mkdir(parents=True, exist_ok=True)
    textures_output.mkdir(parents=True, exist_ok=True)

    texture_cache = {}

    def export(texture_reference):
        if not texture_reference:
            return None
        return export_texture(
            minecraft_root / "textures",
            textures_output,
            texture_reference,
            resolution,
            texture_cache,
        )

    converted = []
    skipped = 0

    for blockstate_file in sorted((minecraft_root / "blockstates").glob("*.json")):
        name = blockstate_file.stem
        if name in SKIPPED_BLOCK_NAMES:
            skipped += 1
            continue

        blockstate = json.loads(blockstate_file.read_text(encoding="utf-8"))
        model_reference = pick_model_reference(blockstate)
        if not model_reference:
            skipped += 1
            continue

        parents, textures = resolve_model(minecraft_root / "models", model_reference)
        mapped = map_basic_block(parents, textures, export)
        if not mapped:
            skipped += 1
            continue

        mesh, texture_field, transparent, solid = mapped
        block_definition = {
            "name": name,
            "mesh": mesh,
            "texture": texture_field,
            "transparent": transparent,
            "solid": solid,
            "cast_shadows": solid and not transparent,
        }
        if not solid:
            block_definition["physics"] = {"blocking": False, "hittable": True}

        (blocks_output / f"{name}.json").write_text(
            json.dumps(block_definition, indent=2), encoding="utf-8"
        )
        converted.append(name)

    manifest = {
        "id": MOD_IDENTIFIER,
        "version": MOD_VERSION,
        "name": MOD_DISPLAY_NAME,
        "block_order": sorted(converted),
    }
    (output_directory / "mod.json").write_text(
        json.dumps(manifest, indent=2), encoding="utf-8"
    )

    return len(converted), len(texture_cache), skipped


def main():
    parser = argparse.ArgumentParser(
        description="Transpilador básico Minecraft -> Vox Engine mod."
    )
    parser.add_argument("assets_dir", type=Path)
    parser.add_argument("-o", "--out-dir", type=Path, default=Path("mods/minecraft"))
    parser.add_argument("--resolution", type=int, default=16)
    arguments = parser.parse_args()

    block_count, texture_count, skipped = transpile(
        arguments.assets_dir, arguments.out_dir, arguments.resolution
    )
    print(
        f"Gerados {block_count} blocos e {texture_count} texturas em "
        f"{arguments.out_dir} ({skipped} ignorados)."
    )


if __name__ == "__main__":
    main()
