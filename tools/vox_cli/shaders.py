import filecmp
import os
import re
import shutil
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from incremental import BuildState, BuildStep
from project import BIN_DIRECTORY, BUILD_STATE_DIRECTORY, REPOSITORY_ROOT, BuildError, find_tool, report

SHADER_DIRECTORY = REPOSITORY_ROOT / "src" / "assets" / "shaders"
RUNTIME_SHADERS = (
    "common.slang",
    "worldgen_api.slang",
    "worldgen_chunk.slang",
    "worldgen_lod.slang",
    "worldgen_probe.slang",
    "worldgen_underground.slang",
    "vegetation_candidates.slang",
)
LIBRARY_SHADERS = (*RUNTIME_SHADERS, "lighting.slang")
COMMON_ARGUMENTS = ("-target", "spirv", "-profile", "spirv_1_6")
CAPABILITY_ARGUMENTS = (
    "-capability",
    "spvGroupNonUniform",
    "-capability",
    "spvGroupNonUniformBallot",
    "-capability",
    "spvGroupNonUniformArithmetic",
    "-capability",
    "spvGroupNonUniformVote",
)
ENTRY_ARGUMENTS = {
    "rt.slang": (
        "-entry",
        "rt_denoise_0",
        "-entry",
        "rt_denoise_1",
        "-entry",
        "rt_denoise_2",
        "-entry",
        "sun_shadow_trace",
    ),
}
GEOMETRY_MODULE_SUFFIXES = {"mesh": ".mesh.spv", "vertex": ".vertex.spv"}
SHARED_VERTEX_ENTRIES = ("composite_vertex",)
ENTRY_NAME_ARGUMENTS = ("-fvk-use-entrypoint-name",)
ENTRY_POINT_PATTERN = re.compile(r'\[shader\("(\w+)"\)\]\s*(?:\[[^\]]*\]\s*)*\w+\s+(\w+)\s*\(')
RELEASE_ARGUMENTS = ("-O3",)
DEBUG_ARGUMENTS = ("-g2", "-O0")


def build_shaders(state: BuildState, shader_debug: bool) -> None:
    copy_runtime_shaders()
    steps = shader_steps(find_tool("slangc"), shader_debug)
    pending_steps = [step for step in steps if not state.is_current(step)]
    worker_count = max(1, (os.cpu_count() or 2) // 2)
    failures = []
    with ThreadPoolExecutor(max_workers=worker_count) as executor:
        for step, completed in zip(pending_steps, executor.map(compile_shader, pending_steps)):
            if completed.returncode == 0:
                state.record(step)
                report(f"{step.name} compilado")
            else:
                state.forget(step)
                failures.append(step.name)
                print(completed.stdout + completed.stderr, flush=True)
    state.save()
    if failures:
        raise BuildError(f"shaders com erro: {', '.join(failures)}")
    report(f"shaders: {len(pending_steps)} compilados, {len(steps) - len(pending_steps)} em dia")


def shader_steps(compiler: str, shader_debug: bool) -> list[BuildStep]:
    sources = sorted(path for path in SHADER_DIRECTORY.glob("*.slang") if path.name not in LIBRARY_SHADERS)
    return [step for source in sources for step in source_steps(compiler, source, shader_debug)]


def source_steps(compiler: str, source: Path, shader_debug: bool) -> list[BuildStep]:
    entry_points = read_entry_points(source)
    geometry_entries = [
        (stage, name)
        for stage, name in entry_points
        if stage in GEOMETRY_MODULE_SUFFIXES and name not in SHARED_VERTEX_ENTRIES
    ]
    if not geometry_entries:
        return [shader_step(compiler, source, shader_debug, f"{source.stem}.spv", ENTRY_ARGUMENTS.get(source.name, ()))]
    other_entries = [name for stage, name in entry_points if (stage, name) not in geometry_entries]
    modules = [(f"{source.stem}.spv", other_entries)] if other_entries else []
    modules += [(f"{name}{GEOMETRY_MODULE_SUFFIXES[stage]}", [name]) for stage, name in geometry_entries]
    return [
        shader_step(compiler, source, shader_debug, module_name, (*ENTRY_NAME_ARGUMENTS, *entry_arguments(entries)))
        for module_name, entries in modules
    ]


def read_entry_points(source: Path) -> list[tuple[str, str]]:
    return ENTRY_POINT_PATTERN.findall(source.read_text(encoding="utf-8"))


def entry_arguments(entries: list[str]) -> tuple[str, ...]:
    return tuple(argument for name in entries for argument in ("-entry", name))


def shader_step(
    compiler: str, source: Path, shader_debug: bool, module_name: str, module_arguments: tuple[str, ...]
) -> BuildStep:
    output = BIN_DIRECTORY / module_name
    dependency_file = BUILD_STATE_DIRECTORY / f"{output.stem}.d"
    capability_arguments = () if source.name in ENTRY_ARGUMENTS else CAPABILITY_ARGUMENTS
    command = (
        compiler,
        source.relative_to(REPOSITORY_ROOT).as_posix(),
        *COMMON_ARGUMENTS,
        *capability_arguments,
        *(DEBUG_ARGUMENTS if shader_debug else RELEASE_ARGUMENTS),
        "-emit-spirv-directly",
        "-depfile",
        dependency_file.relative_to(REPOSITORY_ROOT).as_posix(),
        "-o",
        output.relative_to(REPOSITORY_ROOT).as_posix(),
        *module_arguments,
    )
    return BuildStep(f"shader:{module_name}", command, (output,), (source,), dependency_file)


def compile_shader(step: BuildStep) -> subprocess.CompletedProcess:
    BUILD_STATE_DIRECTORY.mkdir(parents=True, exist_ok=True)
    return subprocess.run(
        step.command, cwd=REPOSITORY_ROOT, capture_output=True, encoding="utf-8", errors="replace"
    )


def copy_runtime_shaders() -> None:
    sources = [SHADER_DIRECTORY / name for name in RUNTIME_SHADERS]
    sources.extend(sorted((SHADER_DIRECTORY / "lib").glob("*.slang")))
    for source in sources:
        destination = BIN_DIRECTORY / "shaders" / source.relative_to(SHADER_DIRECTORY)
        if destination.exists() and filecmp.cmp(source, destination, shallow=False):
            continue
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, destination)
