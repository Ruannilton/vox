> Manual sections: 2.2 (2.2.1–2.2.2.6), 2.3 (2.3.1–2.3.5) (pp. 24–29) | Back to [INDEX.md](./INDEX.md)

# Profiling Environment Guidelines & Building the Server

## 2.2 Check Your Environment

Reliably measuring execution performance on modern hardware requires understanding and controlling OS and CPU variables that affect timings.

### 2.2.1 Operating System

In a multitasking OS, applications compete for CPU and memory resources:
- Close browsers, music players, messengers, Steam/Uplay, and other non-essential background processes before profiling.
- Never profile with a debugger attached. In MSVC, run **Start Without Debugging** (`Ctrl+F5`) instead of `F5`.
- Background interference from other processes is visible if context switch capture is enabled ([06-callstacks-and-system-tracing.md](./06-callstacks-and-system-tracing.md#3183-context-switches)).

### 2.2.2 CPU Design

Modern CPU behavior is driven by cache configuration, prefetchers, memory timings, branch predictors, execution unit counts, and CPU topology ([06-callstacks-and-system-tracing.md](./06-callstacks-and-system-tracing.md#3184-cpu-topology)).

#### 2.2.2.1 Superscalar Out-of-Order Speculative Execution
Most CPUs (except low-cost ARM cores) do not execute instructions linearly in source order. Tracy does not insert serialization barriers that would distort real execution—it reports what the hardware actually executes, which can occasionally yield counterintuitive timings.

#### 2.2.2.2 Simultaneous Multithreading (SMT / Hyper-Threading)
When SMT is active, two logical threads compete for execution pipelines inside the same physical core. For clean single-thread measurements, ensure physical core resources are not shared with competing workloads; conversely, keep SMT enabled if you specifically want to measure contention behavior under deployment conditions.

#### 2.2.2.3 Turbo Mode Frequency Scaling (Turbo Boost / Precision Boost)
Turbo clocks fluctuate dynamically based on active core count, instruction mix (integer, FP, 128/256/512-wide SIMD), silicon quality, core rating, cooling, and background OS activity on other cores.
- **Recommendation**: Disable turbo mode and lock to base frequency when benchmarking micro-optimizations (even at base clock, thermal throttling remains possible).

#### 2.2.2.4 Power Saving
Idle cores drop to low frequencies or sleep states. When execution wakes (e.g., after acquiring a mutex or waiting on the GPU), frequency ramp-up skews zone durations—and light CPU workloads may fail to boost to 100% clock.
- **Recommendation**: Disable CPU power-saving / dynamic clock scaling during controlled benchmarks.

#### 2.2.2.5 AVX Offset and Power Licenses
On Intel CPUs (AMD is unaffected), wide SIMD instructions (`AVX2`, `AVX-512`) draw higher power, causing the core to drop frequency and temporarily throttle to half rate while powering up wide execution units before resuming at a lower frequency tier.

#### 2.2.2.6 Summing It Up
Because of turbo switching and power-saving ramp-up, even a branchless function running identical data on an AMD Ryzen CPU can produce a bimodal histogram (e.g., distinct peaks at 13.4 µs and 15.3 µs corresponding to two turbo frequency states, plus a long right tail from power-saving boost latency). Keep these CPU behaviors in mind whenever inspecting histograms in [12-gui-statistics-and-comparison.md](./12-gui-statistics-and-comparison.md#57-find-zone-window).

---

## 2.3 Building the Server

Tracy's root `CMakeLists.txt` is **only** for client integration. Server and CLI utilities live in their own directories (`profiler/`, `capture/`, `csvexport/`, `update/`, `merge/`, `import/`, `monitor/`).

To build the GUI profiler (`profiler` directory):

```sh
cmake -B profiler/build -S profiler -DCMAKE_BUILD_TYPE=Release
cmake --build profiler/build --config Release --parallel
```

Keep client and server on the same Tracy version—the network protocol may change between releases.

> [!WARNING]
> - CMake downloads external dependencies via `git` during configure. Set `CPM_SOURCE_CACHE` (e.g., `export CPM_SOURCE_CACHE=~/.cache/cpm`) so downloads are cached across build directories and allow offline rebuilds.
> - The Tracy server is supported **only on 64-bit platforms** due to RAM requirements.

### 2.3.1 Required Libraries

Most dependencies are fetched automatically by CMake.

#### 2.3.1.1 Unix (Linux / macOS)
Optionally install `pkg-config`, `freetype`, and `glfw` (via `brew` on macOS, or distribution `-dev`/`-devel` packages on Linux) to dynamically link system libraries instead of statically compiling them. Outdated distro packages may fail to build Tracy.

#### 2.3.1.2 Linux
Linux-specific system dependencies (not downloaded automatically):
- **File dialog**: `dbus` + desktop environment XDG portal (or install `gtk3` and force the GTK file selector via build option).
- **Windowing (Wayland by default)**: `libxkbcommon`, `wayland`, `wayland-protocols`, `libglvnd` (or `libegl` on some distros). `glfw` is not required on Wayland.
- **X11 fallback**: Enable the `LEGACY` CMake option (discouraged).
- **Gnome note**: Missing server-side window decorations on Gnome Wayland is intended behavior matching Gnome's policy.

### 2.3.2 Windows on ARM

Install the **"OpenCL, OpenGL, and Vulkan Compatibility Pack"** from the Microsoft Store or the profiler GUI will fail to open.

### 2.3.3 Using an IDE

Recommended IDE: **Visual Studio Code** with extensions `clangd`, `CodeLLDB`, and `CMake Tools`.
- Select the utility folder (e.g., `profiler`) and build variant (`Release` / `Debug`) in the CMake Project Status panel/status bar.
- For MSVC IntelliSense in VS Code, install **Ninja** and set `cmake.generator` to `Ninja`, then wipe and reconfigure build directories.

### 2.3.4 Embedding the Server in a Profiled Application

Possible (though unsupported) to embed the server alongside the client inside your application. Bundled libraries are wrapped in the `tracy` namespace (except Dear ImGui, which you can replace). Note that the embedded server uses the application's global allocator, affecting memory statistics and memory profiling.

Relevant build defines:
- `TRACY_NO_FILESELECTOR`: disables native file dialog; traces save as `trace.tracy`.
- `TRACY_NO_STATISTICS`: disables on-the-fly zone statistics indexing (saves ≥8 bytes/zone and some CPU, at the cost of disabling live zone search/statistics features).
- `TRACY_NO_ROOT_WINDOW`: prevents the profiler UI from occupying the full window so you can host it inside custom ImGui windows.

### 2.3.5 DPI Scaling

The GUI adapts automatically to system DPI scaling. Override manually via the `TRACY_DPI_SCALE` environment variable (e.g., `1` for no scaling).
