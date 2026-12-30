import filecmp
import os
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
    return [shader_step(compiler, source, shader_debug) for source in sources]


def shader_step(compiler: str, source: Path, shader_debug: bool) -> BuildStep:
    output = BIN_DIRECTORY / f"{source.stem}.spv"
    dependency_file = BUILD_STATE_DIRECTORY / f"{source.stem}.d"
    entry_arguments = ENTRY_ARGUMENTS.get(source.name, ())
    capability_arguments = () if entry_arguments else CAPABILITY_ARGUMENTS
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
        *entry_arguments,
    )
    return BuildStep(f"shader:{source.name}", command, (output,), (source,), dependency_file)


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
