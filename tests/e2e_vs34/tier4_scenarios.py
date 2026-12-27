#!/usr/bin/env python3
from __future__ import annotations

import json
import tempfile
from pathlib import Path

from common import (
    BIN_DIR,
    FIXTURES_DIR,
    MODS_CORE_DIR,
    TestCase,
    build_vox_tools_into,
    create_synthetic_mod,
    get_telemetry_dir,
    parse_spirv_entrypoints,
    parse_vpack_header,
    run_cmd,
    run_vox_replay,
    snapshot_all_telemetry_jsons,
    validate_vox_run,
)


def t4_s1_plains_monolith_explore() -> tuple[bool, str]:
    mono = MODS_CORE_DIR / "structures" / "poco_dos_desejos_prado.json"
    plan = MODS_CORE_DIR / "biomes" / "prado_florido.json"
    if not mono.is_file() or not plan.is_file():
        return False, "missing mods/core/structures/poco_dos_desejos_prado.json or prado_florido.json"
    if "poco_dos_desejos_prado" not in plan.read_text(encoding="utf-8", errors="replace"):
        return False, "prado_florido.json does not link poco_dos_desejos_prado"

    vpack_path = BIN_DIR / "game.vpack"
    if not vpack_path.is_file():
        return False, f"missing {vpack_path}"
    hdr = parse_vpack_header(vpack_path)
    if hdr["version"] != 2 or hdr["structure_count"] < 1:
        return False, f"bin/game.vpack is not v2 with structures: {hdr}"

    res = run_vox_replay(
        BIN_DIR / "vox.exe",
        FIXTURES_DIR / "e2e_base.ini",
        FIXTURES_DIR / "e2e_replay_s1_monolith_explore.jsonl",
    )
    return validate_vox_run(res, expect_teardown=False, expect_replay_clean=True)


def t4_s2_crystal_lighting_telemetry() -> tuple[bool, str]:
    mono = MODS_CORE_DIR / "structures" / "poco_dos_desejos_prado.json"
    if not mono.is_file():
        return False, f"missing {mono}"
    before = snapshot_all_telemetry_jsons()
    res = run_vox_replay(
        BIN_DIR / "vox.exe",
        FIXTURES_DIR / "e2e_base.ini",
        FIXTURES_DIR / "e2e_replay_s2_crystal_telemetry.jsonl",
    )
    ok, msg = validate_vox_run(res, expect_teardown=False, expect_replay_clean=True)
    if not ok:
        for f in snapshot_all_telemetry_jsons() - before:
            f.unlink(missing_ok=True)
        return False, msg

    tel_dir = get_telemetry_dir(res.reported_version or None)
    after = snapshot_all_telemetry_jsons()
    created = sorted(after - before)
    matching = [p for p in created if p.parent == tel_dir]
    if not matching:
        for f in created:
            f.unlink(missing_ok=True)
        return False, f"no TelemetrySnapshot JSON produced in {tel_dir}"
    try:
        snap = json.loads(matching[-1].read_text(encoding="utf-8"))
        if not snap.get("heaps") or "times_us" not in snap:
            return False, "TelemetrySnapshot JSON missing heaps or times_us"
    finally:
        for f in created:
            f.unlink(missing_ok=True)
    return True, "crystal lighting & TelemetrySnapshot workload passed cleanly"


def t4_s3_player_structure_edits() -> tuple[bool, str]:
    vpack_path = BIN_DIR / "game.vpack"
    if not vpack_path.is_file():
        return False, f"missing {vpack_path}"
    hdr = parse_vpack_header(vpack_path)
    if hdr["version"] != 2 or hdr["section_count"] != 27 or hdr["structure_count"] < 1:
        return False, f"bin/game.vpack is not v2 with structures: {hdr}"
    voxel_spv = BIN_DIR / "voxel.spv"
    if not voxel_spv.is_file():
        return False, f"missing {voxel_spv}"
    if "stamp_chunk_voxels" not in parse_spirv_entrypoints(voxel_spv):
        return False, "bin/voxel.spv missing stamp_chunk_voxels"

    res = run_vox_replay(
        BIN_DIR / "vox.exe",
        FIXTURES_DIR / "e2e_base.ini",
        FIXTURES_DIR / "e2e_replay_s3_structure_edits.jsonl",
    )
    ok, msg = validate_vox_run(res, expect_teardown=False, expect_replay_clean=True, expect_edits_clean=True)
    if not ok:
        return False, msg
    if "VS-20 CONSTRUÇÃO place:" not in res.log_text:
        return False, "log.txt missing 'VS-20 CONSTRUÇÃO place:' from MouseButton construction"
    if "VS-20 CONSTRUÇÃO remove:" not in res.log_text:
        return False, "log.txt missing 'VS-20 CONSTRUÇÃO remove:' from MouseButton removal"
    return True, "v2 structures + stamp_chunk_voxels + AddBlock/RemoveBlock/MouseButton edits passed cleanly"


def t4_s4_coarse_to_full_lod_teleport() -> tuple[bool, str]:
    vpack_path = BIN_DIR / "game.vpack"
    if not vpack_path.is_file():
        return False, f"missing {vpack_path}"
    hdr = parse_vpack_header(vpack_path)
    if hdr["version"] != 2 or hdr["structure_count"] < 1:
        return False, f"bin/game.vpack is not v2 with structures: {hdr}"

    voxel_spv = BIN_DIR / "voxel.spv"
    lod_spv = BIN_DIR / "lod.spv"
    if not voxel_spv.is_file() or not lod_spv.is_file():
        return False, "missing bin/voxel.spv or bin/lod.spv"
    if "stamp_chunk_voxels" not in parse_spirv_entrypoints(voxel_spv):
        return False, "bin/voxel.spv missing stamp_chunk_voxels"
    if "lod_stamp_cells" not in parse_spirv_entrypoints(lod_spv):
        return False, "bin/lod.spv missing lod_stamp_cells"

    res = run_vox_replay(
        BIN_DIR / "vox.exe",
        FIXTURES_DIR / "e2e_profiling.ini",
        FIXTURES_DIR / "e2e_replay_s4_lod_teleport.jsonl",
    )
    ok, msg = validate_vox_run(res, expect_teardown=False, expect_replay_clean=True)
    if not ok:
        return False, msg
    combined = res.log_text + "\n" + res.stdout
    if "VS-27: coarse" not in combined:
        return False, "missing 'VS-27: coarse' activity in runtime output"
    if "FINAL pose:" not in combined:
        return False, "missing 'FINAL pose:' confirmation after round-trip teleport"
    return True, "coarse-to-full LOD teleport workload completed cleanly"


def t4_s5_custom_mod_vpack_v2_workload() -> tuple[bool, str]:
    static_struct = json.loads((FIXTURES_DIR / "sample_static_structure.json").read_text(encoding="utf-8"))
    with tempfile.TemporaryDirectory(prefix="vox_e2e_t4_s5_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, vox_pack, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err

        core_vmod = tmp_path / "core.vmod"
        if run_cmd([str(vox_mod), str(MODS_CORE_DIR), "-o", str(core_vmod)]).returncode != 0:
            return False, "vox-mod core failed"

        custom_dir = create_synthetic_mod(
            tmp_path / "e2e_custom",
            mod_id="e2e_custom",
            dependencies=["core"],
            blocks={
                "e2e_tile": {"name": "e2e_tile", "mesh": "builtin:cube", "texture": "e2e_tile"}
            },
            biomes={
                "e2e_plateau": {
                    "name": "e2e_plateau",
                    "climate": {"temperature": 0.25, "humidity": 0.15},
                    "base_height": 34,
                    "surface_block": "e2e_tile",
                    "subsurface_block": "core:pedra",
                    "structures": [{"structure": "e2e_obelisk", "chance_per_mille": 35}],
                }
            },
            structures={"e2e_obelisk": static_struct},
            textures={"e2e_tile": b""},
        )
        custom_vmod = tmp_path / "e2e_custom.vmod"
        r_m = run_cmd([str(vox_mod), str(custom_dir), "-o", str(custom_vmod)])
        if r_m.returncode != 0:
            return False, f"vox-mod custom failed: {r_m.stderr.strip()}"

        custom_vpack = tmp_path / "custom_e2e.vpack"
        r_p = run_cmd([str(vox_pack), str(core_vmod), str(custom_vmod), "-o", str(custom_vpack)])
        if r_p.returncode != 0:
            return False, f"vox-pack custom failed: {r_p.stderr.strip() or r_p.stdout.strip()}"

        hdr = parse_vpack_header(custom_vpack)
        if hdr["version"] != 2 or hdr["section_count"] != 27:
            return False, f"custom_e2e.vpack is not v2/27 sections: {hdr}"

        res = run_vox_replay(
            BIN_DIR / "vox.exe",
            FIXTURES_DIR / "e2e_base.ini",
            FIXTURES_DIR / "e2e_replay_s5_custom_mod.jsonl",
            pack_path=custom_vpack,
        )
        ok, msg = validate_vox_run(res, expect_teardown=False, expect_replay_clean=True)
        if not ok:
            return False, msg
        if "custom_e2e.vpack" not in res.log_text:
            return False, "log.txt did not confirm custom_e2e.vpack load"
    return True, "custom mod + vpack v2 + headless replay workload passed cleanly"


def t4_s6_full_teardown_zero_vuid_zero_leaks() -> tuple[bool, str]:
    voxel_spv = BIN_DIR / "voxel.spv"
    lod_spv = BIN_DIR / "lod.spv"
    if not voxel_spv.is_file() or not lod_spv.is_file():
        return False, "missing bin/voxel.spv or bin/lod.spv"
    if "stamp_chunk_voxels" not in parse_spirv_entrypoints(voxel_spv):
        return False, "bin/voxel.spv missing stamp_chunk_voxels"
    if "lod_stamp_cells" not in parse_spirv_entrypoints(lod_spv):
        return False, "bin/lod.spv missing lod_stamp_cells"

    before = snapshot_all_telemetry_jsons()
    res = run_vox_replay(
        BIN_DIR / "vox_tracy.exe",
        FIXTURES_DIR / "e2e_base.ini",
        FIXTURES_DIR / "e2e_replay_s6_full_teardown.jsonl",
        full_teardown=True,
        tracy=True,
    )
    after = snapshot_all_telemetry_jsons()
    for f in after - before:
        f.unlink(missing_ok=True)
    return validate_vox_run(res, expect_teardown=True, expect_replay_clean=True, expect_edits_clean=True)


def get_tests() -> list[TestCase]:
    return [
        TestCase("T4_S1_plains_monolith_explore", 4, "FA6", "Spawn in prado_florido, walk & look around monoliths cleanly", t4_s1_plains_monolith_explore),
        TestCase("T4_S2_crystal_lighting_telemetry", 4, "FA6", "Explore monolith lighting and capture valid TelemetrySnapshot", t4_s2_crystal_lighting_telemetry),
        TestCase("T4_S3_player_structure_edits", 4, "FA6", "AddBlock/RemoveBlock/MouseButton edits flush with rejected=0", t4_s3_player_structure_edits),
        TestCase("T4_S4_coarse_to_full_lod_teleport", 4, "FA6", "Teleport across r=8..24 coarse/full LOD boundary and return", t4_s4_coarse_to_full_lod_teleport),
        TestCase("T4_S5_custom_mod_vpack_v2_workload", 4, "FA6", "Build core + custom structure mod -> v2 .vpack & run replay", t4_s5_custom_mod_vpack_v2_workload),
        TestCase("T4_S6_full_teardown_zero_vuid_zero_leaks", 4, "FA6", "Combined walk/rotate/edit/teleport on vox_tracy --full-teardown", t4_s6_full_teardown_zero_vuid_zero_leaks),
    ]
