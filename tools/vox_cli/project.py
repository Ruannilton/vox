import os
import shutil
import subprocess
from pathlib import Path

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
BIN_DIRECTORY = REPOSITORY_ROOT / "bin"
TARGET_DIRECTORY = REPOSITORY_ROOT / "target"
BUILD_STATE_DIRECTORY = BIN_DIRECTORY / ".build"


class BuildError(Exception):
    pass


def find_tool(name: str) -> str:
    located = shutil.which(name)
    if located:
        return located
    if name == "cargo":
        fallback = Path.home() / ".cargo" / "bin" / ("cargo.exe" if os.name == "nt" else "cargo")
        if fallback.exists():
            return str(fallback)
    raise BuildError(f"{name} não encontrado no PATH")


def run_checked(command: list[str], directory: Path = REPOSITORY_ROOT) -> None:
    completed = subprocess.run(command, cwd=directory)
    if completed.returncode != 0:
        raise BuildError(f"falhou com código {completed.returncode}: {' '.join(command)}")


def report(message: str) -> None:
    print(f"[vox] {message}", flush=True)
