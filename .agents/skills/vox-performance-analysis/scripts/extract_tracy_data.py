import argparse
import csv
import json
import math
import os
import re
import shutil
import statistics
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

EXECUTABLE_SUFFIX = ".exe" if os.name == "nt" else ""

REPLAY_PHASES = [
    ("warmup_streaming", 0.0, 5.0),
    ("look_around", 5.0, 10.0),
    ("walk_sprint", 10.0, 16.5),
    ("block_edits", 16.5, 22.0),
    ("distant_teleport", 22.0, 35.0),
]

UNTRACKED_FREES_PATTERN = re.compile(
    r"untracked_frees[^\n]*?ram=(\d+)\s+vram=(\d+)\s+vram_blocks=(\d+)",
    re.IGNORECASE,
)

GEOMETRY_ASSEMBLY_PREFIXES = ("Expand",)
GEOMETRY_DRAW_PREFIXES = ("DrawMesh", "DrawFluid", "DrawTranslucent")


def parse_finite_float(raw_value, default=0.0):
    if raw_value is None:
        return default
    text = str(raw_value).strip().lower()
    if not text or "nan" in text or text in {"inf", "+inf", "-inf", "infinity", "-infinity"}:
        return default
    try:
        value = float(text)
    except ValueError:
        return default
    return value if math.isfinite(value) else default


def resolve_csvexport_executable(explicit_path):
    if explicit_path:
        candidate = Path(explicit_path)
        if candidate.is_file():
            return str(candidate)
        raise FileNotFoundError(f"tracy-csvexport nao encontrado em {explicit_path}")

    binary_name = f"tracy-csvexport{EXECUTABLE_SUFFIX}"
    script_directory = Path(__file__).resolve().parent
    workspace_root = script_directory.parent.parent.parent.parent
    workspace_candidate = workspace_root / "tools" / "tracy" / binary_name
    if workspace_candidate.is_file():
        return str(workspace_candidate)

    plugin_candidate = (
        Path.home()
        / ".gemini"
        / "config"
        / "plugins"
        / "tracy-profiler"
        / "skills"
        / "tracy-profiling"
        / "scripts"
        / binary_name
    )
    if plugin_candidate.is_file():
        return str(plugin_candidate)

    path_candidate = shutil.which("tracy-csvexport") or shutil.which(binary_name)
    if path_candidate:
        return path_candidate

    raise FileNotFoundError(f"{binary_name} nao encontrado em tools/tracy, plugin tracy-profiling ou PATH")


def run_csvexport(executable, flags, trace_path, output_csv_path):
    command = [executable, *flags, str(trace_path)]
    completed = subprocess.run(
        command,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    if completed.returncode != 0 and not completed.stdout.strip():
        raise RuntimeError(
            f"Falha ao executar {' '.join(command)} (codigo {completed.returncode}): {completed.stderr.strip()}"
        )
    output_csv_path.write_text(completed.stdout, encoding="utf-8")


def compute_percentile(sorted_values, fraction):
    if not sorted_values:
        return 0.0
    if len(sorted_values) == 1:
        return sorted_values[0]
    position = (len(sorted_values) - 1) * fraction
    lower_index = int(math.floor(position))
    upper_index = int(math.ceil(position))
    if lower_index == upper_index:
        return sorted_values[lower_index]
    weight = position - lower_index
    return sorted_values[lower_index] * (1.0 - weight) + sorted_values[upper_index] * weight


def compute_distribution_metrics(values):
    clean_values = [value for value in values if math.isfinite(value)]
    if not clean_values:
        return None
    sorted_values = sorted(clean_values)
    count = len(sorted_values)
    mean_value = statistics.fmean(sorted_values)
    median_value = statistics.median(sorted_values)
    standard_deviation = statistics.stdev(sorted_values) if count > 1 else 0.0
    coefficient_of_variation = (standard_deviation / mean_value * 100.0) if mean_value > 0.0 else 0.0
    return {
        "count": count,
        "total": sum(sorted_values),
        "mean": mean_value,
        "median": median_value,
        "min": sorted_values[0],
        "p75": compute_percentile(sorted_values, 0.75),
        "p90": compute_percentile(sorted_values, 0.90),
        "p95": compute_percentile(sorted_values, 0.95),
        "p99": compute_percentile(sorted_values, 0.99),
        "p99_9": compute_percentile(sorted_values, 0.999),
        "max": sorted_values[-1],
        "std": standard_deviation,
        "cv_perc": coefficient_of_variation,
    }


def load_frame_events(frames_csv_path):
    frame_events = []
    if not frames_csv_path.is_file():
        return frame_events
    with frames_csv_path.open("r", encoding="utf-8", errors="replace", newline="") as handle:
        reader = csv.DictReader(handle)
        for row in reader:
            if row.get("name") != "frame":
                continue
            start_text = row.get("ns_since_start", "")
            duration_text = row.get("exec_time_ns", "")
            if not start_text or not duration_text:
                continue
            start_nanoseconds = int(parse_finite_float(start_text, 0.0))
            duration_nanoseconds = int(parse_finite_float(duration_text, 0.0))
            frame_events.append((start_nanoseconds, duration_nanoseconds))
    frame_events.sort(key=lambda item: item[0])
    return frame_events


def load_gpu_events(gpu_csv_path):
    gpu_events = []
    if not gpu_csv_path.is_file():
        return gpu_events
    with gpu_csv_path.open("r", encoding="utf-8", errors="replace", newline="") as handle:
        reader = csv.DictReader(handle)
        for row in reader:
            zone_name = (row.get("name") or "").strip()
            start_text = row.get("Time from start of program", "")
            duration_text = row.get("GPU execution time", "")
            if not zone_name or not start_text or not duration_text:
                continue
            start_nanoseconds = int(parse_finite_float(start_text, 0.0))
            duration_nanoseconds = int(parse_finite_float(duration_text, 0.0))
            gpu_events.append((zone_name, start_nanoseconds, duration_nanoseconds))
    return gpu_events


def load_aggregated_zones(zones_csv_path):
    rows = []
    if not zones_csv_path.is_file():
        return rows
    with zones_csv_path.open("r", encoding="utf-8", errors="replace", newline="") as handle:
        reader = csv.DictReader(handle)
        for row in reader:
            zone_name = (row.get("name") or "").strip()
            if not zone_name:
                continue
            rows.append(
                {
                    "name": zone_name,
                    "src_file": row.get("src_file", ""),
                    "src_line": row.get("src_line", ""),
                    "total_ns": parse_finite_float(row.get("total_ns")),
                    "total_perc": parse_finite_float(row.get("total_perc")),
                    "counts": int(parse_finite_float(row.get("counts"))),
                    "mean_ns": parse_finite_float(row.get("mean_ns")),
                    "min_ns": parse_finite_float(row.get("min_ns")),
                    "max_ns": parse_finite_float(row.get("max_ns")),
                    "std_ns": parse_finite_float(row.get("std_ns")),
                }
            )
    rows.sort(key=lambda item: item["total_ns"], reverse=True)
    return rows


def load_plot_samples(plots_csv_path):
    grouped = defaultdict(list)
    if not plots_csv_path.is_file():
        return grouped
    with plots_csv_path.open("r", encoding="utf-8", errors="replace", newline="") as handle:
        reader = csv.DictReader(handle)
        for row in reader:
            raw_value = (row.get("value") or "").strip()
            if not raw_value:
                continue
            plot_name = (row.get("name") or "").strip()
            if not plot_name:
                continue
            numeric_value = parse_finite_float(raw_value, float("nan"))
            if not math.isfinite(numeric_value):
                continue
            grouped[plot_name].append(numeric_value)
    return grouped


def load_messages(messages_csv_path):
    messages = []
    if not messages_csv_path.is_file():
        return messages
    with messages_csv_path.open("r", encoding="utf-8", errors="replace", newline="") as handle:
        reader = csv.DictReader(handle)
        if not reader.fieldnames:
            return messages
        for row in reader:
            time_text = (
                row.get("ns_since_start")
                or row.get("Time from start of program")
                or row.get("time_ns")
                or ""
            )
            message_text = (row.get("message") or row.get("text") or row.get("Message") or "").strip()
            if not message_text:
                continue
            messages.append((int(parse_finite_float(time_text, 0.0)), message_text))
    return messages


def detect_phase_windows_from_messages(messages, frame_events):
    if not frame_events:
        return REPLAY_PHASES
    origin_nanoseconds = frame_events[0][0]
    markers = []
    for timestamp_ns, text in messages:
        if text.startswith("phase:"):
            phase_name = text[len("phase:") :].strip()
            if phase_name:
                offset_seconds = max(0.0, (timestamp_ns - origin_nanoseconds) / 1_000_000_000.0)
                markers.append((phase_name, offset_seconds))
    if len(markers) < 2:
        return REPLAY_PHASES
    markers.sort(key=lambda item: item[1])
    total_span = (frame_events[-1][0] + frame_events[-1][1] - origin_nanoseconds) / 1_000_000_000.0
    windows = []
    for index, (phase_name, start_seconds) in enumerate(markers):
        end_seconds = markers[index + 1][1] if index + 1 < len(markers) else max(start_seconds + 0.001, total_span + 1.0)
        windows.append((phase_name, start_seconds, end_seconds))
    return windows


def load_capture_metadata(trace_path):
    meta_path = Path(f"{trace_path}.meta.json")
    if not meta_path.is_file():
        return {}
    try:
        return json.loads(meta_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return {}


def load_untracked_frees_from_log(trace_path):
    log_path = trace_path.parent.parent / "log.txt"
    if not log_path.is_file():
        return None
    try:
        content = log_path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None
    matches = UNTRACKED_FREES_PATTERN.findall(content)
    if not matches:
        return None
    ram, vram, vram_blocks = matches[-1]
    return {
        "ram": int(ram),
        "vram": int(vram),
        "vram_blocks": int(vram_blocks),
    }


def summarize_frame_list(frame_events):
    if not frame_events:
        return None
    durations_milliseconds = [duration / 1_000_000.0 for _, duration in frame_events]
    metrics = compute_distribution_metrics(durations_milliseconds)
    span_seconds = (frame_events[-1][0] + frame_events[-1][1] - frame_events[0][0]) / 1_000_000_000.0
    if span_seconds <= 0.0:
        span_seconds = metrics["total"] / 1000.0
    over_60_fps_count = sum(1 for value in durations_milliseconds if value > 16.67)
    over_30_fps_count = sum(1 for value in durations_milliseconds if value > 33.33)
    metrics["span_s"] = span_seconds
    metrics["pct_over_16_67ms"] = over_60_fps_count / len(durations_milliseconds) * 100.0
    metrics["pct_over_33_33ms"] = over_30_fps_count / len(durations_milliseconds) * 100.0
    metrics["fps_median"] = (1000.0 / metrics["median"]) if metrics["median"] > 0.0 else 0.0
    return metrics


def summarize_gpu_events(gpu_events):
    grouped = defaultdict(list)
    for zone_name, _, duration_nanoseconds in gpu_events:
        grouped[zone_name].append(duration_nanoseconds / 1_000_000.0)
    summary = []
    for zone_name, durations_milliseconds in grouped.items():
        metrics = compute_distribution_metrics(durations_milliseconds)
        if metrics is None:
            continue
        summary.append(
            {
                "name": zone_name,
                "count": metrics["count"],
                "total_ms": metrics["total"],
                "mean_ms": metrics["mean"],
                "median_ms": metrics["median"],
                "p95_ms": metrics["p95"],
                "max_ms": metrics["max"],
            }
        )
    summary.sort(key=lambda item: item["total_ms"], reverse=True)
    return summary


def summarize_geometry(gpu_summary, frame_count):
    def milliseconds_per_frame(prefixes):
        total = sum(item["total_ms"] for item in gpu_summary if item["name"].startswith(prefixes))
        return total / frame_count if frame_count else 0.0

    assembled = any(item["name"].startswith(GEOMETRY_ASSEMBLY_PREFIXES) for item in gpu_summary)
    drawn = any(item["name"].startswith(GEOMETRY_DRAW_PREFIXES) for item in gpu_summary)
    if not assembled and not drawn:
        return None
    assembly = milliseconds_per_frame(GEOMETRY_ASSEMBLY_PREFIXES)
    draw = milliseconds_per_frame(GEOMETRY_DRAW_PREFIXES)
    return {
        "pipeline": "compute" if assembled else "mesh_shader",
        "assembly_ms_per_frame": assembly,
        "draw_ms_per_frame": draw,
        "total_ms_per_frame": assembly + draw,
    }


def format_phase_gpu_top(gpu_summary, limit=4):
    if not gpu_summary:
        return "-"
    parts = [
        f"{item['name']}={item['mean_ms']:.2f}ms (max {item['max_ms']:.2f}ms, n={item['count']})"
        for item in gpu_summary[:limit]
    ]
    return "; ".join(parts)


def build_metrics_payload(
    trace_path,
    frame_events,
    gpu_events,
    self_zones,
    inclusive_zones,
    plot_samples,
    phase_windows,
    metadata,
    untracked_frees,
    top_count,
):
    global_frames = summarize_frame_list(frame_events)
    global_gpu_summary = summarize_gpu_events(gpu_events)
    phases = {}
    if frame_events:
        origin_nanoseconds = frame_events[0][0]
        for phase_name, start_seconds, end_seconds in phase_windows:
            phase_frames = [
                (start_ns, dur_ns)
                for start_ns, dur_ns in frame_events
                if start_seconds <= (start_ns - origin_nanoseconds) / 1_000_000_000.0 < end_seconds
            ]
            phase_gpu = [
                (zone_name, start_ns, dur_ns)
                for zone_name, start_ns, dur_ns in gpu_events
                if start_seconds <= (start_ns - origin_nanoseconds) / 1_000_000_000.0 < end_seconds
            ]
            phases[phase_name] = {
                "window_s": [round(start_seconds, 3), round(end_seconds, 3)],
                "frames": summarize_frame_list(phase_frames),
                "top_gpu_zones": summarize_gpu_events(phase_gpu)[:6],
            }

    plots_summary = {}
    vram_by_stage = {}
    for plot_name in sorted(plot_samples):
        metrics = compute_distribution_metrics(plot_samples[plot_name])
        if metrics is None:
            continue
        plots_summary[plot_name] = {
            "count": metrics["count"],
            "min": metrics["min"],
            "median": metrics["median"],
            "p95": metrics["p95"],
            "max": metrics["max"],
        }
        if plot_name.startswith("VRAM/Stage/"):
            stage_name = plot_name[len("VRAM/Stage/") :]
            vram_by_stage[stage_name] = {
                "median_mib": metrics["median"],
                "max_mib": metrics["max"],
            }

    return {
        "schema_version": 1,
        "source": "tracy",
        "trace_name": trace_path.name,
        "meta": metadata,
        "global_frames": global_frames,
        "phases": phases,
        "top_cpu_self": self_zones[:top_count],
        "top_cpu_inclusive": inclusive_zones[:top_count],
        "gpu_zones": global_gpu_summary,
        "geometry": summarize_geometry(global_gpu_summary, len(frame_events)),
        "plots": plots_summary,
        "vram_by_stage": vram_by_stage,
        "untracked_frees": untracked_frees,
    }


def build_markdown_summary(
    trace_path,
    output_directory,
    metrics_payload,
    frame_events,
    gpu_events,
    self_zones,
    inclusive_zones,
    plot_samples,
    messages,
    phase_windows,
    top_count,
):
    lines = []
    lines.append(f"# Resumo Tracy: {trace_path.name}")
    lines.append("")
    lines.append(f"- Trace: `{trace_path}`")
    lines.append(f"- CSVs exportados: `{output_directory}`")
    lines.append(f"- Frames (`frame` CPU): {len(frame_events)}")
    lines.append(f"- Zonas GPU coletadas: {len(gpu_events)}")
    lines.append(f"- Plots distintos: {len(plot_samples)}")
    lines.append(f"- Mensagens: {len(messages)}")
    if metrics_payload.get("meta", {}).get("thermal_throttle_warning"):
        lines.append("- **AVISO**: Possivel *thermal throttling* detectado via `nvidia-smi`.")
    lines.append("")

    global_frames = metrics_payload.get("global_frames")
    lines.append("## 1. Frame Pacing Global")
    lines.append("")
    if global_frames:
        lines.append(
            "| frames | span_s | fps_med | mean_ms | median_ms | p75_ms | p90_ms | p95_ms | p99_ms | p99_9_ms | max_ms | cv_perc | >16.67ms (%) | >33.33ms (%) |"
        )
        lines.append(
            "| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
        )
        lines.append(
            f"| {global_frames['count']} | {global_frames['span_s']:.2f} | {global_frames['fps_median']:.1f} | "
            f"{global_frames['mean']:.3f} | {global_frames['median']:.3f} | {global_frames['p75']:.3f} | "
            f"{global_frames['p90']:.3f} | {global_frames['p95']:.3f} | {global_frames['p99']:.3f} | "
            f"{global_frames['p99_9']:.3f} | {global_frames['max']:.3f} | {global_frames['cv_perc']:.1f} | "
            f"{global_frames['pct_over_16_67ms']:.2f} | {global_frames['pct_over_33_33ms']:.2f} |"
        )
    else:
        lines.append("Nenhum evento da zone `frame` encontrado.")
    lines.append("")

    lines.append("## 2. Desempenho por Fase do Replay")
    lines.append("")
    if frame_events:
        lines.append(
            "| fase | janela (s) | frames | mean_ms | median_ms | p95_ms | p99_ms | max_ms | >16.67ms (%) | >33.33ms (%) | top GPU zones |"
        )
        lines.append(
            "| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :--- |"
        )
        for phase_name, start_seconds, end_seconds in phase_windows:
            phase_data = metrics_payload["phases"].get(phase_name, {})
            phase_frame_stats = phase_data.get("frames")
            phase_gpu_summary = phase_data.get("top_gpu_zones", [])
            if phase_frame_stats:
                lines.append(
                    f"| {phase_name} | [{start_seconds:.1f}, {end_seconds:.1f}) | {phase_frame_stats['count']} | "
                    f"{phase_frame_stats['mean']:.3f} | {phase_frame_stats['median']:.3f} | "
                    f"{phase_frame_stats['p95']:.3f} | {phase_frame_stats['p99']:.3f} | "
                    f"{phase_frame_stats['max']:.3f} | {phase_frame_stats['pct_over_16_67ms']:.2f} | "
                    f"{phase_frame_stats['pct_over_33_33ms']:.2f} | {format_phase_gpu_top(phase_gpu_summary)} |"
                )
            else:
                lines.append(
                    f"| {phase_name} | [{start_seconds:.1f}, {end_seconds:.1f}) | 0 | - | - | - | - | - | - | - | {format_phase_gpu_top(phase_gpu_summary)} |"
                )
    else:
        lines.append("Impossivel alinhar fases sem eventos `frame`.")
    lines.append("")

    lines.append(f"## 3. Top {top_count} CPU Zones (Self / Exclusive)")
    lines.append("")
    if self_zones:
        lines.append("| zone | arquivo:linha | total_ms | total_% | counts | mean_ms | max_ms | std_ms |")
        lines.append("| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: |")
        for item in self_zones[:top_count]:
            location = f"{Path(item['src_file']).name}:{item['src_line']}"
            lines.append(
                f"| {item['name']} | {location} | {item['total_ns'] / 1e6:.2f} | {item['total_perc']:.2f} | "
                f"{item['counts']} | {item['mean_ns'] / 1e6:.4f} | {item['max_ns'] / 1e6:.3f} | {item['std_ns'] / 1e6:.4f} |"
            )
    else:
        lines.append("Nenhuma zone self exportada.")
    lines.append("")

    lines.append(f"## 4. Top {top_count} CPU Zones (Inclusive)")
    lines.append("")
    if inclusive_zones:
        lines.append("| zone | arquivo:linha | total_ms | total_% | counts | mean_ms | max_ms | std_ms |")
        lines.append("| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: |")
        for item in inclusive_zones[:top_count]:
            location = f"{Path(item['src_file']).name}:{item['src_line']}"
            lines.append(
                f"| {item['name']} | {location} | {item['total_ns'] / 1e6:.2f} | {item['total_perc']:.2f} | "
                f"{item['counts']} | {item['mean_ns'] / 1e6:.4f} | {item['max_ns'] / 1e6:.3f} | {item['std_ns'] / 1e6:.4f} |"
            )
    else:
        lines.append("Nenhuma zone inclusive exportada.")
    lines.append("")

    global_gpu_summary = metrics_payload.get("gpu_zones", [])
    lines.append("## 5. Zonas GPU (Globais)")
    lines.append("")
    if global_gpu_summary:
        lines.append("| zone | counts | total_ms | mean_ms | median_ms | p95_ms | max_ms |")
        lines.append("| :--- | ---: | ---: | ---: | ---: | ---: | ---: |")
        for item in global_gpu_summary:
            lines.append(
                f"| {item['name']} | {item['count']} | {item['total_ms']:.2f} | {item['mean_ms']:.3f} | "
                f"{item['median_ms']:.3f} | {item['p95_ms']:.3f} | {item['max_ms']:.3f} |"
            )
    else:
        lines.append("Nenhuma zone GPU exportada.")
    lines.append("")
    geometry = metrics_payload.get("geometry")
    if geometry:
        lines.append(
            f"- **Geometria** (`{geometry['pipeline']}`): montagem {geometry['assembly_ms_per_frame']:.3f} ms, "
            f"desenho {geometry['draw_ms_per_frame']:.3f} ms, soma {geometry['total_ms_per_frame']:.3f} ms por quadro."
        )
        lines.append("")

    lines.append("## 6. Plots Tracy")
    lines.append("")
    plots_summary = metrics_payload.get("plots", {})
    if plots_summary:
        lines.append("| plot | count | min | median | p95 | max |")
        lines.append("| :--- | ---: | ---: | ---: | ---: | ---: |")
        for plot_name in sorted(plots_summary):
            item = plots_summary[plot_name]
            lines.append(
                f"| {plot_name} | {item['count']} | {item['min']:.2f} | {item['median']:.2f} | "
                f"{item['p95']:.2f} | {item['max']:.2f} |"
            )
    else:
        lines.append("Nenhum plot exportado.")
    lines.append("")

    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description="Exporta CSVs, metrics.json e summary.md de um arquivo .tracy.")
    parser.add_argument("trace_path", help="Caminho do arquivo .tracy")
    parser.add_argument("--out-dir", default="", help="Diretorio de saida dos CSVs, metrics.json e summary.md")
    parser.add_argument("--csvexport", default="", help="Caminho explicito para tracy-csvexport.exe")
    parser.add_argument("--top", type=int, default=15, help="Quantidade de zones no ranking")
    arguments = parser.parse_args()

    trace_path = Path(arguments.trace_path).resolve()
    if not trace_path.is_file():
        print(f"ERRO: arquivo .tracy nao encontrado: {trace_path}", file=sys.stderr)
        return 1

    output_directory = (
        Path(arguments.out_dir).resolve()
        if arguments.out_dir
        else trace_path.parent / f"{trace_path.stem}_exports"
    )
    output_directory.mkdir(parents=True, exist_ok=True)

    csvexport_executable = resolve_csvexport_executable(arguments.csvexport)

    exports = [
        ("zones_inclusive.csv", []),
        ("zones_self.csv", ["-e"]),
        ("frames_unwrapped.csv", ["-u", "-f", "frame"]),
        ("gpu_zones_unwrapped.csv", ["-g", "-u"]),
        ("plots_unwrapped.csv", ["-p", "-u"]),
        ("messages.csv", ["-m"]),
    ]

    for filename, flags in exports:
        run_csvexport(csvexport_executable, flags, trace_path, output_directory / filename)

    frame_events = load_frame_events(output_directory / "frames_unwrapped.csv")
    gpu_events = load_gpu_events(output_directory / "gpu_zones_unwrapped.csv")
    self_zones = load_aggregated_zones(output_directory / "zones_self.csv")
    inclusive_zones = load_aggregated_zones(output_directory / "zones_inclusive.csv")
    plot_samples = load_plot_samples(output_directory / "plots_unwrapped.csv")
    messages = load_messages(output_directory / "messages.csv")
    phase_windows = detect_phase_windows_from_messages(messages, frame_events)
    metadata = load_capture_metadata(trace_path)
    untracked_frees = load_untracked_frees_from_log(trace_path)

    metrics_payload = build_metrics_payload(
        trace_path=trace_path,
        frame_events=frame_events,
        gpu_events=gpu_events,
        self_zones=self_zones,
        inclusive_zones=inclusive_zones,
        plot_samples=plot_samples,
        phase_windows=phase_windows,
        metadata=metadata,
        untracked_frees=untracked_frees,
        top_count=arguments.top,
    )

    metrics_path = output_directory / "metrics.json"
    metrics_path.write_text(json.dumps(metrics_payload, indent=2), encoding="utf-8")

    markdown_summary = build_markdown_summary(
        trace_path=trace_path,
        output_directory=output_directory,
        metrics_payload=metrics_payload,
        frame_events=frame_events,
        gpu_events=gpu_events,
        self_zones=self_zones,
        inclusive_zones=inclusive_zones,
        plot_samples=plot_samples,
        messages=messages,
        phase_windows=phase_windows,
        top_count=arguments.top,
    )

    summary_path = output_directory / "summary.md"
    summary_path.write_text(markdown_summary, encoding="utf-8")
    print(markdown_summary)
    return 0


if __name__ == "__main__":
    sys.exit(main())
