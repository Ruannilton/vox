> Manual sections: 3.12 (3.12.1–3.12.1.4), 3.18 (3.18.1–3.18.8) (pp. 51–54, 71–75) | Back to [INDEX.md](./INDEX.md)

# Call Stacks, Symbols & Automated System Tracing

## 3.12 Collecting Call Stacks

Capture true call stacks by appending `S` to macros and passing a capture depth:
- `ZoneScopedS`, `ZoneScopedNS`, `ZoneScopedCS`, `ZoneScopedNCS`
- `TracyAllocS`, `TracyFreeS`
- `TracyMessageS`, `TracyMessageLS`, `TracyMessageCS`, `TracyMessageLCS`
- `TracyGpuZoneS`, `TracyGpuZoneCS`, `TracyVkZoneS`, `TracyVkZoneCS` (plus named and transient variants)

To enable call stack capture on **all** non-`S` macros automatically, define `TRACY_CALLSTACK` to the desired depth (does not override explicit `S` macros).

Maximum OS-retrievable depth is **62 frames**. Tracy automatically filters uninteresting wrapper frames (e.g., pass-through intrinsic wrappers).

**Table 7: Median times of zone capture with call stack** (x86/x64: i7-8700K; ARM: Banana Pi; ARM64: ODROID-C2)

| Depth | x86 | x64 | ARM | ARM64 |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 34 ns | 98 ns | 6.62 µs | 6.63 µs |
| 2 | 35 ns | 150 ns | 8.08 µs | 8.25 µs |
| 3 | 36 ns | 168 ns | 9.75 µs | 10 µs |
| 4 | 39 ns | 190 ns | 10.92 µs | 11.58 µs |
| 5 | 42 ns | 206 ns | 12.5 µs | 13.33 µs |
| 10 | 52 ns | 306 ns | 19.62 µs | 21.71 µs |
| 15 | 63 ns | 415 ns | 26.83 µs | 30.13 µs |
| 20 | 77 ns | 531 ns | 34.25 µs | 38.71 µs |
| 25 | 89 ns | 630 ns | 41.17 µs | 47.17 µs |
| 30 | 109 ns | 735 ns | 48.33 µs | 55.63 µs |
| 35 | 123 ns | 843 ns | 55.87 µs | 64.09 µs |
| 40 | 142 ns | 950 ns | 63.12 µs | 72.59 µs |
| 45 | 154 ns | 1.05 µs | 70.54 µs | 81 µs |
| 50 | 167 ns | 1.16 µs | 78 µs | 89.5 µs |
| 55 | 179 ns | 1.26 µs | 85.04 µs | 98 µs |
| 60 | 193 ns | 1.37 µs | 92.75 µs | 106.59 µs |

> [!IMPORTANT]
> - Collecting call stacks also triggers retrieval of executable machine code ([3.18.7](#3187-executable-code-retrieval)).
> - Tracy initializes call stack facilities even if unused; define `TRACY_NO_CALLSTACK` to disable all call stack collection.
> - On supported platforms, define `TRACY_LIBUNWIND_BACKTRACE` and link `libunwind` (`https://github.com/libunwind/libunwind`) for potentially faster backtraces.

### 3.12.1 Debugging Symbols

Compile with debugging symbols enabled:
- **MSVC**: `Linker -> Debugging -> Generate Debug Info` -> **Generate Debug Information**.
- **GCC / Clang**: compile with `-g`, do **not** strip (`-s`), add `-fno-omit-frame-pointer` (essential for clean stack unwinding), and link with `-rdynamic` (or `--export-dynamic`).
- **macOS (OSX)**: run `dsymutil` to extract debug info.
- **iOS**: add an Xcode *New Run Script Phase* copying `${TARGET_BUILD_DIR}/${WRAPPER_NAME}.dSYM/*` into `${TARGET_BUILD_DIR}/${UNLOCALIZED_RESOURCES_FOLDER_PATH}/${PRODUCT_NAME}.dSYM`.

#### 3.12.1.1 External Libraries
- **Windows**: Configure symbol `.pdb` servers in MSVC (`Tools -> Options -> Debugging -> Symbols`; increases startup time). Libraries installed via `vcpkg` include PDBs even in release builds and local source paths.
- **Linux**: Install distro `debuginfo`/`dbgsym` packages, or enable **debuginfod** (`https://sourceware.org/elfutils/Debuginfod.html`): configure server, define `TRACY_DEBUGINFOD`, and link `libdebuginfod` for on-demand symbol and source delivery (first run populates cache).

#### 3.12.1.2 Using `dbghelp` on Windows
`dbghelp.dll` (`Sym*` functions) is **not thread-safe**. If your app uses `dbghelp`, define `TRACY_DBGHELP_LOCK=DbgHelp` and provide C-linkage lock functions:

```c
extern "C" {
    static HANDLE dbgHelpLock;
    void DbgHelpInit()   { dbgHelpLock = CreateMutex(nullptr, FALSE, nullptr); }
    void DbgHelpLock()   { WaitForSingleObject(dbgHelpLock, INFINITE); }
    void DbgHelpUnlock() { ReleaseMutex(dbgHelpLock); }
}
```

Set `TRACY_NO_DBGHELP_INIT_LOAD=1` to skip preloading all driver/module PDBs at startup and load symbols on demand instead.

#### 3.12.1.3 Disabling Resolution of Inline Frames
Resolving inline frames on Windows can be orders of magnitude slower than basic resolution (causing huge query backlogs). Define `TRACY_NO_CALLSTACK_INLINES` for fast basic symbol resolution.

#### 3.12.1.4 Offline Symbol Resolution
Set environment variable `TRACY_SYMBOL_OFFLINE_RESOLVE=1` (or define `TRACY_SYMBOL_OFFLINE_RESOLVE`) so the client records only shared library paths and image-base-relative offsets (`[unresolved]` in raw trace). Resolve later using `tracy-update`:
- `-r`: resolve symbols offline and write a new `.tracy` file.
- `-p`: path substitution rules (can pass multiple) if running on a different filesystem.
- `-a <tool>`: custom `addr2line`-compatible tool (e.g., cross-toolchain `addr2line` or `llvm-addr2line`; works on all platforms including Windows, overriding `DbgHelp`).
- `-A "<args>"`: pass extra arguments verbatim to the resolution tool. For PE (Windows) and Mach-O (Apple) images with non-zero preferred image bases, pass `-A "--relative-address"` for `llvm-addr2line` / `llvm-symbolizer` (ELF needs no adjustment).

> [!IMPORTANT]
> - `tracy-update` performs **no symbol version checking**; mismatched binaries/PDBs produce wrong symbols.
> - Symbol statistics are not retroactively updated after offline resolution and continue reporting unresolved symbols.

---

## 3.18 Automated Data Collection

Tracy automatically collects system-wide telemetry where supported ([02-client-setup-and-build-options.md](./02-client-setup-and-build-options.md#26-feature-support-matrix)).

### 3.18.1 Privilege Elevation

Kernel-level telemetry (context switches, Windows call stack sampling, hardware Vsync) requires elevated privileges on the **profiled application** (not the server):
- **Unix**: run as `root`.
- **Windows**: Run as administrator (or run MSVC elevated so launched apps inherit admin rights).
- **Android**: rooted device ([02-client-setup-and-build-options.md](./02-client-setup-and-build-options.md#21104-android-80)).

Disable kernel access via compile define `TRACY_NO_SYSTEM_TRACING` or runtime environment variable `TRACY_NO_SYSTEM_TRACING=1`.

On Linux, `perf_event` opens 1 file descriptor per logical CPU per active data category, which can exhaust open-file limits on high-core-count CPUs. Work around with `ulimit -n 65536` or disabling unneeded categories.

### 3.18.2 CPU Usage

System-wide CPU load sampled every **100 ms** across all running processes (displayed as a plot).

### 3.18.3 Context Switches

Tracks OS scheduler preemption/resumption per thread so you can distinguish actual execution time from suspended/waiting intervals. Requires privilege elevation; disable with `TRACY_NO_CONTEXT_SWITCH`.

### 3.18.4 CPU Topology

Discovers **package -> die -> core -> thread (logical CPU)** hierarchy. Combined with context switches, this highlights core contention (SMT sharing), L1/L2 cache invalidation (core migration), and L3 cache invalidation (package migration).
- Note: Throughout the Tracy manual, *core* usually refers to a **logical CPU**.

### 3.18.5 Call Stack Sampling

Periodically captures call stacks of running threads without manual markup:
- Requires privilege elevation on **Windows** (default **8 kHz**, OS max); does **not** require root on **Linux/Android** (default **10 kHz**, limited by `kernel.perf_event_max_sample_rate`; running as root on Linux adds kernel stack frames).
- Override sampling frequency (Hz) with `TRACY_SAMPLING_HZ`.
- Disable with `TRACY_NO_SAMPLING`.
- Manual control: define `TRACY_SAMPLING_PROFILER_MANUAL_START` when compiling `TracyClient.cpp`, then call `tracy::BeginSamplingProfiling()` / `tracy::EndSamplingProfiling()` (C API: `TracyCBeginSamplingProfiling()` / `TracyCEndSamplingProfiling()`).

> [!NOTE]
> **Linux sampling rate limits**: If `dmesg` shows `perf: interrupt took too long, lowering kernel.perf_event_max_sample_rate to <value>`, Tracy automatically adapts its period. Raise limits via `sysctl` (`kernel.perf_event_max_sample_rate` or setting `kernel.perf_cpu_time_max_percent=0` with caution).

#### 3.18.5.1 Wait Stacks
Captures call stacks at context switch events to show why a thread slept/waited:
1. Random preemptive multitasking (expected, benign).
2. Expected waits (sleep, mutex wait, I/O).
3. Unexpected waits (e.g., antivirus scanning every file read).

Because wait stacks are triggered by scheduler events rather than unbiased timer ticks, they appear only on the timeline and in the Wait Stacks window—they are **excluded** from sampling statistics, flame graphs, symbol costs, and zone call stack reconstruction. Disable wait stack collection (keeping context switch events) via `TRACY_NO_WAIT_STACKS`.
- **Platform difference**: Windows captures wait stacks when execution **resumes**; Linux captures when the scheduler **preempts** execution.

### 3.18.6 Hardware Sampling

Uses CPU Performance Monitoring Units (PMUs) on **Linux** and **Windows WSL2** (no privilege elevation required; x86 fully supported including Intel PEBS / AMD IBS, select ARM PMUs supported):
1. **Instructions Per Cycle (IPC)**: `#instructions retired / #cycles` (disable via `TRACY_NO_SAMPLE_RETIREMENT`). Higher is better.
2. **Branch miss rate**: `#branch misses / #branch instructions` (disable via `TRACY_NO_SAMPLE_BRANCH`). Lower is better.
3. **Cache miss rate**: `#cache misses / #cache references` (disable via `TRACY_NO_SAMPLE_CACHE`). Lower is better.

> [!WARNING]
> - Hardware PMU counters are scarce; you may not be able to collect all three metrics simultaneously—disable unneeded ones with `TRACY_NO_SAMPLE_*`.
> - **Measurement skid**: Hardware counters trigger asynchronously (~1 per million events), so hits may land on adjacent instructions (e.g., branch miss attributed to a `mul` before/after compare+jump; Intel PEBS has less skid than AMD IBS).
> - Because numerators and denominators come from independent random samples, nonsensical ratios (>100% miss rate) can occur at low sample counts—always verify sample counts.

### 3.18.7 Executable Code Retrieval

Captures machine code for functions **≤ 128 KB** with symbol info for disassembly view (causes a brief capture slowdown at startup as unseen code is fetched). Disable via `TRACY_NO_CODE_TRANSFER`, or strip later via `tracy-update -s C` ([10-capturing-and-cli-tools.md](./10-capturing-and-cli-tools.md#484-data-removal)).

> [!IMPORTANT]
> Never unload runtime modules ([04-markup-core.md](./04-markup-core.md#311-program-data-lifetime)). On Linux, Tracy overrides `dlclose` to prevent shared library unloading.

### 3.18.8 Vertical Synchronization

On Windows and Linux (with kernel access/elevation), captures hardware Vsync events as `[x] Vsync` frame sets per monitor `x` (may differ from application swap cadence due to desktop composition, buffering, or idle display refresh suppression). Disable via `TRACY_NO_VSYNC_CAPTURE`.
