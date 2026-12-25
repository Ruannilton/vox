import filecmp
import os
import shutil
import subprocess
from dataclasses import dataclass

from project import BIN_DIRECTORY, REPOSITORY_ROOT, TARGET_DIRECTORY, BuildError, find_tool, report, run_checked

EXECUTABLE_SUFFIX = ".exe" if os.name == "nt" else ""
PROFILER_PATH = REPOSITORY_ROOT / "tools" / "tracy" / "tracy-profiler.exe"
CAPTURE_SCRIPT = (
    REPOSITORY_ROOT / ".agents" / "skills" / "vox-performance-analysis" / "scripts" / "run_perf_capture.ps1"
)


@dataclass(frozen=True)
class EngineOptions:
    tracy: bool = False
    release: bool = False
    output_name: str = "vox"


def build_engine(options: EngineOptions) -> None:
    command = [find_tool("cargo"), "build", "--workspace", "--bin", "vox"]
    if options.tracy:
        command += ["--features", "tracy"]
    if options.release:
        command.append("--release")
    run_checked(command)
    built_executable = TARGET_DIRECTORY / profile_directory(options.release) / f"vox{EXECUTABLE_SUFFIX}"
    published_executable = BIN_DIRECTORY / f"{options.output_name}{EXECUTABLE_SUFFIX}"
    if published_executable.exists() and filecmp.cmp(built_executable, published_executable, shallow=False):
        return
    try:
        shutil.copyfile(built_executable, published_executable)
    except PermissionError as error:
        raise BuildError(f"{published_executable.name} está em uso; feche o Vox e tente de novo") from error
    report(f"{published_executable.name} atualizado")


def launch_engine(arguments: list[str], wait: bool) -> int:
    command = [str(BIN_DIRECTORY / f"vox{EXECUTABLE_SUFFIX}"), *arguments]
    if wait:
        return subprocess.run(command, cwd=BIN_DIRECTORY).returncode
    creation_flags = subprocess.CREATE_NEW_CONSOLE if os.name == "nt" else 0
    subprocess.Popen(command, cwd=BIN_DIRECTORY, creationflags=creation_flags)
    return 0


def open_profiler() -> None:
    if PROFILER_PATH.exists():
        subprocess.Popen([str(PROFILER_PATH)], cwd=REPOSITORY_ROOT)
    else:
        report(f"profiler ausente em {PROFILER_PATH.relative_to(REPOSITORY_ROOT)}; abra a interface do Tracy manualmente")


def run_studio(arguments: list[str]) -> int:
    run_checked([find_tool("cargo"), "build", "--workspace", "--bin", "vox-mod-studio"])
    executable = TARGET_DIRECTORY / profile_directory(False) / f"vox-mod-studio{EXECUTABLE_SUFFIX}"
    return subprocess.run([str(executable), *arguments], cwd=REPOSITORY_ROOT).returncode


def run_tests(tracy: bool, arguments: list[str]) -> int:
    command = [find_tool("cargo"), "test", "--workspace"]
    if tracy:
        command += ["--features", "tracy"]
    return subprocess.run([*command, *arguments], cwd=REPOSITORY_ROOT).returncode


def run_capture(arguments: list[str]) -> int:
    command = ["powershell", "-ExecutionPolicy", "Bypass", "-File", str(CAPTURE_SCRIPT), *arguments]
    return subprocess.run(command, cwd=REPOSITORY_ROOT).returncode


def profile_directory(release: bool) -> str:
    return "release" if release else "debug"
