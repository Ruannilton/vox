import argparse
import json
import sys
from pathlib import Path


def _pct_delta(baseline: float, current: float) -> float:
    if baseline <= 0.0:
        return 0.0
    return (current - baseline) / baseline * 100.0


def _peak_vram_mib(payload: dict) -> float | None:
    plots = payload.get("plots") or {}
    for key in ("VRAM/VmaAllocatedMiB", "VRAM/Heap0UsedMiB", "VRAM/TrackedMiB"):
        entry = plots.get(key)
        if isinstance(entry, dict) and entry.get("max") is not None:
            return float(entry["max"])
    vram_stage = payload.get("vram_by_stage")
    if isinstance(vram_stage, dict) and vram_stage:
        total = 0.0
        for item in vram_stage.values():
            if isinstance(item, dict) and item.get("max_mib") is not None:
                total += float(item["max_mib"])
        return total if total > 0.0 else None
    return None


def compare_metrics(
    baseline: dict,
    current: dict,
    max_frame_regression_pct: float = 5.0,
    max_p95_regression_pct: float = 8.0,
    max_gpu_zone_regression_pct: float = 10.0,
    max_vram_regression_mib: float = 32.0,
) -> dict:
    regressions = []
    warnings = []
    rows = []

    if (baseline.get("meta") or {}).get("thermal_throttle_warning"):
        warnings.append("Baseline apresenta alerta de thermal throttling.")
    if (current.get("meta") or {}).get("thermal_throttle_warning"):
        warnings.append("Execucao atual apresenta alerta de thermal throttling.")

    base_frames = baseline.get("global_frames") or {}
    curr_frames = current.get("global_frames") or {}
    for metric_key, threshold, label in (
        ("median", max_frame_regression_pct, "global_frame_median_ms"),
        ("p95", max_p95_regression_pct, "global_frame_p95_ms"),
    ):
        base_value = base_frames.get(metric_key)
        curr_value = curr_frames.get(metric_key)
        if base_value is not None and curr_value is not None:
            delta_pct = _pct_delta(float(base_value), float(curr_value))
            status = "REGRESSION" if delta_pct > threshold else "OK"
            if status == "REGRESSION":
                regressions.append(f"{label}: {base_value:.3f}ms -> {curr_value:.3f}ms (+{delta_pct:.1f}%)")
            rows.append((label, f"{base_value:.3f} ms", f"{curr_value:.3f} ms", f"{delta_pct:+.1f}%", status))

    base_phases = baseline.get("phases") or {}
    curr_phases = current.get("phases") or {}
    for phase_name in sorted(set(base_phases) & set(curr_phases)):
        b_phase = (base_phases[phase_name] or {}).get("frames") or {}
        c_phase = (curr_phases[phase_name] or {}).get("frames") or {}
        if b_phase.get("median") is not None and c_phase.get("median") is not None:
            b_val = float(b_phase["median"])
            c_val = float(c_phase["median"])
            delta_pct = _pct_delta(b_val, c_val)
            status = "REGRESSION" if delta_pct > max_frame_regression_pct else "OK"
            if status == "REGRESSION":
                regressions.append(f"phase.{phase_name}.median: {b_val:.3f}ms -> {c_val:.3f}ms (+{delta_pct:.1f}%)")
            rows.append((f"phase:{phase_name} (med)", f"{b_val:.3f} ms", f"{c_val:.3f} ms", f"{delta_pct:+.1f}%", status))

    base_gpu = {item["name"]: item for item in (baseline.get("gpu_zones") or []) if "name" in item}
    curr_gpu = {item["name"]: item for item in (current.get("gpu_zones") or []) if "name" in item}
    for zone_name in sorted(set(base_gpu) & set(curr_gpu)):
        b_mean = float(base_gpu[zone_name].get("mean_ms", 0.0))
        c_mean = float(curr_gpu[zone_name].get("mean_ms", 0.0))
        if b_mean < 0.25:
            continue
        delta_pct = _pct_delta(b_mean, c_mean)
        status = "REGRESSION" if delta_pct > max_gpu_zone_regression_pct else "OK"
        if status == "REGRESSION":
            regressions.append(f"gpu.{zone_name}: {b_mean:.3f}ms -> {c_mean:.3f}ms (+{delta_pct:.1f}%)")
        rows.append((f"gpu:{zone_name}", f"{b_mean:.3f} ms", f"{c_mean:.3f} ms", f"{delta_pct:+.1f}%", status))

    base_vram = _peak_vram_mib(baseline)
    curr_vram = _peak_vram_mib(current)
    if base_vram is not None and curr_vram is not None:
        delta_mib = curr_vram - base_vram
        status = "REGRESSION" if delta_mib > max_vram_regression_mib else "OK"
        if status == "REGRESSION":
            regressions.append(f"vram_peak_mib: {base_vram:.1f} MiB -> {curr_vram:.1f} MiB (+{delta_mib:.1f} MiB)")
        rows.append(("vram_peak_mib", f"{base_vram:.1f} MiB", f"{curr_vram:.1f} MiB", f"{delta_mib:+.1f} MiB", status))

    curr_untracked = current.get("untracked_frees")
    if isinstance(curr_untracked, dict):
        nonzero = {pool: int(count) for pool, count in curr_untracked.items() if int(count) != 0}
        if nonzero:
            regressions.append(f"untracked_frees != 0: {nonzero}")
            rows.append(("untracked_frees", "0", str(nonzero), "fail", "REGRESSION"))
        else:
            rows.append(("untracked_frees", "0", "0", "0", "OK"))

    return {
        "passed": len(regressions) == 0,
        "regressions": regressions,
        "warnings": warnings,
        "rows": rows,
    }


def format_markdown_report(result: dict, baseline_label: str, current_label: str) -> str:
    lines = [
        "# Comparacao de Performance",
        "",
        f"- Baseline: `{baseline_label}`",
        f"- Atual: `{current_label}`",
        f"- Resultado: **{'APROVADO' if result['passed'] else 'REGRESSAO'}**",
        "",
    ]
    for warning in result["warnings"]:
        lines.append(f"> AVISO: {warning}")
    if result["warnings"]:
        lines.append("")
    lines.append("| metrica | baseline | atual | delta | status |")
    lines.append("| :--- | ---: | ---: | ---: | :--- |")
    for metric, base_str, curr_str, delta_str, status in result["rows"]:
        lines.append(f"| {metric} | {base_str} | {curr_str} | {delta_str} | {status} |")
    if result["regressions"]:
        lines.append("")
        lines.append("## Regressoes Detectadas")
        for item in result["regressions"]:
            lines.append(f"- {item}")
    lines.append("")
    return "\n".join(lines)


def main(raw_arguments=None):
    parser = argparse.ArgumentParser(description="Compara metrics.json / bench_summary.json e detecta regressoes.")
    parser.add_argument("baseline", help="Arquivo JSON baseline")
    parser.add_argument("current", help="Arquivo JSON atual")
    parser.add_argument("--max-frame-regression-pct", type=float, default=5.0)
    parser.add_argument("--max-p95-regression-pct", type=float, default=8.0)
    parser.add_argument("--max-gpu-zone-regression-pct", type=float, default=10.0)
    parser.add_argument("--max-vram-regression-mib", type=float, default=32.0)
    parser.add_argument("--json-out", default="")
    arguments = parser.parse_args(raw_arguments)

    baseline_path = Path(arguments.baseline)
    current_path = Path(arguments.current)
    baseline = json.loads(baseline_path.read_text(encoding="utf-8"))
    current = json.loads(current_path.read_text(encoding="utf-8"))

    result = compare_metrics(
        baseline,
        current,
        max_frame_regression_pct=arguments.max_frame_regression_pct,
        max_p95_regression_pct=arguments.max_p95_regression_pct,
        max_gpu_zone_regression_pct=arguments.max_gpu_zone_regression_pct,
        max_vram_regression_mib=arguments.max_vram_regression_mib,
    )
    if arguments.json_out:
        Path(arguments.json_out).write_text(json.dumps(result, indent=2), encoding="utf-8")
    print(format_markdown_report(result, str(baseline_path), str(current_path)))
    return 0 if result["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
