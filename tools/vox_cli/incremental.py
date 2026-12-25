import hashlib
import json
from dataclasses import dataclass
from pathlib import Path

STATE_VERSION = 1


@dataclass(frozen=True)
class BuildStep:
    name: str
    command: tuple[str, ...]
    outputs: tuple[Path, ...]
    inputs: tuple[Path, ...] = ()
    dependency_file: Path | None = None


class BuildState:
    def __init__(self, root: Path, state_path: Path) -> None:
        self.root = root
        self.state_path = state_path
        self.records = self._load()

    def is_current(self, step: BuildStep) -> bool:
        record = self.records.get(step.name)
        if record is None or record["command"] != self._command_signature(step):
            return False
        if step.dependency_file is None and set(record["inputs"]) != self._path_keys(step.inputs):
            return False
        if set(record["outputs"]) != self._path_keys(step.outputs):
            return False
        recorded_files = {**record["inputs"], **record["outputs"]}
        return all(hash_file(self.root / path) == digest for path, digest in recorded_files.items())

    def record(self, step: BuildStep) -> None:
        inputs = step.inputs
        if step.dependency_file is not None:
            inputs = (*inputs, *read_dependency_file(step.dependency_file))
        self.records[step.name] = {
            "command": self._command_signature(step),
            "inputs": self._digests(inputs),
            "outputs": self._digests(step.outputs),
        }

    def forget(self, step: BuildStep) -> None:
        self.records.pop(step.name, None)

    def save(self) -> None:
        self.state_path.parent.mkdir(parents=True, exist_ok=True)
        temporary_path = self.state_path.with_suffix(".tmp")
        content = {"version": STATE_VERSION, "steps": self.records}
        temporary_path.write_text(json.dumps(content, indent=1), encoding="utf-8")
        temporary_path.replace(self.state_path)

    def _load(self) -> dict:
        try:
            content = json.loads(self.state_path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return {}
        return content["steps"] if content.get("version") == STATE_VERSION else {}

    def _path_keys(self, paths: tuple[Path, ...]) -> set[str]:
        return {self._path_key(path) for path in paths}

    def _path_key(self, path: Path) -> str:
        resolved = path.resolve()
        if resolved.is_relative_to(self.root):
            return resolved.relative_to(self.root).as_posix()
        return resolved.as_posix()

    def _digests(self, paths: tuple[Path, ...]) -> dict[str, str | None]:
        return {self._path_key(path): hash_file(path) for path in paths}

    def _command_signature(self, step: BuildStep) -> list[str]:
        executable = Path(step.command[0])
        try:
            status = executable.stat()
        except OSError:
            return list(step.command)
        return [*step.command, str(status.st_size), str(status.st_mtime_ns)]


def hash_file(path: Path) -> str | None:
    try:
        with path.open("rb") as file:
            return hashlib.file_digest(file, "blake2b").hexdigest()
    except OSError:
        return None


def read_dependency_file(path: Path) -> tuple[Path, ...]:
    return parse_dependencies(path.read_text(encoding="utf-8"))


def parse_dependencies(content: str) -> tuple[Path, ...]:
    paths = []
    for line in content.replace("\\\r\n", " ").replace("\\\n", " ").splitlines():
        tokens = split_escaped_tokens(line)
        separator = next((index for index, token in enumerate(tokens) if token.endswith("\0")), None)
        if separator is not None:
            paths.extend(Path(token) for token in tokens[separator + 1 :])
    return tuple(dict.fromkeys(paths))


def split_escaped_tokens(line: str) -> list[str]:
    tokens = []
    current = ""
    position = 0
    while position < len(line):
        character = line[position]
        following = line[position + 1] if position + 1 < len(line) else ""
        if character == "\\" and following and following in "\\: #":
            current += following
            position += 2
            continue
        if character == ":" and following in ("", " "):
            tokens.append(current + "\0")
            current = ""
        elif character == " ":
            if current:
                tokens.append(current)
            current = ""
        else:
            current += character
        position += 1
    if current:
        tokens.append(current)
    return tokens
