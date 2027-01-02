import argparse
import os
import sys
import time

from cleanup import DEFAULT_KEEP_INCREMENTAL_PER_CRATE, auto_prune_target, clean_target
from content import build_content
from engine import (
    EngineOptions,
    build_engine,
    launch_engine,
    launch_launcher,
    open_profiler,
    run_capture,
    run_gpu_capture,
    run_journal,
    run_studio,
    run_sys_capture,
    run_tests,
)
from incremental import BuildState
from package import assemble_package
from project import BUILD_STATE_DIRECTORY, REPOSITORY_ROOT, BuildError, report
from shaders import build_shaders

DEFAULT_CLEAN_DAYS = 7.0
LAUNCHER_COMPANIONS = ("vox-mod-studio", "vox-launcher")
LAUNCHER_DEBUG_ENGINE = "vox-debug"
DESCRIPTION = "Compila, executa e mantém o Vox. Argumentos extras são repassados ao programa executado."


def main(arguments: list[str]) -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    parser = create_parser()
    options, extra_arguments = parser.parse_known_args(arguments)
    if extra_arguments and not options.accepts_extra:
        parser.error(f"argumentos desconhecidos: {' '.join(extra_arguments)}")
    try:
        return options.handler(options, extra_arguments)
    except BuildError as error:
        print(f"[vox] ERRO: {error}", file=sys.stderr, flush=True)
        return 1
    except KeyboardInterrupt:
        return 130


def create_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="vox", description=DESCRIPTION, allow_abbrev=False)
    commands = parser.add_subparsers(dest="command", required=True, metavar="comando")

    run_parser = add_command(commands, "run", "compila o que mudou e abre o Vox", handle_run, True)
    add_build_options(run_parser)

    tracy_parser = add_command(commands, "tracy", "abre o Tracy e roda o Vox instrumentado", handle_tracy, True)
    add_build_options(tracy_parser)
    tracy_parser.add_argument("--headless", action="store_true", help="captura sem janela com salvamento periódico")
    tracy_parser.add_argument("--sampling", action="store_true", help="ativa sampling, system-tracing e callstacks")

    build_parser = add_command(commands, "build", "compila o que mudou sem executar", handle_build, False)
    add_build_options(build_parser)
    build_parser.add_argument("--tracy", action="store_true", help="ativa a feature tracy")
    build_parser.add_argument("--sampling", action="store_true", help="ativa feature tracy-sampling (com --tracy)")
    build_parser.add_argument("--output", default="vox", metavar="NOME", help="nome do executável em bin/")

    launcher_parser = add_command(commands, "launcher", "compila o que mudou e abre o Vox Launcher", handle_launcher, True)
    add_build_options(launcher_parser)

    package_parser = add_command(commands, "package", "compila e monta o pacote distribuível em dist/", handle_package, False)
    add_build_options(package_parser)

    add_command(commands, "studio", "compila e abre o Vox Mod Studio", handle_studio, True)
    add_command(commands, "perf", "captura headless ou `perf compare <base> <atual>`", handle_perf, True)
    add_command(commands, "gpu-capture", "captura de GPU via Nsight Graphics CLI (ngfx-capture)", handle_gpu_capture, True)
    add_command(commands, "sys-capture", "captura de timeline CPU/GPU via Nsight Systems CLI (nsys)", handle_sys_capture, True)

    add_command(commands, "journal", "converte gravações do journal; repassa os argumentos ao vox-journal", handle_journal, True)

    test_parser = add_command(commands, "test", "cargo test --workspace; aceita filtro e opções do cargo", handle_test, True)
    test_parser.add_argument("--tracy", action="store_true", help="ativa a feature tracy")

    clean_parser = add_command(commands, "clean", "mostra o que sobra na target e pergunta antes de apagar", handle_clean, False)
    clean_parser.add_argument("--days", type=float, default=DEFAULT_CLEAN_DAYS, help="idade mínima dos caches incrementais")
    clean_parser.add_argument(
        "--keep-incremental",
        type=int,
        default=DEFAULT_KEEP_INCREMENTAL_PER_CRATE,
        help="quantas sessões incrementais manter por crate",
    )
    clean_parser.add_argument("--all", action="store_true", help="apaga a target inteira")
    clean_parser.add_argument("--yes", action="store_true", help="não pergunta")
    return parser


def add_command(commands, name: str, description: str, handler, accepts_extra: bool) -> argparse.ArgumentParser:
    parser = commands.add_parser(name, help=description, description=description, allow_abbrev=False)
    parser.set_defaults(handler=handler, accepts_extra=accepts_extra)
    return parser


def add_build_options(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--release", action="store_true", help="perfil release do Cargo")
    parser.add_argument("--shader-debug", action="store_true", help="shaders com -g2 -O0 (ou VOX_SHADER_DEBUG=1)")


def handle_run(options: argparse.Namespace, extra_arguments: list[str]) -> int:
    build_all(options, EngineOptions(release=options.release))
    return launch_engine(extra_arguments, wait=False)


def handle_tracy(options: argparse.Namespace, extra_arguments: list[str]) -> int:
    headless_flags = {"--tracy-headless", "--tracy-save-interval", "--tracy-dir", "--tracy-output"}
    headless = options.headless or any(argument in headless_flags for argument in extra_arguments)
    if not headless:
        open_profiler()
    build_all(options, EngineOptions(tracy=True, release=options.release, sampling=options.sampling))
    arguments = list(extra_arguments)
    if headless and "--tracy-headless" not in arguments:
        arguments.insert(0, "--tracy-headless")
    if "--tracy" not in arguments:
        arguments.insert(0, "--tracy")
    return launch_engine(arguments, wait=True)


def handle_build(options: argparse.Namespace, _: list[str]) -> int:
    build_all(options, EngineOptions(options.tracy, options.release, options.output, sampling=options.sampling))
    return 0


def handle_launcher(options: argparse.Namespace, extra_arguments: list[str]) -> int:
    engine_options = EngineOptions(
        release=options.release,
        companions=LAUNCHER_COMPANIONS,
        debug_output_name=LAUNCHER_DEBUG_ENGINE,
    )
    build_all(options, engine_options)
    return launch_launcher(extra_arguments)


def handle_package(options: argparse.Namespace, _: list[str]) -> int:
    engine_options = EngineOptions(
        release=options.release,
        companions=LAUNCHER_COMPANIONS,
        debug_output_name=LAUNCHER_DEBUG_ENGINE,
    )
    build_all(options, engine_options)
    assemble_package(options.release)
    return 0


def handle_studio(_: argparse.Namespace, extra_arguments: list[str]) -> int:
    return run_studio(extra_arguments)


def handle_perf(_: argparse.Namespace, extra_arguments: list[str]) -> int:
    return run_capture(extra_arguments)


def handle_gpu_capture(_: argparse.Namespace, extra_arguments: list[str]) -> int:
    return run_gpu_capture(extra_arguments)


def handle_sys_capture(_: argparse.Namespace, extra_arguments: list[str]) -> int:
    return run_sys_capture(extra_arguments)


def handle_journal(_: argparse.Namespace, extra_arguments: list[str]) -> int:
    return run_journal(extra_arguments)


def handle_test(options: argparse.Namespace, extra_arguments: list[str]) -> int:
    return run_tests(options.tracy, extra_arguments)


def handle_clean(options: argparse.Namespace, _: list[str]) -> int:
    return clean_target(options.days, options.all, options.yes, options.keep_incremental)


def build_all(options: argparse.Namespace, engine_options: EngineOptions) -> None:
    started_at = time.perf_counter()
    shader_debug = options.shader_debug or os.environ.get("VOX_SHADER_DEBUG") == "1"
    state = BuildState(REPOSITORY_ROOT, BUILD_STATE_DIRECTORY / "state.json")
    build_shaders(state, shader_debug)
    build_content(state)
    build_engine(engine_options)
    auto_prune_target()
    report(f"build pronto em {time.perf_counter() - started_at:.1f} s")
