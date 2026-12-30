import filecmp
import os
import shutil
import subprocess
import sys
from dataclasses import dataclass

from pathlib import Path

from project import BIN_DIRECTORY, REPOSITORY_ROOT, TARGET_DIRECTORY, BuildError, find_tool, report, run_checked

EXECUTABLE_SUFFIX = ".exe" if os.name == "nt" else ""
PROFILER_PATH = REPOSITORY_ROOT / "tools" / "tracy" / f"tracy-profiler{EXECUTABLE_SUFFIX}"
CAPTURE_SCRIPT = (
    REPOSITORY_ROOT / ".agents" / "skills" / "vox-performance-analysis" / "scripts" / "run_perf_capture.py"
)
COMPARE_SCRIPT = (
    REPOSITORY_ROOT / ".agents" / "skills" / "vox-performance-analysis" / "scripts" / "compare_perf.py"
)


@dataclass(frozen=True)
class EngineOptions:
    tracy: bool = False
    release: bool = False
    output_name: str = "vox"
    companions: tuple[str, ...] = ()
    debug_output_name: str | None = None
    sampling: bool = False


def build_engine(options: EngineOptions) -> None:
    command = [find_tool("cargo"), "build", "--workspace", "--bin", "vox"]
    for companion in options.companions:
        command += ["--bin", companion]
    if options.tracy:
        features = "tracy,tracy-sampling" if options.sampling else "tracy"
        command += ["--features", features]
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
    if arguments and arguments[0] == "compare":
        command = [sys.executable, str(COMPARE_SCRIPT), *arguments[1:]]
    else:
        command = [sys.executable, str(CAPTURE_SCRIPT), *arguments]
    return subprocess.run(command, cwd=REPOSITORY_ROOT).returncode


def find_nsight_executable(tool: str) -> Path | None:
    in_path = shutil.which(tool) or shutil.which(f"{tool}{EXECUTABLE_SUFFIX}")
    if in_path:
        return Path(in_path)
    if os.name == "nt":
        program_files = Path(os.environ.get("ProgramFiles", r"C:\Program Files")) / "NVIDIA Corporation"
        if tool == "ngfx-capture":
            matches = sorted(program_files.glob("Nsight Graphics*/host/windows-desktop-nomad-x64/ngfx-capture.exe"), reverse=True)
        else:
            matches = sorted(program_files.glob("Nsight Systems*/target-windows-x64/nsys.exe"), reverse=True)
        if matches:
            return matches[0]
    return None


def _read_engine_version() -> str:
    version_file = REPOSITORY_ROOT / "crates" / "vox-app" / "VERSION"
    if version_file.is_file():
        return version_file.read_text(encoding="utf-8").strip() or "dev"
    return "dev"


def _format_gpu_capture_arguments(arguments: list[str]) -> list[str]:
    if "--args" not in arguments:
        return list(arguments)
    split_index = arguments.index("--args")
    prefix = list(arguments[:split_index])
    forwarded = list(arguments[split_index + 1 :])
    if not forwarded:
        return prefix
    joined = subprocess.list2cmdline(forwarded)
    return [*prefix, f"--args={joined}"]


def run_gpu_capture(arguments: list[str]) -> int:
    executable = find_nsight_executable("ngfx-capture")
    if executable is None:
        print(
            "[vox] ERRO: ngfx-capture nao encontrado no PATH nem em Program Files\\NVIDIA Corporation\\Nsight Graphics*.",
            file=sys.stderr,
        )
        return 1
    output_dir = BIN_DIRECTORY / "debug" / _read_engine_version() / "nsight"
    output_dir.mkdir(parents=True, exist_ok=True)
    app_executable = BIN_DIRECTORY / f"vox{EXECUTABLE_SUFFIX}"
    command = [
        str(executable),
        "--exe",
        str(app_executable),
        "--working-dir",
        str(BIN_DIRECTORY),
        "--output-dir",
        str(output_dir),
        *_format_gpu_capture_arguments(arguments),
    ]
    return subprocess.run(command, cwd=REPOSITORY_ROOT).returncode


def run_sys_capture(arguments: list[str]) -> int:
    executable = find_nsight_executable("nsys")
    if executable is None:
        print(
            "[vox] ERRO: nsys nao encontrado no PATH nem em Program Files\\NVIDIA Corporation\\Nsight Systems*.",
            file=sys.stderr,
        )
        return 1
    output_dir = BIN_DIRECTORY / "debug" / _read_engine_version() / "nsight"
    output_dir.mkdir(parents=True, exist_ok=True)
    output_prefix = output_dir / "sys_capture"
    app_executable = BIN_DIRECTORY / f"vox{EXECUTABLE_SUFFIX}"
    trace_option = "--trace=vulkan,vulkan-annotations,wddm" if os.name == "nt" else "--trace=vulkan,osrt"
    command = [
        str(executable),
        "profile",
        trace_option,
        "--sample=cpu",
        "--force-overwrite=true",
        "-o",
        str(output_prefix),
        str(app_executable),
        *arguments,
    ]
    return subprocess.run(command, cwd=BIN_DIRECTORY).returncode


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
