import filecmp
import os
import shutil
from pathlib import Path

from incremental import BuildState, BuildStep
from project import BIN_DIRECTORY, REPOSITORY_ROOT, find_tool, report, run_checked

EXECUTABLE_SUFFIX = ".exe" if os.name == "nt" else ""
CORE_MOD_DIRECTORY = REPOSITORY_ROOT / "mods" / "core"
GENERATED_PROJECTS_NAME = ".vox-projects"
WASM_WORKSPACE = CORE_MOD_DIRECTORY / GENERATED_PROJECTS_NAME / "rust"
WASM_MANIFEST = WASM_WORKSPACE / "unified" / "ecs_core" / "Cargo.toml"
WASM_TARGET = "wasm32-unknown-unknown"
PACK_TOOLS = ("vox-mod", "vox-pack")


def build_content(state: BuildState) -> None:
    (BIN_DIRECTORY / "mods").mkdir(parents=True, exist_ok=True)
    build_core_wasm(state)
    build_pack_tools()
    for step in pack_steps():
        run_step(state, step)


def build_pack_tools() -> None:
    report("ferramentas de empacotamento (vox-mod, vox-pack)...")
    run_checked([find_tool("cargo"), "build", "--workspace", "--bin", "vox-mod", "--bin", "vox-pack"])
    target_directory = REPOSITORY_ROOT / "target" / "debug"
    for executable in PACK_TOOLS:
        built_binary = target_directory / f"{executable}{EXECUTABLE_SUFFIX}"
        published_binary = tool_path(executable)
        if not published_binary.exists() or not filecmp.cmp(built_binary, published_binary, shallow=False):
            shutil.copy2(built_binary, published_binary)


def pack_steps() -> list[BuildStep]:
    core_mod = BIN_DIRECTORY / "mods" / "core.vmod"
    game_pack = BIN_DIRECTORY / "game.vpack"
    identifier_map = BIN_DIRECTORY / "game.idmap.json"
    mod_tool = tool_path("vox-mod")
    pack_tool = tool_path("vox-pack")
    return [
        BuildStep(
            "mod:core",
            (str(mod_tool), "mods/core", "-o", "bin/mods/core.vmod"),
            (core_mod,),
            (mod_tool, *mod_sources(CORE_MOD_DIRECTORY)),
        ),
        BuildStep(
            "pacote:game",
            (str(pack_tool), "bin/mods/core.vmod", "-o", "bin/game.vpack", "--idmap-out", "bin/game.idmap.json"),
            (game_pack, identifier_map),
            (pack_tool, core_mod),
        ),
    ]


def mod_sources(directory: Path) -> tuple[Path, ...]:
    return tuple(
        path
        for path in sorted(directory.rglob("*"))
        if path.is_file() and GENERATED_PROJECTS_NAME not in path.relative_to(directory).parts
    )


def run_step(state: BuildState, step: BuildStep) -> None:
    if state.is_current(step):
        report(f"{step.name} em dia")
        return
    report(f"{step.name}...")
    state.forget(step)
    state.save()
    run_checked(list(step.command))
    state.record(step)
    state.save()


def build_core_wasm(state: BuildState) -> None:
    if not WASM_MANIFEST.exists():
        return
    target_directory = WASM_WORKSPACE / "target"
    published_module = CORE_MOD_DIRECTORY / "ecs" / "core.wasm"
    command = (
        find_tool("cargo"),
        "build",
        "--manifest-path",
        str(WASM_MANIFEST),
        "--target",
        WASM_TARGET,
        "--target-dir",
        str(target_directory),
        "--release",
    )
    step = BuildStep("wasm:core", command, (published_module,), wasm_sources(published_module))
    if state.is_current(step):
        report("core.wasm em dia")
        return
    report("core.wasm...")
    state.forget(step)
    state.save()
    run_checked(list(step.command))
    built_module = target_directory / WASM_TARGET / "release" / "vox_ecs_core.wasm"
    if not published_module.exists() or not filecmp.cmp(built_module, published_module, shallow=False):
        shutil.copyfile(built_module, published_module)
    state.record(step)
    state.save()


def wasm_sources(published_module: Path) -> tuple[Path, ...]:
    sources: list[Path] = [WASM_MANIFEST]
    lock_file = WASM_MANIFEST.parent / "Cargo.lock"
    if lock_file.is_file():
        sources.append(lock_file)
    ecs_directory = CORE_MOD_DIRECTORY / "ecs"
    if ecs_directory.is_dir():
        sources.extend(
            path
            for path in sorted(ecs_directory.rglob("*"))
            if path.is_file() and path != published_module
        )
    for crate_name in ("vox-mod-abi", "vox-mod-macros", "vox-mod-sdk"):
        crate_directory = REPOSITORY_ROOT / "crates" / crate_name
        if crate_directory.is_dir():
            sources.extend(
                path
                for path in sorted(crate_directory.rglob("*"))
                if path.is_file() and (path.suffix == ".rs" or path.name == "Cargo.toml")
            )
    return tuple(dict.fromkeys(sources))


def tool_path(executable: str) -> Path:
    return BIN_DIRECTORY / f"{executable}{EXECUTABLE_SUFFIX}"
