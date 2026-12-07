import struct
import sys

BIOME_DEFINITION_FMT = "<2ffIIIIIIIIIIIQ"
BIOME_DEFINITION_SIZE = 64
WORLDGEN_PROBE_GLOBALS_FMT = "<QQIIII"
WORLDGEN_PROBE_GLOBALS_SIZE = 32


def fnv1a_64(data: bytes) -> int:
    value = 0xCBF29CE484222325
    for byte in data:
        value ^= byte
        value = (value * 0x00000100000001B3) & 0xFFFFFFFFFFFFFFFF
    return value


def resolve_conformance_table(biome_generators: list[str], default_generator: str) -> tuple[list[str], list[int]]:
    unique: list[str] = []
    if default_generator:
        unique.append(default_generator)
    for generator in biome_generators:
        resolved = generator or default_generator
        if resolved and resolved not in unique:
            unique.append(resolved)
    ids = [unique.index(generator or default_generator) for generator in biome_generators]
    return unique, ids


def main() -> int:
    assert struct.calcsize(BIOME_DEFINITION_FMT) == BIOME_DEFINITION_SIZE
    assert struct.calcsize(WORLDGEN_PROBE_GLOBALS_FMT) == WORLDGEN_PROBE_GLOBALS_SIZE

    packed = struct.pack(
        BIOME_DEFINITION_FMT,
        0.5,
        -0.25,
        32.0,
        1,
        2,
        3,
        4,
        0,
        2,
        1,
        8,
        0,
        1,
        16,
        0x1000_0000_0000_0040,
    )
    assert len(packed) == 64
    unpacked = struct.unpack(BIOME_DEFINITION_FMT, packed)
    assert unpacked[12] == 1
    assert unpacked[13] == 16
    assert unpacked[14] == 0x1000_0000_0000_0040

    unique_single, ids_single = resolve_conformance_table(
        ["CoreLayeredBiomeGen", "CoreLayeredBiomeGen"],
        "CoreLayeredBiomeGen",
    )
    assert unique_single == ["CoreLayeredBiomeGen"]
    assert ids_single == [0, 0]

    unique_multi, ids_multi = resolve_conformance_table(
        ["CoreLayeredBiomeGen", "PlateauBiomeGen", "CoreLayeredBiomeGen", "CavernBiomeGen"],
        "CoreLayeredBiomeGen",
    )
    assert unique_multi == ["CoreLayeredBiomeGen", "PlateauBiomeGen", "CavernBiomeGen"]
    assert ids_multi == [0, 1, 0, 2]

    hash_a = fnv1a_64(b"core:CoreClimatePipeline|CoreLayeredBiomeGen")
    hash_b = fnv1a_64(b"core:CoreClimatePipeline|CoreLayeredBiomeGen|PlateauBiomeGen")
    assert hash_a != hash_b

    print("worldgen_link_sim OK: BiomeDefinition=64B, WorldgenProbeGlobals=32B, conformances & hash verified")
    return 0


if __name__ == "__main__":
    sys.exit(main())
