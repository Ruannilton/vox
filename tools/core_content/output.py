import json
from pathlib import Path

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
CORE_DIRECTORY = REPOSITORY_ROOT / "mods" / "core"
GENERATED_FILES = Path(__file__).with_name("generated_files.txt")
written_paths: set[str] = set()


def write_json(relative_path: str, content: dict) -> None:
    written_paths.add(relative_path)
    path = CORE_DIRECTORY / relative_path
    path.parent.mkdir(parents=True, exist_ok=True)
    text = json.dumps(content, ensure_ascii=False, indent=2) + "\n"
    path.write_text(text, encoding="utf-8", newline="\n")


def read_json(relative_path: str) -> dict:
    return json.loads((CORE_DIRECTORY / relative_path).read_text(encoding="utf-8"))


def remove_file(relative_path: str) -> None:
    (CORE_DIRECTORY / relative_path).unlink(missing_ok=True)


def merge_into_block(name: str, changes: dict) -> None:
    relative_path = f"blocks/{name}.json"
    block = read_json(relative_path)
    for key, value in changes.items():
        if key == "tags":
            block["tags"] = sorted(set(block.get("tags", [])) | set(value))
        else:
            block[key] = value
    write_json(relative_path, block)


def discard_stale_files() -> None:
    previous = set(GENERATED_FILES.read_text(encoding="utf-8").splitlines()) if GENERATED_FILES.exists() else set()
    for relative_path in previous - written_paths:
        remove_file(relative_path)
    GENERATED_FILES.write_text("\n".join(sorted(written_paths)) + "\n", encoding="utf-8")
