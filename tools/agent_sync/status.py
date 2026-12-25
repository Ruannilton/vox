import re
import subprocess
import sys
import time
from pathlib import Path

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
SPECIFICATION_DIRECTORIES = ("docs/especificacoes", "docs/obsidian/especificacoes")
RECENT_BRANCH_SECONDS = 30 * 24 * 60 * 60
STATE_FIELDS = ("Responsável", "Branch", "Atualizado em", "Próximo passo", "Bloqueios e achados")


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    print_worktrees()
    base_reference = find_base_reference()
    base_files = list_task_files(base_reference)
    print_features(base_reference, base_files)
    for reference in list_recent_branches(base_reference):
        changed_files = {
            path: blob for path, blob in list_task_files(reference).items() if base_files.get(path) != blob
        }
        print_features(reference, changed_files)
    return 0


def run_git(*arguments: str, directory: Path = REPOSITORY_ROOT) -> str:
    completed = subprocess.run(
        ["git", "-c", "core.quotepath=false", *arguments],
        cwd=directory,
        capture_output=True,
        encoding="utf-8",
        errors="replace",
        check=True,
    )
    return completed.stdout


def find_base_reference() -> str:
    references = run_git("for-each-ref", "--format=%(refname:short)", "refs/heads/main", "refs/remotes/origin/main")
    available = references.split()
    if not available:
        raise SystemExit("branch main não encontrada")
    return "main" if "main" in available else available[0]


def list_recent_branches(base_reference: str) -> list[str]:
    output = run_git(
        "for-each-ref",
        "--sort=-committerdate",
        f"--no-merged={base_reference}",
        "--format=%(objectname) %(committerdate:unix) %(refname:short)",
        "refs/heads",
        "refs/remotes",
    )
    oldest_accepted = time.time() - RECENT_BRANCH_SECONDS
    branches = {}
    for line in output.splitlines():
        commit, committed_at, reference = line.split(" ", 2)
        if int(committed_at) >= oldest_accepted:
            branches.setdefault(commit, reference)
    return list(branches.values())


def list_task_files(reference: str) -> dict[str, str]:
    files = {}
    for line in run_git("ls-tree", "-r", reference, "--", *SPECIFICATION_DIRECTORIES).splitlines():
        metadata, path = line.split("\t", 1)
        if path.endswith("/tasks.md"):
            files[path] = metadata.split()[2]
    return files


def print_worktrees() -> None:
    print("Pastas de trabalho")
    for block in run_git("worktree", "list", "--porcelain").strip().split("\n\n"):
        fields = dict(line.partition(" ")[::2] for line in block.splitlines())
        directory = Path(fields["worktree"])
        if "bare" in fields or not directory.exists():
            continue
        branch = fields.get("branch", "HEAD solto").removeprefix("refs/heads/")
        pending_count = len(run_git("status", "--porcelain", directory=directory).splitlines())
        print(f"  {directory} [{branch}] {pending_count} arquivos não commitados")


def print_features(reference: str, files: dict[str, str]) -> None:
    rendered = [text for path, blob in files.items() if (text := render_feature(path, blob))]
    if not rendered:
        return
    last_commit = run_git("log", "-1", "--format=%cd, %s", "--date=format:%Y-%m-%d %H:%M", reference).strip()
    print(f"\n{reference} (último commit: {last_commit})")
    print("\n".join(rendered))


def render_feature(path: str, blob: str) -> str | None:
    content = run_git("cat-file", "blob", blob)
    completed_count = len(re.findall(r"^\s*- \[[xX]\]", content, re.MULTILINE))
    open_count = len(re.findall(r"^\s*- \[ \]", content, re.MULTILINE))
    if open_count == 0:
        return None
    lines = [f"  {path.split('/')[-2]}: {completed_count} de {completed_count + open_count} concluídas"]
    state_section = re.search(r"^## Estado\s*\n(.*?)(?=^## |\Z)", content, re.MULTILINE | re.DOTALL)
    if state_section is None:
        lines.append("    sem seção Estado")
        return "\n".join(lines)
    for field in STATE_FIELDS:
        value = re.search(rf"^- \*\*{field}\*\*:[ \t]*(.+)$", state_section.group(1), re.MULTILINE)
        if value and value.group(1).strip() != "—":
            lines.append(f"    {field}: {value.group(1).strip()}")
    return "\n".join(lines)


if __name__ == "__main__":
    sys.exit(main())
