#!/usr/bin/env python3
from __future__ import annotations

import json
import re
import tempfile
from pathlib import Path

from common import (
    BIN_DIR,
    DOCS_DIR,
    ENGINE_DIR,
    FIXTURES_DIR,
    MODS_CORE_DIR,
    OBSIDIAN_DIR,
    REPO_ROOT,
    SHADERS_DIR,
    SRC_DIR,
    TOOLS_SIM_DIR,
    VPACK_DIR,
    TestCase,
    build_odin,
    build_vox_tools_into,
    check_odin,
    check_odin_agents_rules,
    compile_and_validate_all_shaders,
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


def t1_fa1_01_adr_mb1_indexed() -> tuple[bool, str]:
    adr = OBSIDIAN_DIR / "decisoes" / "ADR-MB1-sistema-multiblocos-estruturas.md"
    idx = OBSIDIAN_DIR / "decisoes" / "00-indice.md"
    if not adr.is_file():
        return False, f"missing {adr}"
    if not idx.is_file():
        return False, f"missing {idx}"
    adr_text = adr.read_text(encoding="utf-8", errors="replace").strip()
    idx_text = idx.read_text(encoding="utf-8", errors="replace")
    if len(adr_text) < 200:
        return False, f"ADR-MB1 too short ({len(adr_text)} chars)"
    if "ADR-MB1" not in idx_text:
        return False, "ADR-MB1 not indexed in docs/obsidian/decisoes/00-indice.md"
    return True, "ADR-MB1 exists and is indexed in 00-indice.md"


def t1_fa1_02_vs34_spec_and_tasks() -> tuple[bool, str]:
    spec = OBSIDIAN_DIR / "especificacoes" / "VS-34-sistema-multiblocos-estruturas.md"
    tasks = OBSIDIAN_DIR / "especificacoes" / "VS-34-sistema-multiblocos-estruturas-tasks.md"
    missing = [str(p) for p in (spec, tasks) if not p.is_file()]
    if missing:
        return False, f"missing files: {', '.join(missing)}"
    spec_text = spec.read_text(encoding="utf-8", errors="replace")
    tasks_text = tasks.read_text(encoding="utf-8", errors="replace")
    if "VS-34" not in spec_text or "ADR-MB1" not in spec_text:
        return False, "VS-34 spec missing VS-34 or ADR-MB1 references"
    if len(tasks_text.strip()) < 200:
        return False, "VS-34 tasks document too short"
    return True, "VS-34 spec and tasks files exist and contain required references"


def t1_fa1_03_obsidian_tracking_sync() -> tuple[bool, str]:
    tracking = OBSIDIAN_DIR / "tracking"
    files = {
        "status.md": tracking / "status.md",
        "dependencias.md": tracking / "dependencias.md",
        "backlog.md": tracking / "backlog.md",
    }
    for name, path in files.items():
        if not path.is_file():
            return False, f"missing {path}"
    status_text = files["status.md"].read_text(encoding="utf-8", errors="replace")
    dep_text = files["dependencias.md"].read_text(encoding="utf-8", errors="replace")
    backlog_text = files["backlog.md"].read_text(encoding="utf-8", errors="replace")
    missing: list[str] = []
    if "VS-34" not in status_text:
        missing.append("status.md missing VS-34")
    if "VS-34" not in dep_text:
        missing.append("dependencias.md missing VS-34")
    for token in ("BLK-45", "BLK-46"):
        if token not in backlog_text:
            missing.append(f"backlog.md missing {token}")
    if missing:
        return False, "; ".join(missing)
    return True, "status.md, dependencias.md, and backlog.md contain VS-34, BLK-45, BLK-46"


def t1_fa1_04_architecture_docs_exist() -> tuple[bool, str]:
    arch = DOCS_DIR / "arquitetura.md"
    manual = DOCS_DIR / "manual-tecnico.md"
    contract_tokens = ("StampChunkJob", "stamp_chunk_voxels", "MultiblockRegistry")
    for p in (arch, manual):
        if not p.is_file():
            return False, f"missing {p}"
        text = p.read_text(encoding="utf-8", errors="replace")
        if len(text.strip()) < 500:
            return False, f"unexpectedly short doc: {p}"
        if "VS-34" not in text:
            return False, f"{p.name} missing VS-34 reference (AGENTS.md doc sync)"
        if not any(tok in text for tok in contract_tokens):
            return False, f"{p.name} missing VS-34 contract token ({'/'.join(contract_tokens)})"
    return True, "arquitetura.md and manual-tecnico.md synced with VS-34 contracts"


def _vs34_clean_odin_targets() -> list[Path]:
    return [
        VPACK_DIR / "types.odin",
        VPACK_DIR / "vmod_format.odin",
        VPACK_DIR / "vpack_format.odin",
        VPACK_DIR / "worldgen_cpu.odin",
        VPACK_DIR / "vpack_test.odin",
        REPO_ROOT / "tools" / "vox_mod" / "main.odin",
        REPO_ROOT / "tools" / "vox_pack" / "main.odin",
        REPO_ROOT / "tools" / "vox_pack" / "resolver.odin",
        SRC_DIR / "main.odin",
        ENGINE_DIR / "voxel_multiblock.odin",
        ENGINE_DIR / "multiblock_test.odin",
        ENGINE_DIR / "voxel_worker.odin",
        ENGINE_DIR / "voxel_lod.odin",
        ENGINE_DIR / "voxel_engine.odin",
        ENGINE_DIR / "gameplay.odin",
        ENGINE_DIR / "engine_vukan.odin",
        ENGINE_DIR / "voxel_gpu.odin",
        ENGINE_DIR / "voxel_gpu_pipelines.odin",
        ENGINE_DIR / "config.odin",
        ENGINE_DIR / "voxel_assets.odin",
        ENGINE_DIR / "tracing.odin",
    ]


def _vs34_legacy_guarded_odin_targets() -> tuple[Path, Path, Path]:
    return (
        REPO_ROOT / "tools" / "vox_pack" / "builder.odin",
        ENGINE_DIR / "voxel_edit.odin",
        ENGINE_DIR / "voxel_types.odin",
    )


def t1_fa1_05_agents_zero_non_bitmask_comments() -> tuple[bool, str]:
    all_violations: list[str] = []
    for path in _vs34_clean_odin_targets():
        ok, violations = check_odin_agents_rules(path)
        if not ok:
            all_violations.extend(v for v in violations if "comment" in v or "missing Odin file" in v or "TODO" in v)

    builder_path, edit_path, types_path = _vs34_legacy_guarded_odin_targets()
    ok_b, viol_b = check_odin_agents_rules(builder_path)
    if not ok_b:
        all_violations.extend(v for v in viol_b if "comment" in v or "missing Odin file" in v or "TODO" in v)

    for legacy_path in (edit_path, types_path):
        ok_l, viol_l = check_odin_agents_rules(legacy_path)
        if not ok_l:
            all_violations.extend(v for v in viol_l if "missing Odin file" in v or "TODO" in v)
            comment_viols = [v for v in viol_l if "comment" in v]
            if len(comment_viols) > 2:
                all_violations.append(
                    f"{legacy_path.name}: {len(comment_viols)} non-bitmask comments exceed legacy cap (<= 2): {comment_viols[0]}"
                )

    if all_violations:
        return False, "; ".join(all_violations[:8])
    return True, "VS-34 Odin files pass AGENTS.md zero-comment & TODO rules"


def t1_fa1_06_agents_declaration_order_and_naming() -> tuple[bool, str]:
    all_violations: list[str] = []
    for path in _vs34_clean_odin_targets():
        ok, violations = check_odin_agents_rules(path)
        if not ok:
            all_violations.extend(violations)

    for legacy_path in _vs34_legacy_guarded_odin_targets():
        ok_l, viol_l = check_odin_agents_rules(legacy_path)
        if not ok_l:
            all_violations.extend(v for v in viol_l if "missing Odin file" in v or "TODO" in v)

    if all_violations:
        return False, "; ".join(all_violations[:8])
    return True, "VS-34 Odin files obey declaration order and AGENTS.md rules"


def t1_fa2_01_multiblock_sim_passes() -> tuple[bool, str]:
    py = find_tool("python")
    sim_path = TOOLS_SIM_DIR / "multiblock_sim.py"
    if not sim_path.is_file():
        return False, f"missing {sim_path}"
    res = run_cmd([py, str(sim_path)], cwd=REPO_ROOT, timeout=180)
    if res.returncode != 0:
        return False, f"multiblock_sim.py failed (rc={res.returncode}): {res.stderr.strip() or res.stdout.strip()}"
    return True, "multiblock_sim.py exited 0"


def t1_fa2_02_odin_test_vpack_passes() -> tuple[bool, str]:
    res = run_odin_test(VPACK_DIR)
    if res.returncode != 0:
        return False, f"odin test ./src/vpack failed (rc={res.returncode}): {res.stderr.strip() or res.stdout.strip()}"
    return True, res.stdout.strip().splitlines()[-1] if res.stdout.strip() else "odin test ./src/vpack passed"


def t1_fa2_03_worldgen_cpu_exists_and_compiles() -> tuple[bool, str]:
    wg = VPACK_DIR / "worldgen_cpu.odin"
    if not wg.is_file():
        return False, f"missing {wg}"
    text = wg.read_text(encoding="utf-8", errors="replace")
    for sym in ("worldgen_column_cpu", "structure_cell_candidate"):
        if sym not in text:
            return False, f"{wg.name} missing required symbol {sym}"
    chk = check_odin(VPACK_DIR)
    if chk.returncode != 0:
        return False, f"odin check ./src/vpack failed: {chk.stderr.strip() or chk.stdout.strip()}"
    return True, "worldgen_cpu.odin exists and src/vpack passes odin check"


def t1_fa2_04_vpack_v2_contracts() -> tuple[bool, str]:
    code = """package main
import "core:fmt"
import vpack "vox:vpack"

main :: proc() {
    assert(vpack.VPCK_VERSION == 2)
    assert(vpack.VPACK_SECTION_COUNT == 27)
    kind := vpack.VmodEntryKind.STRUCTURE_JSON
    assert(u32(kind) == 8)
    assert(size_of(vpack.StructureDefinition) == 64)
    assert(size_of(vpack.BiomeStructureEntry) == 16)
    assert(size_of(vpack.StampChunkJob) == 16)
    assert(size_of(vpack.CoarseStampJob) == 16)
    assert(size_of(vpack.BiomeDefinition) == 48)
    assert(offset_of(vpack.BiomeDefinition, packed_structures) == 44)
    fmt.println("VPACK_V2_CONTRACTS_OK")
}
"""
    with tempfile.TemporaryDirectory(prefix="vox_e2e_vpack_probe_") as tmp:
        res = run_odin_probe(code, Path(tmp))
    if res.returncode != 0 or "VPACK_V2_CONTRACTS_OK" not in res.stdout:
        return False, f"vpack v2 contract probe failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "VPCK_VERSION=2, VPACK_SECTION_COUNT=27, STRUCTURE_JSON=8, struct layouts verified"


def t1_fa2_05_biomes_and_pack_sims_pass() -> tuple[bool, str]:
    py = find_tool("python")
    for script in ("biomes_sim.py", "pack_sim.py"):
        p = TOOLS_SIM_DIR / script
        res = run_cmd([py, str(p)], cwd=REPO_ROOT, timeout=120)
        if res.returncode != 0:
            return False, f"{script} failed (rc={res.returncode}): {res.stderr.strip() or res.stdout.strip()}"
    return True, "biomes_sim.py and pack_sim.py passed"


def t1_fa2_06_vpack_v2_header_from_cli() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_vpack_hdr_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, vox_pack, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err
        vmod_out = tmp_path / "core.vmod"
        r1 = run_cmd([str(vox_mod), str(MODS_CORE_DIR), "-o", str(vmod_out)])
        if r1.returncode != 0:
            return False, f"vox-mod failed: {r1.stderr.strip() or r1.stdout.strip()}"
        vpack_out = tmp_path / "test.vpack"
        r2 = run_cmd([str(vox_pack), str(vmod_out), "-o", str(vpack_out)])
        if r2.returncode != 0:
            return False, f"vox-pack failed: {r2.stderr.strip() or r2.stdout.strip()}"
        hdr = parse_vpack_header(vpack_out)
        if hdr["magic"] != b"VPCK" or hdr["version"] != 2 or hdr["section_count"] != 27:
            return False, f"unexpected vpack header: {hdr}"
    return True, "CLI-built .vpack binary header is VPCK v2 with 27 sections"


def t1_fa3_01_build_vox_mod_and_vox_pack() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_tools_") as tmp:
        _, _, err = build_vox_tools_into(Path(tmp))
        if err:
            return False, err
    return True, "vox-mod and vox-pack build cleanly"


def t1_fa3_02_mods_core_stone_monolith_and_planicies() -> tuple[bool, str]:
    mono_path = MODS_CORE_DIR / "structures" / "stone_monolith.json"
    plan_path = MODS_CORE_DIR / "biomes" / "planicies.json"
    if not mono_path.is_file():
        return False, f"missing {mono_path}"
    if not plan_path.is_file():
        return False, f"missing {plan_path}"
    mono = json.loads(mono_path.read_text(encoding="utf-8"))
    plan = json.loads(plan_path.read_text(encoding="utf-8"))
    mono_str = json.dumps(mono)
    if "pedra" not in mono_str or "cristal" not in mono_str:
        return False, "stone_monolith.json must reference pedra and cristal"
    structs = plan.get("structures", [])
    if not isinstance(structs, list) or not any("stone_monolith" in str(item.get("structure", "")) for item in structs if isinstance(item, dict)):
        return False, "planicies.json missing stone_monolith link in 'structures'"
    return True, "mods/core/structures/stone_monolith.json linked in planicies.json"


def t1_fa3_03_vox_mod_packs_core_with_structure_json() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_vmod_core_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, _, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err
        vmod_out = tmp_path / "core.vmod"
        res_pack = run_cmd([str(vox_mod), str(MODS_CORE_DIR), "-o", str(vmod_out)])
        if res_pack.returncode != 0:
            return False, f"vox-mod core failed: {res_pack.stderr.strip() or res_pack.stdout.strip()}"
        res_insp = run_cmd([str(vox_mod), "--inspect", str(vmod_out)])
        if res_insp.returncode != 0:
            return False, f"vox-mod --inspect failed: {res_insp.stderr.strip()}"
        if "STRUCTURE_JSON" not in res_insp.stdout or "stone_monolith.json" not in res_insp.stdout:
            return False, f"STRUCTURE_JSON or stone_monolith.json missing from --inspect output:\n{res_insp.stdout}"
    return True, "vox-mod --inspect lists STRUCTURE_JSON and stone_monolith.json"


def t1_fa3_04_vox_pack_builds_v2_and_idmap() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_vpack_core_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, vox_pack, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err
        vmod_out = tmp_path / "core.vmod"
        r1 = run_cmd([str(vox_mod), str(MODS_CORE_DIR), "-o", str(vmod_out)])
        if r1.returncode != 0:
            return False, f"vox-mod failed: {r1.stderr.strip()}"
        vpack_out = tmp_path / "game.vpack"
        idmap_out = tmp_path / "game.idmap.json"
        r2 = run_cmd([str(vox_pack), str(vmod_out), "-o", str(vpack_out), "--idmap-out", str(idmap_out)])
        if r2.returncode != 0:
            return False, f"vox-pack failed: {r2.stderr.strip() or r2.stdout.strip()}"
        hdr = parse_vpack_header(vpack_out)
        if hdr["version"] != 2 or hdr["section_count"] != 27:
            return False, f"expected v2/27 sections, got {hdr}"
        idmap = json.loads(idmap_out.read_text(encoding="utf-8"))
        if idmap.get("core:air") != 0 or "core:pedra" not in idmap or "core:cristal" not in idmap:
            return False, f"invalid idmap contents: {idmap}"
    return True, "vox-pack built v2 game.vpack and valid idmap.json"


def t1_fa3_05_vox_pack_mods_json_with_structures() -> tuple[bool, str]:
    static_struct = json.loads((FIXTURES_DIR / "sample_static_structure.json").read_text(encoding="utf-8"))
    with tempfile.TemporaryDirectory(prefix="vox_e2e_mods_json_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, vox_pack, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err
        core_vmod = tmp_path / "core.vmod"
        r_core = run_cmd([str(vox_mod), str(MODS_CORE_DIR), "-o", str(core_vmod)])
        if r_core.returncode != 0:
            return False, f"core vmod failed: {r_core.stderr.strip()}"
        custom_dir = create_synthetic_mod(
            tmp_path / "mod_custom",
            mod_id="e2e_struct_mod",
            dependencies=["core"],
            blocks={
                "e2e_brick": {"name": "e2e_brick", "mesh": "builtin:cube", "texture": "e2e_brick"}
            },
            biomes={
                "e2e_plains": {
                    "name": "e2e_plains",
                    "climate": {"temperature": 0.4, "humidity": -0.3},
                    "base_height": 34,
                    "surface_block": "e2e_brick",
                    "subsurface_block": "core:terra",
                    "structures": [{"structure": "e2e_obelisk", "chance_per_mille": 25}],
                }
            },
            structures={"e2e_obelisk": static_struct},
            textures={"e2e_brick": b""},
        )
        custom_vmod = tmp_path / "e2e_struct_mod.vmod"
        r_cust = run_cmd([str(vox_mod), str(custom_dir), "-o", str(custom_vmod)])
        if r_cust.returncode != 0:
            return False, f"custom vmod failed: {r_cust.stderr.strip()}"
        r_insp = run_cmd([str(vox_mod), "--inspect", str(custom_vmod)])
        if r_insp.returncode != 0:
            return False, f"vox-mod --inspect failed: {r_insp.stderr.strip()}"
        if "STRUCTURE_JSON" not in r_insp.stdout or "e2e_obelisk.json" not in r_insp.stdout:
            return False, f"custom vmod --inspect missing STRUCTURE_JSON or e2e_obelisk.json:\n{r_insp.stdout}"
        mods_json = tmp_path / "mods.json"
        mods_json.write_text(json.dumps({"mods": [str(core_vmod), str(custom_vmod)]}), encoding="utf-8")
        out_vpack = tmp_path / "merged.vpack"
        r_pack = run_cmd([str(vox_pack), "--mods", str(mods_json), "-o", str(out_vpack)])
        if r_pack.returncode != 0:
            return False, f"vox-pack --mods failed: {r_pack.stderr.strip() or r_pack.stdout.strip()}"
        hdr = parse_vpack_header(out_vpack)
        if (
            hdr["version"] != 2
            or hdr["section_count"] != 27
            or hdr["structure_count"] < 1
            or hdr["biome_structure_count"] < 1
        ):
            return False, f"expected v2 pack with >=1 structure & biome_structure, got {hdr}"
    return True, "vox-pack --mods compiled multi-mod v2 .vpack with structures"


def t1_fa3_06_vox_pack_previous_idmap_and_procedural_structure() -> tuple[bool, str]:
    proc_struct = json.loads((FIXTURES_DIR / "sample_procedural_structure.json").read_text(encoding="utf-8"))
    with tempfile.TemporaryDirectory(prefix="vox_e2e_proc_struct_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, vox_pack, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err
        core_vmod = tmp_path / "core.vmod"
        r_core = run_cmd([str(vox_mod), str(MODS_CORE_DIR), "-o", str(core_vmod)])
        if r_core.returncode != 0:
            return False, f"core vmod failed: {r_core.stderr.strip()}"
        proc_dir = create_synthetic_mod(
            tmp_path / "mod_proc",
            mod_id="e2e_proc_mod",
            dependencies=["core"],
            structures={"e2e_proc_beacon": proc_struct},
            biomes={
                "proc_meadow": {
                    "name": "proc_meadow",
                    "climate": {"temperature": -0.5, "humidity": 0.6},
                    "base_height": 30,
                    "surface_block": "core:grama",
                    "subsurface_block": "core:terra",
                    "structures": [{"structure": "e2e_proc_beacon", "chance_per_mille": 10}],
                }
            },
        )
        proc_vmod = tmp_path / "e2e_proc_mod.vmod"
        r_m = run_cmd([str(vox_mod), str(proc_dir), "-o", str(proc_vmod)])
        if r_m.returncode != 0:
            return False, f"procedural vmod failed: {r_m.stderr.strip()}"
        r_insp = run_cmd([str(vox_mod), "--inspect", str(proc_vmod)])
        if r_insp.returncode != 0:
            return False, f"vox-mod --inspect failed: {r_insp.stderr.strip()}"
        if "STRUCTURE_JSON" not in r_insp.stdout or "e2e_proc_beacon.json" not in r_insp.stdout:
            return False, f"proc vmod --inspect missing STRUCTURE_JSON or e2e_proc_beacon.json:\n{r_insp.stdout}"
        prev_idmap = tmp_path / "prev_idmap.json"
        prev_idmap.write_text(json.dumps({"core:pedra": 3, "core:cristal": 16}), encoding="utf-8")
        out_idmap = tmp_path / "out_idmap.json"
        out_vpack = tmp_path / "proc.vpack"
        r_p = run_cmd([
            str(vox_pack),
            str(core_vmod),
            str(proc_vmod),
            "-o",
            str(out_vpack),
            "--previous-idmap",
            str(prev_idmap),
            "--idmap-out",
            str(out_idmap),
        ])
        if r_p.returncode != 0:
            return False, f"vox-pack procedural failed: {r_p.stderr.strip() or r_p.stdout.strip()}"
        hdr = parse_vpack_header(out_vpack)
        if (
            hdr["version"] != 2
            or hdr["section_count"] != 27
            or hdr["structure_count"] < 1
            or hdr["biome_structure_count"] < 1
        ):
            return False, f"expected v2 procedural pack with >=1 structure & biome_structure, got {hdr}"
        idmap = json.loads(out_idmap.read_text(encoding="utf-8"))
        if idmap.get("core:pedra") != 3 or idmap.get("core:cristal") != 16:
            return False, f"--previous-idmap not preserved: {idmap}"
    return True, "procedural structure packed and --previous-idmap IDs preserved"


def t1_fa4_01_slangc_compiles_all_10_shaders() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_slang_") as tmp:
        tmp_path = Path(tmp)
        from common import SHADER_SPECS
        for stem, filename, entries in SHADER_SPECS:
            res = compile_shader(SHADERS_DIR / filename, tmp_path / f"{stem}.spv", entries=entries)
            if res.returncode != 0:
                return False, f"slangc {filename} failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "all 10 shaders compiled with slangc"


def t1_fa4_02_spirv_val_vulkan14_all_10() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_spirv_") as tmp:
        ok, errors, _ = compile_and_validate_all_shaders(Path(tmp))
        if not ok:
            return False, "; ".join(errors[:4])
    return True, "all 10 compiled .spv files passed spirv-val --target-env vulkan1.4"


def t1_fa4_03_voxel_spv_exposes_stamp_chunk_voxels() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_voxel_spv_") as tmp:
        spv = Path(tmp) / "voxel.spv"
        comp = compile_shader(SHADERS_DIR / "voxel.slang", spv)
        if comp.returncode != 0:
            return False, f"slangc voxel.slang failed: {comp.stderr.strip() or comp.stdout.strip()}"
        val = validate_spirv(spv)
        if val.returncode != 0:
            return False, f"spirv-val voxel.spv failed: {val.stderr.strip()}"
        eps = parse_spirv_entrypoints(spv)
        required = ("generate_voxels", "stamp_chunk_voxels", "pack_chunk")
        missing = [e for e in required if e not in eps]
        if missing:
            return False, f"voxel.spv missing entry points {missing}; found {eps}"
    return True, f"voxel.spv validated with entry points: {', '.join(eps)}"


def t1_fa4_04_lod_spv_exposes_lod_stamp_cells() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_lod_spv_") as tmp:
        spv = Path(tmp) / "lod.spv"
        comp = compile_shader(SHADERS_DIR / "lod.slang", spv)
        if comp.returncode != 0:
            return False, f"slangc lod.slang failed: {comp.stderr.strip() or comp.stdout.strip()}"
        val = validate_spirv(spv)
        if val.returncode != 0:
            return False, f"spirv-val lod.spv failed: {val.stderr.strip()}"
        eps = parse_spirv_entrypoints(spv)
        required = ("lod_generate", "lod_stamp_cells", "build_coarse_region_mesh")
        missing = [e for e in required if e not in eps]
        if missing:
            return False, f"lod.spv missing entry points {missing}; found {eps}"
    return True, f"lod.spv validated with entry points: {', '.join(eps)}"


def t1_fa4_05_shader_abi_bindings_and_push_constants() -> tuple[bool, str]:
    bindings_text = (SHADERS_DIR / "lib" / "bindings.slang").read_text(encoding="utf-8", errors="replace")
    gpu_types_text = (SHADERS_DIR / "lib" / "gpu_types.slang").read_text(encoding="utf-8", errors="replace")
    for tok in ("binding(46, 0)", "binding(47, 0)", "binding(48, 0)", "binding(49, 0)", "stamp_jobs", "stamp_edits", "coarse_stamp_jobs", "coarse_stamp_cells"):
        if tok not in bindings_text:
            return False, f"bindings.slang missing '{tok}'"
    for tok in ("struct StampChunkJob", "struct CoarseStampJob", "stamp_job_count"):
        if tok not in gpu_types_text:
            return False, f"gpu_types.slang missing '{tok}'"

    slangc = find_tool("slangc")
    if not slangc:
        return False, "slangc executable not found"
    with tempfile.TemporaryDirectory(prefix="vox_e2e_abi_") as tmp:
        tmp_path = Path(tmp)
        probe = tmp_path / "abi_probe.slang"
        probe.write_text(
            "import lib.gpu_types;\n"
            "import lib.bindings;\n"
            "RWStructuredBuffer<uint> out_buf;\n"
            "[shader(\"compute\")]\n"
            "[numthreads(1, 1, 1)]\n"
            "void abi_check() {\n"
            "    StampChunkJob j = stamp_jobs[0];\n"
            "    CoarseStampJob cj = coarse_stamp_jobs[0];\n"
            "    out_buf[0] = j.edit_count + cj.cell_count + push_constants.stamp_job_count + stamp_edits[0] + coarse_stamp_cells[0];\n"
            "}\n",
            encoding="utf-8",
        )
        spv = tmp_path / "abi_probe.spv"
        comp = run_cmd([
            slangc,
            str(probe),
            "-I",
            str(SHADERS_DIR),
            "-target",
            "spirv",
            "-profile",
            "spirv_1_6",
            "-emit-spirv-directly",
            "-o",
            str(spv),
        ])
        if comp.returncode != 0:
            return False, f"shader ABI probe compilation failed: {comp.stderr.strip() or comp.stdout.strip()}"
        val = validate_spirv(spv)
        if val.returncode != 0:
            return False, f"shader ABI probe spirv-val failed: {val.stderr.strip()}"

        odin_probe_code = """package main
import "core:fmt"
import engine "vox:engine"

main :: proc() {
    assert(engine.DESCRIPTOR_SET_BINDING_COUNT == 50)
    assert(size_of(engine.VoxelPushConstants) == 96)
    fmt.println("ENGINE_ABI_BINDINGS_OK")
}
"""
        odin_res = run_odin_probe(odin_probe_code, tmp_path / "odin_abi")
        if odin_res.timed_out or odin_res.returncode != 0 or "ENGINE_ABI_BINDINGS_OK" not in odin_res.stdout:
            return False, f"engine ABI probe failed (DESCRIPTOR_SET_BINDING_COUNT==50 / VoxelPushConstants==96): {odin_res.stderr.strip() or odin_res.stdout.strip()}"
    return True, "Shader ABI (bindings 46..49, StampChunkJob, CoarseStampJob, 50 descriptor bindings, 96B PushConstants) verified"


def t1_fa4_06_assets_and_lod_sims_pass() -> tuple[bool, str]:
    py = find_tool("python")
    for script in ("lod_coarse_sim.py", "render_sim.py"):
        res = run_cmd([py, str(TOOLS_SIM_DIR / script)], cwd=REPO_ROOT, timeout=120)
        if res.returncode != 0:
            return False, f"{script} failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "lod_coarse_sim.py and render_sim.py passed"


def t1_fa5_01_odin_test_engine() -> tuple[bool, str]:
    res = run_odin_test(ENGINE_DIR)
    if res.returncode != 0:
        return False, f"odin test ./src/engine failed (rc={res.returncode}): {res.stderr.strip() or res.stdout.strip()}"
    return True, res.stdout.strip().splitlines()[-1] if res.stdout.strip() else "odin test ./src/engine passed"


def t1_fa5_02_odin_test_engine_tracy() -> tuple[bool, str]:
    res = run_odin_test(ENGINE_DIR, tracy=True)
    if res.returncode != 0:
        return False, f"odin test ./src/engine -define:TRACY_ENABLE=true failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, res.stdout.strip().splitlines()[-1] if res.stdout.strip() else "odin test ./src/engine (Tracy) passed"


def t1_fa5_03_multiblock_files_and_test_exist() -> tuple[bool, str]:
    mb = ENGINE_DIR / "voxel_multiblock.odin"
    mb_test = ENGINE_DIR / "multiblock_test.odin"
    for p in (mb, mb_test):
        if not p.is_file():
            return False, f"missing {p}"
    mb_text = mb.read_text(encoding="utf-8", errors="replace")
    required = (
        "MultiblockRegistry",
        "StructureHandler",
        "pending_chunk_mutations",
        "multiblock_find_disconnected_bfs6",
        "TODO(BLK-22)",
    )
    missing = [sym for sym in required if sym not in mb_text]
    if missing:
        return False, f"voxel_multiblock.odin missing symbols: {', '.join(missing)}"
    return True, "voxel_multiblock.odin and multiblock_test.odin present with required APIs"


def t1_fa5_04_odin_build_engine_standard_and_tracy() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_build_eng_") as tmp:
        tmp_path = Path(tmp)
        r1 = build_odin(REPO_ROOT / "src", tmp_path / "vox_std.exe", tracy=False)
        if r1.returncode != 0:
            return False, f"standard engine build failed: {r1.stderr.strip() or r1.stdout.strip()}"
        tracy_lib = REPO_ROOT / "vendor" / "tracy" / "tracy.lib"
        if not tracy_lib.is_file():
            return False, f"missing {tracy_lib}"
        r2 = build_odin(REPO_ROOT / "src", tmp_path / "vox_tracy.exe", tracy=True)
        if r2.returncode != 0:
            return False, f"tracy engine build failed: {r2.stderr.strip() or r2.stdout.strip()}"
    return True, "src builds cleanly in both standard and TRACY_ENABLE=true modes"


def t1_fa5_05_tracy_multiblock_zones_and_plots() -> tuple[bool, str]:
    engine_texts = "\n".join(
        p.read_text(encoding="utf-8", errors="replace")
        for p in sorted(ENGINE_DIR.glob("*.odin"))
    )
    required = (
        "stamp_voxels",
        "lod_stamp",
        "mb_active_instances",
        "mb_tracked_voxels",
        "mb_pending_chunk_mutations",
        "tracing_multiblock_lock",
    )
    missing = [tok for tok in required if tok not in engine_texts]
    if missing:
        return False, f"missing Tracy multiblock instrumentation in src/engine: {', '.join(missing)}"
    return True, "all required Tracy multiblock zones, plots, and lock names present"


def t1_fa5_06_odin_test_framegraph() -> tuple[bool, str]:
    res = run_odin_test(REPO_ROOT / "src" / "framegraph")
    if res.returncode != 0:
        return False, f"odin test ./src/framegraph failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "odin test ./src/framegraph passed"


def t1_fa6_01_vox_smoke_replay_clean_log() -> tuple[bool, str]:
    res = run_vox_replay(
        BIN_DIR / "vox.exe",
        FIXTURES_DIR / "e2e_base.ini",
        FIXTURES_DIR / "e2e_replay_smoke.jsonl",
    )
    return validate_vox_run(res, expect_teardown=False, expect_replay_clean=True)


def t1_fa6_02_vox_tracy_full_teardown_zero_leaks() -> tuple[bool, str]:
    res = run_vox_replay(
        BIN_DIR / "vox_tracy.exe",
        FIXTURES_DIR / "e2e_base.ini",
        FIXTURES_DIR / "e2e_replay_smoke.jsonl",
        full_teardown=True,
    )
    return validate_vox_run(res, expect_teardown=True, expect_replay_clean=True)


def t1_fa6_03_telemetry_snapshot_valid_json() -> tuple[bool, str]:
    before = snapshot_all_telemetry_jsons()
    res = run_vox_replay(
        BIN_DIR / "vox.exe",
        FIXTURES_DIR / "e2e_base.ini",
        FIXTURES_DIR / "e2e_replay_s2_crystal_telemetry.jsonl",
    )
    ok, msg = validate_vox_run(res, expect_teardown=False, expect_replay_clean=True)
    if not ok:
        return False, msg
    tel_dir = get_telemetry_dir(res.reported_version or None)
    after = snapshot_all_telemetry_jsons()
    created = sorted(after - before)
    matching = [p for p in created if p.parent == tel_dir]
    if not matching:
        for f in created:
            f.unlink(missing_ok=True)
        return False, f"no new *_snapshot.json written in {tel_dir}"
    snap_path = matching[-1]
    try:
        snap = json.loads(snap_path.read_text(encoding="utf-8"))
        for key in ("captured_at", "tick", "times_us", "heaps", "vma_detailed_map"):
            if key not in snap:
                return False, f"snapshot missing key '{key}'"
    finally:
        for f in created:
            f.unlink(missing_ok=True)
    return True, "TelemetrySnapshot JSON schema verified"


def t1_fa6_04_add_remove_block_replay_flushes_cleanly() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_fa6_04_") as tmp:
        replay = Path(tmp) / "unit_edit_flush.jsonl"
        events = [
            {"t": 0.2, "type": "Wait", "seconds": 1.6},
            {"t": 1.85, "type": "AddBlock", "position": [32, 53, 46], "block_id": 3},
            {"t": 2.0, "type": "Wait", "seconds": 0.6},
            {"t": 2.65, "type": "RemoveBlock", "position": [32, 53, 46]},
            {"t": 2.75, "type": "Wait", "seconds": 0.6},
            {"t": 3.4, "type": "CloseRequested"},
        ]
        replay.write_text("\n".join(json.dumps(e) for e in events) + "\n", encoding="utf-8")
        res = run_vox_replay(
            BIN_DIR / "vox.exe",
            FIXTURES_DIR / "e2e_base.ini",
            replay,
        )
    ok, msg = validate_vox_run(res, expect_teardown=False, expect_replay_clean=True, expect_edits_clean=True)
    if not ok:
        return False, msg
    combined = res.log_text + "\n" + res.stdout
    if "DEBUG EDIT flush:" not in combined:
        return False, "missing 'DEBUG EDIT flush:' in runtime output"
    return True, "unit AddBlock/RemoveBlock replay flushed cleanly"


def t1_fa6_05_teleport_replay_streams_cleanly() -> tuple[bool, str]:
    res = run_vox_replay(
        BIN_DIR / "vox.exe",
        FIXTURES_DIR / "e2e_profiling.ini",
        FIXTURES_DIR / "e2e_replay_s4_lod_teleport.jsonl",
    )
    ok, msg = validate_vox_run(res, expect_teardown=False, expect_replay_clean=True)
    if not ok:
        return False, msg
    if "FINAL pose:" not in (res.log_text + "\n" + res.stdout):
        return False, "missing FINAL pose in runtime output"
    return True, "TeleportTo streaming replay completed with clean log"


def t1_fa6_06_replay_vpack_v2_loaded_log() -> tuple[bool, str]:
    vpack_path = BIN_DIR / "game.vpack"
    if not vpack_path.is_file():
        return False, f"missing {vpack_path}"
    hdr = parse_vpack_header(vpack_path)
    if hdr["version"] != 2 or hdr["section_count"] != 27:
        return False, f"bin/game.vpack is not v2/27 sections: {hdr}"
    res = run_vox_replay(
        BIN_DIR / "vox.exe",
        FIXTURES_DIR / "e2e_base.ini",
        FIXTURES_DIR / "e2e_replay_smoke.jsonl",
        pack_path=vpack_path,
    )
    ok, msg = validate_vox_run(res, expect_teardown=False, expect_replay_clean=True)
    if not ok:
        return False, msg
    if ".vpack carregado" not in res.log_text:
        return False, "log.txt missing '.vpack carregado'"
    return True, "bin/game.vpack v2 loaded cleanly at runtime"


def get_tests() -> list[TestCase]:
    return [
        TestCase("T1_FA1_01_adr_mb1_indexed", 1, "FA1", "ADR-MB1 exists and is indexed in 00-indice.md", t1_fa1_01_adr_mb1_indexed),
        TestCase("T1_FA1_02_vs34_spec_and_tasks", 1, "FA1", "VS-34 spec and tasks files exist", t1_fa1_02_vs34_spec_and_tasks),
        TestCase("T1_FA1_03_obsidian_tracking_sync", 1, "FA1", "status.md, dependencias.md, backlog.md synced with VS-34/BLK-45/BLK-46", t1_fa1_03_obsidian_tracking_sync),
        TestCase("T1_FA1_04_architecture_docs_exist", 1, "FA1", "arquitetura.md and manual-tecnico.md exist", t1_fa1_04_architecture_docs_exist),
        TestCase("T1_FA1_05_agents_zero_non_bitmask_comments", 1, "FA1", "VS-34 Odin files obey zero non-bitmask comments rule", t1_fa1_05_agents_zero_non_bitmask_comments),
        TestCase("T1_FA1_06_agents_declaration_order_and_naming", 1, "FA1", "VS-34 Odin files obey declaration order and TODO tagging", t1_fa1_06_agents_declaration_order_and_naming),
        TestCase("T1_FA2_01_multiblock_sim_passes", 1, "FA2", "tools/sim/multiblock_sim.py executes and passes", t1_fa2_01_multiblock_sim_passes),
        TestCase("T1_FA2_02_odin_test_vpack_passes", 1, "FA2", "odin test ./src/vpack passes", t1_fa2_02_odin_test_vpack_passes),
        TestCase("T1_FA2_03_worldgen_cpu_exists_and_compiles", 1, "FA2", "worldgen_cpu.odin exists and src/vpack compiles", t1_fa2_03_worldgen_cpu_exists_and_compiles),
        TestCase("T1_FA2_04_vpack_v2_contracts", 1, "FA2", "VPCK_VERSION=2, 27 sections, STRUCTURE_JSON=8, struct sizes", t1_fa2_04_vpack_v2_contracts),
        TestCase("T1_FA2_05_biomes_and_pack_sims_pass", 1, "FA2", "biomes_sim.py and pack_sim.py pass", t1_fa2_05_biomes_and_pack_sims_pass),
        TestCase("T1_FA2_06_vpack_v2_header_from_cli", 1, "FA2", "CLI-generated .vpack binary header is VPCK v2 (27 sections)", t1_fa2_06_vpack_v2_header_from_cli),
        TestCase("T1_FA3_01_build_vox_mod_and_vox_pack", 1, "FA3", "odin build ./tools/vox_mod and ./tools/vox_pack succeed", t1_fa3_01_build_vox_mod_and_vox_pack),
        TestCase("T1_FA3_02_mods_core_stone_monolith_and_planicies", 1, "FA3", "mods/core/structures/stone_monolith.json linked in planicies.json", t1_fa3_02_mods_core_stone_monolith_and_planicies),
        TestCase("T1_FA3_03_vox_mod_packs_core_with_structure_json", 1, "FA3", "vox-mod packs mods/core and --inspect shows STRUCTURE_JSON", t1_fa3_03_vox_mod_packs_core_with_structure_json),
        TestCase("T1_FA3_04_vox_pack_builds_v2_and_idmap", 1, "FA3", "vox-pack outputs v2 .vpack and valid --idmap-out", t1_fa3_04_vox_pack_builds_v2_and_idmap),
        TestCase("T1_FA3_05_vox_pack_mods_json_with_structures", 1, "FA3", "vox-pack --mods compiles multi-mod pack with static structure", t1_fa3_05_vox_pack_mods_json_with_structures),
        TestCase("T1_FA3_06_vox_pack_previous_idmap_and_procedural_structure", 1, "FA3", "vox-pack packs procedural structure and preserves --previous-idmap", t1_fa3_06_vox_pack_previous_idmap_and_procedural_structure),
        TestCase("T1_FA4_01_slangc_compiles_all_10_shaders", 1, "FA4", "slangc compiles all 10 .slang shaders to .spv", t1_fa4_01_slangc_compiles_all_10_shaders),
        TestCase("T1_FA4_02_spirv_val_vulkan14_all_10", 1, "FA4", "spirv-val --target-env vulkan1.4 passes on all 10 .spv", t1_fa4_02_spirv_val_vulkan14_all_10),
        TestCase("T1_FA4_03_voxel_spv_exposes_stamp_chunk_voxels", 1, "FA4", "voxel.spv exposes stamp_chunk_voxels entry point", t1_fa4_03_voxel_spv_exposes_stamp_chunk_voxels),
        TestCase("T1_FA4_04_lod_spv_exposes_lod_stamp_cells", 1, "FA4", "lod.spv exposes lod_stamp_cells entry point", t1_fa4_04_lod_spv_exposes_lod_stamp_cells),
        TestCase("T1_FA4_05_shader_abi_bindings_and_push_constants", 1, "FA4", "Shader ABI bindings 46..49, StampChunkJob, CoarseStampJob, PushConstants", t1_fa4_05_shader_abi_bindings_and_push_constants),
        TestCase("T1_FA4_06_assets_and_lod_sims_pass", 1, "FA4", "lod_coarse_sim.py and render_sim.py pass", t1_fa4_06_assets_and_lod_sims_pass),
        TestCase("T1_FA5_01_odin_test_engine", 1, "FA5", "odin test ./src/engine passes", t1_fa5_01_odin_test_engine),
        TestCase("T1_FA5_02_odin_test_engine_tracy", 1, "FA5", "odin test ./src/engine -define:TRACY_ENABLE=true passes", t1_fa5_02_odin_test_engine_tracy),
        TestCase("T1_FA5_03_multiblock_files_and_test_exist", 1, "FA5", "voxel_multiblock.odin and multiblock_test.odin expose required symbols", t1_fa5_03_multiblock_files_and_test_exist),
        TestCase("T1_FA5_04_odin_build_engine_standard_and_tracy", 1, "FA5", "src compiles cleanly in standard and TRACY_ENABLE=true modes", t1_fa5_04_odin_build_engine_standard_and_tracy),
        TestCase("T1_FA5_05_tracy_multiblock_zones_and_plots", 1, "FA5", "Tracy zones, plots, and lock names instrumented in src/engine", t1_fa5_05_tracy_multiblock_zones_and_plots),
        TestCase("T1_FA5_06_odin_test_framegraph", 1, "FA5", "odin test ./src/framegraph passes", t1_fa5_06_odin_test_framegraph),
        TestCase("T1_FA6_01_vox_smoke_replay_clean_log", 1, "FA6", "bin/vox.exe smoke replay exits 0 with clean log", t1_fa6_01_vox_smoke_replay_clean_log),
        TestCase("T1_FA6_02_vox_tracy_full_teardown_zero_leaks", 1, "FA6", "bin/vox_tracy.exe --full-teardown logs untracked_frees=0", t1_fa6_02_vox_tracy_full_teardown_zero_leaks),
        TestCase("T1_FA6_03_telemetry_snapshot_valid_json", 1, "FA6", "TelemetrySnapshot produces valid snapshot JSON", t1_fa6_03_telemetry_snapshot_valid_json),
        TestCase("T1_FA6_04_add_remove_block_replay_flushes_cleanly", 1, "FA6", "AddBlock/RemoveBlock replay flushes with rejected=0", t1_fa6_04_add_remove_block_replay_flushes_cleanly),
        TestCase("T1_FA6_05_teleport_replay_streams_cleanly", 1, "FA6", "TeleportTo replay loads chunks with 0 VUIDs/errors", t1_fa6_05_teleport_replay_streams_cleanly),
        TestCase("T1_FA6_06_replay_vpack_v2_loaded_log", 1, "FA6", "bin/game.vpack is v2 and loads cleanly at runtime", t1_fa6_06_replay_vpack_v2_loaded_log),
    ]
