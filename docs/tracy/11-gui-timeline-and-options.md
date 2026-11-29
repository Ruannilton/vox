> Manual sections: 5.1–5.5, 5.21, 5.23–5.25 (pp. 87–100, 120–122) | Back to [INDEX.md](./INDEX.md)

# GUI Analysis: Timeline, Controls, Options & Messages

The graphical analyzer (`tracy-profiler`) uses the same UI for both live captures and saved `.tracy` files.

---

## 5.1 Time Display

Tracy formats durations compactly (`123 ns`, `123.45 µs`, `123.45 ms`, `12.34 s`, `1:23.4`, `12:34:56`, `1d12:34:56`). Where exact precision matters, full nanosecond resolution is shown alongside wall time (e.g., `1:23 456,789,012 ns`).

---

## 5.2 Main Profiler Window

Split into three sections: **Control menu**, **Frame time graph**, and **Timeline view**.

### 5.2.1 Control Menu

Top toolbar buttons:
- **Connection** (live only): opens [Connection information pop-up](./10-capturing-and-cli-tools.md#453-connection-information-pop-up).
- **Close** (saved) / **Pause**, **Resume**, **Stopped** (live):
  - `Pause` (or interacting with timeline besides zooming) stops auto-scrolling while capture continues.
  - `Resume`: follow *Newest three frames* or *Use current zoom level*.
- **Options**: toggles [Options menu](#54-options-menu).
- **Messages**: toggles [Messages window](#55-messages-window).
- **Find**: toggles [Find zone window](./12-gui-statistics-and-comparison.md#57-find-zone-window) (`Ctrl+F`).
- **Statistics**: toggles [Statistics window](./12-gui-statistics-and-comparison.md#56-statistics-window).
- **Flame**: toggles [Flame graph](./12-gui-statistics-and-comparison.md#59-flame-graph).
- **Memory**: toggles [Memory window](./13-gui-memory-locks-source-and-cpu.md#510-memory-window).
- **Compare**: toggles [Compare traces window](./12-gui-statistics-and-comparison.md#58-compare-traces-window).
- **Info**: toggles [Trace information window](./12-gui-statistics-and-comparison.md#513-trace-information-window).
- **Tools**: dropdown for optional windows:
  - *Playback* ([5.21](#521-frame-image-playback-window)), *CPU data* ([13-gui-memory-locks-source-and-cpu.md](./13-gui-memory-locks-source-and-cpu.md#522-cpu-data-window)), *Annotations* ([5.24](#524-annotation-list-window)), *Limits* ([5.25](#525-time-range-limits)), *Wait stacks* ([13-gui-memory-locks-source-and-cpu.md](./13-gui-memory-locks-source-and-cpu.md#518-stacks-windows)), *Frame statistics* ([12-gui-statistics-and-comparison.md](./12-gui-statistics-and-comparison.md#514-frame-statistics-window)).
- **User manual**: built-in manual viewer (lower quality than PDF).
- **Display scale**: runtime UI zoom (`Ctrl++`, `Ctrl+-`, `Ctrl+0` reset; persisted if *Save UI scale* is enabled).
- **Tracy Assist**: opens [Tracy Assist chat](./14-tracy-assist.md) (if enabled in Global settings).

Status row below buttons:
- **Frame block** (when frames exist): frame set name + count (left-click to jump to a specific frame), `<` / `>` buttons (previous/next frame), dropdown to switch active frame set.
- **View time range**, **Total capture time span** (middle-click to zoom out to full capture), and **Profiler memory usage**.

#### 5.2.1.1 Notification Area
Displays load timings, three pulsing dots (background analysis still running), **Crash** icon (click for crash call stack), **Query backlog** icon (red = backlogged, yellow = in-flight), **Deadlock** red icon (hover for cycles), and **orange reminder icons** whenever timeline elements (empty labels, context switches, CPU data, GPU zones, CPU zones, locks, plots, ghost zones, or individual timeline items) are hidden in Options—click an icon to re-enable it.

### 5.2.2 Frame Time Graph

Bars represent frames left-to-right; height = frame time. Color encodes **Target FPS**:
- **Blue**: met `2 × target FPS` (green target line).
- **Green**: met `target FPS` (yellow line).
- **Yellow**: met `0.5 × target FPS` (red target line).
- **Red**: missed all time limits.

Violet box marks frames currently visible on the timeline.
- **Left-click / drag**: focus timeline on frame(s).
- **Right-drag**: scroll graph horizontally.
- **Mouse wheel**: zoom graph (when merged into 1 pixel column, height shows the maximum frame time).
- **`Ctrl` + Left-click**: jump to frame in [Frame image playback window](#521-frame-image-playback-window).

### 5.2.3 Timeline View

Displays all captured events along the horizontal time axis (unprofiled intervals dimmed). Events too narrow to render individually are shown at minimum width with a **zig-zag pattern** (zoom in for detail).

#### 5.2.3.1 Time Scale
Leftmost label shows start offset; hover anywhere on the scale for an exact timestamp tooltip.

#### 5.2.3.2 Frame Sets
One row per frame set below the time scale; active set is bright with vertical frame separators projected across the timeline. Left-click a row to make it active; **middle-click** a frame to zoom to it; `Ctrl` + left-click to open its frame image. With *Draw frame targets* enabled, over-budget frames get a red background.

#### 5.2.3.3 Sections
Reconstructs parent-child hierarchy when possible into a single lane (middle-click a section to zoom to it; filter visibility by category in Options).

#### 5.2.3.4 Zones, Locks, and Plots Display

Left-hand index label color coding:
- **Light blue**: GPU context (multi-threaded Vulkan/OpenCL/D3D12/Metal/WebGPU contexts split by thread).
- **Pink**: CPU data graph.
- **White**: CPU thread (turns **bright red** on crash). Includes a ghost-icon toggle if sampling was performed.
- **Green**: Fiber / coroutine / green thread.
- **Light red**: Lock.
- **Yellow**: Plot.

Track controls on labels:
- Collapse arrow (`▼`): hides/expands track; dots below it let you middle-click a **zone depth limit** (hover to preview cut line).
- **Hover**: info tooltip. **Middle-click**: zoom timeline to track extent. **Left-click thread name**: toggle zone drawing in that thread.
- **Right-click context menu**: **Hide** (restore via Options) or **Pin** / **Unpin** (pinned threads/GPU queues stick to top; pinned plots stick to bottom).

Track contents:
- **Zones**: Hover highlights all zones with identical source location in white. **Left-click** -> [Zone information](./12-gui-statistics-and-comparison.md#515-zone-information-window). **`Ctrl` + Left-click** -> [Find zone](./12-gui-statistics-and-comparison.md#57-find-zone-window). **Middle-click** -> zoom to zone. Triangle on thread separator indicates message(s) (hollow = 1, filled = multiple).
- **Ghost zones**: Toggle via the ghost icon on a thread label (shown automatically when a thread has sampling data but no instrumented zones). Darker background = inlined function; red text = kernel-mode. Left-click opens source view: (1) non-inline with symbols -> function entry line; (2) non-inline without symbols -> semi-random sampled line inside function; (3) inline -> semi-random line inside inlined body.
  - *Caveat*: Reported durations reflect gaps between periodic samples, not exact call lifetimes; check [5.16.1 Reading call stacks](./13-gui-memory-locks-source-and-cpu.md#5161-reading-call-stacks) for return-stack ordering.
- **Call stack samples**: Dots below thread label (**Green** = app code, **Blue** = external library, **Red** = kernel). Hover for summary; left-click for [Call stack window](./13-gui-memory-locks-source-and-cpu.md#516-call-stack-window).
- **Context switches**: Thick line below samples (**Green** = running, **Red** = waiting to resume, **Blue** = waiting + migrating to another CPU core, **Bronze** = in scheduler run queue ready to resume, **Dotted** = suspended). Hover red regions for wait reason / wait stack.
- **CPU data**: System CPU load graph (**Green** = profiled app, **Gray** = other processes) + per-logical-CPU execution rows (`[package:core] CPU thread`):
  - **Bright color** (or orange if dynamic colors off): tracked profiler thread.
  - **Dark blue**: untracked thread in the profiled app (e.g., profiler/library helper threads).
  - **Gray**: other system processes.
  - Hovering a thread or CPU zone draws migration lines and wake-up origin lines (solid circle = wake-up source, colored by wait reason). Left-click locks the thread visualization across panning; left-click empty space to unlock.
- **Locks**: **Green** = uncontended hold (disabled by default; enable in Options), **Yellow** = held while another thread wants it, **Red** = blocked waiting (contended regions always draw on top when zoomed out). Left-click -> [Lock information](./13-gui-memory-locks-source-and-cpu.md#520-lock-information-window); middle-click -> zoom.
- **Plots**: Displays y-range, min/max, and visible point count (hollow box = single point, filled box = multiple merged points). Includes automatic **Memory usage** plot (click point -> allocation info) and **CPU usage** plot (system-wide).

### 5.2.4 Navigating the View

- **Hover**: vertical alignment line across all threads.
- **Left-drag**: measure time span.
- **Right-drag**: pan horizontally and vertically (time scale & frame sets remain pinned at top).
- **Mouse wheel**: zoom (`Ctrl` = finer, `Shift` = faster).
- **Middle-drag**: zoom into selected range (`Ctrl` + middle-drag = zoom out).
- **Keyboard**: `A` / `D` pan left/right; `W` / `S` zoom in/out.

---

## 5.3 Time Ranges & 5.3.1 Annotating the Trace

Define a time range by holding **`Ctrl` + Left-dragging** on the timeline (or right-clicking a zone, section, or frame):
- **Set time range for**: *Find zone*, *Statistics* (also limits sample stats in Source view), *Flame graph*, *Wait stacks*, *Memory*, *Frame statistics*.
- **Add annotation**: creates a highlighted custom note region (click description to edit/delete in [5.23](#523-annotation-settings-window)). Annotations are stored in the trace **sidecar file**, not inside `.tracy` ([15-export-import-config-and-reference.md](./15-export-import-config-and-reference.md#92-trace-specific-settings)).

Ranges only draw on the timeline when their target window or the [Time range limits](#525-time-range-limits) window is open; drag range edges to resize.

---

## 5.4 Options Menu

Controls visibility and styling (settings marked `*` can be saved globally via **Save current options as defaults**; delete the config file to reset):
- **Draw empty labels**: show threads with nothing visible at current zoom.
- **Draw frame targets** & **Target FPS**: red timeline background for frames exceeding target FPS + frame graph thresholds.
- **Draw context switches** / **Darken inactive thread**.
- **Draw CPU data** / **Draw CPU usage graph** / **Draw stack samples**.
- **Draw sections**: toggle section categories and *Group by category*.
- **Draw GPU zones**: toggle individual GPU contexts and calibrate uncalibrated CPU/GPU drift offsets (or click **Auto** for linear drift estimation).
- **Draw CPU zones**:
  - *Draw ghost zones*
  - *Zone colors*: *Disabled* (blue), *Thread dynamic*, *Source location dynamic*, plus *Ignore custom* and *Inherit parent colors*.
  - *Zone name shortening*: *Disabled*, *Minimal length*, *Only normalize*, *As needed*, *As needed + normalize* (normalization strips `const`, common return types, params, and template args).
- **Draw locks**: *Only contended* toggle + per-lock visibility split into single-threaded vs. multi-threaded (contended/uncontended).
- **Draw plots**: *Plot heights* slider, *Filter plots* expression, *Select all*/*Unselect all*, *Flat* vs. *Hierarchical* (`/`-delimited tree, e.g. `GPU/Counters/Draws`).
- **Visible threads**: toggle, drag-reorder, or *Sort* alphabetically.
- **Visible frame sets**: toggle row visibility (still selectable in dropdown).

---

## 5.5 Messages Window

Columns: *time*, *thread*, *message*, *call stack* (`Show` button if captured).
- Hover highlights message on timeline (and shows frame image tooltip if *Show frame images* is enabled); left-click centers timeline; right-click copies message.
- Auto-scrolls during live capture unless scrolled up.
- **Filtering**:
  - *Visible threads* dropdown.
  - *Filter messages*: comma-separated OR terms, `-term` to exclude (e.g., `warn, info, -debug`).
  - *Message source*: *User messages* vs. *Tracy diagnostics*.
  - *Severity*: `Trace`, `Debug`, `Info`, `Warning`, `Error`, `Fatal`.

---

## 5.21 Frame Image Playback Window

Replay captured frame screenshots: *Play*/*Pause*, *Frame image* slider, `<` / `>`, mouse wheel stepping, *Sync timeline*, *Zoom 2×*, *Loop*, and *Limit frame range* (copyable from annotations/sections/limits with optional *Require frame coverage ≥ 75%*). Shows timestamp, frame number, and lossless compression ratio.

---

## 5.23 Annotation Settings & 5.24 Annotation List

- **Settings**: edit description, highlight color, *Generate name*, hide, or remove.
- **List**: shows all annotations with *Visible*, *Edit*, *Zoom*, *Remove* (hold `Ctrl` to enable), color box, description, and *Add annotation* (bookmarks current viewport).

---

## 5.25 Time Range Limits

Central panel managing time range limits for *Find zone*, *Statistics*, *Flame graph*, *Wait stacks*, *Memory*, and *Frame statistics*—supports *Focus*, *Limit to view*, *Add annotation*, and *Copy from...* (Annotation, Sections, or any other window's limit). Colors match the timeline's striped overlays.
