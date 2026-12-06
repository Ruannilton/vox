#!/usr/bin/env python3
from __future__ import annotations

import json
import tempfile
from pathlib import Path

from common import (
    BIN_DIR,
    ENGINE_DIR,
    FIXTURES_DIR,
    MODS_CORE_DIR,
    REPO_ROOT,
    SHADERS_DIR,
    TOOLS_SIM_DIR,
    VPACK_DIR,
    TestCase,
    build_odin,
    build_vox_tools_into,
    compile_shader,
    create_synthetic_mod,
    find_tool,
    get_telemetry_dir,
    parse_spirv_entrypoints,
    parse_vpack_header,
    run_cmd,
    run_odin_probe,
    run_odin_test,
    run_vox_replay,
    snapshot_all_telemetry_jsons,
    validate_spirv,
    validate_vox_run,
)


def t3_01_override_vpack_v2_and_vox_replay() -> tuple[bool, str]:
    static_struct = json.loads((FIXTURES_DIR / "sample_static_structure.json").read_text(encoding="utf-8"))
    with tempfile.TemporaryDirectory(prefix="vox_e2e_t3_01_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, vox_pack, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err

        core_vmod = tmp_path / "core.vmod"
        r_core = run_cmd([str(vox_mod), str(MODS_CORE_DIR), "-o", str(core_vmod)])
        if r_core.returncode != 0:
            return False, f"vox-mod core failed: {r_core.stderr.strip()}"

        override_mod = create_synthetic_mod(
            tmp_path / "override_mod",
            mod_id="e2e_override_mod",
            dependencies=["core"],
            structures={"e2e_obelisk": static_struct},
            overrides={
                "patch_planicies": {
                    "override": "core:planicies",
                    "mode": "patch",
                    "structures": [{"structure": "e2e_override_mod:e2e_obelisk", "chance_per_mille": 30}],
                }
            },
        )
        override_vmod = tmp_path / "e2e_override_mod.vmod"
        r_ov = run_cmd([str(vox_mod), str(override_mod), "-o", str(override_vmod)])
        if r_ov.returncode != 0:
            return False, f"vox-mod override failed: {r_ov.stderr.strip()}"

        merged_vpack = tmp_path / "merged_override.vpack"
        idmap_out = tmp_path / "merged.idmap.json"
        cmd = [str(vox_pack), str(core_vmod), str(override_vmod), "-o", str(merged_vpack), "--idmap-out", str(idmap_out)]
        base_idmap = BIN_DIR / "game.idmap.json"
        if base_idmap.is_file():
            cmd.extend(["--previous-idmap", str(base_idmap)])
        r_pack = run_cmd(cmd)
        if r_pack.returncode != 0:
            return False, f"vox-pack override failed: {r_pack.stderr.strip() or r_pack.stdout.strip()}"

        hdr = parse_vpack_header(merged_vpack)
        if hdr["version"] != 2 or hdr["section_count"] != 27:
            return False, f"expected v2/27 sections, got {hdr}"

        res = run_vox_replay(
            BIN_DIR / "vox.exe",
            FIXTURES_DIR / "e2e_base.ini",
            FIXTURES_DIR / "e2e_replay_smoke.jsonl",
            pack_path=merged_vpack,
        )
        ok, msg = validate_vox_run(res, expect_teardown=False, expect_replay_clean=True)
        if not ok:
            return False, msg
        if "merged_override.vpack" not in res.log_text:
            return False, "log.txt did not confirm loading merged_override.vpack"
    return True, "override + vox-pack v2 + vox.exe --pack replay succeeded cleanly"


def t3_02_stone_monolith_lighting_and_telemetry() -> tuple[bool, str]:
    mono_path = MODS_CORE_DIR / "structures" / "stone_monolith.json"
    if not mono_path.is_file():
        return False, f"missing {mono_path}"

    before = snapshot_all_telemetry_jsons()
    with tempfile.TemporaryDirectory(prefix="vox_e2e_t3_02_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, vox_pack, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err
        core_vmod = tmp_path / "core.vmod"
        core_vpack = tmp_path / "core_monolith.vpack"
        if run_cmd([str(vox_mod), str(MODS_CORE_DIR), "-o", str(core_vmod)]).returncode != 0:
            return False, "vox-mod core failed"
        r_pack = run_cmd([str(vox_pack), str(core_vmod), "-o", str(core_vpack)])
        if r_pack.returncode != 0:
            return False, f"vox-pack core failed: {r_pack.stderr.strip() or r_pack.stdout.strip()}"
        hdr = parse_vpack_header(core_vpack)
        if hdr["version"] != 2 or hdr["structure_count"] < 1:
            return False, f"core_monolith.vpack missing structures or v2 header: {hdr}"

        res = run_vox_replay(
            BIN_DIR / "vox.exe",
            FIXTURES_DIR / "e2e_base.ini",
            FIXTURES_DIR / "e2e_replay_s2_crystal_telemetry.jsonl",
            pack_path=core_vpack,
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
        return False, f"TelemetrySnapshot did not generate a snapshot JSON in {tel_dir}"
    try:
        snap = json.loads(matching[-1].read_text(encoding="utf-8"))
        if "times_us" not in snap or "heaps" not in snap:
            return False, "TelemetrySnapshot JSON missing times_us or heaps"
    finally:
        for f in created:
            f.unlink(missing_ok=True)
    return True, "core:stone_monolith v2 pack + lighting + TelemetrySnapshot verified"


def t3_03_full_stamp_mirror_and_coarse_lod_transition() -> tuple[bool, str]:
    voxel_spv = BIN_DIR / "voxel.spv"
    lod_spv = BIN_DIR / "lod.spv"
    if not voxel_spv.is_file() or not lod_spv.is_file():
        return False, "missing bin/voxel.spv or bin/lod.spv"
    if "stamp_chunk_voxels" not in parse_spirv_entrypoints(voxel_spv):
        return False, "bin/voxel.spv missing stamp_chunk_voxels"
    if "lod_stamp_cells" not in parse_spirv_entrypoints(lod_spv):
        return False, "bin/lod.spv missing lod_stamp_cells"

    with tempfile.TemporaryDirectory(prefix="vox_e2e_t3_03_") as tmp:
        replay = Path(tmp) / "pairwise_stamp_mirror_lod.jsonl"
        events = [
            {"t": 0.2, "type": "Wait", "seconds": 1.8},
            {"t": 2.05, "type": "TeleportTo", "position": [512.0, 75.0, 512.0]},
            {"t": 2.1, "type": "Wait", "seconds": 1.6},
            {"t": 3.75, "type": "AddBlock", "position": [512, 50, 512], "block_id": 3},
            {"t": 3.85, "type": "Wait", "seconds": 0.6},
            {"t": 4.5, "type": "RemoveBlock", "position": [512, 50, 512]},
            {"t": 4.6, "type": "Wait", "seconds": 0.6},
            {"t": 5.25, "type": "TeleportTo", "position": [32.0, 75.0, 60.0]},
            {"t": 5.35, "type": "Wait", "seconds": 1.2},
            {"t": 6.6, "type": "CloseRequested"},
        ]
        replay.write_text("\n".join(json.dumps(e) for e in events) + "\n", encoding="utf-8")
        res = run_vox_replay(
            BIN_DIR / "vox.exe",
            FIXTURES_DIR / "e2e_profiling.ini",
            replay,
        )
    ok, msg = validate_vox_run(res, expect_teardown=False, expect_replay_clean=True, expect_edits_clean=True)
    if not ok:
        return False, msg
    combined = res.log_text + "\n" + res.stdout
    if "VS-27: coarse" not in combined:
        return False, "missing 'VS-27: coarse' streaming log during pairwise transition"
    return True, "Full stamp + Mirror C2 + Coarse LOD transition + edits verified"


def t3_04_external_edits_unload_and_reload() -> tuple[bool, str]:
    mb = ENGINE_DIR / "voxel_multiblock.odin"
    if not mb.is_file():
        return False, f"missing {mb}"
    ut = run_odin_test(ENGINE_DIR)
    if ut.returncode != 0:
        return False, f"odin test ./src/engine failed: {ut.stderr.strip() or ut.stdout.strip()}"

    res = run_vox_replay(
        BIN_DIR / "vox.exe",
        FIXTURES_DIR / "e2e_base.ini",
        FIXTURES_DIR / "e2e_replay_unload_reload.jsonl",
    )
    return validate_vox_run(res, expect_teardown=False, expect_replay_clean=True, expect_edits_clean=True)


def t3_05_cpu_worldgen_sim_and_shader_abi_parity() -> tuple[bool, str]:
    py = find_tool("python")
    sim = run_cmd([py, str(TOOLS_SIM_DIR / "multiblock_sim.py")], cwd=REPO_ROOT, timeout=180)
    if sim.returncode != 0:
        return False, f"multiblock_sim.py failed: {sim.stderr.strip() or sim.stdout.strip()}"

    ut = run_odin_test(VPACK_DIR)
    if ut.returncode != 0:
        return False, f"odin test ./src/vpack failed: {ut.stderr.strip() or ut.stdout.strip()}"

    with tempfile.TemporaryDirectory(prefix="vox_e2e_t3_05_") as tmp:
        tmp_path = Path(tmp)
        for stem in ("voxel", "lod"):
            spv = tmp_path / f"{stem}.spv"
            c = compile_shader(SHADERS_DIR / f"{stem}.slang", spv)
            if c.returncode != 0:
                return False, f"slangc {stem}.slang failed: {c.stderr.strip() or c.stdout.strip()}"
            v = validate_spirv(spv)
            if v.returncode != 0:
                return False, f"spirv-val {stem}.spv failed: {v.stderr.strip()}"

        probe_code = """package main
import "core:fmt"
import vpack "vox:vpack"
import engine "vox:engine"

main :: proc() {
    assert(vpack.VPCK_VERSION == 2)
    assert(vpack.VPACK_SECTION_COUNT == 27)
    assert(size_of(vpack.StampChunkJob) == 16)
    assert(size_of(vpack.CoarseStampJob) == 16)
    assert(size_of(vpack.BiomeDefinition) == 48)
    assert(engine.DESCRIPTOR_SET_BINDING_COUNT == 50)
    assert(size_of(engine.VoxelPushConstants) == 96)
    fmt.println("CROSS_ABI_PARITY_OK")
}
"""
        pr = run_odin_probe(probe_code, tmp_path)
        if pr.returncode != 0 or "CROSS_ABI_PARITY_OK" not in pr.stdout:
            return False, f"cross-module ABI probe failed: {pr.stderr.strip() or pr.stdout.strip()}"
    return True, "multiblock_sim + vpack tests + voxel/lod SPIR-V + Odin/Shader ABI parity passed"


def t3_06_tracy_build_unit_tests_and_full_teardown() -> tuple[bool, str]:
    tracy_lib = REPO_ROOT / "vendor" / "tracy" / "tracy.lib"
    if not tracy_lib.is_file():
        return False, f"missing {tracy_lib}"
    ut = run_odin_test(ENGINE_DIR, tracy=True)
    if ut.returncode != 0:
        return False, f"odin test ./src/engine -define:TRACY_ENABLE=true failed: {ut.stderr.strip() or ut.stdout.strip()}"
    with tempfile.TemporaryDirectory(prefix="vox_e2e_t3_06_") as tmp:
        tracy_exe = Path(tmp) / "vox_tracy_e2e.exe"
        bld = build_odin(REPO_ROOT / "src", tracy_exe, tracy=True)
        if bld.timed_out or bld.returncode != 0:
            return False, f"tracy build failed: {bld.stderr.strip() or bld.stdout.strip()}"
        res = run_vox_replay(
            tracy_exe,
            FIXTURES_DIR / "e2e_base.ini",
            FIXTURES_DIR / "e2e_replay_smoke.jsonl",
            full_teardown=True,
        )
    return validate_vox_run(res, expect_teardown=True, expect_replay_clean=True)


def get_tests() -> list[TestCase]:
    return [
        TestCase("T3_01_override_vpack_v2_and_vox_replay", 3, "FA3+FA6", "vox-mod override + vox-pack v2 + vox.exe --pack replay", t3_01_override_vpack_v2_and_vox_replay),
        TestCase("T3_02_stone_monolith_lighting_and_telemetry", 3, "FA3+FA4+FA6", "core:stone_monolith v2 pack + lighting + TelemetrySnapshot", t3_02_stone_monolith_lighting_and_telemetry),
        TestCase("T3_03_full_stamp_mirror_and_coarse_lod_transition", 3, "FA4+FA5+FA6", "Full stamp + Mirror C2 + Coarse LOD r=8..24 transition", t3_03_full_stamp_mirror_and_coarse_lod_transition),
        TestCase("T3_04_external_edits_unload_and_reload", 3, "FA5+FA6", "External E1 edits + chunk unload + reload cycle", t3_04_external_edits_unload_and_reload),
        TestCase("T3_05_cpu_worldgen_sim_and_shader_abi_parity", 3, "FA2+FA4+FA5", "multiblock_sim + vpack + voxel/lod SPIR-V + ABI parity", t3_05_cpu_worldgen_sim_and_shader_abi_parity),
        TestCase("T3_06_tracy_build_unit_tests_and_full_teardown", 3, "FA5+FA6", "TRACY_ENABLE=true unit tests + --full-teardown zero leaks", t3_06_tracy_build_unit_tests_and_full_teardown),
    ]
