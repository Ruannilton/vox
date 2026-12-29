import json
import os
import shutil
import subprocess
import time
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path

from project import REPOSITORY_ROOT, TARGET_DIRECTORY, BuildError, find_tool, report

if os.name == "nt":
    import msvcrt
else:
    import fcntl

SECONDS_PER_DAY = 24 * 60 * 60
DEFAULT_KEEP_INCREMENTAL_PER_CRATE = 2
CARGO_LOCK_NAMES = (".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock")
AFFIRMATIVE_ANSWERS = ("s", "sim")


@dataclass(frozen=True)
class Removal:
    reason: str
    path: Path
    size: int


def clean_target(
    older_than_days: float,
    everything: bool,
    assume_yes: bool,
    keep_incremental_per_crate: int = DEFAULT_KEEP_INCREMENTAL_PER_CRATE,
) -> int:
    if not TARGET_DIRECTORY.exists():
        report("a pasta target não existe")
        return 0
    profiles = profile_directories(TARGET_DIRECTORY)
    with cargo_locks(profiles):
        removals = (
            plan_everything()
            if everything
            else plan_stale(profiles, older_than_days, keep_incremental_per_crate)
        )
        total_size = directory_size(TARGET_DIRECTORY)
        show_plan(removals, total_size)
        if not removals or not (assume_yes or confirm()):
            report("nada foi apagado")
            return 0
        if not everything:
            delete(removals)
            return 0
    delete(removals)
    return 0


def auto_prune_target(keep_incremental_per_crate: int = DEFAULT_KEEP_INCREMENTAL_PER_CRATE) -> int:
    if not TARGET_DIRECTORY.exists():
        return 0
    profiles = profile_directories(TARGET_DIRECTORY)
    if not profiles:
        return 0
    try:
        with cargo_locks(profiles):
            candidates: list[Path] = []
            for profile in profiles:
                candidates.extend(superseded_units(profile / "build"))
                candidates.extend(
                    superseded_incremental_caches(profile / "incremental", keep_incremental_per_crate)
                )
            freed_bytes = 0
            removed_count = 0
            for path in candidates:
                try:
                    size = directory_size(path)
                    shutil.rmtree(path, ignore_errors=False)
                except OSError:
                    continue
                freed_bytes += size
                removed_count += 1
    except BuildError:
        return 0
    if removed_count > 0:
        report(f"limpeza automática: {format_size(freed_bytes)} liberados ({removed_count} pastas antigas)")
    return freed_bytes


def plan_everything() -> list[Removal]:
    return [Removal("target inteira", TARGET_DIRECTORY, directory_size(TARGET_DIRECTORY))]


def plan_stale(
    profiles: list[Path],
    older_than_days: float,
    keep_incremental_per_crate: int = DEFAULT_KEEP_INCREMENTAL_PER_CRATE,
) -> list[Removal]:
    packages = workspace_packages()
    oldest_accepted = time.time() - older_than_days * SECONDS_PER_DAY
    removals = []
    for profile in profiles:
        for path in superseded_units(profile / "build"):
            reason = (
                "versões antigas dos crates do Vox"
                if path.parent.name in packages
                else "unidades antigas de dependências"
            )
            removals.append(Removal(reason, path, directory_size(path)))
        old_incremental = set(old_incremental_caches(profile / "incremental", oldest_accepted))
        excess_incremental = set(
            superseded_incremental_caches(profile / "incremental", keep_incremental_per_crate)
        )
        for path in sorted(old_incremental | excess_incremental):
            reason = (
                f"caches incrementais sem uso há {older_than_days:g} dias"
                if path in old_incremental
                else f"caches incrementais excedentes (mantendo {max(0, keep_incremental_per_crate)} por crate)"
            )
            removals.append(Removal(reason, path, directory_size(path)))
    return removals


def superseded_units(build_directory: Path, packages: set[str] | None = None) -> list[Path]:
    newest: dict[tuple, tuple[float, Path]] = {}
    superseded = []
    package_directories = (
        child_directories(build_directory)
        if packages is None
        else [build_directory / package for package in sorted(packages)]
    )
    for package_directory in package_directories:
        for unit in child_directories(package_directory):
            identity = unit_identity(unit)
            if identity is None:
                continue
            key, modified_at = identity
            previous = newest.get(key)
            if previous is None:
                newest[key] = (modified_at, unit)
            elif previous[0] < modified_at:
                superseded.append(previous[1])
                newest[key] = (modified_at, unit)
            else:
                superseded.append(unit)
    return superseded


def unit_identity(unit: Path) -> tuple[tuple, float] | None:
    fingerprints = sorted((unit / "fingerprint").glob("*.json"))
    if len(fingerprints) != 1:
        return None
    try:
        content = json.loads(fingerprints[0].read_text(encoding="utf-8"))
        modified_at = fingerprints[0].stat().st_mtime
    except (OSError, ValueError):
        return None
    fields = ("path", "target", "profile", "features", "compile_kind")
    return (unit.parent.name, fingerprints[0].name, *(str(content.get(field)) for field in fields)), modified_at


def old_incremental_caches(directory: Path, oldest_accepted: float) -> list[Path]:
    return [path for path in child_directories(directory) if path.stat().st_mtime < oldest_accepted]


def superseded_incremental_caches(directory: Path, keep_per_crate: int) -> list[Path]:
    grouped: dict[str, list[tuple[float, Path]]] = {}
    for path in child_directories(directory):
        crate_name = incremental_crate_name(path.name)
        grouped.setdefault(crate_name, []).append((directory_last_modified(path), path))
    keep_count = max(0, keep_per_crate)
    superseded: list[Path] = []
    for entries in grouped.values():
        entries.sort(key=lambda entry: entry[0], reverse=True)
        for _, path in entries[keep_count:]:
            superseded.append(path)
    return sorted(superseded)


def incremental_crate_name(directory_name: str) -> str:
    prefix, separator, suffix = directory_name.rpartition("-")
    if separator and prefix and suffix.isalnum():
        return prefix
    return directory_name


def directory_last_modified(directory: Path) -> float:
    latest = directory.stat().st_mtime
    try:
        with os.scandir(directory) as entries:
            for entry in entries:
                try:
                    latest = max(latest, entry.stat(follow_symlinks=False).st_mtime)
                except OSError:
                    continue
    except OSError:
        pass
    return latest


def workspace_packages() -> set[str]:
    completed = subprocess.run(
        [find_tool("cargo"), "metadata", "--no-deps", "--offline", "--format-version", "1"],
        cwd=REPOSITORY_ROOT,
        capture_output=True,
        encoding="utf-8",
    )
    if completed.returncode != 0:
        raise BuildError(completed.stderr.strip())
    return {package["name"] for package in json.loads(completed.stdout)["packages"]}


def profile_directories(target_directory: Path) -> list[Path]:
    return [path for path in child_directories(target_directory) if (path / ".cargo-lock").exists()]


@contextmanager
def cargo_locks(profiles: list[Path]) -> Iterator[None]:
    files = []
    try:
        for profile in profiles:
            for name in CARGO_LOCK_NAMES:
                path = profile / name
                if path.exists():
                    file = path.open("r+b")
                    files.append(file)
                    lock_file(file)
        yield
    except BlockingIOError as error:
        raise BuildError("há um build do Cargo em andamento; espere ele terminar") from error
    finally:
        for file in files:
            file.close()


def lock_file(file) -> None:
    try:
        if os.name == "nt":
            msvcrt.locking(file.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError as error:
        raise BlockingIOError from error


def show_plan(removals: list[Removal], total_size: int) -> None:
    report(f"target ocupa {format_size(total_size)}")
    for reason in dict.fromkeys(removal.reason for removal in removals):
        selected = [removal for removal in removals if removal.reason == reason]
        report(f"{reason}: {len(selected)} pastas, {format_size(sum(removal.size for removal in selected))}")


def confirm() -> bool:
    try:
        return input("Apagar? [s/N] ").strip().lower() in AFFIRMATIVE_ANSWERS
    except EOFError:
        return False


def delete(removals: list[Removal]) -> None:
    for removal in removals:
        shutil.rmtree(removal.path)
    report(f"{format_size(sum(removal.size for removal in removals))} liberados")


def child_directories(directory: Path) -> list[Path]:
    if not directory.is_dir():
        return []
    return sorted(path for path in directory.iterdir() if path.is_dir() and not path.is_symlink())


def directory_size(directory: Path) -> int:
    seen_files = set()
    total = 0
    for current, _, names in os.walk(directory):
        for name in names:
            status = os.lstat(os.path.join(current, name))
            identity = (status.st_dev, status.st_ino)
            if identity not in seen_files:
                seen_files.add(identity)
                total += status.st_size
    return total


def format_size(size: int) -> str:
    return f"{size / 1024**3:.2f} GB"
