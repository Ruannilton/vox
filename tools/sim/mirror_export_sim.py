import random
import re
from pathlib import Path

from ores_sim import generate_vein_offsets, hash_combine

CHUNK_SIZE = 32
CHUNK_VOXEL_COUNT = CHUNK_SIZE**3
EXPORT_THREADS = 64
ORE_CELL_SIZE = 16
SHADER_DIRECTORY = Path(__file__).resolve().parents[2] / "src/assets/shaders"


def shader_constant(relative_path, name):
    text = (SHADER_DIRECTORY / relative_path).read_text(encoding="utf-8")
    return int(re.search(rf"\b{name}\s*=\s*(\d+)u?;", text).group(1))


def dense_index(coordinate):
    return coordinate[0] | coordinate[2] << 5 | coordinate[1] << 10


def mirror_index(coordinate):
    return coordinate[1] | coordinate[2] << 5 | coordinate[0] << 10


def coordinate_from_mirror_index(index):
    return index >> 10, index & 31, (index >> 5) & 31


def export_writes(voxels_per_group):
    for group in range(CHUNK_VOXEL_COUNT // voxels_per_group):
        group_writes = [
            group * voxels_per_group + thread + offset
            for offset in range(0, voxels_per_group, EXPORT_THREADS)
            for thread in range(EXPORT_THREADS)
        ]
        yield group_writes


def check_export(voxels_per_group):
    generator = random.Random(7)
    dense = [generator.randrange(1 << 16) for _ in range(CHUNK_VOXEL_COUNT)]
    exported = [None] * CHUNK_VOXEL_COUNT
    for group_writes in export_writes(voxels_per_group):
        assert group_writes == list(range(group_writes[0], group_writes[0] + voxels_per_group))
        for index in group_writes:
            assert exported[index] is None
            exported[index] = dense[dense_index(coordinate_from_mirror_index(index))]
    for x in range(CHUNK_SIZE):
        for y in range(CHUNK_SIZE):
            for z in range(CHUNK_SIZE):
                coordinate = (x, y, z)
                assert coordinate_from_mirror_index(mirror_index(coordinate)) == coordinate
                assert exported[mirror_index(coordinate)] == dense[dense_index(coordinate)]


def vein_shapes():
    text = (Path(__file__).parent / "ores_sim.py").read_text(encoding="utf-8")
    body = text[text.index("def generate_vein_offsets"):]
    body = body[: body.index("\ndef ", 1)]
    return sorted(set(re.findall(r'shape == "(\w+)"', body)) | {"cluster"})


def check_vein_reach(maximum_reach, maximum_offsets):
    widest = {}
    for shape in vein_shapes():
        for size in range(1, maximum_offsets + 1):
            for seed in range(12):
                for offset in generate_vein_offsets(hash_combine(seed, size), size, shape):
                    widest[shape] = max(widest.get(shape, 0), *map(abs, offset))
    assert max(widest.values()) <= maximum_reach, widest
    return widest


def anchor_reaches_chunk(anchor, maximum_reach):
    return all(-maximum_reach <= axis < CHUNK_SIZE + maximum_reach for axis in anchor)


def check_anchor_shortcut(maximum_reach, maximum_offsets):
    generator = random.Random(11)
    skipped = 0
    for _ in range(4000):
        anchor = tuple(generator.randrange(-ORE_CELL_SIZE, 3 * ORE_CELL_SIZE) for _ in range(3))
        if anchor_reaches_chunk(anchor, maximum_reach):
            continue
        skipped += 1
        shape = generator.choice(vein_shapes())
        size = generator.randrange(1, maximum_offsets + 1)
        for offset in generate_vein_offsets(generator.getrandbits(32), size, shape):
            voxel = [anchor[axis] + offset[axis] for axis in range(3)]
            assert not all(0 <= axis < CHUNK_SIZE for axis in voxel)
    return skipped


def check_altitude_shortcut():
    for origin in range(-64, 128, CHUNK_SIZE):
        for altitude_min in range(-70, 140, 7):
            for altitude_max in range(altitude_min, 140, 9):
                reaches = altitude_max >= origin and altitude_min < origin + CHUNK_SIZE
                expected = any(
                    altitude_min <= y <= altitude_max for y in range(origin, origin + CHUNK_SIZE)
                )
                assert reaches == expected


def main():
    voxels_per_group = shader_constant("lib/constants.slang", "MIRROR_EXPORT_VOXELS_PER_GROUP")
    maximum_reach = shader_constant("worldgen_underground.slang", "ORE_MAX_VEIN_REACH")
    maximum_offsets = shader_constant("worldgen_underground.slang", "ORE_MAX_VEIN_OFFSETS")
    check_export(voxels_per_group)
    widest = check_vein_reach(maximum_reach, maximum_offsets)
    skipped = check_anchor_shortcut(maximum_reach, maximum_offsets)
    check_altitude_shortcut()
    print(f"mirror_export_sim OK: alcance por forma={widest}, ancoras descartadas={skipped}/4000")


if __name__ == "__main__":
    main()
