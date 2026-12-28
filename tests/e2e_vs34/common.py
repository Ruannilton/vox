#!/usr/bin/env python3
from __future__ import annotations

import configparser
from dataclasses import dataclass
import glob
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import threading
import zlib
from typing import Callable

REPO_ROOT = Path(__file__).resolve().parents[2]
BIN_DIR = REPO_ROOT / "bin"
EXECUTABLE_SUFFIX = ".exe" if os.name == "nt" else ""
VOX_BIN = BIN_DIR / f"vox{EXECUTABLE_SUFFIX}"
VOX_TRACY_BIN = BIN_DIR / f"vox_tracy{EXECUTABLE_SUFFIX}"
SRC_DIR = REPO_ROOT / "src"
VPACK_DIR = REPO_ROOT / "tools" / "vpack"
CRATES_DIR = REPO_ROOT / "crates"
ENGINE_DIR = CRATES_DIR / "vox-engine" / "src"
CONFIG_DIR = CRATES_DIR / "vox-config" / "src"
MODS_CORE_DIR = REPO_ROOT / "mods" / "core"
SHADERS_DIR = SRC_DIR / "assets" / "shaders"
DOCS_DIR = REPO_ROOT / "docs"
OBSIDIAN_DIR = DOCS_DIR / "obsidian"
TOOLS_SIM_DIR = REPO_ROOT / "tools" / "sim"
SUITE_DIR = Path(__file__).resolve().parent
FIXTURES_DIR = SUITE_DIR / "fixtures"

RT_ENTRIES = [
    "rt_denoise_0",
    "rt_denoise_1",
    "rt_denoise_2",
]

SHADER_SPECS: list[tuple[str, str, list[str] | None]] = [
    ("edit", "edit.slang", None),
    ("entity_light", "entity_light.slang", None),
    ("heavy", "heavy.slang", None),
    ("hiz", "hiz.slang", None),
    ("light", "light.slang", None),
    ("lod", "lod.slang", None),
    ("render", "render.slang", None),
    ("rt", "rt.slang", RT_ENTRIES),
    ("ui", "ui.slang", None),
    ("voxel", "voxel.slang", None),
    ("wavefront_pt", "wavefront_pt.slang", None),
]

_RUNTIME_LOCK = threading.Lock()


@dataclass(frozen=True)
class TestCase:
    id: str
    tier: int
    feature_area: str
    description: str
    fn: Callable[[], tuple[bool, str]]


@dataclass
class CmdResult:
    returncode: int
    stdout: str
    stderr: str
    timed_out: bool
    cmd_str: str


@dataclass
class VoxRunResult:
    returncode: int
    stdout: str
    stderr: str
    log_text: str
    log_exists: bool
    timed_out: bool
    cmd_str: str
    log_path: str = ""
    reported_version: str = ""


def read_version_string() -> str:
    cargo_file = REPO_ROOT / "Cargo.toml"
    cargo_text = cargo_file.read_text(encoding="utf-8")
    cargo_match = re.search(r'(?m)^\s*version\s*=\s*"([^"]+)"', cargo_text)
    if not cargo_match:
        raise RuntimeError(f"Could not parse version from {cargo_file}")
    return cargo_match.group(1)


def get_debug_dir(version: str | None = None) -> Path:
    return BIN_DIR / "debug" / (version or read_version_string())


def get_log_path(version: str | None = None) -> Path:
    return get_debug_dir(version) / "log.txt"


def get_telemetry_dir(version: str | None = None) -> Path:
    return get_debug_dir(version) / "telemetry"


def find_tool(name: str) -> str | None:
    if name == "python":
        return sys.executable
    executable_suffix = ".exe" if os.name == "nt" else ""
    found = shutil.which(name)
    if found:
        return found
    candidates: list[str] = []
    if name == "odin":
        if os.name == "nt":
            candidates.append(r"D:\Dev\tools\odin\dist\odin.exe")
    elif name == "cargo":
        candidates.append(str(Path.home() / ".cargo" / "bin" / f"cargo{executable_suffix}"))
    elif name in ("slangc", "spirv-val", "spirv-dis"):
        vulkan_sdk = os.environ.get("VULKAN_SDK")
        if vulkan_sdk:
            candidates.append(str(Path(vulkan_sdk) / "bin" / f"{name}{executable_suffix}"))
            candidates.append(str(Path(vulkan_sdk) / "Bin" / f"{name}{executable_suffix}"))
        if os.name == "nt":
            candidates.extend(sorted(glob.glob(rf"C:\VulkanSDK\*\Bin\{name}.exe"), reverse=True))
    for cand in candidates:
        if os.path.isfile(cand):
            return cand
    return None


def run_cmd(
    cmd: list[str],
    cwd: Path | str = REPO_ROOT,
    timeout: int = 180,
    env: dict[str, str] | None = None,
) -> CmdResult:
    cmd_str = " ".join(str(part) for part in cmd)
    merged_env = os.environ.copy()
    if env:
        merged_env.update(env)
    try:
        proc = subprocess.run(
            [str(part) for part in cmd],
            cwd=str(cwd),
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout,
            env=merged_env,
        )
        return CmdResult(
            returncode=proc.returncode,
            stdout=proc.stdout,
            stderr=proc.stderr,
            timed_out=False,
            cmd_str=cmd_str,
        )
    except subprocess.TimeoutExpired as exc:
        out = exc.stdout.decode("utf-8", "replace") if isinstance(exc.stdout, bytes) else (exc.stdout or "")
        err = exc.stderr.decode("utf-8", "replace") if isinstance(exc.stderr, bytes) else (exc.stderr or "")
        return CmdResult(
            returncode=-1,
            stdout=out,
            stderr=f"{err}\nTIMEOUT after {timeout}s".strip(),
            timed_out=True,
            cmd_str=cmd_str,
        )
    except OSError as exc:
        return CmdResult(
            returncode=-1,
            stdout="",
            stderr=f"OS error executing {cmd_str}: {exc}",
            timed_out=False,
            cmd_str=cmd_str,
        )


def build_odin(
    pkg_dir: Path | str,
    out_exe: Path | str | None = None,
    tracy: bool = False,
    extra_flags: list[str] | None = None,
    timeout: int = 180,
) -> CmdResult:
    odin = find_tool("odin")
    if not odin:
        return CmdResult(-1, "", "odin executable not found", False, "odin build")
    cmd = [odin, "build", str(pkg_dir)]
    if out_exe is not None:
        cmd.append(f"-out:{out_exe}")
    if tracy:
        cmd.extend(["-define:TRACY_ENABLE=true", "-define:TRACY_CALLSTACK=10"])
    if extra_flags:
        cmd.extend(extra_flags)
    return run_cmd(cmd, cwd=REPO_ROOT, timeout=timeout)


def check_odin(pkg_dir: Path | str, no_entry_point: bool = True, timeout: int = 120) -> CmdResult:
    odin = find_tool("odin")
    if not odin:
        return CmdResult(-1, "", "odin executable not found", False, "odin check")
    cmd = [odin, "check", str(pkg_dir)]
    if no_entry_point:
        cmd.append("-no-entry-point")
    return run_cmd(cmd, cwd=REPO_ROOT, timeout=timeout)


def run_odin_test(pkg_dir: Path | str, tracy: bool = False, timeout: int = 240) -> CmdResult:
    odin = find_tool("odin")
    if not odin:
        return CmdResult(-1, "", "odin executable not found", False, "odin test")
    cmd = [odin, "test", str(pkg_dir)]
    if tracy:
        cmd.append("-define:TRACY_ENABLE=true")
    return run_cmd(cmd, cwd=REPO_ROOT, timeout=timeout)


def run_odin_probe(code: str, tmp_dir: Path, timeout: int = 120) -> CmdResult:
    odin = find_tool("odin")
    if not odin:
        return CmdResult(-1, "", "odin executable not found", False, "odin run")
    probe_dir = tmp_dir / "probe"
    probe_dir.mkdir(parents=True, exist_ok=True)
    rewritten_code = code.replace('"vox:vpack"', '"vox_tools:vpack"')
    (probe_dir / "probe.odin").write_text(rewritten_code, encoding="utf-8")
    tools_collection = str(REPO_ROOT / "tools").replace("\\", "/")
    return run_cmd(
        [
            odin,
            "run",
            str(probe_dir),
            f"-collection:vox_tools={tools_collection}",
        ],
        cwd=REPO_ROOT,
        timeout=timeout,
    )


def run_cargo_test(
    package: str | None = None,
    tracy: bool = False,
    test_filter: str | None = None,
    timeout: int = 240,
) -> CmdResult:
    cargo = find_tool("cargo")
    if not cargo:
        return CmdResult(-1, "", "cargo executable not found", False, "cargo test")
    cmd = [cargo, "test"]
    if package:
        cmd.extend(["-p", package])
    else:
        cmd.append("--workspace")
    if tracy:
        cmd.extend(["--features", "tracy"])
    if test_filter:
        cmd.append(test_filter)
    return run_cmd(cmd, cwd=REPO_ROOT, timeout=timeout)


def build_cargo_vox(tracy: bool = False, timeout: int = 240) -> CmdResult:
    cargo = find_tool("cargo")
    if not cargo:
        return CmdResult(-1, "", "cargo executable not found", False, "cargo build")
    cmd = [cargo, "build", "--bin", "vox"]
    if tracy:
        cmd.extend(["--features", "tracy"])
    return run_cmd(cmd, cwd=REPO_ROOT, timeout=timeout)


def check_rust_agents_rules(path: Path) -> tuple[bool, list[str]]:
    if not path.is_file():
        return False, [f"missing Rust file: {path}"]
    text = path.read_text(encoding="utf-8", errors="replace")
    violations: list[str] = []
    allowed_bitmask = re.compile(r"(bit|bits|mask|<<|0x[0-9a-fA-F]+|TODO\((VS|BLK)-\d+\))", re.IGNORECASE)
    for line_no, line in enumerate(text.splitlines(), 1):
        stripped = line.strip()
        if stripped.startswith("//"):
            if "TODO" in stripped and not re.search(r"TODO\((VS|BLK)-\d+\)", stripped):
                violations.append(f"{path.name}:{line_no}: untagged TODO comment: {stripped[:60]}")
            elif not allowed_bitmask.search(stripped):
                violations.append(f"{path.name}:{line_no}: non-bitmask comment: {stripped[:60]}")
    return len(violations) == 0, violations


def compile_shader(
    slang_path: Path,
    out_spv: Path,
    entries: list[str] | None = None,
    timeout: int = 60,
) -> CmdResult:
    slangc = find_tool("slangc")
    if not slangc:
        return CmdResult(-1, "", "slangc executable not found", False, "slangc")
    out_spv.parent.mkdir(parents=True, exist_ok=True)
    cmd = [
        slangc,
        str(slang_path),
        "-target",
        "spirv",
        "-profile",
        "spirv_1_6",
        "-capability",
        "spvGroupNonUniform",
        "-capability",
        "spvGroupNonUniformArithmetic",
        "-g2",
        "-O0",
        "-emit-spirv-directly",
        "-o",
        str(out_spv),
    ]
    if entries:
        for entry in entries:
            cmd.extend(["-entry", entry])
    return run_cmd(cmd, cwd=REPO_ROOT, timeout=timeout)


def validate_spirv(spv_path: Path, timeout: int = 60) -> CmdResult:
    spirv_val = find_tool("spirv-val")
    if not spirv_val:
        return CmdResult(-1, "", "spirv-val executable not found", False, "spirv-val")
    return run_cmd([spirv_val, "--target-env", "vulkan1.4", str(spv_path)], cwd=REPO_ROOT, timeout=timeout)


def disassemble_spirv(spv_path: Path, timeout: int = 60) -> CmdResult:
    spirv_dis = find_tool("spirv-dis")
    if not spirv_dis:
        return CmdResult(-1, "", "spirv-dis executable not found", False, "spirv-dis")
    return run_cmd([spirv_dis, "--no-color", str(spv_path)], cwd=REPO_ROOT, timeout=timeout)


def compile_and_validate_all_shaders(out_dir: Path) -> tuple[bool, list[str], dict[str, Path]]:
    errors: list[str] = []
    outputs: dict[str, Path] = {}
    for stem, filename, entries in SHADER_SPECS:
        slang_path = SHADERS_DIR / filename
        out_spv = out_dir / f"{stem}.spv"
        outputs[stem] = out_spv
        comp = compile_shader(slang_path, out_spv, entries=entries)
        if comp.returncode != 0:
            errors.append(f"slangc {filename} failed (rc={comp.returncode}): {comp.stderr.strip() or comp.stdout.strip()}")
            continue
        val = validate_spirv(out_spv)
        if val.returncode != 0:
            errors.append(f"spirv-val {stem}.spv failed (rc={val.returncode}): {val.stderr.strip() or val.stdout.strip()}")
    return len(errors) == 0, errors, outputs


def parse_spirv_entrypoints(spv_path: Path) -> list[str]:
    data = spv_path.read_bytes()
    if len(data) < 20 or len(data) % 4 != 0:
        raise ValueError(f"Invalid SPIR-V byte length: {len(data)}")
    words = struct.unpack(f"<{len(data) // 4}I", data)
    if words[0] != 0x07230203:
        raise ValueError(f"Invalid SPIR-V magic: 0x{words[0]:08X}")
    index = 5
    entrypoints: list[str] = []
    while index < len(words):
        word_count = words[index] >> 16
        opcode = words[index] & 0xFFFF
        if word_count == 0 or index + word_count > len(words):
            raise ValueError(f"Corrupt SPIR-V instruction at word {index}")
        if opcode == 15 and word_count >= 4:
            raw_bytes = struct.pack(f"<{word_count - 3}I", *words[index + 3 : index + word_count])
            name = raw_bytes.split(b"\x00", 1)[0].decode("utf-8", "replace")
            entrypoints.append(name)
        index += word_count
    return entrypoints


def make_minimal_rgba_png(width: int = 16, height: int = 16, rgba: tuple[int, int, int, int] = (140, 140, 140, 255)) -> bytes:
    pixel = bytes(rgba)
    row = b"\x00" + pixel * width
    raw = row * height

    def chunk(ctype: bytes, body: bytes) -> bytes:
        crc = zlib.crc32(ctype + body) & 0xFFFFFFFF
        return struct.pack(">I", len(body)) + ctype + body + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def get_core_texture_dimensions() -> tuple[int, int]:
    textures_dir = MODS_CORE_DIR / "textures"
    for png_path in sorted(textures_dir.rglob("*.png")):
        data = png_path.read_bytes()
        if len(data) >= 24 and data[:8] == b"\x89PNG\r\n\x1a\n":
            return struct.unpack(">II", data[16:24])
    return (16, 16)


def create_synthetic_mod(
    root_dir: Path,
    mod_id: str,
    version: str = "1.0.0",
    dependencies: list[str] | None = None,
    blocks: dict[str, dict] | None = None,
    biomes: dict[str, dict] | None = None,
    structures: dict[str, dict] | None = None,
    overrides: dict[str, dict] | None = None,
    textures: dict[str, bytes] | None = None,
    texture_size: tuple[int, int] | None = None,
    worldgen: dict | None = None,
    block_order: list[str] | None = None,
    allow_block_id_for_negative_test: bool = False,
) -> Path:
    root_dir.mkdir(parents=True, exist_ok=True)
    manifest: dict = {
        "id": mod_id,
        "name": f"Synthetic {mod_id}",
        "version": version,
        "dependencies": dependencies or [],
    }
    if block_order is not None:
        manifest["block_order"] = block_order
    if worldgen is not None:
        manifest["worldgen"] = worldgen
    (root_dir / "mod.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")

    if blocks:
        blocks_dir = root_dir / "blocks"
        blocks_dir.mkdir(parents=True, exist_ok=True)
        for name, obj in blocks.items():
            if not allow_block_id_for_negative_test and isinstance(obj, dict) and "id" in obj:
                raise ValueError(f"Synthetic valid block '{name}' must not declare 'id'")
            (blocks_dir / f"{name}.json").write_text(json.dumps(obj, indent=2), encoding="utf-8")

    if biomes:
        biomes_dir = root_dir / "biomes"
        biomes_dir.mkdir(parents=True, exist_ok=True)
        for name, obj in biomes.items():
            (biomes_dir / f"{name}.json").write_text(json.dumps(obj, indent=2), encoding="utf-8")

    if structures:
        structures_dir = root_dir / "structures"
        structures_dir.mkdir(parents=True, exist_ok=True)
        for name, obj in structures.items():
            (structures_dir / f"{name}.json").write_text(json.dumps(obj, indent=2), encoding="utf-8")

    if overrides:
        overrides_dir = root_dir / "overrides"
        overrides_dir.mkdir(parents=True, exist_ok=True)
        for name, obj in overrides.items():
            (overrides_dir / f"{name}.json").write_text(json.dumps(obj, indent=2), encoding="utf-8")

    if textures:
        tex_dir = root_dir / "textures"
        tex_dir.mkdir(parents=True, exist_ok=True)
        w, h = texture_size or get_core_texture_dimensions()
        for name, raw in textures.items():
            target = tex_dir / (name if name.endswith(".png") else f"{name}.png")
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(raw if raw else make_minimal_rgba_png(w, h))

    return root_dir


def build_vox_tools_into(out_dir: Path) -> tuple[Path | None, Path | None, str]:
    out_dir.mkdir(parents=True, exist_ok=True)
    executable_suffix = ".exe" if os.name == "nt" else ""
    vox_mod_exe = out_dir / f"vox-mod{executable_suffix}"
    vox_pack_exe = out_dir / f"vox-pack{executable_suffix}"
    res_mod = build_odin(REPO_ROOT / "tools" / "vox_mod", vox_mod_exe)
    if res_mod.returncode != 0:
        return None, None, f"build vox_mod failed: {res_mod.stderr.strip() or res_mod.stdout.strip()}"
    res_pack = build_odin(REPO_ROOT / "tools" / "vox_pack", vox_pack_exe)
    if res_pack.returncode != 0:
        return None, None, f"build vox_pack failed: {res_pack.stderr.strip() or res_pack.stdout.strip()}"
    return vox_mod_exe, vox_pack_exe, ""


def parse_vpack_header(vpack_path: Path) -> dict:
    data = vpack_path.read_bytes()
    if len(data) < 340:
        raise ValueError(f"vpack too small: {len(data)} bytes")
    magic = data[:4]
    version, flags, payload_crc32, total_size = struct.unpack("<3IQ", data[4:24])
    mod_count, block_count = struct.unpack("<2I", data[24:32])
    structure_count = 0
    structure_voxel_count = 0
    structure_palette_count = 0
    structure_param_count = 0
    biome_structure_count = 0
    section_count = 0
    sections_valid = False
    section_errors: list[str] = []

    if version >= 2:
        if len(data) < 784:
            section_errors.append(f"v2 vpack too small for aligned header/sections: {len(data)} < 784")
        else:
            (
                structure_count,
                structure_voxel_count,
                structure_palette_count,
                structure_param_count,
                biome_structure_count,
            ) = struct.unpack("<5I", data[80:100])
            if total_size != len(data):
                section_errors.append(f"total_size {total_size} != file len {len(data)}")
            expected_offset = (772 + 15) & ~15
            for idx in range(27):
                sec_off, sec_size = struct.unpack_from("<2Q", data, 340 + idx * 16)
                if sec_off != expected_offset:
                    section_errors.append(f"section[{idx}] offset {sec_off} != expected {expected_offset}")
                if sec_off + sec_size > len(data):
                    section_errors.append(f"section[{idx}] end {sec_off + sec_size} > file len {len(data)}")
                expected_offset = (sec_off + sec_size + 15) & ~15
            if expected_offset != total_size:
                section_errors.append(f"final aligned offset {expected_offset} != total_size {total_size}")
            actual_crc = zlib.crc32(data[772:]) & 0xFFFFFFFF
            if actual_crc != payload_crc32:
                section_errors.append(f"payload_crc32 mismatch: got 0x{actual_crc:08X}, header 0x{payload_crc32:08X}")
            sections_valid = len(section_errors) == 0
            section_count = 27 if sections_valid else 0
    elif version == 1 and len(data) >= 640:
        first_section_offset = struct.unpack("<Q", data[320:328])[0]
        if first_section_offset >= 320 and (first_section_offset - 320) % 16 == 0:
            section_count = (first_section_offset - 320) // 16
            sections_valid = section_count == 20

    return {
        "magic": magic,
        "version": version,
        "flags": flags,
        "payload_crc32": payload_crc32,
        "total_size": total_size,
        "actual_size": len(data),
        "mod_count": mod_count,
        "block_count": block_count,
        "structure_count": structure_count,
        "structure_voxel_count": structure_voxel_count,
        "structure_palette_count": structure_palette_count,
        "structure_param_count": structure_param_count,
        "biome_structure_count": biome_structure_count,
        "section_count": section_count,
        "sections_valid": sections_valid,
        "section_errors": section_errors,
    }


def run_vox_replay(
    exe_path: Path,
    config_path: Path,
    replay_path: Path,
    pack_path: Path | None = None,
    full_teardown: bool = False,
    no_record: bool = True,
    exit_after_replay: bool = True,
    timeout: int = 120,
    tracy: bool = False,
) -> VoxRunResult:
    if not exe_path.is_file():
        return VoxRunResult(-1, "", f"Executable not found: {exe_path}", "", False, False, str(exe_path))

    cmd = [str(exe_path), "--config", str(config_path)]
    if pack_path is not None:
        cmd.extend(["--pack", str(pack_path)])
    cmd.extend(["--replay", str(replay_path)])
    cmd.append("--validation")
    if exit_after_replay:
        cmd.append("--exit-after-replay")
    if no_record:
        cmd.append("--no-record")
    if full_teardown:
        cmd.append("--full-teardown")
    if tracy:
        cmd.append("--tracy")

    with _RUNTIME_LOCK:
        debug_root = BIN_DIR / "debug"
        pre_mtimes = (
            {p.resolve(): p.stat().st_mtime_ns for p in debug_root.glob("*/log.txt")}
            if debug_root.is_dir()
            else {}
        )
        get_log_path(read_version_string()).unlink(missing_ok=True)
        res = run_cmd(cmd, cwd=BIN_DIR, timeout=timeout)
        ver_match = re.search(r"Vox Engine\s+([^\s]+)", res.stdout)
        reported_version = ver_match.group(1) if ver_match else ""
        log_path = get_log_path(reported_version or None)
        resolved = log_path.resolve()
        log_exists = log_path.is_file() and (
            resolved not in pre_mtimes or log_path.stat().st_mtime_ns > pre_mtimes[resolved]
        )
        log_text = log_path.read_text(encoding="utf-8", errors="replace") if log_exists else ""

    return VoxRunResult(
        returncode=res.returncode,
        stdout=res.stdout,
        stderr=res.stderr,
        log_text=log_text,
        log_exists=log_exists,
        timed_out=res.timed_out,
        cmd_str=res.cmd_str,
        log_path=str(log_path),
        reported_version=reported_version,
    )


def validate_vox_run(
    res: VoxRunResult,
    expect_teardown: bool = False,
    expect_validation_layers: bool = True,
    expect_replay_clean: bool = True,
    expect_edits_clean: bool = False,
) -> tuple[bool, str]:
    failures: list[str] = []
    if res.timed_out:
        failures.append("process timed out")
    if res.returncode != 0:
        failures.append(f"returncode={res.returncode}")
    if not res.log_exists:
        failures.append(f"missing fresh log file {res.log_path or get_log_path()}")

    combined = "\n".join([res.stdout, res.stderr, res.log_text])
    bad_lines: list[str] = []
    for line in combined.splitlines():
        if any(tok in line for tok in ("[ERROR]", "[WARN ]", "VUID-", "SYNC-")):
            bad_lines.append(line.strip())
    if bad_lines:
        failures.append(f"found {len(bad_lines)} error/warn/VUID/SYNC lines (first: {bad_lines[0]})")

    if expect_validation_layers:
        if 'Validation layers ativas: ["VK_LAYER_KHRONOS_validation"]' not in combined:
            failures.append("missing active VK_LAYER_KHRONOS_validation confirmation")

    if expect_replay_clean:
        match = re.search(r"REPLAY SUMMARY:\s*despachados=(\d+),\s*pulados\(linhas\)=(\d+),\s*ignorados\(aguardando\)=(\d+)", combined)
        if not match:
            failures.append("missing REPLAY SUMMARY line")
        else:
            dispatched, skipped, ignored = map(int, match.groups())
            if dispatched <= 0 or skipped != 0:
                failures.append(f"unexpected REPLAY SUMMARY: despachados={dispatched} pulados={skipped} ignorados={ignored}")

    if expect_edits_clean:
        match = re.search(
            r"FINAL edits:\s*applied=(\d+)\s+noop=(\d+)\s+rejected=(\d+)\s+deferred=(\d+)\s+\(fila=(\d+),\s*pend[^\s=]*=(\d+)\)",
            combined,
        )
        if not match:
            failures.append("missing FINAL edits summary line")
        else:
            applied, _, rejected, _, queued, pending = map(int, match.groups())
            if applied <= 0:
                failures.append(f"FINAL edits applied={applied} <= 0")
            if rejected != 0:
                failures.append(f"FINAL edits rejected={rejected} != 0")
            if queued != 0:
                failures.append(f"FINAL edits fila={queued} != 0")
            if pending != 0:
                failures.append(f"FINAL edits pendências={pending} != 0")

    if expect_teardown:
        if "Vulkan instance destroyed successfully" not in combined:
            failures.append("missing 'Vulkan instance destroyed successfully'")
        expected_shutdown = "tracing_memory_on_shutdown: untracked_frees ram=0 vram=0 vram_blocks=0"
        if expected_shutdown not in res.log_text:
            failures.append(f"missing '{expected_shutdown}' in log.txt")
        if expected_shutdown not in res.stdout:
            failures.append(f"missing '{expected_shutdown}' in stdout")
        if (
            "tracing_memory_destroy: untracked_frees" in combined
            and "tracing_memory_destroy: untracked_frees ram=0 vram=0 vram_blocks=0" not in combined
        ):
            failures.append("non-zero untracked_frees in tracing_memory_destroy")

    if failures:
        tail = "\n".join(combined.splitlines()[-12:])
        return False, "; ".join(failures) + (f"\n--- tail ---\n{tail}" if tail else "")
    return True, "clean run verified"


def validate_jsonl_fixture(path: Path) -> tuple[bool, str]:
    py = find_tool("python")
    events_check = TOOLS_SIM_DIR / "events_check.py"
    if not py or not events_check.is_file():
        return False, "python or events_check.py missing"
    res = run_cmd([py, str(events_check), str(path)], cwd=REPO_ROOT, timeout=30)
    if res.returncode != 0:
        return False, f"events_check.py failed on {path.name}: {res.stdout.strip()} {res.stderr.strip()}"

    events: list[dict] = []
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if line:
            events.append(json.loads(line))
    if not events:
        return False, f"{path.name}: empty jsonl"
    if events[-1].get("type") != "CloseRequested":
        return False, f"{path.name}: last event must be CloseRequested, got {events[-1].get('type')!r}"

    end_t = float(events[-1]["t"])
    required_end = 0.0
    for ev in events[:-1]:
        t = float(ev["t"])
        if ev.get("type") == "Wait":
            required_end = max(required_end, t + float(ev.get("seconds", 0.0)))
        elif ev.get("type") == "KeyPress" and "duration" in ev:
            required_end = max(required_end, t + float(ev["duration"]))
    if end_t + 1e-9 < required_end:
        return False, f"{path.name}: trailing CloseRequested t={end_t} precedes Wait/KeyPress end={required_end}"
    return True, f"{path.name}: {len(events)} events valid"


def validate_ini_fixture(path: Path) -> tuple[bool, str]:
    cp = configparser.ConfigParser(interpolation=None)
    try:
        cp.read_string(path.read_text(encoding="utf-8"))
    except configparser.Error as exc:
        return False, f"{path.name}: INI parse error: {exc}"

    required_sections = ("streaming", "compute", "sync", "lighting", "lod", "textures", "occlusion", "assets")
    for sec in required_sections:
        if not cp.has_section(sec):
            return False, f"{path.name}: missing section [{sec}]"

    try:
        vision = cp.getint("streaming", "vision")
        generation = cp.getint("streaming", "generation")
        unload = cp.getint("streaming", "unload")
        shadow_distance = cp.getint("streaming", "shadow_distance")
        chunks_per_batch = cp.getint("compute", "chunks_per_batch")
        batches_in_flight = cp.getint("compute", "batches_in_flight")
        frames_in_flight = cp.getint("sync", "frames_in_flight")
        radius_full = cp.getint("lod", "radius_full")
        radius_coarse = cp.getint("lod", "radius_coarse")
        radius_coarse_unload = cp.getint("lod", "radius_coarse_unload")
    except (configparser.NoOptionError, ValueError) as exc:
        return False, f"{path.name}: missing/invalid numeric option: {exc}"

    checks = [
        (1 <= vision <= 25, "vision out of 1..25"),
        (vision <= generation < unload, "must satisfy vision <= generation < unload"),
        (1 <= shadow_distance <= vision, "shadow_distance out of 1..vision"),
        (1 <= chunks_per_batch <= 64 and 1 <= batches_in_flight <= 8, "compute batch limits violated"),
        (chunks_per_batch * batches_in_flight <= 256, "scratch chunks > 256"),
        (2 <= frames_in_flight <= 4, "frames_in_flight out of 2..4"),
        (1 <= radius_full < vision, "radius_full must satisfy 1 <= radius_full < vision"),
        (generation <= radius_coarse <= 25 and radius_coarse < radius_coarse_unload, "lod coarse bounds violated"),
    ]
    for ok, msg in checks:
        if not ok:
            return False, f"{path.name}: {msg}"
    return True, f"{path.name}: valid INI"


def _scan_odin_comments_and_strings(text: str) -> tuple[list[tuple[int, str]], str]:
    comments: list[tuple[int, str]] = []
    code_chars: list[str] = []
    i = 0
    n = len(text)
    line = 1
    in_dq = False
    in_bt = False
    block_depth = 0
    block_start_line = 1
    block_buf: list[str] = []

    while i < n:
        ch = text[i]
        nxt = text[i + 1] if i + 1 < n else ""

        if block_depth > 0:
            if ch == "/" and nxt == "*":
                block_depth += 1
                block_buf.append("/*")
                i += 2
                continue
            if ch == "*" and nxt == "/":
                block_depth -= 1
                block_buf.append("*/")
                i += 2
                if block_depth == 0:
                    comments.append((block_start_line, "".join(block_buf)))
                    block_buf.clear()
                continue
            block_buf.append(ch)
            if ch == "\n":
                line += 1
                code_chars.append("\n")
            i += 1
            continue

        if in_dq:
            code_chars.append(ch)
            if ch == "\\" and i + 1 < n:
                code_chars.append(nxt)
                if nxt == "\n":
                    line += 1
                i += 2
                continue
            if ch == '"':
                in_dq = False
            elif ch == "\n":
                line += 1
                in_dq = False
            i += 1
            continue

        if in_bt:
            code_chars.append(ch)
            if ch == "`":
                in_bt = False
            elif ch == "\n":
                line += 1
            i += 1
            continue

        if ch == '"':
            in_dq = True
            code_chars.append(ch)
            i += 1
        elif ch == "`":
            in_bt = True
            code_chars.append(ch)
            i += 1
        elif ch == "/" and nxt == "/":
            start = i
            while i < n and text[i] != "\n":
                i += 1
            comments.append((line, text[start:i]))
        elif ch == "/" and nxt == "*":
            block_depth = 1
            block_start_line = line
            block_buf = ["/*"]
            i += 2
        else:
            if ch == "\n":
                line += 1
            code_chars.append(ch)
            i += 1

    if block_depth > 0:
        comments.append((block_start_line, "".join(block_buf)))

    return comments, "".join(code_chars)


def _is_bitmask_comment(comment: str) -> bool:
    if comment.startswith("/*"):
        return False
    body = comment[2:].strip().lower()
    return ("bit" in body or "bits" in body) and any(tok in body for tok in ("=", "<<", "..", "0..", "mask", "máscara"))


def snapshot_all_telemetry_jsons() -> set[Path]:
    debug_root = BIN_DIR / "debug"
    if not debug_root.is_dir():
        return set()
    return set(debug_root.glob("*/telemetry/*_snapshot.json"))


def _count_braces_outside_strings(line: str) -> int:
    delta = 0
    i = 0
    n = len(line)
    in_dq = False
    in_sq = False
    in_bt = False
    while i < n:
        ch = line[i]
        if in_dq:
            if ch == "\\" and i + 1 < n:
                i += 2
                continue
            if ch == '"':
                in_dq = False
        elif in_sq:
            if ch == "\\" and i + 1 < n:
                i += 2
                continue
            if ch == "'":
                in_sq = False
        elif in_bt:
            if ch == "`":
                in_bt = False
        else:
            if ch == '"':
                in_dq = True
            elif ch == "'":
                in_sq = True
            elif ch == "`":
                in_bt = True
            elif ch == "{":
                delta += 1
            elif ch == "}":
                delta -= 1
        i += 1
    return delta


def check_odin_agents_rules_text(text: str, label: str) -> tuple[bool, list[str]]:
    violations: list[str] = []
    comments, stripped_code = _scan_odin_comments_and_strings(text)

    for line_no, comment in comments:
        if comment.startswith("/*"):
            violations.append(f"{label}:{line_no}: block comment forbidden by AGENTS.md rule 0")
        elif not _is_bitmask_comment(comment):
            violations.append(f"{label}:{line_no}: non-bitmask comment forbidden by AGENTS.md rule 0: {comment[:60]}")
        if "TODO" in comment and not re.search(r"TODO\((VS|BLK)-\d+\)", comment):
            violations.append(f"{label}:{line_no}: untagged TODO must reference (VS-XX) or (BLK-XX)")

    phase = 0  # 0=package, 1=import, 2=decls(const/struct/var), 3=procs
    brace_depth = 0
    when_depth = 0
    when_brace_stack: list[int] = []
    for line_no, raw_line in enumerate(stripped_code.splitlines(), 1):
        line = raw_line.strip()
        while when_brace_stack and brace_depth < when_brace_stack[-1]:
            when_brace_stack.pop()
            when_depth -= 1

        if line and not line.startswith("#") and not line.startswith("@"):
            in_top_level_or_when = brace_depth == 0 or (brace_depth == when_depth)
            if in_top_level_or_when:
                if line.startswith("package "):
                    if phase > 0:
                        violations.append(f"{label}:{line_no}: package declaration out of order")
                elif line.startswith("import "):
                    if phase > 1:
                        violations.append(f"{label}:{line_no}: import after declarations/procs (AGENTS.md rule 8)")
                    phase = 1
                elif line.startswith("foreign import "):
                    if phase == 3 or (phase > 1 and when_depth == 0):
                        violations.append(f"{label}:{line_no}: import after declarations/procs (AGENTS.md rule 8)")
                    elif phase < 1:
                        phase = 1
                elif line.startswith("when "):
                    if "{" in line:
                        when_depth += 1
                        when_brace_stack.append(brace_depth + 1)
                elif re.match(r"^[A-Za-z_][A-Za-z0-9_]*\s*::\s*proc\b", line):
                    phase = 3
                elif phase < 2 and ("::" in line or re.match(r"^[A-Za-z_][A-Za-z0-9_]*\s*:", line)):
                    phase = 2
                elif phase == 3 and re.match(r"^[A-Za-z_][A-Za-z0-9_]*\s*::\s*(struct|enum|union|bit_set)\b", line):
                    violations.append(f"{label}:{line_no}: type declaration after proc (AGENTS.md rule 8)")

        brace_depth = max(0, brace_depth + _count_braces_outside_strings(line))

    return len(violations) == 0, violations


def check_odin_agents_rules(file_path: Path) -> tuple[bool, list[str]]:
    if not file_path.is_file():
        return False, [f"missing Odin file: {file_path}"]
    text = file_path.read_text(encoding="utf-8")
    return check_odin_agents_rules_text(text, file_path.name)
