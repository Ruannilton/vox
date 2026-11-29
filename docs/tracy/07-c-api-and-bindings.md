> Manual sections: 3.14 (3.14.1–3.14.13) (pp. 56–62) | Back to [INDEX.md](./INDEX.md)

# C API & Implementing Language Bindings

Include `public/tracy/TracyC.h` to instrument C code or build FFI bindings for other languages (Rust, Zig, Odin, C#, etc.).

> [!IMPORTANT]
> Tracy's implementation is written in C++, so even pure C programs or FFI consumers must link against the C++ standard library (and compile `TracyClient.cpp` with a C++ compiler).
> Note: Section 3.14 header notes no C API macro wrapper for Lua; for GPU zones, low-level `___tracy_emit_gpu_*` C functions exist as documented in [3.14.8](#3148-gpu-zones).

---

## 3.14.1 Setting Thread Names

```c
TracyCSetThreadName(name)
```

---

## 3.14.2 Frame Markup

- `TracyCFrameMark`
- `TracyCFrameMarkNamed(name)`
- `TracyCFrameMarkStart(name)`
- `TracyCFrameMarkEnd(name)`
- `TracyCFrameImage(image, width, height, offset, flip)`

See [04-markup-core.md](./04-markup-core.md#33-marking-frames) for pooling and lifetime requirements.

---

## 3.14.3 Zone Markup

Start a zone (creates a local stack struct named `ctx`):
- `TracyCZone(ctx, active)`
- `TracyCZoneN(ctx, name, active)`
- `TracyCZoneC(ctx, color, active)`
- `TracyCZoneNC(ctx, name, color, active)`

Because C has no RAII destructors, you **must** end every zone manually on all return paths (or use GCC/Clang `__attribute__((cleanup))`):
- `TracyCZoneEnd(ctx)`

Attach zone metadata (follow the zone stack top-of-stack rule in [04-markup-core.md](./04-markup-core.md#342-multiple-zones-in-one-scope)):
- `TracyCZoneText(ctx, txt, size)` / `TracyCZoneTextF(ctx, fmt, ...)`
- `TracyCZoneValue(ctx, value)`
- `TracyCZoneName(ctx, txt, size)` / `TracyCZoneNameF(ctx, fmt, ...)`

### 3.14.3.1 Zone Context Data Structure (`TracyCZoneCtx`)

To start a zone in one function and end it in another (or store it in a thread-local stack):
- `ctx` is an opaque, immutable variable of type `TracyCZoneCtx`.
- Copy it **by value/assignment** (`TracyCZoneCtx` may be passed or returned by value). **Never** take or use its address (`&ctx`).
- Every started `TracyCZoneCtx` must be ended **exactly once**.
- A zone **must** end on the **same thread** where it started (unless using [fibers](#3149-fibers)).

### 3.14.3.2 Zone Validation

Because manual C instrumentation can easily miss an exit path, Tracy validates C API zone balance by default (terminating the session on mismatch; see [10-capturing-and-cli-tools.md](./10-capturing-and-cli-tools.md#410-instrumentation-failures)). Define `TRACY_NO_VERIFY` once instrumentation is verified to eliminate validation overhead.

### 3.14.3.3 Transient Zones in C API

No direct transient zone macro exists in `TracyC.h`; implement them using the allocated source-location functions in [3.14.13](#31413-using-the-c-api-to-implement-bindings).

---

## 3.14.4 Section Markup

- `TracyCSectionEnter(fmt, ...)` -> returns `uint32_t` ID
- `TracyCSectionEnterCategory(category, fmt, ...)` -> returns `uint32_t` ID
- `TracyCSectionLeave(id)`
- `TracyCSectionSetup(category, fmt, ...)`

---

## 3.14.5 Lock Markup

Declare a lock context alongside each mutex:

```c
TracyCLockCtx tracy_lock_ctx;
HANDLE lock;
```

Regular lock macros:
- `TracyCLockAnnounce(lock_ctx)` (on lock creation)
- `TracyCLockTerminate(lock_ctx)` (on lock destruction)
- `TracyCLockBeforeLock(lock_ctx)`
- `TracyCLockAfterLock(lock_ctx)`
- `TracyCLockAfterTryLock(lock_ctx, acquired)`
- `TracyCLockBeforeUnlock(lock_ctx)`
- `TracyCLockMark(lock_ctx)` (optional, after acquiring)
- `TracyCLockCustomName(lock_ctx, name, size)`

Example usage:

```c
TracyCLockBeforeLock(tracy_lock_ctx);
WaitForSingleObject(lock, INFINITE);
TracyCLockAfterLock(tracy_lock_ctx);

// Try-lock:
TracyCLockBeforeLock(tracy_lock_ctx);
int acquired = WaitForSingleObject(lock, 200) == WAIT_OBJECT_0;
TracyCLockAfterTryLock(tracy_lock_ctx, acquired);

// Unlock:
TracyCLockBeforeUnlock(tracy_lock_ctx);
ReleaseMutex(lock);
```

Shared lock context (`TracyCSharedLockCtx`) macros:
- `TracyCSharedLockAnnounce(lock_ctx)` / `TracyCSharedLockTerminate(lock_ctx)`
- `TracyCSharedLockBeforeLock(lock_ctx)` / `TracyCSharedLockAfterLock(lock_ctx)` / `TracyCSharedLockBeforeUnlock(lock_ctx)` / `TracyCSharedLockAfterTryLock(lock_ctx, acquired)`
- `TracyCSharedLockBeforeSharedLock(lock_ctx)` / `TracyCSharedLockAfterSharedLock(lock_ctx)` / `TracyCSharedLockBeforeSharedUnlock(lock_ctx)` / `TracyCSharedLockAfterTrySharedLock(lock_ctx, acquired)`
- `TracyCSharedLockMark(lock_ctx)` / `TracyCSharedLockCustomName(lock_ctx, name, size)`

---

## 3.14.6 Memory Profiling

- `TracyCAlloc(ptr, size)` / `TracyCFree(ptr)`
- Memory pools ([04-markup-core.md](./04-markup-core.md#391-memory-pools)): `N`-postfixed macros (`TracyCAllocN`, `TracyCFreeN`, etc.).
- There is no `realloc` macro; emit `TracyCFree` / `TracyCAlloc` according to `realloc` semantics.
- Avoid reporting `TracyCFree` for memory allocated by untracked external/system libraries.

---

## 3.14.7 Plots and Messages

- `TracyCPlot(name, val)` / `TracyCPlotF(name, val)` / `TracyCPlotI(name, val)`
- `TracyCMessage(txt, size)` / `TracyCMessageL(txt)`
- `TracyCMessageC(txt, size, color)` / `TracyCMessageLC(txt, color)`
- `TracyCAppInfo(txt, size)`

---

## 3.14.8 GPU Zones (Low-Level C Interface)

The C API exposes raw GPU emission functions without timestamp-query helpers (use `TracyOpenGL.hpp`, `TracyVulkan.hpp`, etc. as reference implementations). There are two variants: asynchronous (for strictly single-threaded APIs like OpenGL) and `_serial` (ensures global event ordering across threads).

Key functions:
- `___tracy_emit_gpu_new_context` (or `_serial`): parameters `context` (8-bit ID `0–255`), `gpuTime`, `period`, `flags`, `type`.
- `___tracy_emit_gpu_context_name`: set context display name.
- `___tracy_emit_gpu_zone_begin_alloc`: takes `srcloc` (from `___tracy_alloc_srcloc` or `___tracy_alloc_srcloc_name`) and per-frame unique `queryId`.
- `___tracy_emit_gpu_zone_end`: ends GPU zone.
- `___tracy_emit_gpu_time`: emit resolved GPU timestamps (after all timestamps for a frame are emitted, `queryId` values can be reused).
- `___tracy_emit_gpu_time_sync`: periodic CPU/GPU clock resync (causes CPU/GPU pipeline stall; do not call every frame).

> [!IMPORTANT]
> **On-demand GPU zone pitfall**: When using `TRACY_ON_DEMAND`, read `TracyCIsConnected` **once** per zone and use that same boolean for **both** `___tracy_emit_gpu_zone_begin_alloc` and `___tracy_emit_gpu_zone_end`. Otherwise Tracy may receive a zone end without a matching zone begin.

---

## 3.14.9 Fibers

- `TracyCFiberEnter(fiber)`
- `TracyCFiberLeave`

Follow all rules in [04-markup-core.md](./04-markup-core.md#311-fibers).

---

## 3.14.10 Connection Status

- `TracyCIsConnected`

---

## 3.14.11 Getting Time

- `___tracy_get_time()` (equivalent to C++ `Profiler::GetTime()`).

---

## 3.14.12 Call Stacks

Append `S` to C API macros and pass capture depth: `TracyCZoneS`, `TracyCZoneNS`, `TracyCZoneCS`, `TracyCZoneNCS`, `TracyCAllocS`, `TracyCFreeS`, etc.

---

## 3.14.13 Using the C API to Implement Bindings

Functions prefixed with `___tracy_` are exposed specifically for implementing FFI bindings in other languages:

- `___tracy_startup_profiler(void)` / `___tracy_shutdown_profiler(void)` (manual lifetime)
- `___tracy_alloc_srcloc(uint32_t line, const char* source, size_t sourceSz, const char* function, size_t functionSz)` -> returns `uint64_t`
- `___tracy_alloc_srcloc_name(uint32_t line, const char* source, size_t sourceSz, const char* function, size_t functionSz, const char* name, size_t nameSz)` -> returns `uint64_t`
  - Exclude any trailing null terminators from `sourceSz`, `functionSz`, `nameSz`.
  - Strings do **not** need to stay alive after `___tracy_alloc_srcloc*` returns.
- Pass the allocated `uint64_t` to:
  - `___tracy_emit_zone_begin_alloc(srcloc, active)`
  - `___tracy_emit_zone_begin_alloc_callstack(srcloc, depth, active)`
  - Returns `TracyCZoneCtx` (handle via `TracyCZoneEnd` / `___tracy_emit_zone_end`).

> [!IMPORTANT]
> - An allocated `srcloc` handle is **single-use (consumed)** when passed to `___tracy_emit_zone_begin_alloc*`. Allocate a fresh `srcloc` for every zone begin event, even when location strings are identical.
> - When calling `___tracy_*` functions directly from bindings, you must manually guard/disable calls when `TRACY_ENABLE` is not defined.
