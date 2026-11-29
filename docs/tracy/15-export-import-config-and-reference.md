> Manual sections: Chapters 7–9, Appendices A–B, References (pp. 128–133) | Back to [INDEX.md](./INDEX.md)

# Exporting CSV, Importing External Traces, Config Files & Reference

## 7. Exporting Statistics to CSV (`tracy-csvexport`)

Exports primary zone and frame statistics from a `.tracy` file to `stdout`:

```sh
tracy-csvexport [options] <capture.tracy>
```

### Default Output Columns (Zone Statistics)
- `name`: Zone name
- `src_file`: Source file
- `src_line`: Source line
- `total_ns`: Total zone time (ns)
- `total_perc`: Percentage of program execution time
- `counts`: Zone execution count
- `mean_ns`: Mean zone time (ns; equivalent to GUI MPTC)
- `min_ns`: Minimum zone time (ns)
- `max_ns`: Maximum zone time (ns)
- `std_ns`: Standard deviation (ns)

### CLI Options
- `-h, --help`: show help.
- `-f, --filter <name>`: filter zone names.
- `-F, --frames`: report frame statistics (one row per frame set).
- `-S, --sections`: add per-section frame statistics rows (valid only with `-F`; adds `section` and `instances` columns).
- `-c, --case`: make name filtering case-sensitive.
- `-s, --sep <separator>`: custom CSV separator (default `,`).
- `-e, --self`: use self (exclusive) time.
- `-u, --unwrap`: output every zone entry individually (timestamp + duration) instead of aggregated stats.
- `-g, --gpu`: report each GPU zone event.
- `-m, --messages`: report only messages.
- `-p, --plot`: report plot data (valid only with `-u`).
- `-t, --truncated_mean [percentile]`: report truncated mean (optional percentile `1–99`, default `90`).

### Frame Statistics Output Columns (`-F`)
- `frame_set`: Frame set name
- `continuous`: `1` = continuous, `0` = discontinuous
- `frames`: Total frames in set
- `counts`: Frames included in statistics
- `total_ns`: Total frame time (ns)
- `span_perc`: % of program execution time
- `min_ns`, `max_ns`, `mean_ns`, `median_ns`, `std_ns`: Frame timing stats (ns)
- `cv_perc`: Coefficient of variation (`std / mean`, %)
- `p75_ns`, `p90_ns`, `p99_ns`, `p99_9_ns`: 75th, 90th, 99th, 99.9th percentiles (ns)

---

## 8. Importing External Profiling Data

External traces must be converted to `.tracy` before opening in `tracy-profiler`:

- **`chrome:tracing`** (`.json` or Zstandard-compressed `.json.zst`):
  ```sh
  tracy-import-chrome mytracefile.json mytracefile.tracy
  tracy-profiler mytracefile.tracy
  ```
- **Fuchsia tracing format** (`.fxt` or `.fxt.zst`, `https://fuchsia.dev/fuchsia-src/reference/tracing/trace-format`):
  ```sh
  tracy-import-fuchsia mytracefile.fxt mytracefile.tracy
  tracy-profiler mytracefile.tracy
  ```

**Tips & Limitations**:
- Both utilities recognize a custom `loc` tag on zone begin events formatted as `filename:line` (e.g., `hello.c:42`) for source location attribution.
- Tracy is a single-process profiler: if input traces contain `PID` fields, each `PID+TID` pair generates a synthetic *pseudo-TID* (omit `PID` entries if you need original `TID` numbers preserved).
- Imported traces may omit data that does not map directly to Tracy's internal structures.

---

## 9. Configuration Files & Directories

The client writes nothing to disk (reads `/proc` on Linux only). The server stores persistent UI state, sidecars, and cache on disk:

### 9.1 Root Configuration Directory
Stores window positions, connection history, default options, etc.:
- **Windows**: `%APPDATA%/tracy`
- **Linux / macOS / Unix**: `$XDG_CONFIG_HOME/tracy` (fallback `$HOME/.config/tracy`)

### 9.2 Trace-Specific Settings (Sidecars)
Saved `.tracy` files are immutable. Per-trace custom descriptions, annotations, and previous viewport positions are saved in JSON sidecar files:
- Default path: `sidecar/[program]/[date].json` inside the root configuration directory (`[date]` formatted `YYYY-MM-DD-HH-MM-SS`).
- **Public sidecar** (enabled in Trace info window): writes `<trace>.json` next to the `.tracy` file so both move together.

### 9.3 Cache Files
Precalculated acceleration caches (safe to delete anytime):
- **Windows**: `%LOCALAPPDATA%/tracy`
- **Linux / macOS / Unix**: `$XDG_CACHE_HOME/tracy` (fallback `$HOME/.cache/tracy`)

---

## Appendix A: License

Tracy Profiler (`https://github.com/wolfpld/tracy`) is licensed under the **3-clause BSD license**, Copyright (c) 2017–2026, Bartosz Taudul `<wolf@nereid.pl>`.

---

## Appendix B: Inventory of External Libraries

Entries marked `(client)` are embedded in client code:

- **3-clause BSD**: `getopt_port`, `libbacktrace` `(client)`, `Zstandard`, `Diff Template Library (dtl)`, `Capstone`
- **2-clause BSD**: `concurrentqueue` `(client)`, `LZ4` `(client)`, `xxHash`
- **Public domain**: `rpmalloc` `(client)`, `gl3w`, `stb_image`, `stb_image_resize`
- **zlib**: `Native File Dialog Extended`, `IconFontCppHeaders`, `pdqsort`, `glfw`
- **MIT**: `Dear ImGui`, `JSON for Modern C++ (nlohmann/json)`, `robin-hood-hashing`, `SPSCQueue` `(client)`, `ini (rxi/ini)`, `PPQSort`, `wayland-protocols`
- **FreeType License**: `FreeType`
- **Apache 2.0**: `Droid Sans`
- **SIL Open Font License 1.1**: `Fira Code`, `Font Awesome`, `Noto Emoji`

---

## References

- **[AR19]** Andreas Abel and Jan Reineke. *uops.info: Characterizing latency, throughput, and port usage of instructions on intel microarchitectures.* In ASPLOS '19, pp. 673–686, ACM, 2019.
- **[ISO12]** ISO/IEC 14882:2011 *Information technology — Programming languages — C++*, February 2012.
