import struct
import sys

MAX_QUERY_COLUMNS = 16
MAX_COMPONENT_SIZE_BYTES = 4096
MAX_QUERY_FILTERS = 4
INVALID_BLOCK_ID = 0xFFFFFFFF

FIELD_LAYOUT = {
    "bool": (1, 1, "<B"),
    "u8": (1, 1, "<B"),
    "i8": (1, 1, "<b"),
    "u16": (2, 2, "<H"),
    "i16": (2, 2, "<h"),
    "f32": (4, 4, "<f"),
    "i32": (4, 4, "<i"),
    "u32": (4, 4, "<I"),
    "block_ref": (4, 4, "<I"),
    "structure_ref": (4, 4, "<I"),
    "mob_species_ref": (4, 4, "<I"),
    "enum": (4, 4, "<I"),
    "f64": (8, 8, "<d"),
    "i64": (8, 8, "<q"),
    "u64": (8, 8, "<Q"),
    "block_tag_ref": (8, 8, "<Q"),
    "vec2_f32": (8, 4, "<2f"),
    "vec3_f32": (12, 4, "<3f"),
    "color_rgb": (12, 4, "<3f"),
    "vec3_i32": (12, 4, "<3i"),
    "vec4_f32": (16, 4, "<4f"),
}


def align_up(value: int, align: int) -> int:
    return (value + (align - 1)) & ~(align - 1)


def fnv1a_64(text: str) -> int:
    h = 0xCBF29CE484222325
    for b in text.encode("utf-8"):
        h ^= b
        h = (h * 0x00000100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def compute_pod_layout(fields: list[dict]) -> tuple[list[dict], int, int, int]:
    if not fields:
        return ([], 0, 1, 0)
    ordered = sorted(fields, key=lambda f: FIELD_LAYOUT[f["kind"]][1], reverse=True)
    offset = 0
    max_align = 1
    placed = []
    for f in ordered:
        size, align, fmt = FIELD_LAYOUT[f["kind"]]
        max_align = max(max_align, align)
        offset = align_up(offset, align)
        placed.append({**f, "offset": offset, "size": size, "fmt": fmt})
        offset += size
    total = align_up(offset, max_align)
    trailing_pad = total - offset
    return (placed, total, max_align, trailing_pad)


def resolve_semantic(kind: str, value, block_ids: dict, structure_ids: dict, variants=None):
    if kind == "block_ref" and isinstance(value, str):
        if not value or value.lower() == "none":
            return INVALID_BLOCK_ID
        return block_ids[value]
    if kind == "structure_ref" and isinstance(value, str):
        return structure_ids[value]
    if kind == "block_tag_ref" and isinstance(value, str):
        return fnv1a_64(value)
    if kind == "enum" and isinstance(value, str) and variants:
        return variants.index(value)
    if kind == "bool":
        return 1 if value else 0
    return value


def pack_component_bytes(fields: list[dict], values: dict, block_ids: dict, structure_ids: dict) -> bytes:
    placed, total, _, _ = compute_pod_layout(fields)
    if total > MAX_COMPONENT_SIZE_BYTES:
        raise ValueError(f"componente excede {MAX_COMPONENT_SIZE_BYTES} bytes: {total}")
    buf = bytearray(total)
    for f in placed:
        raw = values.get(f["name"], f["default"])
        resolved = resolve_semantic(f["kind"], raw, block_ids, structure_ids, f.get("enum_variants"))
        if f["kind"] in ("vec2_f32", "vec3_f32", "vec4_f32", "color_rgb", "vec3_i32"):
            struct.pack_into(f["fmt"], buf, f["offset"], *resolved)
        else:
            struct.pack_into(f["fmt"], buf, f["offset"], resolved)
    return bytes(buf)


def validate_query(columns: list[dict]) -> list[str]:
    issues = []
    if len(columns) > MAX_QUERY_COLUMNS:
        issues.append(f"limite de {MAX_QUERY_COLUMNS} colunas excedido: {len(columns)}")
    reads = set()
    writes = set()
    filters = 0
    for col in columns:
        comp = col["component"]
        access = col["access"]
        if access == "read":
            if comp in writes:
                issues.append(f"aliasing write+read em {comp}")
            if comp in reads:
                issues.append(f"read duplicado em {comp}")
            reads.add(comp)
        elif access == "write":
            if comp in reads or comp in writes:
                issues.append(f"aliasing write em {comp}")
            writes.add(comp)
        elif access in ("with", "without"):
            filters += 1
    if filters > MAX_QUERY_FILTERS:
        issues.append(f"filtros excedem {MAX_QUERY_FILTERS}: {filters}")
    return issues


def run_tests() -> None:
    mixed_fields = [
        {"name": "flag", "kind": "bool", "default": False},
        {"name": "small", "kind": "u8", "default": 0},
        {"name": "heat", "kind": "f32", "default": 1.0},
        {"name": "mask", "kind": "u64", "default": 0},
        {"name": "offset", "kind": "vec3_f32", "default": [1.0, 2.0, 3.0]},
        {"name": "mode", "kind": "enum", "default": "active", "enum_variants": ["idle", "active"]},
    ]
    placed, total, max_align, trailing_pad = compute_pod_layout(mixed_fields)
    assert max_align == 8, max_align
    assert total % max_align == 0, (total, max_align)
    assert trailing_pad == 2, trailing_pad
    assert placed[0]["name"] == "mask" and placed[0]["offset"] == 0

    torch_fields = [
        {"name": "remaining", "kind": "f32", "default": 3600.0},
        {"name": "capacity", "kind": "f32", "default": 3600.0},
        {"name": "burn_rate_per_tick", "kind": "f32", "default": 1.0},
        {"name": "low_fuel_threshold", "kind": "f32", "default": 0.25},
        {"name": "min_light_scale", "kind": "f32", "default": 0.2},
        {"name": "depleted_block_id", "kind": "block_ref", "default": "core:tocha_apagada"},
    ]
    blob = pack_component_bytes(
        torch_fields,
        {"remaining": 5.0},
        {"core:tocha_apagada": 42},
        {},
    )
    assert len(blob) == 24
    assert struct.unpack_from("<f", blob, 0)[0] == 5.0
    assert struct.unpack_from("<I", blob, 20)[0] == 42

    assert fnv1a_64("edible_grass") != fnv1a_64("edible_wood")
    assert fnv1a_64("fn init() {}") == fnv1a_64("fn init() {}")

    assert validate_query([{"component": "a", "access": "write"}, {"component": "a", "access": "read"}])
    assert validate_query([{"component": "a", "access": "write"}, {"component": "a", "access": "write"}])
    assert validate_query([{"component": "a", "access": "read"}, {"component": "a", "access": "read"}])
    assert not validate_query([{"component": "a", "access": "write"}, {"component": "b", "access": "with"}])
    assert validate_query([{"component": f"c{i}", "access": "read"} for i in range(MAX_QUERY_COLUMNS + 1)])

    oversized = [{"name": f"v{i}", "kind": "vec4_f32", "default": [0.0] * 4} for i in range(257)]
    try:
        pack_component_bytes(oversized, {}, {}, {})
        raise AssertionError("deveria falhar acima de 4096 bytes")
    except ValueError:
        pass

    print("dynamic_ecs_sim.py: TODOS OS TESTES PASSARAM")


if __name__ == "__main__":
    run_tests()
    sys.exit(0)
