> Manual sections: Chapter 4 (4.1–4.10) (pp. 77–87) | Back to [INDEX.md](./INDEX.md)

# Capturing Data, CLI Utilities & Trace Maintenance

## 4.1 Command Line Capture (`tracy-capture`)

Headless CLI utility in the `capture/` directory:

- `-o output.tracy`: output trace file path (**required**).
- `-a address`: client IP or hostname (defaults to `localhost`).
- `-p port`: network port (optional).
- `-f`: force overwrite if output file exists.
- `-s seconds`: capture duration before auto-disconnect (optional).
- `-m memlimit`: memory limit as percentage of total system RAM (may exceed 100% to allow swap; disconnects if exceeded; disabled by default).

Example output:

```text
% ./tracy-capture -a 127.0.0.1 -o trace
Connecting to 127.0.0.1:8086...
Timer resolution: 3 ns
1.33 Mbps / 40.4% = 3.29 Mbps | Net: 64.42 MB | Mem: 283.03 MB | Time: 10.6 s
```

Displays: calibrated client timer resolution, compressed network rate / compression ratio = uncompressed data rate, transferred bytes, server RAM usage, and trace duration. Press `Ctrl+C` to disconnect and write the trace (or use `-s`).

---

## 4.2 Multi-Client Capture Daemon (`tracy-capture-daemon`)

Listens for UDP broadcast announcements and captures multiple clients simultaneously into separate files (`<program>_<ip>_<port>.tracy`, appending `_1`, `_2` on reconnects):

- `-o, --output <dir>`: output directory (**required**, created if missing; directory is locked while daemon runs).
- `-p, --port <port>`: UDP listen port (default `8086`).
- `-m, --memory <limit>`: per-client RAM limit (% of system memory).
- `--filter-name <pattern>`: capture only matching program names.
- `--filter-port <port>`: capture only clients on the specified data port.

Press `Ctrl+C` to gracefully stop discovery and flush all active traces.

---

## 4.3 External Monitoring (`tracy-monitor`)

Profiles unmodified third-party binaries, system services, or unsupported languages on **Linux (`x86-64` and `ARM64`)** from outside the process using the same sampling mechanism as the client ([06-callstacks-and-system-tracing.md](./06-callstacks-and-system-tracing.md#3185-call-stack-sampling)):

- Launch from start (`Ctrl+C` stops both monitor and app):
  ```sh
  tracy-monitor ./my_program arg1 arg2
  ```
- Attach to running PID or process name (truncated to 15 chars; target stays running on exit):
  ```sh
  tracy-monitor -p 12345
  tracy-monitor -n my_program
  ```

Options:
- `--hz N`: sampling frequency in Hz (default `10000`, range `1–1000000`).
- `--port N`: port on which monitor serves profiler connections (default `8086`).
- `-o, --output FILE`: save trace directly to file on exit (monitor acts as server; GUI cannot connect simultaneously).
- `-f, --force`: overwrite existing output file.
- Supports `TRACY_ON_DEMAND` build option (samples recorded only while profiler is connected).

Captures sampled call stacks (with inline frames if symbols exist; `-fno-omit-frame-pointer` recommended), machine code for disassembly, CPU usage, and (with privileges) kernel frames, context switches, wait stacks, per-thread CPU time, RAPL power plots, and hardware Vsync.

---

## 4.4 Merging Trace Files (`tracy-merge`)

Combines multiple traces (e.g., from `tracy-capture-daemon` for a multi-process app) into one `.tracy` file:

```sh
tracy-merge -o merged.tracy trace1.tracy trace2.tracy trace3.tracy
```

Flags: `-o, --output <file>` (required), `-f, --force`, `-h, --help`. Thread names are prefixed with process name (and `[PID]` on collision).

> [!WARNING]
> **Merge limitations**:
> - **No clock synchronization**: only valid for traces captured simultaneously on the same machine.
> - Uses the Import API, so only **zones, messages, and plots** are preserved. **Lost data**: GPU zones, memory allocations, call stacks, lock events, context switches, and frame images.
> - All plots become `Number` format.

---

## 4.5 Interactive Profiling (`tracy-profiler`)

The welcome dialog provides links (User manual, Web/Feature videos, Chat, Sponsor), the **About/Settings** wrench button, **Address entry** (`ip:port`) with history dropdown (hover + `Del` to remove entries), **Connect**, **Open saved trace**, and **Discovered clients** (IPv4 local broadcast domain) with live **Filter** (address/port/name; incompatible versions grayed out).

Shortcut while connected: `Ctrl+Shift+Alt+R` discards current trace and reconnects to the same address.

### 4.5.1 About Window & Global Settings

Displays version and Git SHA. Expand **Global settings**:
- **Threaded rendering**: multithreaded UI data traversal (faster UI, higher profiler CPU usage).
- **Reduce render rate when focus is lost**: throttles UI to 20 FPS when unfocused.
- **Target FPS**: default target FPS for Frame time graph ([11-gui-timeline-and-options.md](./11-gui-timeline-and-options.md#522-frame-time-graph)).
- **Zone colors** / **Zone name shortening**: defaults for new traces.
- **Scroll multipliers**: horizontal/vertical timeline scroll sensitivity.
- **Memory limit**: stop recording if profiler RAM exceeds % of total system RAM (uncapped for swap).
- **Enable achievements**: toggles gamified tutorial icon (★) in bottom-right corner.
- **Save UI scale**: persists manual display scale across sessions.
- **Enable Tracy Assist**: enables local LLM assistant ([14-tracy-assist.md](./14-tracy-assist.md)).

### 4.5.2 Achievements
Gamified tutorial list unlocked via the bottom-right ★ button when enabled.

### 4.5.3 Connection Information Pop-up
Accessible during live capture via the **Connection** button:
- Shows bandwidth graph, compression ratio, uncompressed rate, total transferred MB, FPS, frame time, last frame image thumbnail, and interactive **Trace parameters** ([04-markup-core.md](./04-markup-core.md#319-trace-parameters)).
- **Query backlog** (`held_back + in_flight`): real-time performance/completeness may lag until both drain to zero. Red circle = connected; gray = disconnected.
- **Save trace...**: saves current data (note: if saved while live capture is still running, in-flight data may be missing).
- **Stop**: stops new events and waits for pending queries before disconnecting.
- **Discard**: drops current trace.

### 4.5.4 Automatic Loading / Connecting & 4.5.5 Web URL Loading
- CLI args for `tracy-profiler`: pass `<file.tracy>` to open immediately, `-a <address>` to auto-connect, `-p <port>` to set connection/discovery port.
- Web demo URL loading: `https://tracy.nereid.pl/?t=https://example.com/capture.tracy` (requires `Access-Control-Allow-Origin` header; HTTPS for internet URLs, HTTP allowed on LAN; limited by browser RAM).

---

## 4.6 Connection Speed & 4.7 Memory Usage

- Typical bandwidth: **1–100 Mbps** (extreme i7-8700K stress test peaked at **950 Mbps**, 27M zones/s consuming 1 GB RAM/s).
- **All captured data stays in RAM** until saved to disk. Keep instrumentation moderate, limit capture duration, or use `TRACY_ON_DEMAND` ([02-client-setup-and-build-options.md](./02-client-setup-and-build-options.md#216-on-demand-profiling)) to avoid exhausting RAM.

---

## 4.8 Trace Versioning & Archival (`tracy-update`)

Upgrades older `.tracy` files to the current format and recompresses/strips data:

```sh
./tracy-update old.tracy new.tracy
```
*(Loads the entire trace into RAM during conversion.)*

### 4.8.1 Archival Compression Modes
- `-4`: LZ4 (fast save/load)
- `-h`: LZ4 HC
- `-e`: LZ4 extreme
- `-z <level>`: Zstandard (`1–22`, directly loadable by Tracy; recommended for archival)

**Table 9: Compression results for an example trace** (Ryzen 9 3900X)

| Mode | Size | Ratio | Save time | Load time |
| --- | ---: | ---: | ---: | ---: |
| `lz4` | 162.48 MB | 17.19% | 1.91 s | 470 ms |
| `lz4 hc` | 77.33 MB | 8.18% | 39.24 s | 401 ms |
| `lz4 extreme` | 72.67 MB | 7.68% | 4:30 | 406 ms |
| `zstd 1` | 63.17 MB | 6.68% | 2.27 s | 868 ms |
| `zstd 2` | 63.29 MB | 6.69% | 2.31 s | 884 ms |
| `zstd 3` | 62.94 MB | 6.65% | 2.43 s | 867 ms |
| `zstd 4` | 62.81 MB | 6.64% | 2.44 s | 855 ms |
| `zstd 5` | 61.04 MB | 6.45% | 3.98 s | 855 ms |
| `zstd 6` | 60.27 MB | 6.37% | 4.19 s | 827 ms |
| `zstd 7` | 61.53 MB | 6.50% | 6.6 s | 761 ms |
| `zstd 8` | 60.44 MB | 6.39% | 7.84 s | 746 ms |
| `zstd 9` | 59.58 MB | 6.30% | 9.6 s | 724 ms |
| `zstd 10` | 59.36 MB | 6.28% | 10.29 s | 706 ms |
| `zstd 11` | 59.20 MB | 6.26% | 11.23 s | 717 ms |
| `zstd 12` | 58.51 MB | 6.19% | 15.43 s | 695 ms |
| `zstd 13` | 56.16 MB | 5.94% | 35.55 s | 642 ms |
| `zstd 14` | 55.76 MB | 5.89% | 37.74 s | 627 ms |
| `zstd 15` | 54.65 MB | 5.78% | 1:01 | 600 ms |
| `zstd 16` | 50.94 MB | 5.38% | 1:34 | 537 ms |
| `zstd 17` | 50.18 MB | 5.30% | 1:44 | 542 ms |
| `zstd 18` | 49.91 MB | 5.28% | 2:17 | 554 ms |
| `zstd 19` | 46.99 MB | 4.97% | 7:09 | 605 ms |
| `zstd 20` | 46.81 MB | 4.95% | 7:08 | 608 ms |
| `zstd 21` | 45.77 MB | 4.84% | 13:01 | 614 ms |
| `zstd 22` | 45.52 MB | 4.81% | 15:11 | 621 ms |

### 4.8.2 Compression Streams (`-j streams`)
Parallelizes saving and loading across `streams` threads (do not exceed CPU core count; the same stream count is required at load time).

**Table 10: File size increase vs. single stream**

| Mode | 4 streams | 8 streams | 16 streams | 32 streams |
| --- | ---: | ---: | ---: | ---: |
| `lz4` | 100.30% | 100.30% | 100.61% | 102.73% |
| `lz4 hc` | 100.80% | 101.20% | 101.61% | 102.41% |
| `lz4 ext` | 100.40% | 101.21% | 101.62% | 102.02% |
| `zstd 1` | 100.90% | 101.36% | 101.81% | 102.26% |
| `zstd 3` | 100.51% | 101.02% | 101.53% | 102.04% |
| `zstd 6` | 100.55% | 101.10% | 101.65% | 102.75% |
| `zstd 9` | 101.27% | 103.16% | 105.06% | 108.23% |
| `zstd 18` | 103.08% | 106.15% | 109.23% | 115.38% |
| `zstd 22` | 107.08% | 113.27% | 122.12% | 130.97% |

**Table 11: Save-time speedup vs. single stream**

| Mode | 4 streams | 8 streams | 16 streams | 32 streams |
| --- | ---: | ---: | ---: | ---: |
| `lz4` | 2.04× | 2.52× | 2.11× | 3.24× |
| `lz4 hc` | 3.56× | 6.73× | 9.49× | 15.26× |
| `lz4 ext` | 3.38× | 6.53× | 9.57× | 17.03× |
| `zstd 1` | 2.24× | 3.68× | 3.40× | 3.37× |
| `zstd 3` | 3.23× | 4.13× | 4.07× | 4.50× |
| `zstd 6` | 3.52× | 6.00× | 6.53× | 6.95× |
| `zstd 9` | 3.10× | 4.26× | 5.12× | 5.40× |
| `zstd 18` | 3.22× | 5.41× | 8.49× | 14.51× |
| `zstd 22` | 3.99× | 7.47× | 11.10× | 18.20× |

### 4.8.3 Frame Images Dictionary (`-d`)
Computes a compression dictionary across frame images during `tracy-update` save (cannot be enabled during live capture) to reduce RAM usage when similar frames repeat.

### 4.8.4 Data Removal (`-s <flags>`)
Strip sensitive or unneeded data categories from a trace (flags can be concatenated, e.g. `-s CSi`):
- `l`: locks
- `m`: messages
- `p`: plots
- `M`: memory
- `i`: frame images
- `c`: context switches
- `s`: sampling data
- `C`: symbol machine code
- `S`: source file cache

---

## 4.9 Source File Cache Scan (`tracy-update -c`)

Re-scans disk for source files missing from the trace cache during update (useful when captured on another machine or across Windows/WSL path differences) if they pass timestamp validity checks ([13-gui-memory-locks-source-and-cpu.md](./13-gui-memory-locks-source-and-cpu.md#5171-source-file-view)).

---

## 4.10 Instrumentation Failures

Unbalanced zone begin/end events or a `TracyFree` without a matching `TracyAlloc` causes Tracy to immediately terminate the client connection and display an error message.
