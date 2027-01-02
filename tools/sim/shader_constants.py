import re
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[2]
SHADERS = REPOSITORY / "src" / "assets" / "shaders"
ENGINE = REPOSITORY / "crates" / "vox-engine" / "src"


def read_constant(path, name):
    pattern = rf"\bconst\s+(?:\w+\s+)?{name}\s*(?::[^=]+)?=\s*([^;]+);"
    match = re.search(pattern, path.read_text(encoding="utf-8"))
    if match is None:
        raise SystemExit(f"constante {name} ausente em {path}")
    text = re.sub(r"float[234]\(", "[", match.group(1)).replace(")", "]") if "float" in match.group(1) else match.group(1)
    text = re.sub(r"(?<=[\dA-Fa-f.])u\b|(?<=[\d.])f\b", "", text)
    return eval(text, {"__builtins__": {}})


def expect(condition, message):
    if not condition:
        raise SystemExit(f"FALHOU: {message}")
    print(f"ok: {message}")
