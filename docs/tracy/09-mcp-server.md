> Manual sections: 3.16 (3.16.1–3.16.6) (pp. 64–67) | Back to [INDEX.md](./INDEX.md)

# Tracy MCP Server (Agentic Analysis)

Tracy includes an optional **Model Context Protocol (MCP)** server (`extra/mcp/tracy_mcp.py`) running as a Python sidecar process so AI coding assistants can load `.tracy` captures, execute analysis queries via `Worker` Python bindings, and compare builds (e.g., A/B optimization validation). It does **not** depend on Tracy Assist ([14-tracy-assist.md](./14-tracy-assist.md)).

---

## 3.16.1 Building

Enable `TRACY_CLIENT_PYTHON` to build both the Client and Server Python bindings:

```sh
cmake -B build -DTRACY_CLIENT_PYTHON=ON
cmake --build build --config Release
```

---

## 3.16.2 Running

```sh
pip install mcp
python extra/mcp/tracy_mcp.py
```

Environment variables:

```sh
PYTHONPATH=/path/to/tracy/build/python/Release
TRACY_CAPTURES_DIR=/path/to/captures   # enables list_captures
TRACY_MCP_PORT=47380                   # optional; default 47380
TRACY_MCP_TRANSPORT=streamable-http    # optional; streamable-http or sse
```

---

## 3.16.3 Integrating with an AI Assistant

Runs as a **singleton** on Streamable HTTP (`http://127.0.0.1:47380/mcp` by default; writes URL to `extra/mcp/tracy_mcp.port`). Only one process loads `TracyServerBindings`; subsequent launches exit immediately if the port is already bound. Set `TRACY_MCP_TRANSPORT=sse` for legacy SSE transport.

Example JSON MCP config:

```json
{
  "mcpServers": {
    "tracy": {
      "url": "http://127.0.0.1:47380/mcp"
    }
  }
}
```

---

## 3.16.4 Available Tools

| Tool | Purpose |
| --- | --- |
| `list_captures` | List top-level `*.tracy` files in `TRACY_CAPTURES_DIR`. |
| `list_instances` | List all captures currently loaded in the server. |
| `load_capture` | Load a `.tracy` file by path (optional alias). |
| `connect_instance` | Set the active capture instance for subsequent analysis calls. |
| `live_connect` | Connect to a running Tracy-instrumented app by address and port. |
| `discover_instances` | Scan a port range for running Tracy-instrumented apps. |
| `save_trace` | Snapshot a loaded/live instance to `.tracy` (holds main-thread lock; defaults to `async_mode=True`). |
| `eval` | Run arbitrary Python against the active `Worker` object (`ctx`). Supports `async_mode=True`. |
| `task` | Poll, cancel, or list background tasks started with `async_mode=True`. |

---

## 3.16.5 Worker API (Available via `eval` as `ctx`)

All timestamps and durations are in **nanoseconds**.

### 3.16.5.1 Capture Metadata
- `get_capture_name()` / `get_capture_program()` — Capture name and program string.
- `get_host_info()` — OS, CPU, RAM, and compiler string.
- `get_resolution()` — Timer resolution (ns).
- `get_first_time()` / `get_last_time()` — Trace time span (ns).

### 3.16.5.2 CPU Zones
- `get_all_zone_stats()` — `dict[str, ZoneStats]` keyed by zone name (`min`, `max`, `total`, `avg`, `count`, `sum_sq` in ns; includes nested zones).
- `get_root_zone_stats()` — Aggregates only top-level zones per thread (safe to sum across zones without double-counting).
- `get_thread_zone_stats(thread_id)` — Zone stats for a single thread.
- `get_zone_stats(srcloc_id)` — Stats for a single source location.
- `get_zone_durations(name)` — List of individual durations (ns) for distribution/percentile analysis.
- `get_zone_source_location(name)` — `{"name", "function", "file", "line", "color"}`.

### 3.16.5.3 GPU Zones
- `get_all_gpu_zone_stats()` — `dict[str, GpuZoneStats]`.
- `get_gpu_contexts()` — List of `GpuContextSummary` objects.
- `get_gpu_zone_durations(name)` — Individual GPU zone durations (ns).

### 3.16.5.4 Frames
- `get_frame_times()` — Per-frame durations (ns) for the default frame set.
- `get_frame_times_named(name)` — Per-frame durations (ns) for a named frame set.
- `get_frame_boundaries()` — List of `(start_ns, end_ns)` tuples per frame.
- `get_frame_count()` — Frame count for the default frame set.

### 3.16.5.5 Threads, Messages, Plots, Memory, Locks & Symbols
- `get_threads()` — List of `ThreadData` (`id`, `count`, `is_fiber`).
- `get_messages()` — List of `MessageInfo` (`time`, `text`, `color`, `thread`).
- `get_plots()` — List of `PlotSummary` (`name`, `type`, `min`, `max`, `sum`, `avg`, `count`).
- `get_plot_samples(name, start_ns, end_ns, max_samples)` — Decimated list of `(time, value)` pairs.
- `get_plot_window_stats(name, start_ns, end_ns)` — `PlotSummary` over a specific time window.
- `get_memory_events()` — Raw allocation events (pointer, size, alloc/free times, callstack index).
- `get_locks()` — List of `LockSummary` objects; use `get_lock_wait_stats()` for contention analysis.
- `get_symbol_stats()` — Callstack-sample hit counts per symbol (sort by `excl` to find hot functions).
- `get_callstack_frames(callstack_idx)` — List of `{"name", "file", "line", "addr"}` frames.

---

## 3.16.6 Loading a Capture

Opening a `.tracy` file in the Tracy GUI does **not** load it into the MCP server. Always call `load_capture` with the full file path (or `list_captures` first if `TRACY_CAPTURES_DIR` is set).
