> Manual sections: 5.6–5.9, 5.13–5.15 (pp. 100–108, 110–112) | Back to [INDEX.md](./INDEX.md)

# GUI Analysis: Statistics, Histograms, Comparison & Zone Info

## 5.6 Statistics Window

Displays overall execution costs across the trace. Modes available depending on captured data: **Instrumentation**, **Sampling** (or **Symbols** when symbol info exists without sampling), and **GPU**.

### 5.6.1 Instrumentation Mode

Columns: *zone name & location*, *total time*, *count*, *mean time per call*, *thread count*. Sort by any column.
- **Timing** menu:
  - *With children*: inclusive time.
  - *Self only*: exclusive time (subtracts instrumented children).
  - *Non-reentrant*: inclusive time counting only the outermost occurrence of recursive zones on a thread's stack.
- Left-click a zone to open it in [Find zone](#57-find-zone-window).
- **Filter zones**: expression syntax (`a, b, -c`).
- **Limit range** / **Limits**: restrict to time range (red striped overlay; zones must be **entirely inside** the region to be counted).

### 5.6.2 Sampling Mode

Constructed by mapping sampled binary instruction addresses back to source lines/symbols (times are guesstimated as `sample_count × mean_sample_interval`).

- **Name**: symbol base function (red = kernel-mode). Expandable to inspect inlined functions:
  - *Aggregate*: combine multiple inlinings of the same function inside one symbol (disables inline entry stacks).
  - *Top inline*: display busiest inline function instead of base symbol name.
  - *Inlines*: flatten all functions without grouping by symbol (`▸ inline (parent)`).
- **Location**: *Entry* (function/inline insertion site), *Sample* (sampled address inside body), *Smart* (Entry for non-inline, Sample for inline), *Address* (`@` address).
- **Image** (*Short images* trims path), **Hide unknown**, **Show time** (switches Count vs. Time; % time is vs. wall-clock, % count is vs. non-wait samples; *Base relative* makes inline % relative to parent symbol), **Code size** (symbol byte size; `less than` for inlines; retrieved code ≤ 128 KB allows right-clicking location -> Symbol view).
- **Filters**: *Filter symbols* (also matches executable image name), *Kernel*, *External* (hidden by default), *Timing* (exclusive/inclusive; non-reentrant unavailable), *Limit range* (self-time only), *Show all* (lists un-sampled symbols too).
- **Copy CSV**: exports visible rows with columns `name`, `src_file`, `src_line`, `total_ns`, `counts`.

### 5.6.3 GPU Zones Mode

Analogous to Instrumentation mode for captured GPU zones (with fewer options).

---

## 5.7 Find Zone Window (`Ctrl+F`)

Search zones by name (matching static zone names, not per-call `ZoneName`) and inspect execution-time distribution histograms and statistics across all calls. GPU zones are prefixed with a GPU icon (grouping, found-zones list, and zone samples are CPU-only). Right-click source location to open [Source view](./13-gui-memory-locks-source-and-cpu.md#517-source-view-window) (`Ctrl`+right-click forces source-only without symbol disassembly matching).

Histogram controls:
- **Log values** (y-axis log scale) / **Log time** (x-axis log scale).
- **Cumulate time**: bar height shows total time spent in each bin rather than call count (reveals whether rare slow bins dominate total time).
- **Self time**: subtracts child zones (mutually exclusive with *Running time*).
- **Running time**: removes OS preemption/wait time using context switch data (mutually exclusive with *Self time*).
- **Minimum values in bin**: trims sparse tail outliers at both ends.
- **Left-drag** on histogram to filter to a duration sub-range (right-click to reset).

**Found zones** grouping modes:
- *Thread*, *User text*, *Zone name*, *Call stacks* (navigate with `<` / `>`, *Select*, *Call stack*), *Parent* (zone hierarchy; middle-click jumps Find Zone to parent), *No grouping*.
- Sort groups by order, count, total time, or mean time; left-click group name to overlay its distribution on the histogram (*Clear* to reset). Expand group -> left-click entry for Zone info, middle-click to zoom timeline.

Displayed metrics:
- `mean`, `median` (P50), `mode` (bin-quantized), `σ` (std dev), `coefficient of variation` ($\sigma / \text{mean}$), `P75`, `P90`, `P99`, `P99.9`.
- Vertical lines on histogram: red (mean), blue (median), orange (group mean), green (group median).
- Hovering a matching zone on the timeline pulses its bin on the histogram.

> [!NOTE]
> Always interpret multimodal histograms alongside [03-environment-and-server-build.md](./03-environment-and-server-build.md#222-cpu-design) (turbo frequency switching and power-saving ramp-up).

### 5.7.1 – 5.7.4 Interactions & Subsections
- **Timeline interaction**: matching zones highlight in yellow (or bright blue if inside selected histogram range).
- **Frame time graph interaction**: enable *Show zone time in frames* to draw each frame bar gray with a white portion showing accumulated zone time (red overflow if > frame time, e.g., across multiple threads; affected by *Self time*, not *Running time*).
- **Limit range**: green striped overlay (zones must lie completely inside).
- **Samples**: lists call stack samples captured inside the zone (filtered by histogram range / group; short zones rarely catch samples).

---

## 5.8 Compare Traces Window

Compare an optimized trace against a reference trace across three tabs: **Zones**, **Frames**, and **Source diff**.
- Open optimized trace -> click **Open second trace** to load reference trace (set trace descriptions in [5.13](#513-trace-information-window) to tell them apart).
- Yellow = current trace; Red = external reference trace.
- **Link selection**: picking a source location in one trace selects it in the other (verify manually for overloaded functions).
- **Normalize values**: scales counts/histograms as if both traces recorded the same number of zones.
- Displays absolute and relative differences (`less` / `more` color-coded green/red up to 2× difference).
- **Limit range**: compare specific intervals via *Copy from...* annotations or sections.

### 5.8.1 Source Files Diff
Lists deleted, added, and changed files between older and newer trace (*Switch* reverses diff direction). Matches by exact path/filename only (no rename/move tracking).

---

## 5.9 Flame Graph

Aggregates zones into a single hierarchical call-tree chart over the trace.
- **Default ordering**: preserves approximate chronological call order; toggle **Sort by time** to sort heaviest children to the left.
- **Navigation**: wheel zoom (`Ctrl` fine, `Shift` fast), right-drag pan, horizontal scrollbar, *Reset view*.
- **Modes**: **Instrumentation** vs. **Sampling** (`External` shows system library frames; separate toggle for *external tails*—calls leaving your code into I/O/network; `Group by name` merges template/multi-address instantiations; unresolved frames show image name or `[unknown]`; `Short images`).
- **Limit range**: restricts flame graph to selected time range.

---

## 5.13 Trace Information Window

Shows program name, capture timestamp, profiler version, custom **Description** (*Generate name* creates random ID), **Public sidecar** toggle (saves `.json` sidecar beside `.tracy`; [15-export-import-config-and-reference.md](./15-export-import-config-and-reference.md#92-trace-specific-settings)), **Trace statistics**, **CPU topology**, host OS/CPU/RAM/compiler, `TracyAppInfo`, and **Crash info**.

**Source location substitutions**: ECMAScript regex rules to remap captured paths to local disk paths (does not alter already-cached files), e.g., Windows capture viewed on Unix:
- `^C:\\Users\\user\\Desktop` -> `/home/user`
- `\\` -> `/`
- Uncheck *Enforce source file modification time older than trace capture time* if viewing source files modified under version control.

---

## 5.14 Frame Statistics Window

Shows histogram and percentile statistics for the active frame set (with switcher). Supports **Limit to view** (visible timeline range) and **Limit range** (intersection applied when both are active).

---

## 5.15 Zone Information Window

Inspects a single zone (one window at a time; highlighted green on timeline):
- Source location, thread, timing.
- **Wait regions** (if context switches captured): wait timings, wait reasons, and topology migrations (`C` = cross-core, `P` = cross-package).
- **Memory events** allocated/freed inside the zone; **Messages** logged in scope (optionally *exclude children*).
- **Parent zones** (hover = red outline, left-click = inspect, middle-click = zoom, right-click location = source view).
- **Child zones** (grouped by source location) & **Time distribution in child zones** (recursively aggregates all descendant work; selecting a group opens Find Zone restricted to children of this zone).
- **Call stack** (or heuristic **Call stack reconstruction** indicated by magic wand icon when sampling is enabled without `ZoneScopedS`).
- Controls: *Zoom to zone*, *Go to parent*, *Statistics*, *Call stack*, *Source*, *Go back*, and *Copy to clipboard*.
