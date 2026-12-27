import random

from shader_constants import ENGINE, SHADERS, expect, read_constant

CONSTANTS = SHADERS / "lib" / "constants.slang"
BIOME_MAP = ENGINE / "voxel_biome_map.rs"
TILES = read_constant(CONSTANTS, "BIOME_MAP_TILES_PER_AXIS")
TILE_SHIFT = read_constant(CONSTANTS, "BIOME_MAP_TILE_SHIFT")
MAP_SIZE = read_constant(CONSTANTS, "BIOME_MAP_SIZE")
BLOCKS_PER_TEXEL = int(read_constant(CONSTANTS, "BIOME_MAP_BLOCKS_PER_TEXEL"))
TEXELS_PER_TILE = read_constant(BIOME_MAP, "BIOME_MAP_TEXELS_PER_TILE")
UPLOADS_PER_FRAME = read_constant(BIOME_MAP, "TILE_UPLOADS_PER_FRAME")
BLOCKS_PER_TILE = TEXELS_PER_TILE * BLOCKS_PER_TEXEL


def tile_slot(tile):
    return (tile[1] % TILES) * TILES + tile[0] % TILES


def shader_slot_and_texel(texel):
    wrapped = [axis & (MAP_SIZE - 1) for axis in texel]
    tile = [axis >> TILE_SHIFT for axis in wrapped]
    local = [axis & (TEXELS_PER_TILE - 1) for axis in wrapped]
    return tile[1] * TILES + tile[0], local[1] * TEXELS_PER_TILE + local[0]


class SlidingMap:
    def __init__(self):
        self.origin = None
        self.stored = [None] * (TILES * TILES)

    def move(self, camera):
        origin = tuple(axis // BLOCKS_PER_TILE - TILES // 2 for axis in camera)
        if origin == self.origin:
            return 0
        self.origin = origin
        written = 0
        for z in range(origin[1], origin[1] + TILES):
            for x in range(origin[0], origin[0] + TILES):
                slot = tile_slot((x, z))
                if self.stored[slot] != (x, z):
                    self.stored[slot] = (x, z)
                    written += 1
        return written

    def sample_is_valid(self, block):
        texel = [axis // BLOCKS_PER_TEXEL for axis in block]
        minimum = [axis * TEXELS_PER_TILE for axis in self.origin]
        clamped = [
            min(max(texel[axis], minimum[axis]), minimum[axis] + MAP_SIZE - 1) for axis in range(2)
        ]
        slot, _ = shader_slot_and_texel(clamped)
        return self.stored[slot] == tuple(axis // TEXELS_PER_TILE for axis in clamped)


def main():
    expect(TILES * TEXELS_PER_TILE == MAP_SIZE and 1 << TILE_SHIFT == TEXELS_PER_TILE, "shader e engine usam o mesmo mapa")
    generator = random.Random(99)
    addresses = {
        shader_slot_and_texel((x, z)) for x in range(-300, -300 + MAP_SIZE) for z in range(170, 170 + MAP_SIZE)
    }
    expect(len(addresses) == MAP_SIZE * MAP_SIZE, "cada texel da janela tem um endereço próprio")

    sliding = SlidingMap()
    expect(sliding.move((0, 0)) == TILES * TILES, "a primeira janela grava o mapa inteiro")
    position = [0.0, 0.0]
    largest_write = 0
    for step in range(3000):
        if step == 1500:
            position = [-51234.0, 87654.0]
        position[0] += generator.uniform(-2.0, 12.0)
        position[1] += generator.uniform(-12.0, 2.0)
        camera = tuple(int(axis) for axis in position)
        written = sliding.move(camera)
        if step == 1500:
            expect(written == TILES * TILES, "o teleporte troca todos os tiles")
        else:
            largest_write = max(largest_write, written)
        for _ in range(20):
            block = [axis + generator.randint(-3000, 3000) for axis in camera]
            if not sliding.sample_is_valid(block):
                raise SystemExit(f"FALHOU: tile antigo lido em {block}")
    expect(True, "nenhuma leitura devolve tile de outra posição, dentro ou fora da janela")
    expect(largest_write <= UPLOADS_PER_FRAME, f"caminhada grava no máximo {largest_write} tiles por vez (limite {UPLOADS_PER_FRAME})")


if __name__ == "__main__":
    main()
