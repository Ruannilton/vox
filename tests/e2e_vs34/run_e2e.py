#!/usr/bin/env python3
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import py_compile
import sys
import time

SUITE_DIR = Path(__file__).resolve().parent
if str(SUITE_DIR) not in sys.path:
    sys.path.insert(0, str(SUITE_DIR))

from common import (
    FIXTURES_DIR,
    SUITE_DIR as COMMON_SUITE_DIR,
    TestCase,
    find_tool,
    validate_ini_fixture,
    validate_jsonl_fixture,
)
import tier1_features
import tier2_boundaries
import tier3_combinations
import tier4_scenarios

FEATURE_AREAS = ("FA1", "FA2", "FA3", "FA4", "FA5", "FA6")


def collect_all_tests() -> list[TestCase]:
    tests: list[TestCase] = []
    tests.extend(tier1_features.get_tests())
    tests.extend(tier2_boundaries.get_tests())
    tests.extend(tier3_combinations.get_tests())
    tests.extend(tier4_scenarios.get_tests())
    return tests


def filter_tests(tests: list[TestCase], tier: str | None, substr: str | None) -> list[TestCase]:
    selected = tests
    if tier and tier != "all":
        tier_num = int(tier)
        selected = [t for t in selected if t.tier == tier_num]
    if substr:
        needle = substr.lower()
        selected = [t for t in selected if needle in t.id.lower() or needle in t.description.lower() or needle in t.feature_area.lower()]
    return selected


def cmd_list(tests: list[TestCase]) -> int:
    grouped: dict[tuple[int, str], list[TestCase]] = defaultdict(list)
    for t in tests:
        grouped[(t.tier, t.feature_area)].append(t)
    for (tier, fa) in sorted(grouped):
        print(f"=== Tier {tier} | {fa} ({len(grouped[(tier, fa)])} tests) ===")
        for tc in grouped[(tier, fa)]:
            print(f"  [{tc.tier}][{tc.feature_area}] {tc.id}: {tc.description}")
    print(f"Total listed: {len(tests)}")
    return 0


def cmd_self_check(tests: list[TestCase]) -> int:
    errors: list[str] = []

    py_modules = (
        COMMON_SUITE_DIR / "common.py",
        COMMON_SUITE_DIR / "tier1_features.py",
        COMMON_SUITE_DIR / "tier2_boundaries.py",
        COMMON_SUITE_DIR / "tier3_combinations.py",
        COMMON_SUITE_DIR / "tier4_scenarios.py",
        COMMON_SUITE_DIR / "run_e2e.py",
    )
    for mod_path in py_modules:
        try:
            py_compile.compile(str(mod_path), doraise=True)
            print(f"[OK] py_compile: {mod_path.name}")
        except py_compile.PyCompileError as exc:
            errors.append(f"py_compile failed for {mod_path.name}: {exc}")

    ids = [t.id for t in tests]
    dups = [k for k, v in Counter(ids).items() if v > 1]
    if dups:
        errors.append(f"duplicate test IDs: {dups}")
    else:
        print(f"[OK] unique test IDs: {len(ids)}")

    t1 = [t for t in tests if t.tier == 1]
    t2 = [t for t in tests if t.tier == 2]
    t3 = [t for t in tests if t.tier == 3]
    t4 = [t for t in tests if t.tier == 4]

    for fa in FEATURE_AREAS:
        c1 = sum(1 for t in t1 if t.feature_area == fa)
        c2 = sum(1 for t in t2 if t.feature_area == fa)
        if c1 < 5:
            errors.append(f"Tier 1 {fa} has {c1} tests (need >= 5)")
        if c2 < 5:
            errors.append(f"Tier 2 {fa} has {c2} tests (need >= 5)")
    if len(t1) < 30:
        errors.append(f"Tier 1 has {len(t1)} tests (need >= 30)")
    if len(t2) < 30:
        errors.append(f"Tier 2 has {len(t2)} tests (need >= 30)")
    if len(t3) < 6:
        errors.append(f"Tier 3 has {len(t3)} tests (need >= 6)")
    if len(t4) < 6:
        errors.append(f"Tier 4 has {len(t4)} tests (need >= 6)")
    print(f"[OK] tier counts: T1={len(t1)}, T2={len(t2)}, T3={len(t3)}, T4={len(t4)}, total={len(tests)}")

    jsonl_files = sorted(FIXTURES_DIR.glob("*.jsonl"))
    if not jsonl_files:
        errors.append("no .jsonl fixtures found")
    for jf in jsonl_files:
        ok, msg = validate_jsonl_fixture(jf)
        if ok:
            print(f"[OK] jsonl: {msg}")
        else:
            errors.append(msg)

    json_files = sorted(FIXTURES_DIR.glob("*.json"))
    if not json_files:
        errors.append("no .json fixtures found")
    for jf in json_files:
        try:
            json.loads(jf.read_text(encoding="utf-8"))
            print(f"[OK] json: {jf.name}")
        except Exception as exc:
            errors.append(f"{jf.name}: invalid JSON ({exc})")

    ini_files = sorted(FIXTURES_DIR.glob("*.ini"))
    if not ini_files:
        errors.append("no .ini fixtures found")
    for inf in ini_files:
        ok, msg = validate_ini_fixture(inf)
        if ok:
            print(f"[OK] ini: {msg}")
        else:
            errors.append(msg)

    for tool_name in ("python", "odin", "slangc", "spirv-val"):
        resolved = find_tool(tool_name)
        if not resolved:
            errors.append(f"required tool not found: {tool_name}")
        else:
            print(f"[OK] tool {tool_name}: {resolved}")

    if errors:
        print("\nSELF-CHECK FAILURES:")
        for err in errors:
            print(f"  [FAIL] {err}")
        return 1
    print("\nSELF-CHECK PASSED")
    return 0


def run_suite(tests: list[TestCase], tier_arg: str, json_report_path: str | None) -> int:
    results: list[dict] = []
    passed_count = 0
    failed_count = 0
    suite_start = time.monotonic()

    for tc in tests:
        t0 = time.monotonic()
        try:
            ok, details = tc.fn()
        except Exception as exc:
            ok, details = False, f"unhandled exception: {type(exc).__name__}: {exc}"
        dt = time.monotonic() - t0
        status = "PASS" if ok else "FAIL"
        if ok:
            passed_count += 1
        else:
            failed_count += 1
        print(f"[{status}] [{tc.tier}][{tc.feature_area}] {tc.id} ({dt:.2f}s) — {details}")
        results.append({
            "id": tc.id,
            "tier": tc.tier,
            "feature_area": tc.feature_area,
            "description": tc.description,
            "passed": ok,
            "details": details,
            "duration_s": round(dt, 3),
        })

    total_dt = time.monotonic() - suite_start
    print(f"\nSUMMARY (tier={tier_arg}): passed={passed_count}, failed={failed_count}, total={len(tests)}, elapsed={total_dt:.2f}s")

    if json_report_path:
        report = {
            "tier": tier_arg,
            "passed": passed_count,
            "failed": failed_count,
            "total": len(tests),
            "elapsed_s": round(total_dt, 3),
            "results": results,
        }
        out_path = Path(json_report_path)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")

    return 0 if failed_count == 0 else 1


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="VS-34 / ADR-MB1 Opaque-Box 4-Tier E2E Test Suite")
    parser.add_argument("--tier", choices=("1", "2", "3", "4", "all"), default="all", help="Select test tier(s) to run")
    parser.add_argument("--list", action="store_true", help="List tests grouped by tier and feature area")
    parser.add_argument("--self-check", action="store_true", help="Validate suite structure, fixtures, and tools")
    parser.add_argument("--filter", default=None, help="Case-insensitive substring filter on test ID/description/FA")
    parser.add_argument("--json-report", default=None, help="Write JSON test report to path")
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    all_tests = collect_all_tests()
    if args.self_check:
        return cmd_self_check(all_tests)

    selected = filter_tests(all_tests, args.tier if not args.list or args.tier != "all" else "all", args.filter)
    if args.list:
        return cmd_list(selected)

    if not selected:
        print("ERRO: no tests matched the selection", file=sys.stderr)
        return 1
    return run_suite(selected, args.tier, args.json_report)


if __name__ == "__main__":
    sys.exit(main())
