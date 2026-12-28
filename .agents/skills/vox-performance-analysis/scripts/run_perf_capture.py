import argparse
import datetime
import os
import re
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

EXECUTABLE_SUFFIX = ".exe" if os.name == "nt" else ""
DEFAULT_TRACY_PORT = 8086
KEY_LOG_PATTERN = re.compile(
    r"Vox Engine|Config efetiva|Validation layers|Dispositivo selecionado|Tracy IsConnected|REPLAY SUMMARY|FINAL pose|FINAL edits"
)


def resolve_tracy_capture_executable(workspace_root: Path) -> Path:
    binary_name = f"tracy-capture{EXECUTABLE_SUFFIX}"
    candidate = workspace_root / "tools" / "tracy" / binary_name
    if candidate.is_file():
        return candidate
    in_path = shutil.which("tracy-capture") or shutil.which(binary_name)
    if in_path:
        return Path(in_path)
    raise FileNotFoundError(f"Binario obrigatorio ausente: {candidate} (ou no PATH).")


def is_port_in_use(port: int) -> bool:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
        probe.settimeout(0.25)
        return probe.connect_ex(("127.0.0.1", port)) == 0


def find_listener_pids(port: int) -> list[int]:
    pids: set[int] = set()
    if os.name == "nt":
        command = [
            "powershell",
            "-NoProfile",
            "-Command",
            f"Get-NetTCPConnection -LocalPort {port} -State Listen -ErrorAction SilentlyContinue | Select-Object -ExpandProperty OwningProcess -Unique",
        ]
        result = subprocess.run(command, capture_output=True, text=True, check=False)
        for line in result.stdout.splitlines():
            line = line.strip()
            if line.isdigit() and int(line) > 0:
                pids.add(int(line))
    else:
        if shutil.which("lsof"):
            result = subprocess.run(
                ["lsof", "-ti", f"tcp:{port}", "-sTCP:LISTEN"],
                capture_output=True,
                text=True,
                check=False,
            )
            for line in result.stdout.splitlines():
                line = line.strip()
                if line.isdigit() and int(line) > 0:
                    pids.add(int(line))
        elif shutil.which("fuser"):
            result = subprocess.run(
                ["fuser", f"{port}/tcp"],
                capture_output=True,
                text=True,
                check=False,
            )
            for token in result.stdout.split():
                if token.isdigit() and int(token) > 0:
                    pids.add(int(token))
    return sorted(pids)


def terminate_pids(pids: list[int]) -> None:
    for pid in pids:
        print(f"[PERF] Encerrando processo na porta {DEFAULT_TRACY_PORT}: PID {pid}", flush=True)
        if os.name == "nt":
            subprocess.run(["taskkill", "/F", "/PID", str(pid)], capture_output=True, check=False)
        else:
            try:
                os.kill(pid, 9)
            except OSError:
                pass


def ensure_port_available(port: int, kill_existing: bool) -> None:
    if not is_port_in_use(port):
        return
    pids = find_listener_pids(port)
    if not kill_existing:
        pid_text = ", ".join(str(pid) for pid in pids) if pids else "desconhecido"
        raise RuntimeError(
            f"Porta TCP {port} ja esta em uso (PID(s): {pid_text}). Feche o processo ou use -KillExisting."
        )
    if pids:
        terminate_pids(pids)
        time.sleep(1.0)
    if is_port_in_use(port):
        raise RuntimeError(f"Porta TCP {port} continua ocupada apos tentar encerrar o processo anterior.")


def read_engine_version(cargo_manifest_path: Path) -> str:
    content = cargo_manifest_path.read_text(encoding="utf-8")
    match = re.search(r'(?m)^\s*version\s*=\s*"([^"]+)"', content)
    if not match:
        raise ValueError(f"Nao foi possivel extrair a versao de {cargo_manifest_path}.")
    return match.group(1)


def resolve_trace_path(output_name: str, workspace_root: Path, tracy_output_directory: Path) -> Path:
    if not output_name:
        timestamp_label = datetime.datetime.now().strftime("%Y%m%d_%H%M%S")
        return tracy_output_directory / f"perf_{timestamp_label}.tracy"
    normalized_name = output_name if output_name.lower().endswith(".tracy") else f"{output_name}.tracy"
    candidate = Path(normalized_name)
    if candidate.is_absolute():
        return candidate
    if "\\" in normalized_name or "/" in normalized_name:
        return workspace_root / normalized_name
    return tracy_output_directory / normalized_name


def normalize_cli_arguments(raw_arguments: list[str]) -> list[str]:
    flag_map = {
        "-outputname": "--output-name",
        "-replaypath": "--replay-path",
        "-configpath": "--config-path",
        "-skipbuild": "--skip-build",
        "-disablevalidation": "--disable-validation",
        "-buildprofile": "--build-profile",
        "-killexisting": "--kill-existing",
        "-shaderdebug": "--shader-debug",
        "-journal": "--journal",
        "-timeoutseconds": "--timeout-seconds",
    }
    normalized = []
    for argument in raw_arguments:
        mapped = flag_map.get(argument.lower())
        normalized.append(mapped if mapped is not None else argument)
    return normalized


def parse_arguments(raw_arguments: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Captura de performance headless com Tracy.")
    parser.add_argument("--output-name", default="")
    parser.add_argument("--replay-path", default="")
    parser.add_argument("--config-path", default="")
    parser.add_argument("--skip-build", action="store_true")
    parser.add_argument("--disable-validation", action="store_true")
    parser.add_argument("--build-profile", choices=("dev", "release"), default="dev")
    parser.add_argument("--kill-existing", action="store_true")
    parser.add_argument("--shader-debug", action="store_true")
    parser.add_argument("--journal", action="store_true")
    parser.add_argument("--timeout-seconds", type=int, default=90)
    return parser.parse_args(normalize_cli_arguments(raw_arguments))


def main(raw_arguments: list[str]) -> int:
    options = parse_arguments(raw_arguments)
    script_directory = Path(__file__).resolve().parent
    skill_directory = script_directory.parent
    workspace_root = skill_directory.parent.parent.parent
    bin_directory = workspace_root / "bin"
    events_check_script = workspace_root / "tools" / "sim" / "events_check.py"
    cargo_manifest_path = workspace_root / "crates" / "vox-app" / "Cargo.toml"
    vox_tracy_executable = bin_directory / f"vox_tracy{EXECUTABLE_SUFFIX}"

    tracy_capture_executable = resolve_tracy_capture_executable(workspace_root)
    if not cargo_manifest_path.is_file():
        raise FileNotFoundError(f"Arquivo de versao ausente: {cargo_manifest_path}.")

    if not options.config_path:
        bin_ini = bin_directory / "vox_profiling.ini"
        resource_ini = skill_directory / "resources" / "vox_profiling.ini"
        resolved_config_path = bin_ini if bin_ini.is_file() else resource_ini
    else:
        candidate = Path(options.config_path)
        resolved_config_path = candidate if candidate.is_absolute() else workspace_root / candidate
    if not resolved_config_path.is_file():
        raise FileNotFoundError(f"Arquivo de configuracao nao encontrado: {resolved_config_path}.")
    resolved_config_path = resolved_config_path.resolve()

    if not options.replay_path:
        resolved_replay_path = skill_directory / "resources" / "benchmark_replay.jsonl"
    else:
        candidate = Path(options.replay_path)
        resolved_replay_path = candidate if candidate.is_absolute() else workspace_root / candidate
    if not resolved_replay_path.is_file():
        raise FileNotFoundError(f"Arquivo de replay nao encontrado: {resolved_replay_path}.")
    resolved_replay_path = resolved_replay_path.resolve()

    if events_check_script.is_file():
        print("[PERF] Validando replay com events_check.py...", flush=True)
        check_result = subprocess.run([sys.executable, str(events_check_script), str(resolved_replay_path)], check=False)
        if check_result.returncode != 0:
            raise RuntimeError(f"Replay invalido segundo events_check.py: {resolved_replay_path}.")

    ensure_port_available(DEFAULT_TRACY_PORT, options.kill_existing)
    bin_directory.mkdir(parents=True, exist_ok=True)

    if not options.skip_build:
        build_command = [
            sys.executable,
            str(workspace_root / "tools" / "vox_cli"),
            "build",
            "--tracy",
            "--output",
            "vox_tracy",
        ]
        if options.build_profile == "release":
            build_command.append("--release")
        if options.shader_debug:
            build_command.append("--shader-debug")
        build_result = subprocess.run(build_command, cwd=workspace_root, check=False)
        if build_result.returncode != 0:
            raise RuntimeError(f"Falha no build com Tracy (codigo {build_result.returncode}).")

    if not vox_tracy_executable.is_file():
        raise FileNotFoundError(f"Executavel nao encontrado: {vox_tracy_executable}. Execute sem -SkipBuild.")

    engine_version = read_engine_version(cargo_manifest_path)
    debug_version_directory = bin_directory / "debug" / engine_version
    tracy_output_directory = debug_version_directory / "tracy"
    tracy_output_directory.mkdir(parents=True, exist_ok=True)

    trace_path = resolve_trace_path(options.output_name, workspace_root, tracy_output_directory)
    trace_path.parent.mkdir(parents=True, exist_ok=True)
    capture_combined_log_path = Path(f"{trace_path}.capture.log")
    engine_log_path = debug_version_directory / "log.txt"

    environment = os.environ.copy()
    if options.disable_validation:
        environment["VK_LOADER_LAYERS_DISABLE"] = "VK_LAYER_KHRONOS_validation"
        print("[PERF] Validation layers desabilitadas via VK_LOADER_LAYERS_DISABLE.", flush=True)

    print(f"[PERF] Iniciando tracy-capture -> {trace_path}", flush=True)
    capture_command = [str(tracy_capture_executable), "-o", str(trace_path), "-f"]
    capture_process = subprocess.Popen(
        capture_command,
        cwd=workspace_root,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    application_process = None
    capture_output = ""
    try:
        time.sleep(0.3)
        application_arguments = [
            str(vox_tracy_executable),
            "--tracy",
            "--config",
            str(resolved_config_path),
            "--replay",
            str(resolved_replay_path),
            "--exit-after-replay",
            "--no-record",
        ]
        if not options.disable_validation:
            application_arguments.append("--validation")
        if options.journal:
            application_arguments.append("--journal")

        print(
            f"[PERF] Executando {vox_tracy_executable.name} com --config {resolved_config_path} --replay {resolved_replay_path}...",
            flush=True,
        )
        application_process = subprocess.Popen(application_arguments, cwd=bin_directory, env=environment)
        try:
            exit_code = application_process.wait(timeout=options.timeout_seconds)
        except subprocess.TimeoutExpired as error:
            raise TimeoutError(
                f"Timeout ({options.timeout_seconds}s) aguardando {vox_tracy_executable.name} finalizar o replay."
            ) from error
        if exit_code != 0:
            raise RuntimeError(f"{vox_tracy_executable.name} encerrou com codigo de erro {exit_code}.")

        try:
            capture_output, _ = capture_process.communicate(timeout=15)
        except subprocess.TimeoutExpired as error:
            capture_process.kill()
            capture_output, _ = capture_process.communicate()
            raise TimeoutError("tracy-capture nao encerrou em 15s apos o app sair.") from error
    finally:
        if application_process is not None and application_process.poll() is None:
            application_process.kill()
            application_process.wait()
        if capture_process.poll() is None:
            capture_process.kill()
            capture_output, _ = capture_process.communicate()

    capture_combined_log_path.write_text(capture_output, encoding="utf-8")
    if not trace_path.is_file():
        raise RuntimeError(f"Arquivo de captura Tracy nao foi gerado: {trace_path}.")
    trace_bytes = trace_path.stat().st_size
    if trace_bytes <= 0:
        raise RuntimeError(f"Arquivo de captura Tracy esta vazio: {trace_path}.")

    print("", flush=True)
    print(f"=== RESUMO DO LOG DA ENGINE ({engine_log_path}) ===", flush=True)
    if engine_log_path.is_file():
        for line in engine_log_path.read_text(encoding="utf-8", errors="replace").splitlines():
            if KEY_LOG_PATTERN.search(line):
                print(line, flush=True)
    else:
        print(f"[AVISO] Log da engine nao encontrado em {engine_log_path}.", flush=True)

    print("", flush=True)
    print("=== LOG DO TRACY CAPTURE ===", flush=True)
    non_empty_lines = [line for line in capture_output.splitlines() if line.strip()]
    for line in non_empty_lines[-15:]:
        print(line, flush=True)

    print("", flush=True)
    print(f"TRACE_PATH={trace_path}", flush=True)
    print(f"TRACE_BYTES={trace_bytes}", flush=True)
    print(f"LOG_PATH={engine_log_path}", flush=True)
    print(f"CAPTURE_LOG_PATH={capture_combined_log_path}", flush=True)
    print(f"VERSION={engine_version}", flush=True)
    print(f"CONFIG_PATH={resolved_config_path}", flush=True)
    print(f"REPLAY_PATH={resolved_replay_path}", flush=True)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Exception as error:
        print(f"[PERF] ERRO: {error}", file=sys.stderr, flush=True)
        sys.exit(1)
