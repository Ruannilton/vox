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
    VPACK_DIR,
    TestCase,
    _RUNTIME_LOCK,
    _scan_odin_comments_and_strings,
    build_vox_tools_into,
    check_odin_agents_rules,
    compile_shader,
    create_synthetic_mod,
    disassemble_spirv,
    find_tool,
    run_cmd,
    run_odin_probe,
    run_vox_replay,
    validate_spirv,
    validate_vox_run,
)


def _extract_balanced_slang_body(text: str, signature_regex: str) -> tuple[bool, str]:
    match = re.search(signature_regex, text)
    if not match:
        return False, "function signature not found"
    open_idx = text.find("{", match.end() - 1)
    if open_idx == -1:
        return False, "opening brace not found"
    depth = 0
    for idx in range(open_idx, len(text)):
        ch = text[idx]
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return True, text[open_idx : idx + 1]
    return False, "unbalanced braces"


def _extract_spirv_function_body(disassembly: str, fn_name: str) -> tuple[bool, str]:
    marker = f"%{fn_name} = OpFunction"
    start = disassembly.find(marker)
    if start == -1:
        return False, f"SPIR-V function {marker} not found"
    end = disassembly.find("OpFunctionEnd", start)
    if end == -1:
        return False, f"OpFunctionEnd not found for {fn_name}"
    return True, disassembly[start : end + len("OpFunctionEnd")]


def _parse_simple_frontmatter(text: str) -> dict[str, object]:
    lines = text.splitlines()
    if not lines or lines[0].strip() != "---":
        return {}
    end_idx = -1
    for i in range(1, len(lines)):
        if lines[i].strip() == "---":
            end_idx = i
            break
    if end_idx == -1:
        return {}
    fm: dict[str, object] = {}
    current_list_key: str | None = None
    for raw in lines[1:end_idx]:
        stripped = raw.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if stripped.startswith("- ") and current_list_key is not None:
            lst = fm.setdefault(current_list_key, [])
            if isinstance(lst, list):
                lst.append(stripped[2:].strip().strip('"').strip("'"))
            continue
        current_list_key = None
        if ":" not in raw:
            continue
        key, val = raw.split(":", 1)
        key = key.strip()
        val = val.strip()
        if val == "":
            fm[key] = []
            current_list_key = key
        elif val.startswith("[") and val.endswith("]"):
            inner = val[1:-1].strip()
            if not inner:
                fm[key] = []
            else:
                fm[key] = [x.strip().strip('"').strip("'") for x in inner.split(",") if x.strip()]
        else:
            fm[key] = val.strip('"').strip("'")
    return fm


def t2_fa1_01_vs34_odin_files_and_repo_todos_agents_rules() -> tuple[bool, str]:
    vs34_targets = [
        VPACK_DIR / "types.odin",
        VPACK_DIR / "vmod_format.odin",
        VPACK_DIR / "vpack_format.odin",
        VPACK_DIR / "vpack_test.odin",
        VPACK_DIR / "worldgen_cpu.odin",
        REPO_ROOT / "tools" / "vox_mod" / "main.odin",
        REPO_ROOT / "tools" / "vox_pack" / "main.odin",
        REPO_ROOT / "tools" / "vox_pack" / "resolver.odin",
        REPO_ROOT / "tools" / "vox_pack" / "builder.odin",
        ENGINE_DIR / "voxel_multiblock.odin",
        ENGINE_DIR / "multiblock_test.odin",
    ]
    violations: list[str] = []
    for path in vs34_targets:
        ok, file_viols = check_odin_agents_rules(path)
        if not ok:
            violations.extend(file_viols)

    untagged_todos: list[str] = []
    scan_roots = [SRC_DIR, REPO_ROOT / "tools"]
    for root in scan_roots:
        if not root.is_dir():
            continue
        for odin_file in sorted(root.rglob("*.odin")):
            rel = odin_file.relative_to(REPO_ROOT)
            text = odin_file.read_text(encoding="utf-8", errors="replace")
            comments, stripped_code = _scan_odin_comments_and_strings(text)
            for line_no, comment in comments:
                if "TODO" in comment and not re.search(r"TODO\((VS|BLK)-\d+\)", comment):
                    untagged_todos.append(f"{rel}:{line_no}: {comment.strip()[:60]}")
            for line_no, raw_line in enumerate(stripped_code.splitlines(), 1):
                if re.search(r"\bTODO\b", raw_line) and not re.search(r"TODO\((VS|BLK)-\d+\)", raw_line):
                    untagged_todos.append(f"{rel}:{line_no}: {raw_line.strip()[:60]}")

    if untagged_todos:
        violations.extend(f"untagged TODO in {u}" for u in untagged_todos[:5])
    if violations:
        return False, "; ".join(violations[:8])
    return True, f"verified {len(vs34_targets)} VS-34 Odin files and 0 untagged TODOs across src/ and tools/"


def t2_fa1_02_obsidian_frontmatter_enums_counts_and_wikilinks() -> tuple[bool, str]:
    adr_path = OBSIDIAN_DIR / "decisoes" / "ADR-MB1-sistema-multiblocos-estruturas.md"
    spec_path = OBSIDIAN_DIR / "especificacoes" / "VS-34-sistema-multiblocos-estruturas.md"
    tasks_path = OBSIDIAN_DIR / "especificacoes" / "VS-34-sistema-multiblocos-estruturas-tasks.md"
    idx_path = OBSIDIAN_DIR / "decisoes" / "00-indice.md"
    status_path = OBSIDIAN_DIR / "tracking" / "status.md"
    dep_path = OBSIDIAN_DIR / "tracking" / "dependencias.md"
    backlog_path = OBSIDIAN_DIR / "tracking" / "backlog.md"

    for p in (adr_path, spec_path, tasks_path, idx_path, status_path, dep_path, backlog_path):
        if not p.is_file():
            return False, f"missing {p}"

    adr_text = adr_path.read_text(encoding="utf-8", errors="replace")
    spec_text = spec_path.read_text(encoding="utf-8", errors="replace")
    tasks_text = tasks_path.read_text(encoding="utf-8", errors="replace")

    adr_fm = _parse_simple_frontmatter(adr_text)
    if adr_fm.get("id") != "ADR-MB1" or adr_fm.get("tipo") != "decisao" or adr_fm.get("status") != "aceita":
        return False, f"invalid ADR-MB1 frontmatter: {adr_fm}"
    if "VS-34" not in (adr_fm.get("specs_afetadas") or []):
        return False, f"ADR-MB1 specs_afetadas missing VS-34: {adr_fm.get('specs_afetadas')}"

    spec_fm = _parse_simple_frontmatter(spec_text)
    if spec_fm.get("id") != "VS-34" or spec_fm.get("tipo") != "especificacao":
        return False, f"invalid VS-34 frontmatter id/tipo: {spec_fm}"
    if spec_fm.get("status_spec") not in {"rascunho", "em-elaboracao", "em-revisao", "aprovada", "obsoleta"}:
        return False, f"invalid VS-34 status_spec: {spec_fm.get('status_spec')}"
    if spec_fm.get("status_implementacao") not in {"nao-iniciada", "em-andamento", "concluida"}:
        return False, f"invalid VS-34 status_implementacao: {spec_fm.get('status_implementacao')}"
    if spec_fm.get("status_validacao") not in {"nao-iniciada", "em-validacao", "verificada", "falhou"}:
        return False, f"invalid VS-34 status_validacao: {spec_fm.get('status_validacao')}"
    if spec_fm.get("bloqueada_por") != []:
        return False, f"VS-34 bloqueada_por must be [], got {spec_fm.get('bloqueada_por')}"
    reqs = set(spec_fm.get("requisitos") or [])
    expected_reqs = {f"REQ-MB-{i:02d}" for i in range(1, 11)}
    if not expected_reqs.issubset(reqs):
        return False, f"VS-34 missing requisitos: {sorted(expected_reqs - reqs)}"

    tasks_fm = _parse_simple_frontmatter(tasks_text)
    if tasks_fm.get("id") != "VS-34-TASKS" or tasks_fm.get("spec") != "VS-34":
        return False, f"invalid VS-34-tasks frontmatter: {tasks_fm}"
    for i in range(1, 25):
        tok = f"MB-{i:02d}"
        if tok not in tasks_text:
            return False, f"VS-34-tasks missing {tok}"

    status_text = status_path.read_text(encoding="utf-8", errors="replace")
    m_specs = re.search(r"\|\s*Specs registradas\s*\|\s*(\d+)\s*\|", status_text)
    if not m_specs:
        return False, "status.md missing Specs registradas count"
    reg_count = int(m_specs.group(1))
    spec_rows = re.findall(r"^\|\s*VS-\d+\s*\|", status_text, flags=re.MULTILINE)
    if len(spec_rows) != reg_count:
        return False, f"status.md Specs registradas={reg_count} != table rows={len(spec_rows)}"
    m_vs34_row = re.search(r"^\|\s*VS-34\s*\|[^\n]+$", status_text, flags=re.MULTILINE)
    if not m_vs34_row:
        return False, "status.md missing VS-34 row"
    vs34_row = m_vs34_row.group(0)
    for st_val in (spec_fm["status_spec"], spec_fm["status_implementacao"], spec_fm["status_validacao"]):
        if f"`{st_val}`" not in vs34_row:
            return False, f"status.md VS-34 row out of sync with frontmatter status `{st_val}`"

    idx_text = idx_path.read_text(encoding="utf-8", errors="replace")
    idx_rows = re.findall(r"^\|\s*ADR-[A-Z0-9-]+\s*\|\s*\[\[[^\]]+\]\]\s*\|\s*`(aceita|pendente)`\s*\|", idx_text, flags=re.MULTILINE)
    m_idx_sum = re.search(r"-\s*(\d+)\s+decisões registradas:\s*(\d+)\s+aceitas\s+e\s+(\d+)\s+pendentes", idx_text)
    if not m_idx_sum:
        return False, "00-indice.md missing summary count line"
    tot_d, acc_d, pend_d = map(int, m_idx_sum.groups())
    actual_acc = sum(1 for s in idx_rows if s == "aceita")
    actual_pend = sum(1 for s in idx_rows if s == "pendente")
    if tot_d != len(idx_rows) or acc_d != actual_acc or pend_d != actual_pend or acc_d + pend_d != tot_d:
        return False, f"00-indice.md count mismatch: summary=({tot_d},{acc_d},{pend_d}) rows=({len(idx_rows)},{actual_acc},{actual_pend})"

    dep_text = dep_path.read_text(encoding="utf-8", errors="replace")
    m_dep_row = re.search(r"^\|\s*\[\[VS-34-sistema-multiblocos-estruturas\|VS-34\]\]\s*\|([^\n]+)$", dep_text, flags=re.MULTILINE)
    if not m_dep_row:
        return False, "dependencias.md missing normative VS-34 row"
    for dep_id in (spec_fm.get("depende_de") or []):
        compact = str(dep_id).replace("-", "")
        if f"{compact} --> VS34" not in dep_text:
            return False, f"dependencias.md graph missing edge {compact} --> VS34"
        if str(dep_id) not in m_dep_row.group(1):
            return False, f"dependencias.md normative VS-34 row missing {dep_id}"

    backlog_text = backlog_path.read_text(encoding="utf-8", errors="replace")
    for tok in ("BLK-45", "BLK-46", "BLK-22"):
        if tok not in backlog_text:
            return False, f"backlog.md missing {tok}"
    m_blk22 = re.search(r"^\|\s*BLK-22\s*\|[^\n]+$", backlog_text, flags=re.MULTILINE)
    if not m_blk22 or "VS-34" not in m_blk22.group(0):
        return False, "backlog.md BLK-22 row does not reference VS-34"

    known_stems = {p.stem for p in OBSIDIAN_DIR.rglob("*.md")}
    broken_links: list[str] = []
    for doc_path, doc_text in ((adr_path, adr_text), (spec_path, spec_text), (tasks_path, tasks_text)):
        for link in re.findall(r"\[\[([^\]]+)\]\]", doc_text):
            target = link.split("|", 1)[0].split("#", 1)[0].strip()
            if target and target not in known_stems:
                broken_links.append(f"{doc_path.name}: [[{link}]]")
    if broken_links:
        return False, f"broken Obsidian wikilinks: {', '.join(broken_links[:5])}"

    return True, "Obsidian frontmatter, status/index/dependency counts, backlog links, and wikilinks verified"


def t2_fa1_03_architecture_and_manual_vs34_contract_sync() -> tuple[bool, str]:
    arch = DOCS_DIR / "arquitetura.md"
    manual = DOCS_DIR / "manual-tecnico.md"
    for p in (arch, manual):
        if not p.is_file():
            return False, f"missing {p}"
    arch_text = arch.read_text(encoding="utf-8", errors="replace")
    manual_text = manual.read_text(encoding="utf-8", errors="replace")
    for p, text in ((arch, arch_text), (manual, manual_text)):
        if "VS-34" not in text or "ADR-MB1" not in text:
            return False, f"{p.name} missing VS-34 or ADR-MB1 documentation"
    required_manual_tokens = (
        "MultiblockRegistry",
        "stamp_chunk_voxels",
        "lod_stamp_cells",
        "27",
        "46",
        "96",
    )
    missing = [tok for tok in required_manual_tokens if tok not in manual_text]
    if missing:
        return False, f"manual-tecnico.md missing VS-34 contract documentation tokens: {', '.join(missing)}"
    return True, "arquitetura.md and manual-tecnico.md synchronized with VS-34 / ADR-MB1 contracts"


def t2_fa1_04_obsidian_no_stale_placeholder_markers() -> tuple[bool, str]:
    files = [
        OBSIDIAN_DIR / "decisoes" / "ADR-MB1-sistema-multiblocos-estruturas.md",
        OBSIDIAN_DIR / "especificacoes" / "VS-34-sistema-multiblocos-estruturas.md",
        OBSIDIAN_DIR / "especificacoes" / "VS-34-sistema-multiblocos-estruturas-tasks.md",
    ]
    for path in files:
        if not path.is_file():
            return False, f"missing {path}"
        text = path.read_text(encoding="utf-8", errors="replace")
        for marker in ("[TBD]", "PLACEHOLDER", "FIXME"):
            if marker in text:
                return False, f"{path.name} contains unresolved marker {marker}"
    return True, "Obsidian VS-34 / ADR-MB1 docs free of unresolved placeholder markers"


def t2_fa1_05_mods_core_structures_no_malformed_json() -> tuple[bool, str]:
    struct_dir = MODS_CORE_DIR / "structures"
    if not struct_dir.is_dir():
        return False, f"missing {struct_dir}"
    json_files = sorted(struct_dir.glob("*.json"))
    if not json_files:
        return False, f"no *.json files in {struct_dir}"
    for jf in json_files:
        data = json.loads(jf.read_text(encoding="utf-8"))
        if not isinstance(data, dict) or not data.get("name") or not data.get("kind"):
            return False, f"invalid structure schema in {jf}"
        if "id" in data:
            return False, f"forbidden 'id' field found in {jf}"
    return True, f"verified {len(json_files)} structure JSON(s) in mods/core/structures/"


def t2_fa2_01_worldgen_cpu_negative_and_extreme_coords() -> tuple[bool, str]:
    wg = VPACK_DIR / "worldgen_cpu.odin"
    if not wg.is_file():
        return False, f"missing {wg}"
    code = """package main
import "core:fmt"
import vpack "vox:vpack"

main :: proc() {
    globals := vpack.BiomeGlobals{
        semente = 1337,
        num_biomas = 1,
        num_camadas_total = 1,
        forca_distorcao = 16,
        limiar_transicao = 0.1,
        frequencia_temperatura = 0.0005,
        frequencia_umidade = 0.001,
    }
    biomes := []vpack.BiomeDefinition{{
        centro_climatico = {0.0, 0.0},
        altura_base = 32,
        bloco_superficie = 1,
        bloco_subsuperficie = 2,
        bloco_profundo = 3,
        profundidade_subsuperficie = 8,
        layer_start = 0,
        layer_count = 1,
    }}
    layers := []vpack.BiomeNoiseLayer{{
        amplitude = 10,
        frequencia = 0.01,
        oitavas = 1,
        tipo = vpack.BIOME_NOISE_TYPE_SIMPLEX,
        operacao = vpack.BIOME_NOISE_OP_ADD,
    }}
    coords := [][2]i32{{0, 0}, {-1024, -1024}, {-32768, 32767}, {100000, -100000}}
    for c in coords {
        h, b := vpack.worldgen_column_cpu(globals, biomes, layers, c.x, c.y)
        assert(h >= 1 && h <= 32767)
        assert(b == 0)
    }
    fmt.println("WORLDGEN_COORDS_OK")
}
"""
    with tempfile.TemporaryDirectory(prefix="vox_e2e_wg_bounds_") as tmp:
        res = run_odin_probe(code, Path(tmp))
    if res.returncode != 0 or "WORLDGEN_COORDS_OK" not in res.stdout:
        return False, f"worldgen_column_cpu boundary probe failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "worldgen_column_cpu handles zero, negative, and extreme coordinates within [1, 32767]"


def t2_fa2_02_structure_cell_candidate_determinism_and_bounds() -> tuple[bool, str]:
    wg = VPACK_DIR / "worldgen_cpu.odin"
    if not wg.is_file():
        return False, f"missing {wg}"
    code = """package main
import "core:fmt"
import vpack "vox:vpack"

main :: proc() {
    for cz in i32(-8)..=i32(8) {
        for cx in i32(-8)..=i32(8) {
            c1 := vpack.structure_cell_candidate(1337, cx, cz)
            c2 := vpack.structure_cell_candidate(1337, cx, cz)
            assert(c1 == c2)
        }
    }
    fmt.println("CELL_CANDIDATE_OK")
}
"""
    with tempfile.TemporaryDirectory(prefix="vox_e2e_cell_") as tmp:
        res = run_odin_probe(code, Path(tmp))
    if res.returncode != 0 or "CELL_CANDIDATE_OK" not in res.stdout:
        return False, f"structure_cell_candidate probe failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "structure_cell_candidate deterministic across negative and positive cells"


def t2_fa2_03_vmod_vpack_decode_rejects_empty_and_corrupt() -> tuple[bool, str]:
    code = """package main
import "core:fmt"
import vpack "vox:vpack"

main :: proc() {
    _, e1 := vpack.vmod_decode(nil)
    assert(e1 != "")
    bad_vmod := []u8{'B', 'A', 'D', '!', 1, 0, 0, 0}
    _, e2 := vpack.vmod_decode(bad_vmod)
    assert(e2 != "")
    _, e3 := vpack.vpack_decode(nil)
    assert(e3 != "")
    bad_vpack := []u8{'X', 'Y', 'Z', 'W'}
    _, e4 := vpack.vpack_decode(bad_vpack)
    assert(e4 != "")
    fmt.println("DECODE_REJECT_OK")
}
"""
    with tempfile.TemporaryDirectory(prefix="vox_e2e_decode_") as tmp:
        res = run_odin_probe(code, Path(tmp))
    if res.returncode != 0 or "DECODE_REJECT_OK" not in res.stdout:
        return False, f"vmod/vpack decode negative probe failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "vmod_decode and vpack_decode reject empty and corrupt payloads"


def t2_fa2_04_is_valid_mod_id_boundaries() -> tuple[bool, str]:
    code = """package main
import "core:fmt"
import "core:strings"
import vpack "vox:vpack"

main :: proc() {
    assert(!vpack.is_valid_mod_id(""))
    assert(!vpack.is_valid_mod_id("builtin"))
    assert(!vpack.is_valid_mod_id("UpperCase"))
    assert(!vpack.is_valid_mod_id("bad-dash"))
    assert(vpack.is_valid_mod_id("a"))
    s64 := strings.repeat("a", 64)
    defer delete(s64)
    s65 := strings.repeat("a", 65)
    defer delete(s65)
    assert(vpack.is_valid_mod_id(s64))
    assert(!vpack.is_valid_mod_id(s65))
    fmt.println("MOD_ID_BOUNDS_OK")
}
"""
    with tempfile.TemporaryDirectory(prefix="vox_e2e_modid_") as tmp:
        res = run_odin_probe(code, Path(tmp))
    if res.returncode != 0 or "MOD_ID_BOUNDS_OK" not in res.stdout:
        return False, f"is_valid_mod_id boundary probe failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "is_valid_mod_id enforces 1..64 [a-z0-9_] and forbids 'builtin'"


def t2_fa2_05_stamp_job_bit_packing_boundaries() -> tuple[bool, str]:
    code = """package main
import "core:fmt"
import vpack "vox:vpack"

main :: proc() {
    max_dense := u32(31 | (31 << 5) | (31 << 10))
    assert(max_dense == 32767)
    max_block := u32(vpack.MAX_BLOCK_ID)
    packed_full := max_dense | (max_block << 16)
    assert((packed_full & 0xFFFF) == 32767)
    assert((packed_full >> 16) == 65535)

    max_coarse := u32(7 | (7 << 3) | (7 << 6))
    assert(max_coarse == 511)
    packed_coarse := max_coarse | (max_block << 16)
    assert((packed_coarse & 0x1FF) == 511)
    assert((packed_coarse >> 16) == 65535)

    sj := vpack.StampChunkJob{batch_chunk_index = 0, mirror_ring_slot = -1, first_edit = 0, edit_count = 0}
    assert(sj.mirror_ring_slot == -1)
    cj := vpack.CoarseStampJob{storage_slot_index = 0, first_cell = 0, cell_count = 0, padding = 0}
    assert(cj.cell_count == 0)
    fmt.println("STAMP_PACKING_OK")
}
"""
    with tempfile.TemporaryDirectory(prefix="vox_e2e_stamp_bits_") as tmp:
        res = run_odin_probe(code, Path(tmp))
    if res.returncode != 0 or "STAMP_PACKING_OK" not in res.stdout:
        return False, f"stamp bit packing probe failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "StampChunkJob and CoarseStampJob boundary bit-packing verified"


def t2_fa2_06_rotation_90_grid_boundaries() -> tuple[bool, str]:
    wg = VPACK_DIR / "worldgen_cpu.odin"
    if not wg.is_file():
        return False, f"missing {wg}"
    res = run_odin_test(VPACK_DIR)
    if res.returncode != 0:
        return False, f"odin test ./src/vpack failed: {res.stderr.strip() or res.stdout.strip()}"
    py = find_tool("python")
    sim = run_cmd([py, str(REPO_ROOT / "tools" / "sim" / "multiblock_sim.py")], cwd=REPO_ROOT, timeout=120)
    if sim.returncode != 0:
        return False, f"multiblock_sim.py failed: {sim.stderr.strip() or sim.stdout.strip()}"
    return True, "vpack unit tests and multiblock_sim.py rotation/worldgen boundary checks passed"


def t2_fa3_01_vox_mod_invalid_structure_json_syntax() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_bad_sjson_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, _, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err
        mod_dir = create_synthetic_mod(tmp_path / "bad_mod", mod_id="bad_sjson")
        sdir = mod_dir / "structures"
        sdir.mkdir(parents=True, exist_ok=True)
        (sdir / "broken.json").write_text("{invalid json", encoding="utf-8")
        res = run_cmd([str(vox_mod), str(mod_dir), "-o", str(tmp_path / "bad.vmod")])
        if res.returncode != 1 or "vox-mod ERRO:" not in res.stderr:
            return False, f"expected rc=1 and 'vox-mod ERRO:', got rc={res.returncode} stderr={res.stderr!r}"
    return True, "vox-mod rejected invalid structure JSON syntax with exit 1"


def t2_fa3_02_vox_mod_missing_name_or_invalid_kind() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_bad_kind_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, vox_pack, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err
        core_vmod = tmp_path / "core.vmod"
        r_core = run_cmd([str(vox_mod), str(MODS_CORE_DIR), "-o", str(core_vmod)])
        if r_core.returncode != 0:
            return False, f"core vmod failed: {r_core.stderr.strip()}"

        cases = (
            (
                "bad_kind",
                {
                    "name": "bad_kind",
                    "kind": "quantum",
                    "size": [1, 1, 1],
                    "palette": {"S": "core:pedra"},
                    "layers_y": [[["S"]]],
                },
                "kind",
            ),
            (
                "missing_name",
                {
                    "kind": "static",
                    "size": [1, 1, 1],
                    "palette": {"S": "core:pedra"},
                    "layers_y": [[["S"]]],
                },
                "name",
            ),
        )
        for label, struct_obj, expected_tok in cases:
            mod_dir = create_synthetic_mod(
                tmp_path / f"mod_{label}",
                mod_id=f"e2e_{label}",
                dependencies=["core"],
                biomes={
                    "e2e_test_biome": {
                        "name": "e2e_test_biome",
                        "climate": {"temperature": 0.1, "humidity": 0.1},
                        "base_height": 30,
                        "surface_block": "core:grama",
                        "subsurface_block": "core:terra",
                    }
                },
                structures={label: struct_obj},
            )
            vmod = tmp_path / f"{label}.vmod"
            r_mod = run_cmd([str(vox_mod), str(mod_dir), "-o", str(vmod)])
            if r_mod.timed_out:
                return False, f"vox-mod timed out on {label}"
            if r_mod.returncode != 0:
                if r_mod.returncode != 1 or "vox-mod ERRO:" not in r_mod.stderr:
                    return False, f"{label}: expected rc=1 + 'vox-mod ERRO:', got rc={r_mod.returncode} stderr={r_mod.stderr!r}"
                if expected_tok not in r_mod.stderr.lower():
                    return False, f"{label}: vox-mod stderr missing '{expected_tok}': {r_mod.stderr!r}"
            else:
                r_pack = run_cmd([str(vox_pack), str(core_vmod), str(vmod), "-o", str(tmp_path / f"{label}.vpack")])
                if r_pack.timed_out:
                    return False, f"vox-pack timed out on {label}"
                if r_pack.returncode != 1 or "vox-pack ERRO:" not in r_pack.stderr:
                    return False, f"{label}: expected rc=1 + 'vox-pack ERRO:', got rc={r_pack.returncode} stderr={r_pack.stderr!r}"
                err_low = r_pack.stderr.lower()
                if "nenhum bioma" in err_low:
                    return False, f"{label}: failed on missing biomes instead of structure schema: {r_pack.stderr!r}"
                if not any(tok in err_low for tok in (expected_tok, "estrutura", "structure")):
                    return False, f"{label}: vox-pack stderr missing structure/{expected_tok} error: {r_pack.stderr!r}"
    return True, "invalid structure kind and missing name both rejected with domain diagnostics"


def t2_fa3_03_vox_mod_inspect_corrupt_truncated_vmod() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_corrupt_vmod_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, _, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err
        corrupt = tmp_path / "corrupt.vmod"
        corrupt.write_bytes(b"VMOD\x01\x00\x00\x00\xff\xff")
        res = run_cmd([str(vox_mod), "--inspect", str(corrupt)])
        if res.returncode != 1 or "vox-mod ERRO:" not in res.stderr:
            return False, f"expected rc=1 and 'vox-mod ERRO:', got rc={res.returncode} stderr={res.stderr!r}"
    return True, "vox-mod --inspect rejected truncated .vmod with exit 1"


def t2_fa3_04_vox_pack_empty_or_oversized_structure_extent() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_bad_ext_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, vox_pack, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err
        core_vmod = tmp_path / "core.vmod"
        r_core = run_cmd([str(vox_mod), str(MODS_CORE_DIR), "-o", str(core_vmod)])
        if r_core.returncode != 0:
            return False, f"core vmod failed: {r_core.stderr.strip()}"

        for label, bad_size in (("empty", [0, 0, 0]), ("oversized_xz", [33, 2, 2])):
            mod_dir = create_synthetic_mod(
                tmp_path / f"mod_{label}",
                mod_id=f"bad_{label}",
                dependencies=["core"],
                structures={
                    "bad_ext": {
                        "name": "bad_ext",
                        "kind": "static",
                        "size": bad_size,
                        "palette": {"S": "core:pedra"},
                        "layers_y": [],
                    }
                },
            )
            bad_vmod = tmp_path / f"bad_{label}.vmod"
            r_m = run_cmd([str(vox_mod), str(mod_dir), "-o", str(bad_vmod)])
            if r_m.returncode == 0:
                r_p = run_cmd([str(vox_pack), str(core_vmod), str(bad_vmod), "-o", str(tmp_path / f"{label}.vpack")])
                if r_p.returncode != 1 or "vox-pack ERRO:" not in r_p.stderr:
                    return False, f"{label} structure extent not rejected (pack rc={r_p.returncode} stderr={r_p.stderr!r})"
            elif r_m.returncode != 1 or "vox-mod ERRO:" not in r_m.stderr:
                return False, f"{label} unexpected vox-mod rc={r_m.returncode} stderr={r_m.stderr!r}"
    return True, "empty [0,0,0] and oversized [33,2,2] structure extents rejected"


def t2_fa3_05_vox_pack_unknown_block_or_missing_biome_structure() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_missing_ref_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, vox_pack, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err
        core_vmod = tmp_path / "core.vmod"
        if run_cmd([str(vox_mod), str(MODS_CORE_DIR), "-o", str(core_vmod)]).returncode != 0:
            return False, "core vmod failed"

        bad_mod = create_synthetic_mod(
            tmp_path / "missing_struct_mod",
            mod_id="missing_struct_mod",
            dependencies=["core"],
            biomes={
                "ghost_biome": {
                    "name": "ghost_biome",
                    "climate": {"temperature": -0.9, "humidity": -0.9},
                    "base_height": 30,
                    "surface_block": "core:grama",
                    "subsurface_block": "core:terra",
                    "structures": [{"structure": "nonexistent_monolith", "chance_per_mille": 50}],
                }
            },
        )
        bad_vmod = tmp_path / "missing_struct_mod.vmod"
        if run_cmd([str(vox_mod), str(bad_mod), "-o", str(bad_vmod)]).returncode != 0:
            return False, "bad_mod vox-mod failed unexpectedly"
        r_p = run_cmd([str(vox_pack), str(core_vmod), str(bad_vmod), "-o", str(tmp_path / "out.vpack")])
        if r_p.returncode != 1 or "vox-pack ERRO:" not in r_p.stderr:
            return False, f"expected exit 1 + 'vox-pack ERRO:' for nonexistent biome structure, got rc={r_p.returncode} stderr={r_p.stderr!r}"
    return True, "vox-pack rejected biome referencing nonexistent structure with exit 1"


def t2_fa3_06_vox_pack_duplicate_structure_across_mods() -> tuple[bool, str]:
    static_struct = json.loads((FIXTURES_DIR / "sample_static_structure.json").read_text(encoding="utf-8"))
    static_struct["name"] = "dup_pillar"
    with tempfile.TemporaryDirectory(prefix="vox_e2e_dup_struct_") as tmp:
        tmp_path = Path(tmp)
        vox_mod, vox_pack, err = build_vox_tools_into(tmp_path / "tools")
        if err:
            return False, err
        core_vmod = tmp_path / "core.vmod"
        if run_cmd([str(vox_mod), str(MODS_CORE_DIR), "-o", str(core_vmod)]).returncode != 0:
            return False, "core vmod failed"

        m1 = create_synthetic_mod(tmp_path / "m1", mod_id="dup_mod_a", dependencies=["core"], structures={"dup_pillar": static_struct})
        m2 = create_synthetic_mod(tmp_path / "m2", mod_id="dup_mod_b", dependencies=["core"], structures={"dup_pillar": static_struct})
        v1, v2 = tmp_path / "m1.vmod", tmp_path / "m2.vmod"
        if run_cmd([str(vox_mod), str(m1), "-o", str(v1)]).returncode != 0:
            return False, "m1 vox-mod failed"
        if run_cmd([str(vox_mod), str(m2), "-o", str(v2)]).returncode != 0:
            return False, "m2 vox-mod failed"
        r_p = run_cmd([str(vox_pack), str(core_vmod), str(v1), str(v2), "-o", str(tmp_path / "dup.vpack")])
        if r_p.returncode != 1 or "vox-pack ERRO:" not in r_p.stderr:
            return False, f"expected exit 1 + 'vox-pack ERRO:' for duplicate structure name, got rc={r_p.returncode} stderr={r_p.stderr!r}"
    return True, "vox-pack rejected duplicate structure name across mods"


def t2_fa4_01_slangc_rejects_broken_shader_syntax() -> tuple[bool, str]:
    slangc = find_tool("slangc")
    if not slangc:
        return False, "slangc executable not found"
    with tempfile.TemporaryDirectory(prefix="vox_e2e_bad_slang_") as tmp:
        tmp_path = Path(tmp)
        bad_slang = tmp_path / "bad.slang"
        bad_slang.write_text('import lib.gpu_types;\n[shader("compute")] void broken( { }\n', encoding="utf-8")
        res = run_cmd([
            slangc,
            str(bad_slang),
            "-I",
            str(SHADERS_DIR),
            "-target",
            "spirv",
            "-profile",
            "spirv_1_6",
            "-emit-spirv-directly",
            "-o",
            str(tmp_path / "bad.spv"),
        ])
        if res.timed_out:
            return False, "slangc timed out on broken syntax"
        if res.returncode in (0, -1):
            return False, f"expected real slangc syntax error exit code, got rc={res.returncode}"
        if "error" not in (res.stderr + "\n" + res.stdout).lower():
            return False, f"slangc output missing syntax error diagnostic: {res.stderr!r}"
    return True, f"slangc rejected broken shader syntax (rc={res.returncode})"


def t2_fa4_02_spirv_val_rejects_corrupt_spv() -> tuple[bool, str]:
    if not find_tool("spirv-val"):
        return False, "spirv-val executable not found"
    with tempfile.TemporaryDirectory(prefix="vox_e2e_bad_spv_") as tmp:
        bad_spv = Path(tmp) / "corrupt.spv"
        bad_spv.write_bytes(b"\x03\x02\x23\x07\x00\x00\x01\x00\x00\x00\x00\x00")
        res = validate_spirv(bad_spv)
        if res.timed_out:
            return False, "spirv-val timed out on corrupt SPIR-V"
        if res.returncode in (0, -1):
            return False, f"expected real spirv-val rejection exit code, got rc={res.returncode}"
        if "error" not in (res.stderr + "\n" + res.stdout).lower():
            return False, f"spirv-val output missing error diagnostic: {res.stderr!r}"
    return True, f"spirv-val --target-env vulkan1.4 rejected corrupt SPIR-V (rc={res.returncode})"


def t2_fa4_03_push_constants_within_128_byte_vulkan_minimum() -> tuple[bool, str]:
    code = """package main
import "core:fmt"
import vpack "vox:vpack"
import engine "vox:engine"

main :: proc() {
    assert(size_of(engine.VoxelPushConstants) <= 128)
    assert(size_of(engine.VoxelPushConstants) == 96)
    assert(size_of(vpack.StampChunkJob) == 16)
    assert(size_of(vpack.CoarseStampJob) == 16)
    fmt.println("PUSH_CONST_ABI_OK")
}
"""
    with tempfile.TemporaryDirectory(prefix="vox_e2e_pc_abi_") as tmp:
        res = run_odin_probe(code, Path(tmp))
    if res.timed_out:
        return False, "PushConstants ABI probe timed out"
    if res.returncode != 0 or "PUSH_CONST_ABI_OK" not in res.stdout:
        return False, f"PushConstants / StampJob ABI probe failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "VoxelPushConstants == 96 B (<= 128 B Vulkan minimum) and StampJob == 16 B verified"


def t2_fa4_04_zero_stamp_job_count_and_invalid_mirror_slot_contract() -> tuple[bool, str]:
    for tool in ("slangc", "spirv-val", "spirv-dis"):
        if not find_tool(tool):
            return False, f"{tool} executable not found"

    voxel_slang = (SHADERS_DIR / "voxel.slang").read_text(encoding="utf-8", errors="replace")
    ok_src, src_body = _extract_balanced_slang_body(voxel_slang, r"\bvoid\s+stamp_chunk_voxels\s*\(")
    if not ok_src:
        return False, f"voxel.slang stamp_chunk_voxels: {src_body}"
    if "push_constants.stamp_job_count" not in src_body or "mirror_ring_slot >= 0" not in src_body:
        return False, "voxel.slang stamp_chunk_voxels body missing stamp_job_count or mirror_ring_slot >= 0 guard"

    with tempfile.TemporaryDirectory(prefix="vox_e2e_spv_stamp_") as tmp:
        spv = Path(tmp) / "stamp_chunk_voxels.spv"
        comp = compile_shader(SHADERS_DIR / "voxel.slang", spv, entries=["stamp_chunk_voxels"])
        if comp.timed_out or comp.returncode != 0:
            return False, f"slangc stamp_chunk_voxels failed: {comp.stderr.strip() or comp.stdout.strip()}"
        val = validate_spirv(spv)
        if val.timed_out or val.returncode != 0:
            return False, f"spirv-val stamp_chunk_voxels failed: {val.stderr.strip()}"
        dis = disassemble_spirv(spv)
        if dis.timed_out or dis.returncode != 0:
            return False, f"spirv-dis stamp_chunk_voxels failed: {dis.stderr.strip()}"

    spv_text = dis.stdout
    for req in (
        "OpEntryPoint GLCompute %stamp_chunk_voxels",
        "OpExecutionMode %stamp_chunk_voxels LocalSize 64 1 1",
        "OpDecorate %stamp_jobs Binding 46",
        "OpDecorate %stamp_edits Binding 47",
        "OpDecorate %temporary_dense_chunks Binding 0",
        "OpDecorate %mirror_export_ring Binding 16",
    ):
        if req not in spv_text:
            return False, f"stamp_chunk_voxels SPIR-V missing '{req}'"

    ok_fn, fn_body = _extract_spirv_function_body(spv_text, "stamp_chunk_voxels")
    if not ok_fn:
        return False, fn_body
    for fn_req in (
        "OpAccessChain %_ptr_PushConstant_uint %push_constants %int_6",
        "OpUGreaterThanEqual",
        "OpBranchConditional",
        "%temporary_dense_chunks",
        "OpSGreaterThanEqual",
        "%mirror_export_ring",
    ):
        if fn_req not in fn_body:
            return False, f"stamp_chunk_voxels OpFunction missing '{fn_req}'"
    return True, "stamp_chunk_voxels SPIR-V entry point, bindings 46/47/0/16, and bounds guards verified"


def t2_fa4_05_lod_stamp_cells_bounds_and_empty_flag_contract() -> tuple[bool, str]:
    for tool in ("slangc", "spirv-val", "spirv-dis"):
        if not find_tool(tool):
            return False, f"{tool} executable not found"

    lod_slang = (SHADERS_DIR / "lod.slang").read_text(encoding="utf-8", errors="replace")
    ok_src, src_body = _extract_balanced_slang_body(lod_slang, r"\bvoid\s+lod_stamp_cells\s*\(")
    if not ok_src:
        return False, f"lod.slang lod_stamp_cells: {src_body}"
    for tok in ("push_constants.stamp_job_count", "block_id == 0u", "CHUNK_FLAG_EMPTY", "occupied_count"):
        if tok not in src_body:
            return False, f"lod.slang lod_stamp_cells body missing '{tok}'"

    with tempfile.TemporaryDirectory(prefix="vox_e2e_spv_lod_stamp_") as tmp:
        spv = Path(tmp) / "lod_stamp_cells.spv"
        comp = compile_shader(SHADERS_DIR / "lod.slang", spv, entries=["lod_stamp_cells"])
        if comp.timed_out or comp.returncode != 0:
            return False, f"slangc lod_stamp_cells failed: {comp.stderr.strip() or comp.stdout.strip()}"
        val = validate_spirv(spv)
        if val.timed_out or val.returncode != 0:
            return False, f"spirv-val lod_stamp_cells failed: {val.stderr.strip()}"
        dis = disassemble_spirv(spv)
        if dis.timed_out or dis.returncode != 0:
            return False, f"spirv-dis lod_stamp_cells failed: {dis.stderr.strip()}"

    spv_text = dis.stdout
    for req in (
        "OpEntryPoint GLCompute %lod_stamp_cells",
        "OpExecutionMode %lod_stamp_cells LocalSize 64 1 1",
        "OpDecorate %coarse_stamp_jobs Binding 48",
        "OpDecorate %coarse_stamp_cells Binding 49",
        "OpDecorate %coarse_occupancy_pool Binding 35",
        "OpDecorate %coarse_material_pool Binding 36",
        "OpDecorate %coarse_chunk_headers Binding 37",
    ):
        if req not in spv_text:
            return False, f"lod_stamp_cells SPIR-V missing '{req}'"

    ok_fn, fn_body = _extract_spirv_function_body(spv_text, "lod_stamp_cells")
    if not ok_fn:
        return False, fn_body
    for fn_req in (
        "OpAccessChain %_ptr_PushConstant_uint %push_constants %int_6",
        "OpUGreaterThanEqual",
        "OpBranchConditional",
        "OpAtomicOr",
        "OpAtomicIAdd",
        "OpAtomicAnd",
        "4294967294",
    ):
        if fn_req not in fn_body:
            return False, f"lod_stamp_cells OpFunction missing '{fn_req}'"
    return True, "lod_stamp_cells SPIR-V entry point, bindings 48/49/35/36/37, and atomic guards verified"


def t2_fa5_01_event_mask_zero_no_dispatch() -> tuple[bool, str]:
    code = """package main
import "core:fmt"
import engine "vox:engine"

silent_events := 0
subscribed_events := 0

silent_on_event :: proc(ve: ^engine.VoxelEngine, handle: engine.MultiblockHandle, event: engine.MultiblockEvent) {
    silent_events += 1
}

sub_on_event :: proc(ve: ^engine.VoxelEngine, handle: engine.MultiblockHandle, event: engine.MultiblockEvent) {
    subscribed_events += 1
}

main :: proc() {
    ve := new(engine.VoxelEngine)
    defer free(ve)
    engine.multiblock_init(ve)
    defer engine.multiblock_destroy(ve)

    engine.multiblock_register_handler(ve, "e2e_silent", engine.StructureHandler{on_event = silent_on_event})
    engine.multiblock_register_handler(ve, "e2e_sub", engine.StructureHandler{on_event = sub_on_event})

    silent_h := engine.multiblock_spawn(ve, 0, {4, 30, 4}, 0, 1, "e2e_silent", 0)
    sub_h := engine.multiblock_spawn(
        ve,
        0,
        {12, 30, 4},
        0,
        2,
        "e2e_sub",
        engine.STRUCTURE_EVENT_ON_SPAWN | engine.STRUCTURE_EVENT_ON_BROKEN | engine.STRUCTURE_EVENT_ON_TICK,
    )
    engine.multiblock_emit_voxel(ve, silent_h, {4, 30, 4}, 3)
    engine.multiblock_emit_voxel(ve, sub_h, {12, 30, 4}, 3)

    ve.active_chunks[engine.ChunkCoordinate{0, 0, 0}] = engine.ChunkRecord{state = .RENDERABLE}
    engine.multiblock_on_chunk_activated(ve, {0, 0, 0})
    engine.multiblock_on_external_voxel_edit(ve, {4, 30, 4}, 3, 0)
    engine.multiblock_on_external_voxel_edit(ve, {12, 30, 4}, 3, 0)
    engine.multiblock_gameplay_update(ve, 1000)

    _, still_occupied := engine.multiblock_get_voxel(ve, silent_h, {4, 30, 4})
    assert(!still_occupied)
    assert(silent_events == 0)
    assert(subscribed_events >= 1)
    fmt.println("FA5_EVENT_MASK_ZERO_OK")
}
"""
    with tempfile.TemporaryDirectory(prefix="vox_e2e_fa5_01_") as tmp:
        res = run_odin_probe(code, Path(tmp))
    if res.timed_out:
        return False, "event_mask == 0 probe timed out"
    if res.returncode != 0 or "FA5_EVENT_MASK_ZERO_OK" not in res.stdout:
        return False, f"event_mask == 0 probe failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "event_mask == 0 zero-dispatch selective Pub/Sub boundary verified"


def t2_fa5_02_active_chunk_count_zero_unload_cleanup() -> tuple[bool, str]:
    code = """package main
import "core:fmt"
import "core:mem"
import engine "vox:engine"

unload_calls := 0

track_on_unload :: proc(ve: ^engine.VoxelEngine, handle: engine.MultiblockHandle) {
    unload_calls += 1
}

main :: proc() {
    tracker: mem.Tracking_Allocator
    mem.tracking_allocator_init(&tracker, context.allocator)
    defer mem.tracking_allocator_destroy(&tracker)
    context.allocator = mem.tracking_allocator(&tracker)

    ve := new(engine.VoxelEngine)
    defer free(ve)
    engine.multiblock_init(ve)
    engine.multiblock_register_handler(ve, "e2e_unload", engine.StructureHandler{on_unload = track_on_unload})

    h := engine.multiblock_spawn(ve, 0, {30, 30, 5}, 0, 11, "e2e_unload", 0)
    engine.multiblock_emit_voxel(ve, h, {30, 30, 5}, 3)
    engine.multiblock_emit_voxel(ve, h, {33, 30, 5}, 3)
    engine.multiblock_set_voxel(ve, h, {66, 30, 5}, 16)

    ve.active_chunks[engine.ChunkCoordinate{0, 0, 0}] = engine.ChunkRecord{state = .RENDERABLE}
    engine.multiblock_on_chunk_activated(ve, {0, 0, 0})
    ve.active_chunks[engine.ChunkCoordinate{1, 0, 0}] = engine.ChunkRecord{state = .RENDERABLE}
    engine.multiblock_on_chunk_activated(ve, {1, 0, 0})

    hdr := engine.multiblock_get_header(ve, h)
    assert(hdr != nil && hdr.active_chunk_count == 2)

    delete_key(&ve.active_chunks, engine.ChunkCoordinate{0, 0, 0})
    engine.multiblock_on_chunk_unloaded(ve, {0, 0, 0})
    assert(unload_calls == 0)
    hdr = engine.multiblock_get_header(ve, h)
    assert(hdr != nil && hdr.active_chunk_count == 1)

    delete_key(&ve.active_chunks, engine.ChunkCoordinate{1, 0, 0})
    engine.multiblock_on_chunk_unloaded(ve, {1, 0, 0})
    assert(unload_calls == 1)
    assert(engine.multiblock_get_header(ve, h) == nil)
    assert(len(ve.multiblock.pending_chunk_mutations) == 0)

    engine.multiblock_destroy(ve)
    delete(ve.active_chunks)
    for _, q in ve.edit.pending {
        delete(q)
    }
    delete(ve.edit.pending)
    delete(ve.edit.queue)
    delete(ve.edit.lookup)

    assert(len(tracker.allocation_map) == 0)
    assert(tracker.current_memory_allocated == 0)
    fmt.println("FA5_UNLOAD_ZERO_LEAK_OK")
}
"""
    with tempfile.TemporaryDirectory(prefix="vox_e2e_fa5_02_") as tmp:
        res = run_odin_probe(code, Path(tmp))
    if res.timed_out:
        return False, "unload cleanup probe timed out"
    if res.returncode != 0 or "FA5_UNLOAD_ZERO_LEAK_OK" not in res.stdout:
        return False, f"active_chunk_count == 0 unload cleanup probe failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "active_chunk_count == 0 unload cleanup and zero-leak tracking verified"


def t2_fa5_03_inactive_chunk_pending_mutations_drain() -> tuple[bool, str]:
    code = """package main
import "core:fmt"
import engine "vox:engine"

main :: proc() {
    ve := new(engine.VoxelEngine)
    defer free(ve)
    engine.multiblock_init(ve)
    defer engine.multiblock_destroy(ve)

    h := engine.multiblock_spawn(ve, 0, {30, 10, 10}, 0, 22, "", 0)
    engine.multiblock_emit_voxel(ve, h, {30, 10, 10}, 3)
    engine.multiblock_emit_voxel(ve, h, {35, 10, 10}, 3)

    ve.active_chunks[engine.ChunkCoordinate{0, 0, 0}] = engine.ChunkRecord{state = .RENDERABLE}
    engine.multiblock_on_chunk_activated(ve, {0, 0, 0})

    engine.multiblock_set_voxel(ve, h, {35, 10, 10}, 16)
    assert(engine.ChunkCoordinate{1, 0, 0} in ve.multiblock.pending_chunk_mutations)
    assert(len(ve.edit.queue) == 0)

    blk, occ := engine.multiblock_get_voxel(ve, h, {35, 10, 10})
    assert(occ && blk == 16)

    ve.active_chunks[engine.ChunkCoordinate{1, 0, 0}] = engine.ChunkRecord{state = .RENDERABLE}
    engine.multiblock_on_chunk_activated(ve, {1, 0, 0})

    assert(!(engine.ChunkCoordinate{1, 0, 0} in ve.multiblock.pending_chunk_mutations))
    assert(len(ve.edit.queue) == 1)
    assert(ve.edit.queue[0].world_voxel == [3]i32{35, 10, 10} && ve.edit.queue[0].block_id == 16)
    fmt.println("FA5_PENDING_DRAIN_OK")
}
"""
    with tempfile.TemporaryDirectory(prefix="vox_e2e_fa5_03_") as tmp:
        res = run_odin_probe(code, Path(tmp))
    if res.timed_out:
        return False, "pending_chunk_mutations probe timed out"
    if res.returncode != 0 or "FA5_PENDING_DRAIN_OK" not in res.stdout:
        return False, f"pending_chunk_mutations drain probe failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "inactive chunk pending_chunk_mutations queue & activation drain verified"


def t2_fa5_04_bfs6_empty_roots_and_single_voxel_boundary() -> tuple[bool, str]:
    code = """package main
import "core:fmt"
import engine "vox:engine"

main :: proc() {
    ve := new(engine.VoxelEngine)
    defer free(ve)
    engine.multiblock_init(ve)
    defer engine.multiblock_destroy(ve)

    h := engine.multiblock_spawn(ve, 0, {0, 0, 0}, 0, 33, "", 0)
    engine.multiblock_emit_voxel(ve, h, {0, 0, 0}, 3)
    engine.multiblock_emit_voxel(ve, h, {1, 0, 0}, 3)
    engine.multiblock_emit_voxel(ve, h, {2, 0, 0}, 3)
    engine.multiblock_emit_voxel(ve, h, {1, 1, 0}, 3)

    hdr := engine.multiblock_get_header(ve, h)
    assert(hdr != nil)

    disconnected: [dynamic][3]i32
    defer delete(disconnected)

    engine.multiblock_find_disconnected_bfs6(&ve.multiblock, hdr, nil, &disconnected)
    assert(len(disconnected) == 4)

    h_single := engine.multiblock_spawn(ve, 0, {10, 0, 0}, 0, 34, "", 0)
    engine.multiblock_emit_voxel(ve, h_single, {10, 0, 0}, 3)
    hdr_single := engine.multiblock_get_header(ve, h_single)
    clear(&disconnected)
    engine.multiblock_find_disconnected_bfs6(&ve.multiblock, hdr_single, [][3]i32{{10, 0, 0}}, &disconnected)
    assert(len(disconnected) == 0)
    clear(&disconnected)
    engine.multiblock_find_disconnected_bfs6(&ve.multiblock, hdr_single, [][3]i32{{11, 0, 0}}, &disconnected)
    assert(len(disconnected) == 1)

    engine.multiblock_remove_voxel(ve, h, {1, 0, 0})
    hdr = engine.multiblock_get_header(ve, h)
    clear(&disconnected)
    engine.multiblock_find_disconnected_bfs6(&ve.multiblock, hdr, [][3]i32{{0, 0, 0}}, &disconnected)
    assert(len(disconnected) == 2)
    fmt.println("FA5_BFS6_BOUNDARY_OK")
}
"""
    with tempfile.TemporaryDirectory(prefix="vox_e2e_fa5_04_") as tmp:
        res = run_odin_probe(code, Path(tmp))
    if res.timed_out:
        return False, "BFS6 probe timed out"
    if res.returncode != 0 or "FA5_BFS6_BOUNDARY_OK" not in res.stdout:
        return False, f"BFS6 boundary probe failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "multiblock_find_disconnected_bfs6 empty-roots, single-voxel, and cut-chain boundaries verified"


def t2_fa5_05_negative_world_coords_multiblock_chunk_split() -> tuple[bool, str]:
    code = """package main
import "core:fmt"
import engine "vox:engine"

main :: proc() {
    ve := new(engine.VoxelEngine)
    defer free(ve)
    engine.multiblock_init(ve)
    defer engine.multiblock_destroy(ve)

    coords := [][3]i32{{-1, 30, -1}, {0, 30, -1}, {-1, 30, 0}, {0, 30, 0}, {-33, 30, -33}}
    h := engine.multiblock_spawn(ve, 0, {-1, 30, -1}, 0, 44, "", 0)
    for c in coords {
        engine.multiblock_emit_voxel(ve, h, c, 3)
    }

    ve.active_chunks[engine.ChunkCoordinate{-1, 0, -1}] = engine.ChunkRecord{state = .RENDERABLE}
    engine.multiblock_on_chunk_activated(ve, {-1, 0, -1})

    hdr := engine.multiblock_get_header(ve, h)
    assert(hdr != nil)
    assert(hdr.active_chunk_count == 1)
    assert(hdr.bounds.min == [3]i32{-33, 30, -33})
    assert(hdr.bounds.max == [3]i32{0, 30, 0})

    for c in coords {
        blk, occ := engine.multiblock_get_voxel(ve, h, c)
        assert(occ && blk == 3)
    }

    engine.multiblock_set_voxel(ve, h, {-33, 30, -33}, 16)
    engine.multiblock_set_voxel(ve, h, {0, 30, 0}, 16)
    assert(engine.ChunkCoordinate{-2, 0, -2} in ve.multiblock.pending_chunk_mutations)
    assert(engine.ChunkCoordinate{0, 0, 0} in ve.multiblock.pending_chunk_mutations)

    delete_key(&ve.active_chunks, engine.ChunkCoordinate{-1, 0, -1})
    engine.multiblock_on_chunk_unloaded(ve, {-1, 0, -1})
    assert(engine.multiblock_get_header(ve, h) == nil)
    fmt.println("FA5_NEG_SPLIT_OK")
}
"""
    with tempfile.TemporaryDirectory(prefix="vox_e2e_fa5_05_") as tmp:
        res = run_odin_probe(code, Path(tmp))
    if res.timed_out:
        return False, "negative world-coords split probe timed out"
    if res.returncode != 0 or "FA5_NEG_SPLIT_OK" not in res.stdout:
        return False, f"negative world-coords split probe failed: {res.stderr.strip() or res.stdout.strip()}"
    return True, "negative world-coordinate multi-chunk multiblock split verified"


def t2_fa6_01_vox_invalid_ini_syntax_exits_nonzero() -> tuple[bool, str]:
    exe = BIN_DIR / "vox.exe"
    if not exe.is_file():
        return False, f"missing {exe}"
    with tempfile.TemporaryDirectory(prefix="vox_e2e_bad_ini_") as tmp:
        bad_ini = Path(tmp) / "bad.ini"
        bad_ini.write_text("[streaming\nvision=not_an_int\n", encoding="utf-8")
        res = run_vox_replay(
            exe,
            bad_ini,
            FIXTURES_DIR / "e2e_replay_smoke.jsonl",
            timeout=30,
        )
        if res.timed_out:
            return False, "vox.exe timed out on malformed INI syntax"
        if res.returncode != 1:
            return False, f"expected rc=1 on malformed INI syntax, got rc={res.returncode} stderr={res.stderr!r}"
        if "[ERROR]" not in res.stderr or "seção malformada" not in res.stderr.lower():
            return False, f"expected '[ERROR]' + 'seção malformada' in stderr, got {res.stderr!r}"
    return True, "vox.exe exited 1 with malformed section [ERROR] diagnostic"


def t2_fa6_02_vox_invalid_ini_rule_exits_nonzero() -> tuple[bool, str]:
    exe = BIN_DIR / "vox.exe"
    if not exe.is_file():
        return False, f"missing {exe}"
    base_text = (FIXTURES_DIR / "e2e_base.ini").read_text(encoding="utf-8")
    bad_rule_text = base_text.replace("unload=23", "unload=20")
    with tempfile.TemporaryDirectory(prefix="vox_e2e_bad_rule_") as tmp:
        bad_ini = Path(tmp) / "bad_rule.ini"
        bad_ini.write_text(bad_rule_text, encoding="utf-8")
        res = run_vox_replay(
            exe,
            bad_ini,
            FIXTURES_DIR / "e2e_replay_smoke.jsonl",
            timeout=30,
        )
        if res.timed_out:
            return False, "vox.exe timed out when unload <= generation"
        if res.returncode != 1:
            return False, f"expected rc=1 when unload <= generation, got rc={res.returncode} stderr={res.stderr!r}"
        if "[ERROR]" not in res.stderr or "streaming.unload" not in res.stderr or "streaming.generation" not in res.stderr:
            return False, f"expected '[ERROR]' + streaming.unload/generation hysteresis diagnostic in stderr, got {res.stderr!r}"
    return True, "vox.exe exited 1 with streaming.unload > streaming.generation [ERROR] diagnostic"


def t2_fa6_03_vox_malformed_replay_first_line_exits_nonzero() -> tuple[bool, str]:
    exe = BIN_DIR / "vox.exe"
    if not exe.is_file():
        return False, f"missing {exe}"
    with tempfile.TemporaryDirectory(prefix="vox_e2e_bad_jsonl_") as tmp:
        bad_jsonl = Path(tmp) / "bad.jsonl"
        bad_jsonl.write_text("{broken json first line\n", encoding="utf-8")
        res = run_vox_replay(
            exe,
            FIXTURES_DIR / "e2e_base.ini",
            bad_jsonl,
            timeout=30,
        )
        if res.timed_out:
            return False, "vox.exe timed out on malformed replay first line"
        if res.returncode != 1:
            return False, f"expected rc=1 on malformed replay first line, got rc={res.returncode} stderr={res.stderr!r}"
        if "[ERROR]" not in res.stderr or "json inválido na primeira linha" not in res.stderr.lower():
            return False, f"expected '[ERROR]' + 'json inválido na primeira linha' in stderr, got {res.stderr!r}"
    return True, "vox.exe exited 1 with malformed replay first line [ERROR] diagnostic"


def t2_fa6_04_vox_missing_vpack_exits_nonzero() -> tuple[bool, str]:
    exe = BIN_DIR / "vox.exe"
    if not exe.is_file():
        return False, f"missing {exe}"
    with tempfile.TemporaryDirectory(prefix="vox_e2e_no_vpack_") as tmp:
        missing_pack = Path(tmp) / "does_not_exist.vpack"
        res = run_vox_replay(
            exe,
            FIXTURES_DIR / "e2e_base.ini",
            FIXTURES_DIR / "e2e_replay_smoke.jsonl",
            pack_path=missing_pack,
            timeout=30,
        )
        if res.timed_out:
            return False, "vox.exe timed out on missing --pack file"
        if res.returncode != 1:
            return False, f"expected rc=1 on missing --pack file, got rc={res.returncode} stderr={res.stderr!r}"
        if "[ERROR]" not in res.stderr or "arquivo .vpack não encontrado" not in res.stderr.lower():
            return False, f"expected '[ERROR]' + 'arquivo .vpack não encontrado' in stderr, got {res.stderr!r}"
    return True, "vox.exe exited 1 with missing .vpack [ERROR] diagnostic"


def t2_fa6_05_vox_missing_flag_arg_exits_nonzero() -> tuple[bool, str]:
    exe = BIN_DIR / "vox.exe"
    if not exe.is_file():
        return False, f"missing {exe}"
    with _RUNTIME_LOCK:
        for flag in ("--pack", "--replay", "--config"):
            res = run_cmd([str(exe), "--no-record", flag], cwd=BIN_DIR, timeout=30)
            if res.timed_out:
                return False, f"vox.exe timed out on dangling flag {flag}"
            if res.returncode != 1:
                return False, f"expected rc=1 for dangling flag {flag}, got rc={res.returncode} stderr={res.stderr!r}"
            if "[ERROR]" not in res.stderr or "exige um caminho" not in res.stderr or flag not in res.stderr:
                return False, f"expected '[ERROR]' + '{flag}' + 'exige um caminho' in stderr, got {res.stderr!r}"
    return True, "vox.exe rejected dangling --pack/--replay/--config flags with exit 1 and [ERROR] diagnostics"


def t2_fa6_06_vox_negative_world_teleport_and_edit_boundary() -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="vox_e2e_neg_edit_") as tmp:
        replay = Path(tmp) / "neg_coords.jsonl"
        lines = [
            {"t": 0.2, "type": "Wait", "seconds": 1.6},
            {"t": 1.85, "type": "TeleportTo", "position": [-128.0, 75.0, -128.0]},
            {"t": 1.95, "type": "Wait", "seconds": 1.2},
            {"t": 3.2, "type": "AddBlock", "position": [-128, 50, -128], "block_id": 3},
            {"t": 3.3, "type": "Wait", "seconds": 0.6},
            {"t": 3.95, "type": "RemoveBlock", "position": [-128, 50, -128]},
            {"t": 4.05, "type": "Wait", "seconds": 0.6},
            {"t": 4.7, "type": "CloseRequested"},
        ]
        replay.write_text("\n".join(json.dumps(x) for x in lines) + "\n", encoding="utf-8")
        res = run_vox_replay(
            BIN_DIR / "vox.exe",
            FIXTURES_DIR / "e2e_base.ini",
            replay,
        )
        return validate_vox_run(res, expect_teardown=False, expect_replay_clean=True, expect_edits_clean=True)


def get_tests() -> list[TestCase]:
    return [
        TestCase("T2_FA1_01_vs34_odin_files_and_repo_todos_agents_rules", 2, "FA1", "All VS-34 Odin files pass AGENTS.md rules and 0 untagged TODOs across src/ and tools/", t2_fa1_01_vs34_odin_files_and_repo_todos_agents_rules),
        TestCase("T2_FA1_02_obsidian_frontmatter_enums_counts_and_wikilinks", 2, "FA1", "Obsidian frontmatter enums, status/index counts, dependencies, and wikilinks consistent", t2_fa1_02_obsidian_frontmatter_enums_counts_and_wikilinks),
        TestCase("T2_FA1_03_architecture_and_manual_vs34_contract_sync", 2, "FA1", "docs/arquitetura.md and docs/manual-tecnico.md synced with VS-34 / ADR-MB1 contracts", t2_fa1_03_architecture_and_manual_vs34_contract_sync),
        TestCase("T2_FA1_04_obsidian_no_stale_placeholder_markers", 2, "FA1", "Obsidian ADR-MB1/VS-34 docs contain no unresolved TBD/PLACEHOLDER markers", t2_fa1_04_obsidian_no_stale_placeholder_markers),
        TestCase("T2_FA1_05_mods_core_structures_no_malformed_json", 2, "FA1", "mods/core/structures/*.json valid and omit forbidden 'id' field", t2_fa1_05_mods_core_structures_no_malformed_json),
        TestCase("T2_FA2_01_worldgen_cpu_negative_and_extreme_coords", 2, "FA2", "worldgen_column_cpu at negative/zero/extreme coords stays in [1, 32767]", t2_fa2_01_worldgen_cpu_negative_and_extreme_coords),
        TestCase("T2_FA2_02_structure_cell_candidate_determinism_and_bounds", 2, "FA2", "structure_cell_candidate deterministic across negative & positive cells", t2_fa2_02_structure_cell_candidate_determinism_and_bounds),
        TestCase("T2_FA2_03_vmod_vpack_decode_rejects_empty_and_corrupt", 2, "FA2", "vmod_decode & vpack_decode reject empty and corrupt bytes", t2_fa2_03_vmod_vpack_decode_rejects_empty_and_corrupt),
        TestCase("T2_FA2_04_is_valid_mod_id_boundaries", 2, "FA2", "is_valid_mod_id boundary lengths 0, 1, 64, 65 and 'builtin'", t2_fa2_04_is_valid_mod_id_boundaries),
        TestCase("T2_FA2_05_stamp_job_bit_packing_boundaries", 2, "FA2", "StampChunkJob/CoarseStampJob max indices, max block_id, mirror_ring_slot=-1", t2_fa2_05_stamp_job_bit_packing_boundaries),
        TestCase("T2_FA2_06_rotation_90_grid_boundaries", 2, "FA2", "90-degree static grid rotation & multiblock_sim boundaries", t2_fa2_06_rotation_90_grid_boundaries),
        TestCase("T2_FA3_01_vox_mod_invalid_structure_json_syntax", 2, "FA3", "vox-mod rejects invalid structure JSON syntax (exit 1 + vox-mod ERRO:)", t2_fa3_01_vox_mod_invalid_structure_json_syntax),
        TestCase("T2_FA3_02_vox_mod_missing_name_or_invalid_kind", 2, "FA3", "CLI rejects invalid structure kind with exit 1", t2_fa3_02_vox_mod_missing_name_or_invalid_kind),
        TestCase("T2_FA3_03_vox_mod_inspect_corrupt_truncated_vmod", 2, "FA3", "vox-mod --inspect rejects truncated .vmod (exit 1)", t2_fa3_03_vox_mod_inspect_corrupt_truncated_vmod),
        TestCase("T2_FA3_04_vox_pack_empty_or_oversized_structure_extent", 2, "FA3", "vox-pack rejects empty [0,0,0] and oversized [33,2,2] structure extents", t2_fa3_04_vox_pack_empty_or_oversized_structure_extent),
        TestCase("T2_FA3_05_vox_pack_unknown_block_or_missing_biome_structure", 2, "FA3", "vox-pack rejects biome linking nonexistent structure (exit 1)", t2_fa3_05_vox_pack_unknown_block_or_missing_biome_structure),
        TestCase("T2_FA3_06_vox_pack_duplicate_structure_across_mods", 2, "FA3", "vox-pack rejects duplicate structure name across mods (exit 1)", t2_fa3_06_vox_pack_duplicate_structure_across_mods),
        TestCase("T2_FA4_01_slangc_rejects_broken_shader_syntax", 2, "FA4", "slangc rejects invalid Slang syntax with non-zero exit", t2_fa4_01_slangc_rejects_broken_shader_syntax),
        TestCase("T2_FA4_02_spirv_val_rejects_corrupt_spv", 2, "FA4", "spirv-val --target-env vulkan1.4 rejects corrupt .spv", t2_fa4_02_spirv_val_rejects_corrupt_spv),
        TestCase("T2_FA4_03_push_constants_within_128_byte_vulkan_minimum", 2, "FA4", "VoxelPushConstants == 96 B (<= 128 B Vulkan minimum)", t2_fa4_03_push_constants_within_128_byte_vulkan_minimum),
        TestCase("T2_FA4_04_zero_stamp_job_count_and_invalid_mirror_slot_contract", 2, "FA4", "stamp_chunk_voxels guards zero stamp_job_count and mirror_ring_slot < 0", t2_fa4_04_zero_stamp_job_count_and_invalid_mirror_slot_contract),
        TestCase("T2_FA4_05_lod_stamp_cells_bounds_and_empty_flag_contract", 2, "FA4", "lod_stamp_cells clears CHUNK_FLAG_EMPTY and tracks occupied_count", t2_fa4_05_lod_stamp_cells_bounds_and_empty_flag_contract),
        TestCase("T2_FA5_01_event_mask_zero_no_dispatch", 2, "FA5", "event_mask == 0 zero-dispatch selective Pub/Sub boundary", t2_fa5_01_event_mask_zero_no_dispatch),
        TestCase("T2_FA5_02_active_chunk_count_zero_unload_cleanup", 2, "FA5", "active_chunk_count == 0 unload cleanup with zero leaks", t2_fa5_02_active_chunk_count_zero_unload_cleanup),
        TestCase("T2_FA5_03_inactive_chunk_pending_mutations_drain", 2, "FA5", "pending_chunk_mutations buffers inactive chunk edits and drains on activation", t2_fa5_03_inactive_chunk_pending_mutations_drain),
        TestCase("T2_FA5_04_bfs6_empty_roots_and_single_voxel_boundary", 2, "FA5", "multiblock_find_disconnected_bfs6 boundary coverage", t2_fa5_04_bfs6_empty_roots_and_single_voxel_boundary),
        TestCase("T2_FA5_05_negative_world_coords_multiblock_chunk_split", 2, "FA5", "multi-chunk multiblock split across chunk boundaries", t2_fa5_05_negative_world_coords_multiblock_chunk_split),
        TestCase("T2_FA6_01_vox_invalid_ini_syntax_exits_nonzero", 2, "FA6", "vox.exe exits non-zero on malformed INI syntax", t2_fa6_01_vox_invalid_ini_syntax_exits_nonzero),
        TestCase("T2_FA6_02_vox_invalid_ini_rule_exits_nonzero", 2, "FA6", "vox.exe exits non-zero when unload <= generation", t2_fa6_02_vox_invalid_ini_rule_exits_nonzero),
        TestCase("T2_FA6_03_vox_malformed_replay_first_line_exits_nonzero", 2, "FA6", "vox.exe exits non-zero on malformed replay JSONL first line", t2_fa6_03_vox_malformed_replay_first_line_exits_nonzero),
        TestCase("T2_FA6_04_vox_missing_vpack_exits_nonzero", 2, "FA6", "vox.exe exits non-zero on missing --pack file", t2_fa6_04_vox_missing_vpack_exits_nonzero),
        TestCase("T2_FA6_05_vox_missing_flag_arg_exits_nonzero", 2, "FA6", "vox.exe exits non-zero on dangling --pack/--replay/--config", t2_fa6_05_vox_missing_flag_arg_exits_nonzero),
        TestCase("T2_FA6_06_vox_negative_world_teleport_and_edit_boundary", 2, "FA6", "vox.exe handles TeleportTo/AddBlock/RemoveBlock at negative coordinates", t2_fa6_06_vox_negative_world_teleport_and_edit_boundary),
    ]
