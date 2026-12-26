import argparse
import json
import operator
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

DEFAULT_PORT = 8690
REQUEST_TIMEOUT_SECONDS = 5.0
POLL_INTERVAL_SECONDS = 0.25
EXIT_FAILURE = 1
EXIT_CONDITION_NOT_MET = 2
EXIT_UNREACHABLE = 3
CONDITION_PATTERN = re.compile(r"\s*(==|!=|>=|<=|>|<)\s*(.+)")
OPERATORS = {
    "==": operator.eq,
    "!=": operator.ne,
    ">=": operator.ge,
    "<=": operator.le,
    ">": operator.gt,
    "<": operator.lt,
}


class QueryError(Exception):
    def __init__(self, message: str, exit_code: int):
        super().__init__(message)
        self.exit_code = exit_code


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    parser = create_parser()
    arguments = parser.parse_args()
    if arguments.until and not arguments.field:
        parser.error("--until exige --field")
    try:
        condition = parse_condition(arguments.until) if arguments.until else None
        url = build_url(arguments.port, arguments.route, arguments.parameters)
        value, satisfied = poll(url, arguments.field, condition, arguments.timeout)
    except QueryError as error:
        print(f"ERRO: {error}", file=sys.stderr)
        return error.exit_code
    print(json.dumps(value, ensure_ascii=False, indent=2))
    return 0 if satisfied else EXIT_CONDITION_NOT_MET


def create_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Consulta o Vox aberto em build de debug")
    parser.add_argument("route", nargs="?", default="/", help="rota, como /api/chunks")
    parser.add_argument("parameters", nargs="*", metavar="nome=valor", help="parâmetros da rota")
    parser.add_argument("--port", type=int, default=DEFAULT_PORT)
    parser.add_argument("--field", help="campo da resposta, como counts_by_state.renderable ou chunk.0")
    parser.add_argument("--until", metavar="CONDIÇÃO", help="repete até o campo atender, como '== 0' ou '> 100'")
    parser.add_argument("--timeout", type=float, default=30.0, help="limite de --until em segundos")
    return parser


def poll(url: str, field: str | None, condition, timeout: float) -> tuple[object, bool]:
    deadline = time.monotonic() + timeout
    while True:
        try:
            value = select_field(fetch(url), field)
        except QueryError as error:
            if condition is None or error.exit_code != EXIT_UNREACHABLE or time.monotonic() >= deadline:
                raise
        else:
            if condition is None or condition(value):
                return value, True
            if time.monotonic() >= deadline:
                return value, False
        time.sleep(POLL_INTERVAL_SECONDS)


def build_url(port: int, route: str, parameters: list[str]) -> str:
    pairs = []
    for parameter in parameters:
        name, separator, value = parameter.partition("=")
        if not separator:
            raise QueryError(f"parâmetro sem '=': {parameter}", EXIT_FAILURE)
        pairs.append((name, value))
    query = f"?{urllib.parse.urlencode(pairs)}" if pairs else ""
    return f"http://127.0.0.1:{port}/{route.lstrip('/')}{query}"


def fetch(url: str) -> object:
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        with opener.open(url, timeout=REQUEST_TIMEOUT_SECONDS) as response:
            return json.load(response)
    except urllib.error.HTTPError as error:
        exit_code = EXIT_UNREACHABLE if error.code == 503 else EXIT_FAILURE
        raise QueryError(f"HTTP {error.code}: {error_message(error)}", exit_code) from error
    except OSError as error:
        raise QueryError(f"o jogo não respondeu em {url}: {error}", EXIT_UNREACHABLE) from error


def error_message(error: urllib.error.HTTPError) -> str:
    try:
        return json.load(error)["error"]
    except (ValueError, KeyError):
        return str(error.reason)


def select_field(value: object, field: str | None) -> object:
    for part in field.split(".") if field else []:
        try:
            value = value[int(part)] if isinstance(value, list) else value[part]
        except (KeyError, IndexError, ValueError, TypeError) as error:
            raise QueryError(f"campo ausente na resposta: {field}", EXIT_FAILURE) from error
    return value


def parse_condition(text: str):
    match = CONDITION_PATTERN.fullmatch(text)
    if match is None:
        raise QueryError(f"condição inválida: {text}", EXIT_FAILURE)
    compare = OPERATORS[match[1]]
    try:
        expected = json.loads(match[2])
    except ValueError:
        expected = match[2].strip()

    def is_satisfied(value: object) -> bool:
        try:
            return compare(value, expected)
        except TypeError:
            return False

    return is_satisfied


if __name__ == "__main__":
    sys.exit(main())
