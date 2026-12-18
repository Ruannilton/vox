import json
import tempfile
import unittest
from pathlib import Path

from PIL import Image

from mc2vmod import transpile


def write_json(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data), encoding="utf-8")


def write_png(path, size, alpha=255):
    path.parent.mkdir(parents=True, exist_ok=True)
    Image.new("RGBA", size, (10, 20, 30, alpha)).save(path)


class TranspileTest(unittest.TestCase):
    def test_end_to_end(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            minecraft = root / "in" / "assets" / "minecraft"
            for name, parent, textures in (
                ("stone", "block/cube_all", {"all": "minecraft:block/stone"}),
                (
                    "oak_log",
                    "block/cube_column",
                    {"end": "block/oak_log_top", "side": "block/oak_log"},
                ),
                ("poppy", "block/cross", {"cross": "block/poppy"}),
            ):
                write_json(
                    minecraft / "blockstates" / f"{name}.json",
                    {"variants": {"": {"model": f"minecraft:block/{name}"}}},
                )
                write_json(
                    minecraft / "models" / "block" / f"{name}.json",
                    {"parent": f"minecraft:{parent}", "textures": textures},
                )
            write_json(minecraft / "blockstates" / "air.json", {"variants": {"": {"model": "block/air"}}})
            write_png(minecraft / "textures" / "block" / "stone.png", (16, 16))
            write_png(minecraft / "textures" / "block" / "oak_log_top.png", (16, 16))
            write_png(minecraft / "textures" / "block" / "oak_log.png", (16, 48))
            write_png(minecraft / "textures" / "block" / "poppy.png", (16, 16), alpha=0)

            output = root / "out"
            blocks, textures, skipped = transpile(root / "in", output, 32)

            self.assertEqual((blocks, textures, skipped), (3, 4, 1))
            manifest = json.loads((output / "mod.json").read_text(encoding="utf-8"))
            self.assertEqual(manifest["block_order"], ["oak_log", "poppy", "stone"])
            poppy = json.loads((output / "blocks" / "poppy.json").read_text(encoding="utf-8"))
            self.assertEqual(poppy["mesh"], "builtin:cross")
            self.assertFalse(poppy["solid"])
            self.assertEqual(poppy["physics"], {"blocking": False, "hittable": True})
            log = json.loads((output / "blocks" / "oak_log.json").read_text(encoding="utf-8"))
            self.assertEqual(log["texture"]["sides"], "minecraft:oak_log")
            self.assertEqual(Image.open(output / "textures" / "oak_log.png").size, (32, 32))


if __name__ == "__main__":
    unittest.main()
