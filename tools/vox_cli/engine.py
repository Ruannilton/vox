import filecmp
import os
import shutil
import subprocess
import sys
from dataclasses import dataclass

from project import BIN_DIRECTORY, REPOSITORY_ROOT, TARGET_DIRECTORY, BuildError, find_tool, report, run_checked

EXECUTABLE_SUFFIX = ".exe" if os.name == "nt" else ""
PROFILER_PATH = REPOSITORY_ROOT / "tools" / "tracy" / f"tracy-profiler{EXECUTABLE_SUFFIX}"
CAPTURE_SCRIPT = (
    REPOSITORY_ROOT / ".agents" / "skills" / "vox-performance-analysis" / "scripts" / "run_perf_capture.py"
)


@dataclass(frozen=True)
class EngineOptions:
    tracy: bool = False
    release: bool = False
    output_name: str = "vox"
    companions: tuple[str, ...] = ()
    debug_output_name: str | None = None


def build_engine(options: EngineOptions) -> None:
    command = [find_tool("cargo"), "build", "--workspace", "--bin", "vox"]
    for companion in options.companions:
        command += ["--bin", companion]
    if options.tracy:
        command += ["--features", "tracy"]
    if options.release:
        command.append("--release")
    run_checked(command)
    publish_executable("vox", options.output_name, options.release)
    for companion in options.companions:
        publish_executable(companion, companion, options.release)
    if options.debug_output_name:
        publish_debug_engine(options)


def launch_engine(arguments: list[str], wait: bool) -> int:
    return launch_published("vox", arguments, wait)


def launch_launcher(arguments: list[str]) -> int:
    return launch_published("vox-launcher", arguments, False)


def open_profiler() -> None:
    if PROFILER_PATH.exists():
        subprocess.Popen([str(PROFILER_PATH)], cwd=REPOSITORY_ROOT)
    elif (in_path := shutil.which("tracy-profiler")):
        subprocess.Popen([in_path], cwd=REPOSITORY_ROOT)
    else:
        report(f"profiler ausente em {PROFILER_PATH.relative_to(REPOSITORY_ROOT)}; abra a interface do Tracy manualmente")


def run_studio(arguments: list[str]) -> int:
    run_checked([find_tool("cargo"), "build", "--workspace", "--bin", "vox-mod-studio"])
    executable = TARGET_DIRECTORY / profile_directory(False) / f"vox-mod-studio{EXECUTABLE_SUFFIX}"
    return subprocess.run([str(executable), *arguments], cwd=REPOSITORY_ROOT).returncode


def run_journal(arguments: list[str]) -> int:
    run_checked([find_tool("cargo"), "build", "--workspace", "--bin", "vox-journal"])
    executable = TARGET_DIRECTORY / profile_directory(False) / f"vox-journal{EXECUTABLE_SUFFIX}"
    return subprocess.run([str(executable), *arguments], cwd=BIN_DIRECTORY).returncode


def run_tests(tracy: bool, arguments: list[str]) -> int:
    command = [find_tool("cargo"), "test", "--workspace"]
    if tracy:
        command += ["--features", "tracy"]
    return subprocess.run([*command, *arguments], cwd=REPOSITORY_ROOT).returncode


def run_capture(arguments: list[str]) -> int:
    command = [sys.executable, str(CAPTURE_SCRIPT), *arguments]
    return subprocess.run(command, cwd=REPOSITORY_ROOT).returncode


def publish_executable(binary_name: str, published_name: str, release: bool) -> None:
    built_executable = TARGET_DIRECTORY / profile_directory(release) / f"{binary_name}{EXECUTABLE_SUFFIX}"
    published_executable = BIN_DIRECTORY / f"{published_name}{EXECUTABLE_SUFFIX}"
    if published_executable.exists() and filecmp.cmp(built_executable, published_executable, shallow=False):
        return
    try:
        shutil.copy(built_executable, published_executable)
    except PermissionError as error:
        raise BuildError(f"{published_executable.name} está em uso; feche o programa e tente de novo") from error
    report(f"{published_executable.name} atualizado")


def publish_debug_engine(options: EngineOptions) -> None:
    if options.release or not options.tracy:
        run_checked([find_tool("cargo"), "build", "--workspace", "--bin", "vox", "--features", "tracy"])
    publish_executable("vox", options.debug_output_name, False)


def launch_published(name: str, arguments: list[str], wait: bool) -> int:
    command = [str(BIN_DIRECTORY / f"{name}{EXECUTABLE_SUFFIX}"), *arguments]
    if wait:
        return subprocess.run(command, cwd=BIN_DIRECTORY).returncode
    creation_flags = subprocess.CREATE_NEW_CONSOLE if os.name == "nt" else 0
    subprocess.Popen(command, cwd=BIN_DIRECTORY, creationflags=creation_flags)
    return 0


def profile_directory(release: bool) -> str:
    return "release" if release else "debug"
