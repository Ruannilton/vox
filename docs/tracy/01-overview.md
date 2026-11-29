> Manual sections: Quick overview, Quick-start guide, Chapter 1 (1.1–1.9.1) (pp. 2, 9–13) | Back to [INDEX.md](./INDEX.md)

# Tracy Profiler Overview & Quick Start

## Quick Overview

Tracy Profiler is a real-time, nanosecond-resolution hybrid frame and sampling profiler for remote or embedded telemetry of games and other applications.

The Tracy Profiler User Manual is organized into the following topics:

- **A quick look at Tracy Profiler**: What Tracy is and how it works (this document).
- **First steps**: Client integration, build options, platform notes, environment checks, and building the server GUI ([02-client-setup-and-build-options.md](./02-client-setup-and-build-options.md), [03-environment-and-server-build.md](./03-environment-and-server-build.md)).
- **Client markup**: Instrumenting applications in C++, C, Lua, Python, Fortran, GPU APIs, and MCP Server ([04-markup-core.md](./04-markup-core.md) – [09-mcp-server.md](./09-mcp-server.md)).
- **Capturing the data**: Headless CLI capture, multi-client daemon, external monitor, merge, interactive GUI connection, compression, and trace updates ([10-capturing-and-cli-tools.md](./10-capturing-and-cli-tools.md)).
- **Analyzing captured data**: Graphical user interface views, statistics, histograms, flame graphs, memory, locks, source/assembly, and CPU data ([11-gui-timeline-and-options.md](./11-gui-timeline-and-options.md) – [13-gui-memory-locks-source-and-cpu.md](./13-gui-memory-locks-source-and-cpu.md)).
- **Tracy Assist**: Built-in local LLM AI assistant ([14-tracy-assist.md](./14-tracy-assist.md)).
- **Export, import, configuration, and reference**: CSV export, Chrome/Fuchsia import, configuration/cache paths, license, and external libraries ([15-export-import-config-and-reference.md](./15-export-import-config-and-reference.md)).

## Quick-Start Guide

For Tracy to profile your application, integrate the profiler into your application and run an independent executable that acts both as a server (with which your application communicates) and as a profiling viewer:

1. Add the Tracy repository to your project directory (source files live in `project/tracy/public`).
2. Add `TracyClient.cpp` as a source file.
3. Add `tracy/Tracy.hpp` as an include file.
4. Include `Tracy.hpp` in every file you are interested in profiling.
5. Define `TRACY_ENABLE` for the **WHOLE** project.
6. Add the macro `FrameMark` at the end of each frame loop.
7. Add the macro `ZoneScoped` as the first line of your function definitions to include them in the profile.
8. Compile and run both your application and the profiler server.
9. Hit **Connect** on the profiler server.

Refer to [02-client-setup-and-build-options.md](./02-client-setup-and-build-options.md) if integration issues arise, and [04-markup-core.md](./04-markup-core.md) for full details on `FrameMark`, `ZoneScoped`, and other instrumentation constructs.

---

## 1. A Quick Look at Tracy Profiler

Tracy is a real-time, nanosecond-resolution hybrid frame and sampling profiler that you can use for remote or embedded telemetry of games and other applications. It can profile:

- **CPU** (direct support for C, C++, Lua, Python, and Fortran; third-party bindings exist for Rust, Zig, C#, OCaml, Odin, etc.)
- **GPU** (OpenGL, Vulkan, Direct3D 11/12, Metal, OpenCL, CUDA, WebGPU, ROCm)
- **Memory allocations**, **locks**, **context switches**, and **screenshots** automatically attributed to captured frames.

While Tracy can perform statistical analysis of sampled call stack data like other statistical profilers (VTune, perf, Very Sleepy), it mainly focuses on manual markup of source code. Manual markup allows frame-by-frame inspection of execution—showing exactly which functions are called, how much time they take, and how they interact across threads—pinpointing causes of semi-random frame stutter that statistical hot-spot analysis alone cannot isolate.

Even though Tracy targets frame profiling for real-time applications, it works equally well with non-frame utilities such as compression tools or event-driven UI applications.

### 1.1 Real-time

Tracy is a real-time profiler in three respects:

1. **Minimal client overhead**: Recording a profiling event takes only a few nanoseconds (see [Performance impact](#17-performance-impact)). Even on low-power mobile devices, execution speed has no noticeable impact.
2. **Real-time profiler UI**: The server recalculates presented data every frame anew and still runs at 60 frames per second without complex offline preprocessing.
3. **Live inspection**: The profiler has full functionality while the profiled application continues running and collecting data, allowing immediate switching to the profiler when a performance drop occurs.

### 1.2 Nanosecond Resolution

To put a nanosecond in perspective using length: if 1 second = 1 meter, then 1 millisecond = 1 millimeter (a 60 FPS frame has 16 ms), 1 microsecond = 1 micron, and 1 nanosecond = 1 nanometer (transistor gates are ~5 nm; light travels ~30 cm in 1 ns).

Tracy achieves single-digit nanosecond measurement resolution using hardware timing mechanisms on x86 and ARM architectures (32-bit and 64-bit):
- **x86**: Uses modern `rdtsc` instruction (Sandy Bridge and later). TSC resolution may vary depending on hardware and multi-socket TSC synchronization.
- **ARM**: Attempts to use the hardware timer register (~40 ns resolution), falling back to the OS timer (250 ns to 1 µs) if kernel configuration forbids access.

Other profilers rely on OS-provided timers (typically 300 ns – 1 µs; note that `std::chrono::high_resolution_clock` is often not truly high-resolution), which hides subtle optimizations such as cache access improvements.

#### 1.2.1 Timer Accuracy

Optimizing a function from 535 ns down to 430 ns (median run time) saves 14 ms per frame if executed 18,000 times—nearly an entire 60 FPS frame budget.

With a low-precision discrete timer (e.g., 300 ns tick interval):
- Two 10 ns ranges (`A` and `D`) can report as 300 ns (if crossing a tick) and 0 ns (if between ticks).
- A 590 ns range (`B`) crossing one tick reports as 300 ns, indistinguishable from `A`.
- A 610 ns range (`C`), only 20 ns longer than `B`, can straddle three ticks and report as 900 ns (a 600 ns artificial difference).

Increasing timer accuracy drastically reduces this measurement error.

### 1.3 Frame Profiler

Tracy slices program execution using the **frame** (a single rendered image, physics step, audio callback, etc.) as a basic work-unit so you can isolate frames exceeding their time budget that cause visible hitches. Frame usage is optional; see [04-markup-core.md](./04-markup-core.md#33-marking-frames).

### 1.4 Sampling Profiler

Tracy periodically samples running threads to provide performance data down to the source line and assembly instruction level—revealing call stacks, fine-tuning targets, or compiler optimizations to port elsewhere. On supported platforms (Linux/WSL2), hardware performance counter sampling explains not only *where* code is slow, but *why*.

### 1.5 Remote or Embedded Telemetry

Tracy uses a **client-server model**:

```text
Thread 1 ──┐
Thread 2 ──┼──▶ Tracy client ──▶ Network ──▶ Tracy server ──▶ Display / Storage
Thread 3 ──┘
```

- **Tracy client**: The profiled application (a thin layer collecting events and sending them over the network).
- **Tracy server**: The profiler itself (connects to the client to receive, process, and store events).

You can profile remotely (e.g., mobile over Wi-Fi to desktop), locally via `localhost`, or embed the visualization front-end directly inside the profiled application (see [03-environment-and-server-build.md](./03-environment-and-server-build.md#234-embedding-the-server-in-profiled-application)).

### 1.6 Why Tracy?

- Free and open-source (3-clause BSD license).
- Out-of-the-box Lua bindings and C API supporting native/interpreted languages (Rust, Odin, etc.).
- Profiles CPU, GPU, locks, memory allocations, context switches, and more.
- Unique features: zone statistical distributions, trace comparisons, inline function frames in sampled call stacks, and source-to-assembly cost mapping.
- Minimal client memory and network bandwidth overhead (heavy processing happens on the server, not in the profiled app).
- Uses low-level kernel APIs and raw assembly where needed.
- Cross-platform client and server.
- Handles millions of frames, zones, and memory events rather than only short captures.
- Can start via automated call stack sampling without manual markup, adding instrumentation later.

### 1.7 Performance Impact

Benchmark using `etcpak` (`https://github.com/wolfpld/etcpak`) compressing a 16384 × 16384 image (4 × 4 pixel block compression function instrumented) across 12 parallel threads:

**Table 1: Zone capture time cost**

| Mode | Zones (total) | Zones (single image) | Clean run | Profiling run | Difference |
| --- | ---: | ---: | ---: | ---: | ---: |
| ETC1 | 201,326,592 | 16,777,216 | 110.9 ms | 148.2 ms | +37.3 ms |
| ETC2 | 201,326,592 | 16,777,216 | 212.4 ms | 250.5 ms | +38.1 ms |

Dividing the average difference (37.7 ms) by 16,777,216 zones per image yields an overhead of **2.25 ns per zone** (covering both start and end events).

#### 1.7.1 Assembly Analysis

Compiled portable C++ x64 assembly for logging the start of a zone:

```asm
mov     byte ptr [rsp+0C0h], 1       ; store zone activity information
mov     r15d, 28h
mov     rax, qword ptr gs:[58h]      ; TLS
mov     r14, qword ptr [rax]         ; queue address
mov     rdi, qword ptr [r15+r14]     ; data address
mov     rbp, qword ptr [rdi+28h]     ; buffer counter
mov     rbx, rbp
and     ebx, 7Fh                     ; 128 item buffer
jne     function+54h                 ; check if current buffer is usable
mov     rdx, rbp
mov     rcx, rdi
call    enqueue_begin_alloc          ; reclaim/alloc next buffer
shl     rbx, 5                       ; buffer items are 32 bytes
add     rbx, qword ptr [rdi+48h]     ; calculate queue item address
mov     byte ptr [rbx], 10h          ; queue item type
rdtsc                                ; retrieve time
shl     rdx, 20h
or      rax, rdx                     ; construct 64 bit timestamp
mov     qword ptr [rbx+1], rax       ; write timestamp
lea     rax, [__tracy_source_location] ; static struct address
mov     qword ptr [rbx+9], rax       ; write source location data
lea     rax, [rbp+1]                 ; increment buffer counter
mov     qword ptr [rdi+28h], rax     ; write buffer counter
```

Zone-end logging is similar and even smaller because it reuses registers retrieved at zone start.

### 1.8 Examples

Example integrations are located in the `examples` directory of the Tracy repository (inspecting the commit history is also helpful).

### 1.9 On the Web

- Homepage: `https://github.com/wolfpld/tracy`
- Bug tracker: `https://github.com/wolfpld/tracy/issues`
- Discord chat: `https://discord.gg/pk78auc`
- Sponsoring development: `https://github.com/sponsors/wolfpld/`
- Interactive demo: `https://tracy.nereid.pl/`

#### 1.9.1 Binary Distribution

Prebuilt binaries and the user manual are published at `https://github.com/wolfpld/tracy/releases`:

- **Windows**: Requires the latest Visual C++ redistributable package.
- **macOS**: Requires removing quarantine attributes before running:
  ```sh
  xattr -d com.apple.quarantine tracy-profiler.app
  ```
- **Linux**: AppImage targeting Ubuntu 24.04 baseline; requires Wayland and an XDG desktop portal implementation.

Development builds are also available as GitHub Actions CI artifacts.
