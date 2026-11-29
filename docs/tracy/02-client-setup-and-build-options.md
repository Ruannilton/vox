> Manual sections: Chapter 2 intro, 2.1 (2.1.1–2.1.14), 2.4, 2.5, 2.6 (pp. 13–24, 29–31) | Back to [INDEX.md](./INDEX.md)

# Client Setup, Build Options, Platforms & Limitations

Tracy Profiler supports **MSVC**, **GCC**, and **clang** (requires **C++11** or newer).

Confirmed working platforms:
- Windows (x86, x64, ARM64 — ARM64 GUI/client requires "OpenCL, OpenGL, and Vulkan Compatibility Pack" from Microsoft Store)
- Linux (x86, x64, ARM, ARM64)
- Android (ARM, ARM64, x86)
- FreeBSD (x64)
- WSL (x64)
- OSX (x64)
- iOS (ARM, ARM64)
- QNX (x64)

Unofficially reported working (after extending the system integration layer): PlayStation 4, Xbox One, Nintendo Switch, Google Stadia. MinGW previously worked but is not actively maintained.

---

## 2.1 Initial Client Setup

Recommended integration: add Tracy as a git submodule (or copy the `public` directory into your project).

- **Version choice**:
  - Last version-tagged revision: stable UI and network protocol, no bug fixes backported.
  - `master` branch: latest features and all bug fixes/PRs, expected to be usable without strict guarantees.

Add `public/TracyClient.cpp` to your build, and add either `public` (to `#include "tracy/Tracy.hpp"`) or `public/tracy` (to `#include "Tracy.hpp"`) to your include paths.

By default, Tracy is **disabled** so production builds incur zero instrumentation overhead. Enable profiling in a dedicated configuration by defining `TRACY_ENABLE`.

> [!IMPORTANT]
> - Spell the macro `TRACY_ENABLE` (no trailing `D`). Define it globally across **all** files (e.g., via `CFLAGS`/`CXXFLAGS`), not as a `#define` in only some source files.
> - Tracy checks whether a macro is *defined* (`#ifdef`), not its numeric value (unless specified otherwise). Writing `TRACY_ENABLE=0` still enables Tracy!
> - Always profile **optimized release builds** with native CPU instructions enabled (e.g., `-march=native`); debug builds alter program behavior with unoptimized code and extra checks.
> - On **Unix**, link `libpthread` and `libdl`. On **BSD**, also link `libexecinfo`.

### 2.1.1 Static Library

When linking Tracy as a static library, linkers drop unreferenced symbols. If you want sampling-only profiling with **no** manual Tracy macros in your code, add `TracyNoop` somewhere (e.g., in `main`) so the linker pulls in the Tracy client library.

### 2.1.2 CMake Integration

Submodule usage:

```cmake
# Set options before add_subdirectory
# Available: TRACY_ENABLE, TRACY_LTO, TRACY_ON_DEMAND, TRACY_NO_BROADCAST,
# TRACY_NO_CODE_TRANSFER, ...
option(TRACY_ENABLE "" ON)
option(TRACY_ON_DEMAND "" ON)
add_subdirectory(3rdparty/tracy) # target: TracyClient or alias Tracy::TracyClient

target_link_libraries(<TARGET> PUBLIC Tracy::TracyClient)
```

`TRACY_ENABLE` defaults to `OFF`.

With CMake 3.11+, you can use `FetchContent`:

```cmake
FetchContent_Declare(
  tracy
  GIT_REPOSITORY https://github.com/wolfpld/tracy.git
  GIT_TAG master
  GIT_SHALLOW TRUE
  GIT_PROGRESS TRUE
)
FetchContent_MakeAvailable(tracy)

target_link_libraries(<TARGET> PUBLIC TracyClient)
```

If enabling whole-project LTO via `CMAKE_INTERPROCEDURAL_OPTIMIZATION` causes issues, set `TRACY_LTO` to enable LTO only on Tracy itself.

### 2.1.3 Build Options

All options default to `OFF` except `TRACY_STATIC` (defaults to the opposite of `BUILD_SHARED_LIBS`), `TRACY_CALLSTACK`, and `TRACY_PLATFORM_HEADER` (value options). Enabled CMake options are forwarded as preprocessor defines; note that some options alter how `TracyClient` itself is built and cannot be applied solely via local macros.

**Table 2: Tracy CMake options**

| Option | Description |
| --- | --- |
| **Basic setup** | |
| `TRACY_ENABLE` | Enable profiling. Without it, instrumentation is compiled out and the client does nothing. |
| `TRACY_ON_DEMAND` | Collect data only while the profiler is connected, instead of starting at program launch ([2.1.6](#216-on-demand-profiling)). |
| `TRACY_NO_EXIT` | Don't let the client exit until all profiling data has been sent to the server. Useful for short-lived apps. |
| `TRACY_STATIC` | Build the client as static (`ON`) or shared (`OFF`) library. Multi-DLL projects need a shared library ([2.1.9](#219-setup-for-multi-dll-projects)). |
| `TRACY_LTO` | Enable link-time optimization of the client library itself. |
| **Networking** | |
| `TRACY_NO_BROADCAST` | Don't announce the client's presence on the local network. Manual connections still work. |
| `TRACY_ONLY_LOCALHOST` | Listen for connections only on the `localhost` interface. |
| `TRACY_ONLY_IPV4` | Accept connections only on IPv4 addresses, disabling IPv6 support. |
| **Data collection** | |
| `TRACY_NO_SYSTEM_TRACING` | Prevent the client from accessing kernel data, disabling all system-level tracing ([06-callstacks-and-system-tracing.md](./06-callstacks-and-system-tracing.md)). |
| `TRACY_NO_CONTEXT_SWITCH` | Disable capture of context switch data. |
| `TRACY_NO_SAMPLING` | Disable call stack sampling. |
| `TRACY_NO_WAIT_STACKS` | Disable capture of context switch call stacks while keeping context switch events. |
| `TRACY_NO_VSYNC_CAPTURE` | Disable capture of hardware Vsync events. |
| `TRACY_NO_CODE_TRANSFER` | Disable retrieval of the program's machine code and source files. |
| `TRACY_NO_FRAME_IMAGE` | Disable frame image support and its compression thread ([04-markup-core.md](./04-markup-core.md#333-frame-images)). |
| `TRACY_NO_CRASH_HANDLER` | Don't install the crash handler ([2.5](#25-crash-handling)). |
| `TRACY_NO_VERIFY` | Disable validation of C API instrumentation correctness ([07-c-api-and-bindings.md](./07-c-api-and-bindings.md)). |
| `TRACY_FIBERS` | Enable fiber support (opt-in due to extra cost on zone capture; [04-markup-core.md](./04-markup-core.md#311-fibers)). |
| `TRACY_IGNORE_MEMORY_FAULTS` | Don't report instrumentation failures for unmatched frees or repeated allocations of the same address. |
| `TRACY_OPENGL_AUTO_CALIBRATION` | Periodically correct OpenGL GPU/CPU clock drift, at the cost of a CPU/GPU sync each time ([05-gpu-profiling.md](./05-gpu-profiling.md)). |
| `TRACY_ROCPROF_CALIBRATION` | Periodically correct ROCm GPU/CPU clock drift (requires `rocprofiler-sdk`). |
| **Call stacks and symbols** | |
| `TRACY_CALLSTACK` | Call stack capture depth; makes non-`S` zone macros collect call stacks ([06-callstacks-and-system-tracing.md](./06-callstacks-and-system-tracing.md)). |
| `TRACY_NO_CALLSTACK` | Disable all call stack functionality. |
| `TRACY_NO_CALLSTACK_INLINES` | Don't resolve inline frames (which can be very slow on Windows). |
| `TRACY_LIBUNWIND_BACKTRACE` | Capture call stacks using `libunwind` (may be faster than default; links `libunwind`). |
| `TRACY_DEBUGINFOD` | Enable on-demand debug symbol delivery through `debuginfod` (links `libdebuginfod`). |
| `TRACY_SYMBOL_OFFLINE_RESOLVE` | Record only image paths and offsets, deferring symbol resolution to `tracy-update`. |
| `TRACY_LIBBACKTRACE_ELF_DYNLOAD_SUPPORT` | Let `libbacktrace` resolve symbols in ELF objects loaded after initial symbol resolution. |
| `TRACY_DEMANGLE` | Disable built-in symbol demangler; you must provide `__tracy_demangle`. |
| **Timers** | |
| `TRACY_TIMER_FALLBACK` | Compile in a lower-resolution timer as backup when the hardware timer is unavailable (Table 3). |
| `TRACY_DISALLOW_HW_TIMER` | Never use the hardware timer even if it appears available. Requires `TRACY_TIMER_FALLBACK`. |
| **Special environments** | |
| `TRACY_MANUAL_LIFETIME` | Expose `StartupProfiler` and `ShutdownProfiler` for manual lifetime management ([2.1.9](#219-setup-for-multi-dll-projects)). |
| `TRACY_PLATFORM_HEADER` | Path to a header providing `TRACY_HAS_CUSTOM_*` hooks for unsupported platforms ([2.1.11](#2111-porting-to-unsupported-platforms)). |
| `TRACY_PATCHABLE_NOPSLEDS` | Emit nopsleds before timer reads so tools like `rr` can patch them. |
| **Diagnostics** | |
| `TRACY_VERBOSE` | Print detailed detected-feature diagnostics to `stderr` ([2.1.12](#2112-troubleshooting)). |
| `TRACY_NO_INTERNAL_MESSAGE` | Don't send profiler internal diagnostic messages to the server. |
| `TRACY_ASSERT` | Route client internal checks through a custom `TRACY_ASSERT(condition)` macro defined before including Tracy headers. |

### 2.1.4 Meson Integration

Place `subprojects/tracy.wrap`:

```ini
[wrap-git]
url = https://github.com/wolfpld/tracy.git
revision = head
depth = 1
```

In `meson.options` (use exact name `tracy_enable` so subproject options inherit it):

```meson
option('tracy_enable', type: 'boolean', value: false, description: 'Enable profiling')
```

In `meson.build`:

```meson
tracy = dependency('tracy', static: true)

if get_option('tracy_enable') and get_option('buildtype') != 'debugoptimized'
  warning('Profiling builds should set --buildtype=debugoptimized')
endif
```

Setup command example (Meson subproject options are lowercased without the `TRACY_` prefix, except `tracy_enable`):

```sh
meson setup build --buildtype=debugoptimized -Dtracy_enable=true -Dtracy:on_demand=true
```

### 2.1.5 Short-lived Applications

For short-lived programs (e.g., finishing in 1 second), set environment variable `TRACY_NO_EXIT=1` or define `TRACY_NO_EXIT`. Tracy will wait at exit until a server connects and downloads all profiling data.

### 2.1.6 On-demand Profiling

By default, Tracy begins recording events before `main()`, storing them in system RAM (never freed, reused for new events—can grow to gigabytes) until the first server connection. Without on-demand mode, a second connection cannot be performed.

Defining `TRACY_ON_DEMAND` records events **only while connected** to a server. Each connection produces a separate capture. A zone appears in a capture only if **both** its begin and end events occur during that connection:
- If disconnected while a zone is open, the end event is dropped and the zone stays unclosed in that capture.
- Zones opened and closed during a later connection while an older zone is still open appear as top-level zones in the new capture.

> [!WARNING]
> `TRACY_ON_DEMAND` adds extra bookkeeping overhead to every profiling event to maintain a coherent state for the profiler.

### 2.1.7 Client Discovery

Clients broadcast presence over UDP on the local network unless `TRACY_NO_BROADCAST` is defined. Customize the broadcast application name using `TracySetProgramName(name)`.

### 2.1.8 Client Network Interface

- Listen on localhost only: define `TRACY_ONLY_LOCALHOST` at compile time or set `TRACY_ONLY_LOCALHOST=1` at runtime.
- Bind a specific client address (e.g., required on QNX): define `TRACY_CLIENT_ADDRESS` as the string address at compile time.
- Listen on IPv4 only (disabling IPv6 default with IPv4 fallback): define `TRACY_ONLY_IPV4` at compile time or set `TRACY_ONLY_IPV4=1` at runtime.

### 2.1.9 Setup for Multi-DLL Projects

Do **not** compile `TracyClient.cpp` into multiple DLLs/shared objects—that creates duplicate profiler instances. Instead:

1. Build a single shared profiler DLL containing `public/TracyClient.cpp` (e.g., via `TRACY_STATIC=OFF`).
2. Link the executable and all profiled DLLs against this shared DLL.
3. On Windows (MSVC or MinGW), define `TRACY_IMPORTS` in the application and DLLs consuming the profiler DLL.

If loading/unloading DLLs at runtime causes crashes or freezes, define `TRACY_MANUAL_LIFETIME`:
- Exposes `StartupProfiler()` and `ShutdownProfiler()`.
- Using any instrumentation before `StartupProfiler()` or after `ShutdownProfiler()` is an error. Guard conditional instrumentation with `TracyIsStarted`.
- If initialized, `ShutdownProfiler()` must be called before program exit.

> [!IMPORTANT]
> Every executable and DLL linked against Tracy **must** use the exact same set of `TRACY_*` feature macros. Tracy encodes build options into internal mangled symbol names (see `public/client/TracyMangle.hpp`), producing linker errors like:
> `unresolved external symbol "int __cdecl GetProfiler_CFG_E1_OD1_DI0_ML0_F0_DHT0_TF0(void)"`
> **Exception**: If your code omits `TRACY_ENABLE` while the library has it enabled, linking succeeds silently yet Tracy still starts up and tries to connect.

### 2.1.10 Problematic Platforms

#### 2.1.10.1 Microsoft Visual Studio
Disable **Edit And Continue** (`C/C++ -> General -> Debug Information Format` — do **not** use `/ZI`), which breaks standard `__LINE__` constexpr behavior and causes errors such as `error C2131: expression did not evaluate to a constant` or `see usage of '__LINE__Var'`.

#### 2.1.10.2 Universal Windows Platform (UWP)
- Call stack sampling and system profiling are unavailable.
- Remote network connections require the `privateNetworkClientServer` capability; localhost requires an inbound loopback exemption.

#### 2.1.10.3 Apple (macOS / iOS)
- Higher profiling performance overhead than other platforms.
- No support for `TRACY_NO_EXIT`.
- Profiling is interrupted upon application exit (can lose trailing zones, memory events, or source location names).
- OpenGL cannot be profiled.

#### 2.1.10.4 Android 8.0+
Google blocks `/proc` access from Android 8.0 onward. On a rooted device, run as root shell to restore system stats, context switches, and performance counters:

```sh
setenforce 0
mount -o remount,hidepid=0 /proc
echo -1 > /proc/sys/kernel/perf_event_paranoid
echo 0 > /proc/sys/kernel/kptr_restrict
```

#### 2.1.10.5 Virtual Machines
Run Tracy on bare metal whenever possible. Virtualization/cloud VMs degrade timestamp precision, fail `RDTSC`/invariant TSC checks, reduce sampling frequency, or omit sample timestamps.

Workarounds:
- `TRACY_TIMER_FALLBACK`: compiles lower-resolution backup timer (`TRACY_TIMER_QPC` on Windows gives even lower resolution).
- `TRACY_DISALLOW_HW_TIMER` (requires `TRACY_TIMER_FALLBACK`): forces the fallback timer even if hardware timer appears available.

**Table 3: Timer options interaction**

| Scenario | HW timer | Fallback timer |
| --- | --- | --- |
| Neither defined | Used | Not compiled in |
| Only `TRACY_TIMER_FALLBACK` | Used | Compiled in as backup |
| `TRACY_DISALLOW_HW_TIMER` + `TRACY_TIMER_FALLBACK` | Disabled | Used |

#### 2.1.10.6 Docker on Linux
Basic features work out of the box; for CPU sampling features, launch the container with elevated privileges (tested on Ubuntu 22.04.3, Docker 24.0.4):
- `--privileged`
- `--mount "type=bind,source=/sys/kernel/debug,target=/sys/kernel/debug,readonly"`
- `--user 0:0`
- `--pid=host`

### 2.1.11 Porting to Unsupported Platforms

Point Tracy to a custom platform header without modifying Tracy's internal `#if` chains:

```text
-DTRACY_PLATFORM_HEADER="\"my_platform.h\""
```

Inside your header, enable hooks with `TRACY_HAS_CUSTOM_*` and declare the matching functions (implement them in a separate linked translation unit; see `examples/CustomPlatform/CustomPlatform(.h|.cpp)` for contracts):
- `TRACY_HAS_CUSTOM_THREAD_ID` -> `tracy::PlatformGetThreadId()` (**Required**)
- `TRACY_HAS_CUSTOM_USER_INFO` -> `tracy::PlatformGetHostname()`, `tracy::PlatformGetUserLogin()`, `tracy::PlatformGetUserFullName()`
- `TRACY_HAS_CUSTOM_SAFE_COPY` -> `tracy::PlatformSafeMemcpy()`
- `TRACY_HAS_CUSTOM_ALLOCATOR` -> `tracy::PlatformMalloc()`, `tracy::PlatformFree()`, `tracy::PlatformRealloc()`, `tracy::PlatformAllocatorInit()`, `tracy::PlatformAllocatorThreadInit()`, `tracy::PlatformAllocatorFinalize()`, `tracy::PlatformAllocatorThreadFinalize()`

Other platform subsystems (call stacks, context switches, crash handling, system tracing) should be disabled with `TRACY_NO_*` macros if unsupported.

> [!IMPORTANT]
> Only place `TRACY_HAS_CUSTOM_*` hooks and `Platform*` declarations in `TRACY_PLATFORM_HEADER`. Do **not** set `TRACY_ENABLE` or `TRACY_ON_DEMAND` there, as `Tracy.hpp` checks them before including the platform header.

### 2.1.12 Troubleshooting

- Diagnostics are sent as Message logs to the server by default (disable via `TRACY_NO_INTERNAL_MESSAGE`).
- Define `TRACY_VERBOSE` to print detected feature diagnostics to `stderr`.

### 2.1.13 Changing Network Port

Default port is **8086** (TCP for data, UDP for discovery broadcasts).
- `TRACY_DATA_PORT`: override data TCP port.
- `TRACY_BROADCAST_PORT`: override UDP broadcast port.
- `TRACY_PORT` (macro or runtime environment variable): override both (data port at runtime without recompiling; specific macros have higher priority).
- If no custom port is set and 8086 is busy, Tracy tries subsequent ports automatically. Query the bound TCP port via the `TracyPort` macro (returns `0` if unbound).

> [!IMPORTANT]
> Ensure firewalls and anti-virus software do not block Tracy's listening port.

### 2.1.14 Limitations

- Maximum **65,535** unique threads per lock.
- Maximum **65,534** unique source locations (split 50/50 between native static source locations and dynamic source locations such as Lua).
- Recursive zones at any point in a zone stack: each unique source location may appear at most **255** times.
- Maximum profiling session duration: **1.6 days** ($2^{47}$ ns), including on-demand sessions.
- Maximum **4 billion** ($2^{32}$) memory free events.
- Maximum **16 million** ($2^{24}$) unique captured call stacks.
- Hardware assumptions: **little-endian** CPU, **48-bit** virtual address space, and server CPU capable of handling **misaligned memory accesses**.

---

## 2.4 Naming Threads

Use `tracy::SetThreadName(name)` (from `public/common/TracySystem.hpp`) rather than OS thread-naming APIs, which have limited capabilities. You can also assign a grouping hint with `tracy::SetThreadNameWithHint(name, int32_t groupHint)` (default/main thread is `0`). Context switch capture attempts to read OS thread names as a fallback only.

### 2.4.1 Source Location Data Customization

Override `TracyFunction`, `TracyFile`, and `TracyLine` (defaulting to `__FUNCTION__`, `__FILE__`, `__LINE__`) **before** including `tracy/Tracy.hpp`:

```cpp
#if defined(__clang__) || defined(__GNUC__)
#  define TracyFunction __PRETTY_FUNCTION__
#elif defined(_MSC_VER)
#  define TracyFunction __FUNCSIG__
#endif

#include <tracy/Tracy.hpp>
```

---

## 2.5 Crash Handling

On supported platforms, Tracy intercepts crashes (segfaults, null dereferences, division by zero) to flush remaining profiling data and send a crash report (reason + call stack) to the server. Disable via `TRACY_NO_CRASH_HANDLER`.

> [!WARNING]
> - **MSVC**: The attached debugger intercepts exceptions first. Choose **Continue** in the debugger dialog to let Tracy finish flushing data.
> - **Linux**: Uses `SIGPWR` by default. If your app/runtime (e.g., Mono GC) uses `SIGPWR`, change it with `TRACY_CRASH_SIGNAL` to an unused signal (see `man 7 signal`).

---

## 2.6 Feature Support Matrix

**Table 4: Feature support matrix**

| Feature | Windows | Linux | Android | OSX | iOS | BSD | QNX |
| --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| Profiling program init | ✓ | ✓ | ✓ | Unsupported | Unsupported | ✓ | ✓ |
| CPU zones | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Locks | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Plots | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Messages | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Memory | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✗ |
| GPU zones (OpenGL) | ✓ | ✓ | ✓ | Unsupported | Unsupported | | ✗ |
| GPU zones (Vulkan) | ✓ | ✓ | ✓ | ✓ | ✓ | | ✗ |
| GPU zones (Metal) | ✗ | ✗ | ✗ | ✓ (M1+) | ✓ (M1+) | ✗ | ✗ |
| GPU zones (CUDA) | ✓ | ✓ | ✗ | ✗ | ✗ | ? | ✗ |
| GPU zones (WebGPU) | ✓ | ✓ | ✓ | ✓ | ✓ | ? | ? |
| Call stacks | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✗ |
| Symbol resolution | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Crash handling | ✓ | ✓ | ✓ | ✗ | ✗ | ✗ | ✗ |
| CPU usage probing | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✗ |
| Context switches | ✓ | ✓ | ✓ | ✗ | Unsupported | ✗ | ✗ |
| Wait stacks | ✓ | ✓ | ✓ | ✗ | Unsupported | ✗ | ✗ |
| CPU topology information | ✓ | ✓ | ✓ | ✗ | ✗ | ✗ | ✗ |
| Call stack sampling | ✓ | ✓ | ✓ | ✗ | Unsupported | ✗ | ✗ |
| Hardware sampling | ✓ (WSL2) | ✓ | ✓ | ✗ | Unsupported | ✗ | ✗ |
| VSync capture | ✓ | ✓ | ✗ | ✗ | ✗ | ✗ | ✗ |
