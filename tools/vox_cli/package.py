import os
import shutil
import subprocess
from pathlib import Path

from engine import EXECUTABLE_SUFFIX, profile_directory
from project import (
    BIN_DIRECTORY,
    REPOSITORY_ROOT,
    TARGET_DIRECTORY,
    BuildError,
    find_tool,
    report,
    run_checked,
)

DISTRIBUTION_DIRECTORY = REPOSITORY_ROOT / "dist"
README_TEMPLATE = Path(__file__).resolve().parent / "package_readme.md"
PUBLISHED_EXECUTABLES = ("vox", "vox-debug", "vox-launcher", "vox-mod-studio")
TOOL_EXECUTABLES = ("vox-pack", "vox-mod", "vox-journal", "vmesh-inspect")
TRACY_EXECUTABLES = ("tracy-profiler.exe", "tracy-capture.exe")
SLANG_LIBRARY_PREFIXES = ("slang", "libslang")
SLANG_EXCLUDED_MARKER = "llvm"
SLANG_MODULE_PREFIX = "slang-standard-module"
VMESH_DIRECTORY = REPOSITORY_ROOT / "tools" / "vox2vmesh"
VMESH_SOURCES = (
    "vox2vmesh.cpp",
    "meshoptimizer/allocator.cpp",
    "meshoptimizer/clusterizer.cpp",
    "meshoptimizer/indexgenerator.cpp",
    "meshoptimizer/simplifier.cpp",
    "meshoptimizer/vcacheoptimizer.cpp",
    "meshoptimizer/vfetchoptimizer.cpp",
    "meshoptimizer/meshletutils.cpp",
)
IGNORED_SOURCE_NAMES = (".vox-projects", "target", "__pycache__")


def assemble_package(release: bool) -> Path:
    build_tools(release)
    name = package_name(release)
    package_directory = DISTRIBUTION_DIRECTORY / name
    shutil.rmtree(package_directory, ignore_errors=True)
    package_directory.mkdir(parents=True)
    copy_executables(package_directory, release)
    copy_runtime_content(package_directory)
    copy_slang_compiler(Path(find_tool("slangc")).resolve(), package_directory)
    build_vmesh_converter(package_directory)
    copy_mod_author_files(package_directory)
    write_readme(package_directory, name)
    archive = archive_package(package_directory)
    report(f"pacote pronto em {archive.relative_to(REPOSITORY_ROOT)}")
    return archive


def package_name(release: bool) -> str:
    version = (REPOSITORY_ROOT / "crates" / "vox-app" / "VERSION").read_text(encoding="utf-8").strip()
    system = "windows" if os.name == "nt" else "linux"
    return f"vox-{version}-{system}-{profile_directory(release)}"


def copy_slang_compiler(compiler: Path, package_directory: Path) -> None:
    binary_directory = compiler.parent
    installation_directory = binary_directory.parent
    shutil.copy2(compiler, package_directory / compiler.name)
    for directory in (binary_directory, installation_directory / "lib"):
        if not directory.is_dir():
            continue
        for path in sorted(directory.iterdir()):
            if path.is_dir() and path.name.startswith(SLANG_MODULE_PREFIX):
                shutil.copytree(path, package_directory / path.name, dirs_exist_ok=True)
            elif is_slang_library(path):
                shutil.copy2(path, package_directory / path.name)
    license_file = installation_directory / "LICENSE"
    if license_file.is_file():
        licenses_directory = package_directory / "licencas"
        licenses_directory.mkdir(exist_ok=True)
        shutil.copy2(license_file, licenses_directory / "slang.txt")


def is_slang_library(path: Path) -> bool:
    name = path.name
    if path.is_symlink() or not path.is_file() or SLANG_EXCLUDED_MARKER in name:
        return False
    return name.startswith(SLANG_LIBRARY_PREFIXES) and (name.endswith(".dll") or ".so" in name)


def build_tools(release: bool) -> None:
    command = [find_tool("cargo"), "build", "--workspace"]
    for tool in TOOL_EXECUTABLES:
        command += ["--bin", tool]
    if release:
        command.append("--release")
    run_checked(command)


def copy_executables(package_directory: Path, release: bool) -> None:
    for name in PUBLISHED_EXECUTABLES:
        copy_required(BIN_DIRECTORY / f"{name}{EXECUTABLE_SUFFIX}", package_directory)
    for name in TOOL_EXECUTABLES:
        copy_required(TARGET_DIRECTORY / profile_directory(release) / f"{name}{EXECUTABLE_SUFFIX}", package_directory)
    if os.name == "nt":
        for name in TRACY_EXECUTABLES:
            copy_required(REPOSITORY_ROOT / "tools" / "tracy" / name, package_directory)


def copy_runtime_content(package_directory: Path) -> None:
    for shader in sorted(BIN_DIRECTORY.glob("*.spv")):
        copy_required(shader, package_directory)
    shutil.copytree(BIN_DIRECTORY / "shaders", package_directory / "shaders")
    copy_required(BIN_DIRECTORY / "game.vpack", package_directory)
    copy_required(BIN_DIRECTORY / "game.idmap.json", package_directory)
    mods_directory = package_directory / "mods"
    mods_directory.mkdir()
    copy_required(BIN_DIRECTORY / "mods" / "core.vmod", mods_directory)


def copy_mod_author_files(package_directory: Path) -> None:
    ignored = shutil.ignore_patterns(*IGNORED_SOURCE_NAMES)
    for source, destination in (
        ("mods/core", "mod-sources/core"),
        ("sdk", "sdk"),
        ("docs/sdk", "docs/sdk"),
    ):
        shutil.copytree(REPOSITORY_ROOT / source, package_directory / destination, ignore=ignored)


def build_vmesh_converter(package_directory: Path) -> None:
    compiler = os.environ.get("CXX") or shutil.which("g++") or shutil.which("c++")
    if not compiler:
        raise BuildError("compilador C++ não encontrado para o vox2vmesh")
    output = package_directory / f"vox2vmesh{EXECUTABLE_SUFFIX}"
    static_arguments = ["-static"] if os.name == "nt" else []
    command = [compiler, "-std=c++17", "-O2", *static_arguments, *VMESH_SOURCES, "-Imeshoptimizer", "-o", str(output)]
    run_checked(command, VMESH_DIRECTORY)


def write_readme(package_directory: Path, name: str) -> None:
    commit = subprocess.run(
        [find_tool("git"), "rev-parse", "HEAD"], cwd=REPOSITORY_ROOT, capture_output=True, encoding="utf-8"
    ).stdout.strip()
    template = README_TEMPLATE.read_text(encoding="utf-8")
    text = template.replace("{pacote}", name).replace("{commit}", commit)
    (package_directory / "LEIAME.md").write_text(text, encoding="utf-8")


def archive_package(package_directory: Path) -> Path:
    archive_format = "zip" if os.name == "nt" else "gztar"
    archive = shutil.make_archive(
        str(package_directory), archive_format, DISTRIBUTION_DIRECTORY, package_directory.name
    )
    return Path(archive)


def copy_required(source: Path, destination_directory: Path) -> None:
    if not source.is_file():
        raise BuildError(f"arquivo ausente no pacote: {source}")
    shutil.copy2(source, destination_directory / source.name)
