import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from biomes import write_biomes
from blocks import append_block_order, retag_existing_blocks, write_building_blocks
from check import find_problems
from foliage import write_foliage
from meshes import write_meshes
from mobs import write_mobs
from ores import write_ores
from output import CORE_DIRECTORY, discard_stale_files
from plants import write_plants
from sounds import write_sounds
from structures import write_structures
from trees import write_trees

GENERATED_BLOCKS = Path(__file__).with_name("generated_blocks.txt")


def main() -> int:
    previous = set(GENERATED_BLOCKS.read_text(encoding="utf-8").split()) if GENERATED_BLOCKS.exists() else set()
    write_meshes()
    blocks = write_building_blocks()
    write_plants(blocks)
    write_trees(blocks)
    retag_existing_blocks()
    write_foliage()
    write_mobs()
    write_biomes(write_structures())
    write_ores()
    write_sounds()
    append_block_order(blocks.names, previous)
    GENERATED_BLOCKS.write_text("\n".join(blocks.names) + "\n", encoding="utf-8")
    discard_stale_files()
    problems = find_problems(CORE_DIRECTORY)
    for problem in problems:
        print(problem)
    print(f"{len(blocks.names)} blocos gerados, {len(problems)} problemas")
    return 1 if problems else 0


if __name__ == "__main__":
    raise SystemExit(main())
