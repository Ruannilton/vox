import filecmp
import os
import shutil
from pathlib import Path

from incremental import BuildState, BuildStep
from project import BIN_DIRECTORY, REPOSITORY_ROOT, BuildError, find_tool, report, run_checked

EXECUTABLE_SUFFIX = ".exe" if os.name == "nt" else ""
CORE_MOD_DIRECTORY = REPOSITORY_ROOT / "mods" / "core"
GENERATED_PROJECTS_NAME = ".vox-projects"
WASM_WORKSPACE = CORE_MOD_DIRECTORY / GENERATED_PROJECTS_NAME / "rust"
WASM_MANIFEST = WASM_WORKSPACE / "unified" / "ecs_core" / "Cargo.toml"
WASM_TARGET = "wasm32-unknown-unknown"
PACK_TOOLS = {"vox-mod": "vox_mod", "vox-pack": "vox_pack"}
SHARED_PACK_PACKAGE = "vpack"


def build_content(state: BuildState) -> None:
    (BIN_DIRECTORY / "mods").mkdir(parents=True, exist_ok=True)
    build_core_wasm()
    odin_compiler = find_tool("odin")
    ensure_odin_stb_libraries(odin_compiler)
    for step in (*pack_tool_steps(odin_compiler), *pack_steps()):
        run_step(state, step)


def ensure_odin_stb_libraries(compiler: str) -> None:
    if os.name == "nt":
        return
    odin_directory = Path(compiler).resolve().parent
    stb_lib_directory = odin_directory / "vendor" / "stb" / "lib"
    build_script = odin_directory / "vendor" / "stb" / "src" / "build_stb.sh"
    if not build_script.is_file():
        return
    if stb_lib_directory.is_dir() and any(stb_lib_directory.glob("stb_image*.a")):
        return
    if not os.access(build_script.parent, os.W_OK):
        raise BuildError(f"bibliotecas STB do Odin ausentes; execute: bash {build_script}")
    report("compilando bibliotecas STB do Odin...")
    run_checked(["bash", str(build_script)], directory=build_script.parent)


def pack_tool_steps(compiler: str) -> list[BuildStep]:
    return [
        BuildStep(
            f"ferramenta:{executable}",
            (compiler, "build", f"tools/{package}", f"-out:bin/{executable}{EXECUTABLE_SUFFIX}"),
            (tool_path(executable),),
            tuple(
                source
                for directory in (package, SHARED_PACK_PACKAGE)
                for source in sorted((REPOSITORY_ROOT / "tools" / directory).glob("*.odin"))
            ),
        )
        for executable, package in PACK_TOOLS.items()
    ]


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


def build_core_wasm() -> None:
    if not WASM_MANIFEST.exists():
        return
    target_directory = WASM_WORKSPACE / "target"
    report("core.wasm...")
    run_checked(
        [
            find_tool("cargo"),
            "build",
            "--manifest-path",
            str(WASM_MANIFEST),
            "--target",
            WASM_TARGET,
            "--target-dir",
            str(target_directory),
            "--release",
        ]
    )
    built_module = target_directory / WASM_TARGET / "release" / "vox_ecs_core.wasm"
    published_module = CORE_MOD_DIRECTORY / "ecs" / "core.wasm"
    if not published_module.exists() or not filecmp.cmp(built_module, published_module, shallow=False):
        shutil.copyfile(built_module, published_module)


def tool_path(executable: str) -> Path:
    return BIN_DIRECTORY / f"{executable}{EXECUTABLE_SUFFIX}"
