import argparse
import re
import sys
from pathlib import Path

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
SOURCE_DIRECTORY = REPOSITORY_ROOT / ".agents" / "skills"
TARGET_DIRECTORY = REPOSITORY_ROOT / ".claude" / "skills"
FRONTMATTER_PATTERN = re.compile(r"\A---\n.*?\n---\n", re.DOTALL)


def main() -> int:
    parser = argparse.ArgumentParser(description="Gera em .claude/skills ponteiros para .agents/skills")
    parser.add_argument("--check", action="store_true", help="apenas verifica, sem escrever")
    arguments = parser.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")

    expected = {source.parent.name: render_pointer(source) for source in sorted(SOURCE_DIRECTORY.glob("*/SKILL.md"))}
    outdated = [name for name, content in expected.items() if read_pointer(name) != content]
    orphans = sorted(
        pointer.parent.name for pointer in TARGET_DIRECTORY.glob("*/SKILL.md") if pointer.parent.name not in expected
    )

    if not arguments.check:
        for name in outdated:
            write_pointer(name, expected[name])
            print(f"atualizada: {name}")
        outdated = []

    for name in outdated:
        print(f"desatualizada: {name}")
    for name in orphans:
        print(f"sem original em .agents/skills: {name}")
    if outdated or orphans:
        return 1
    print(f"{len(expected)} skills sincronizadas")
    return 0


def render_pointer(source: Path) -> str:
    frontmatter = FRONTMATTER_PATTERN.match(source.read_text(encoding="utf-8"))
    if frontmatter is None:
        raise SystemExit(f"frontmatter ausente em {source}")
    relative_path = source.relative_to(REPOSITORY_ROOT).as_posix()
    return (
        f"{frontmatter.group(0)}\n"
        f"Leia e siga integralmente `{relative_path}`, a partir da raiz do repositório. "
        "Os caminhos relativos citados lá partem da pasta daquele arquivo.\n\n"
        "Arquivo gerado por `tools/agent_sync/sync_skills.py`; edite apenas o original.\n"
    )


def read_pointer(name: str) -> str | None:
    path = TARGET_DIRECTORY / name / "SKILL.md"
    return path.read_text(encoding="utf-8") if path.exists() else None


def write_pointer(name: str, content: str) -> None:
    path = TARGET_DIRECTORY / name / "SKILL.md"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    sys.exit(main())
