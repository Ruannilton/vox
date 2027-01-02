import random
import re
import sys
from pathlib import Path

import numpy as np

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
SHADER_LIBRARY = REPOSITORY_ROOT / "src" / "assets" / "shaders" / "lib"
SAMPLES = 20000
QUAD_INDICES = (0, 1, 2, 0, 2, 3)
ITEM_COUNTS = (0, 1, 255, 256, 257, 65535, 65536, 116000, 1048576)
GROUP_COUNT_LIMIT = 65535
TUFT_BIT = 8
VISIBLE_DIFFERENCE = 32
MEAN_DIFFERENCE_LIMIT = 1.0
VISIBLE_PIXEL_LIMIT = 0.005
NOISE_FACTOR = 1.5
MEMORY_LIMIT_BYTES = 64 * 1024 * 1024
RIVER_FALL_BLOCK_LIMIT = 4096
HEAVY_ITEM_LIMIT = 131072
HEAVY_MESHLET_TRIANGLES = 126
MOB_MESHLET_LIMIT = 16384
MOB_MESHLET_TRIANGLES = 126
RECORD_BYTES = {
    "TERRAIN_FACE": 8,
    "COARSE_FACE": 4,
    "HEAVY_TRIANGLE": 4,
    "MOB_TRIANGLE": 4,
    "FLUID_FACE": 16,
    "MACRO_WATER_QUAD": 16,
    "RIVER_FALL_QUAD": 4,
}
LIST_GROUPS = (
    ("TERRAIN_FACE", "COARSE_FACE", "HEAVY_TRIANGLE"),
    ("MOB_TRIANGLE",),
    ("TERRAIN_FACE", "HEAVY_TRIANGLE"),
    ("FLUID_FACE", "MACRO_WATER_QUAD", "RIVER_FALL_QUAD"),
)


def read_shader(name: str) -> str:
    return (SHADER_LIBRARY / name).read_text(encoding="utf-8")


def read_entry(name: str) -> str:
    return (SHADER_LIBRARY.parent / name).read_text(encoding="utf-8")


def shader_value(text: str, name: str) -> int:
    return int(re.search(rf"static const uint\s+{name}\s*=\s*(0x[0-9A-Fa-f]+|\d+)u?;", text)[1], 0)


def shader_constants() -> dict[str, int]:
    text = read_shader("constants.slang")
    return {key: int(value) for key, value in re.findall(r"static const uint (\w+)\s*=\s*(\d+)u?;", text)}


def cube_face_triangles() -> list[tuple[int, ...]]:
    body = read_shader("geometry_vertices.slang").split("CUBE_FACE_TRIANGLES[12] = {")[1].split("};")[0]
    return [tuple(map(int, match)) for match in re.findall(r"uint3\((\d)u, (\d)u, (\d)u\)", body)]


def pack_face(visible: int, brick: int, voxel: int, is_template: bool, block: int, primitive: int) -> tuple[int, int]:
    return visible | brick << 16 | voxel << 26 | int(is_template) << 31, block | primitive << 16


def unpack_face(location: int, surface: int) -> tuple[int, int, int, bool, int, int]:
    return (
        location & 0xFFFF,
        location >> 16 & 1023,
        location >> 26 & 31,
        bool(location >> 31),
        surface & 0xFFFF,
        surface >> 16 & 0xFF,
    )


def random_face(generator: random.Random) -> tuple[int, int, int, bool, int, int]:
    is_template = generator.random() < 0.5
    primitive = generator.randrange(192) if is_template else generator.randrange(6) | generator.choice((0, TUFT_BIT))
    return (
        generator.randrange(65536), generator.randrange(1024), generator.randrange(32),
        is_template, generator.randrange(65536), primitive,
    )


def records_survive_packing() -> bool:
    generator = random.Random(1)
    faces = [(65535, 1023, 31, True, 65535, 191), *(random_face(generator) for _ in range(SAMPLES))]
    return all(unpack_face(*pack_face(*face)) == face and max(pack_face(*face)) < 2**32 for face in faces)


def quad_corner(face: int, corner: int) -> int:
    if face == 0:
        return (4 - corner) & 3
    return corner ^ corner >> 1 if face == 5 else corner


def rotated(triangle: tuple[int, ...]) -> tuple[int, ...]:
    start = triangle.index(min(triangle))
    return triangle[start:] + triangle[:start]


def quads_match_the_mesh_shader() -> bool:
    triangles = cube_face_triangles()
    for face in range(6):
        corners = [quad_corner(face, index) for index in QUAD_INDICES]
        built = {rotated(tuple(corners[:3])), rotated(tuple(corners[3:]))}
        if built != {rotated(triangle) for triangle in triangles[face * 2 : face * 2 + 2]}:
            return False
    return True


def template_triangle_is_kept() -> bool:
    corners = [min(index, 2) for index in QUAD_INDICES]
    return corners[:3] == [0, 1, 2] and len(set(corners[3:])) < 3


def dispatch_visits_every_item(constants: dict[str, int]) -> bool:
    row = constants["GEOMETRY_LIST_GROUPS_PER_ROW"]
    for item_count in ITEM_COUNTS:
        groups_x, groups_y = min(item_count, row), (item_count + row - 1) // row
        if max(groups_x, groups_y) > GROUP_COUNT_LIMIT:
            return False
        items = (np.arange(groups_y)[:, None] * row + np.arange(groups_x)).ravel()
        if not np.array_equal(items[items < item_count], np.arange(item_count)):
            return False
    return True


def allocate(counter: int, wave_faces: list[int], capacity: int) -> tuple[int, list[int], bool]:
    written, has_overflowed = [], False
    for count in wave_faces:
        first, counter = counter, counter + count
        has_overflowed |= first + count > capacity
        written.extend(range(first, min(first + count, capacity)))
    return counter, written, has_overflowed


def draw_commands(first: int, count: int, faces_per_draw: int) -> list[tuple[int, int]]:
    return [
        (min(count - drawn, faces_per_draw) * 6, (first + drawn) * 4) for drawn in range(0, count, faces_per_draw)
    ]


def drawn_faces(commands: list[tuple[int, int]], faces_per_draw: int) -> np.ndarray:
    indices = (np.arange(faces_per_draw)[:, None] * 4 + np.array(QUAD_INDICES)).ravel()
    if indices.max() > 65535:
        raise ValueError("o buffer de índices não cabe em 16 bits")
    return np.concatenate([(indices[:count] + offset)[::6] // 4 for count, offset in commands] or [np.array([], int)])


def phases_draw_their_own_faces(constants: dict[str, int], first_faces: int, second_faces: int) -> bool:
    capacity, faces_per_draw = constants["TERRAIN_FACE_CAPACITY"], constants["GEOMETRY_LIST_QUADS_PER_DRAW"]
    counter, expected_overflow = 0, first_faces + second_faces > capacity
    drawn, overflowed = [], False
    for faces in (first_faces, second_faces):
        base = min(counter, capacity)
        waves = [96] * (faces // 96) + [faces % 96]
        counter, written, wave_overflow = allocate(counter, waves, capacity)
        overflowed |= wave_overflow
        commands = draw_commands(base, min(counter, capacity) - base, faces_per_draw)
        if len(commands) > constants["GEOMETRY_LIST_DRAW_MAXIMUM"]:
            return False
        phase_faces = drawn_faces(commands, faces_per_draw)
        if not np.array_equal(phase_faces, np.array(written, int)):
            return False
        drawn.append(phase_faces)
    total = np.concatenate(drawn)
    return overflowed == expected_overflow and np.array_equal(total, np.arange(min(counter, capacity)))


def triangle_commands_cover_both_phases(first_triangles: int, second_triangles: int, capacity: int) -> bool:
    covered, counter = [], 0
    for triangles in (first_triangles, second_triangles):
        base = min(counter, capacity)
        counter += triangles
        count = min(counter, capacity) - base
        vertices = np.arange(base * 3, (base + count) * 3)
        covered.append(vertices // 3)
    drawn = np.concatenate(covered)
    return np.array_equal(drawn[::3], np.arange(min(counter, capacity)))


def fields_fit(fields: list[tuple[int, int, int]], bits: int = 32) -> bool:
    used = 0
    for shift, width, maximum in fields:
        mask = ((1 << width) - 1) << shift
        if maximum >= 1 << width or used & mask or mask >> bits:
            return False
        used |= mask
    return True


def coarse_record_fits() -> bool:
    lod = read_entry("lod.slang")
    plane, cell = shader_value(lod, "COARSE_FACE_PLANE_SHIFT"), shader_value(lod, "COARSE_FACE_CELL_SHIFT")
    return shader_value(lod, "COARSE_FACE_ITEM_MASK") == (1 << plane) - 1 and fields_fit(
        [(0, 16, 65535), (16, 6, 63), (plane, 4, 11), (cell, 2, 3), (28, 1, 1)]
    )


def triangle_record_fits(shader: str, prefix: str, item_maximum: int, triangles_maximum: int) -> bool:
    text = read_entry(shader)
    shift = shader_value(text, f"{prefix}_SHIFT")
    return shader_value(text, f"{prefix}_ITEM_MASK") == (1 << shift) - 1 and fields_fit(
        [(0, shift, item_maximum), (shift, 32 - shift, triangles_maximum - 1)]
    )


def river_fall_record_fits() -> bool:
    fluid = read_entry("fluid_render.slang")
    column, drop, quad = (shader_value(fluid, f"RIVER_FALL_{name}_SHIFT") for name in ("COLUMN", "DROP", "QUAD"))
    return fields_fit([(0, column, RIVER_FALL_BLOCK_LIMIT - 1), (column, 4, 15), (drop, 4, 15), (quad, 32 - quad, 4)])


def macro_quads_survive_packing() -> bool:
    generator = random.Random(2)
    for _ in range(SAMPLES):
        origin = tuple(generator.randrange(-2**20, 2**20) * 32 for _ in range(2))
        corners = [(origin[0] + generator.randrange(33), origin[1] + generator.randrange(33)) for _ in range(4)]
        level = generator.randrange(65536)
        words = [(level & 0xFF) << 24, (level >> 8) << 24]
        for index, corner in enumerate(corners):
            packed = corner[0] - origin[0] | corner[1] - origin[1] << 6
            words[index >> 1] |= packed << (index & 1) * 12
        unpacked = []
        for index in range(4):
            packed = words[index >> 1] >> (index & 1) * 12
            unpacked.append((origin[0] + (packed & 63), origin[1] + (packed >> 6 & 63)))
        if unpacked != corners or words[0] >> 24 | words[1] >> 24 << 8 != level or max(words) >= 2**32:
            return False
    return True


def water_heights_keep_subpixel_precision() -> bool:
    heights = np.linspace(0.0, 1.0, SAMPLES)
    restored = np.round(heights * 65535.0) / 65535.0
    return float(np.abs(heights - restored).max()) < 1.0 / 65535.0 and restored[0] == 0.0 and restored[-1] == 1.0


def same_triangles(first: list[tuple[int, ...]], second: list[tuple[int, ...]], keeps_winding: bool) -> bool:
    normalize = rotated if keeps_winding else lambda triangle: tuple(sorted(triangle))
    return {normalize(triangle) for triangle in first} == {normalize(triangle) for triangle in second}


def remapped_quads_match() -> bool:
    def built(corner_of) -> list[tuple[int, ...]]:
        corners = [corner_of(index) for index in QUAD_INDICES]
        return [tuple(corners[:3]), tuple(corners[3:])]

    return (
        same_triangles(built(lambda corner: corner), [(0, 1, 2), (0, 2, 3)], True)
        and same_triangles(built(lambda corner: (4 - corner) & 3), [(0, 2, 1), (0, 3, 2)], True)
        and same_triangles(built(lambda corner: corner ^ corner >> 1), [(0, 3, 1), (0, 2, 3)], False)
    )


def list_bytes(constants: dict[str, int]) -> dict[str, int]:
    command_words = (
        constants["GEOMETRY_LIST_PHASES"]
        * constants["GEOMETRY_LIST_DRAW_MAXIMUM"]
        * constants["GEOMETRY_LIST_COMMAND_WORDS"]
    )
    header = 4 * (constants["GEOMETRY_LIST_STATE_WORDS"] + command_words)
    return {name: header + constants[f"{name}_CAPACITY"] * size for name, size in RECORD_BYTES.items()}


def aliased_peak_bytes(constants: dict[str, int]) -> int:
    sizes = list_bytes(constants)
    blocks: list[int] = []
    for group in LIST_GROUPS:
        free = list(range(len(blocks)))
        for size in sorted((sizes[name] for name in group), reverse=True):
            chosen = next((index for index in free if blocks[index] >= size), None)
            if chosen is None:
                blocks.append(size)
            else:
                free.remove(chosen)
    return sum(blocks)


def image_difference(first: np.ndarray, second: np.ndarray) -> tuple[float, float]:
    difference = np.abs(first.astype(np.int16) - second.astype(np.int16))
    return float(difference.mean()), float((difference.max(axis=-1) > VISIBLE_DIFFERENCE).mean())


def images_match(difference: tuple[float, float], noise: tuple[float, float] = (0.0, 0.0)) -> bool:
    mean_limit = max(MEAN_DIFFERENCE_LIMIT, noise[0] * NOISE_FACTOR)
    pixel_limit = max(VISIBLE_PIXEL_LIMIT, noise[1] * NOISE_FACTOR)
    return difference[0] <= mean_limit and difference[1] <= pixel_limit


def tolerance_finds_missing_geometry() -> bool:
    generator = np.random.default_rng(1)
    image = generator.integers(60, 200, (540, 960, 3), dtype=np.int16)
    grain = image + generator.integers(-1, 2, image.shape)
    hole = image.copy()
    hole[100:160, 100:160] = 0
    return images_match(image_difference(image, grain)) and not images_match(image_difference(image, hole))


def load_image(path: str) -> np.ndarray:
    from PIL import Image

    return np.asarray(Image.open(path).convert("RGB"))


def compare(arguments: list[str]) -> int:
    images = [load_image(path) for path in arguments]
    difference = image_difference(images[0], images[1])
    noise = image_difference(images[0], images[2]) if len(images) > 2 else (0.0, 0.0)
    matched = images_match(difference, noise)
    print(f"media={difference[0]:.3f} pixels_visiveis={difference[1]:.4%} ruido={noise[0]:.3f}/{noise[1]:.4%}")
    print("OK" if matched else "DIFERENTE")
    return 0 if matched else 1


def main(arguments: list[str]) -> int:
    if arguments[:1] == ["compare"] and len(arguments) in (3, 4):
        return compare(arguments[1:])
    constants = shader_constants()
    capacity = constants["TERRAIN_FACE_CAPACITY"]
    checks = {
        "registro de 8 bytes": records_survive_packing(),
        "quads iguais ao mesh shader": quads_match_the_mesh_shader(),
        "triangulo de template com sobra degenerada": template_triangle_is_kept(),
        "despacho em duas dimensoes": dispatch_visits_every_item(constants),
        "fases sem sobreposicao": phases_draw_their_own_faces(constants, 700001, 41234),
        "fase 1 vazia": phases_draw_their_own_faces(constants, 0, 20000),
        "lista cheia na fase 2": phases_draw_their_own_faces(constants, capacity - 96 * 3, 96 * 10),
        "triangulos nas duas fases": triangle_commands_cover_both_phases(5000, 300, 2**21)
        and triangle_commands_cover_both_phases(2**21 - 10, 300, 2**21),
        "registro do terreno distante": coarse_record_fits(),
        "registro dos modelos pesados": triangle_record_fits(
            "heavy.slang", "HEAVY_TRIANGLE", HEAVY_ITEM_LIMIT - 1, HEAVY_MESHLET_TRIANGLES
        ),
        "registro dos mobs": triangle_record_fits(
            "mob_render.slang", "MOB_TRIANGLE", MOB_MESHLET_LIMIT - 1, MOB_MESHLET_TRIANGLES
        ),
        "registro das quedas de rio": river_fall_record_fits(),
        "registro da agua macro": macro_quads_survive_packing(),
        "altura da agua em 16 bits": water_heights_keep_subpixel_precision(),
        "cantos remapeados": remapped_quads_match(),
        "memoria abaixo de 64 MiB": aliased_peak_bytes(constants) <= MEMORY_LIMIT_BYTES,
        "tolerancia de imagem": tolerance_finds_missing_geometry(),
    }
    for name, passed in checks.items():
        print(f"{'OK' if passed else 'FALHA'}: {name}")
    for name, size in list_bytes(constants).items():
        print(f"{name}: {size / 2**20:.1f} MiB para {constants[f'{name}_CAPACITY']} registros")
    print(f"pico com reaproveitamento: {aliased_peak_bytes(constants) / 2**20:.1f} MiB")
    return 0 if all(checks.values()) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
