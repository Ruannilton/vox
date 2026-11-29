> Manual sections: Chapter 3 intro, 3.1–3.9, 3.11, 3.19–3.21 (pp. 31–44, 50, 75–76) | Back to [INDEX.md](./INDEX.md)

# Core Client Markup (C++ API)

All user-facing C++ instrumentation is declared in `public/tracy/Tracy.hpp` (include as `#include "tracy/Tracy.hpp"` or `#include "Tracy.hpp"` depending on include path).

Start by instrumenting your application's main loop and top-level calls, then refine deeper hot paths (or use [automated sampling](./06-callstacks-and-system-tracing.md#3185-call-stack-sampling) first to locate hot functions).

---

## 3.1 Handling Text Strings

Tracy macros accept `const char*` strings in two patterns:

1. **Pointer-only macros** (e.g., `TracyMessageL(text)`): The pointed memory **must stay valid and immutable for the entire program lifetime**, including after `main()` exits. In practice, pass string literals (`TracyMessageL("Hello")`).
2. **Pointer + size macros** (e.g., `TracyMessage(text, size)`): Tracy copies `size` bytes (excluding null terminator, e.g. `strlen(text)`) into an internal temporary buffer. Small allocation/copy cost; original pointer may be freed immediately.

Maximum length of any single text string passed to Tracy is **64 KB**.

### 3.1.1 Program Data Lifetime

If you dynamically unload DLLs/shared objects at runtime, string literals and static source-location structs residing in those modules become dangling pointers (or alias newly loaded modules at the same address). Never unload modules containing literals/zones passed to Tracy—or use persistent heap strings / [transient zones](#344-transient-zones).

### 3.1.2 Unique Pointers

Some APIs (`FrameMarkNamed`, `FrameMarkStart`/`End`, `TracyAllocN`/`FreeN`, `TracyFiberEnter`) require the **exact same pointer address** across occurrences of the same logical name. Compilers/linkers may or may not pool identical string literals across translation units (`Enable String Pooling` in MSVC).

Workaround — define a single shared `const char* const`:

```cpp
// In one .cpp file:
const char* const sl_AudioProcessing = "Audio processing";

// In callers:
extern const char* const sl_AudioProcessing;
FrameMarkStart(sl_AudioProcessing);
...
FrameMarkEnd(sl_AudioProcessing);
```

For semi-dynamic names (e.g., numbered workers), allocate a never-freed buffer initialized **once** before passing to Tracy:

```cpp
char* workerId = new char[16];
snprintf(workerId, 16, "Worker %i", id);
FrameMarkStart(workerId);
```

---

## 3.2 Specifying Colors

Specify custom colors in `0xRRGGBB` hexadecimal notation, or use X11 color constants from `common/TracyColor.hpp` (automatically included by `Tracy.hpp`, e.g. `tracy::Color::Coral`).

> [!NOTE]
> Do **not** use `0x000000` for black—`0` is the sentinel for "no custom color". Use `0x000001` instead.

---

## 3.3 Marking Frames

Place `FrameMark` after completing each frame (ideally right after swap buffers / present). Optional for non-frame programs.

### 3.3.1 Secondary Frame Sets

Track additional continuous frame sets with `FrameMarkNamed(name)` (requires pooled unique pointer per [3.1.2](#312-unique-pointers)).

### 3.3.2 Discontinuous Frames

For periodic work with idle gaps (physics steps, audio callbacks), bracket execution with `FrameMarkStart(name)` and `FrameMarkEnd(name)`.

> [!IMPORTANT]
> - Never mix continuous and discontinuous frame marks on the same frame set name.
> - `FrameMarkStart` and `FrameMarkEnd` must be issued in strict order (watch out across threads).
> - Frame set names must use pooled unique pointers ([3.1.2](#312-unique-pointers)).

### 3.3.3 Frame Images

Attach screen captures to main frame set frames via:

```cpp
FrameImage(image, width, height, offset, flip)
```

- `image`: pointer to RGBA pixel data (alpha ignored; data is copied by Tracy).
- `width`, `height`: dimensions **divisible by 4**; scale down (e.g., `320 × 180`) to save RAM and bandwidth (uncompressed 1080p is 8 MB).
- `offset`: how many frames old the image is (for async GPU readback lag).
- `flip`: `true` if the graphics API stores images upside-down (OpenGL: `true`; Vulkan: `false`).

Images are compressed with DXT1 (4 bits/pixel) on a background client thread:

**Table 5: Client compression time of 320 × 180 image**

| Implementation | Required define | Time |
| --- | --- | --- |
| x86 Reference | — | 198.2 µs |
| x86 SSE4.1 | `__SSE4_1__` | 25.4 µs |
| x86 AVX2 | `__AVX2__` | 17.4 µs |
| ARM Reference | — | 1.04 ms |
| ARM32 NEON | `__ARM_NEON` | 529 µs |
| ARM64 NEON | `__ARM_NEON` | 438 µs |

> [!WARNING]
> - Compression runs on a second client thread that wakes periodically even when idle. Define `TRACY_NO_FRAME_IMAGE` to disable frame image support and eliminate this thread.
> - Maximum compressed size per frame image is **256 KB** (`960 × 540` fits within this limit).

#### 3.3.3.1 OpenGL Screen Capture Example

Avoid synchronous `glReadPixels` + CPU resize (stalls GPU pipeline). Instead, downscale on GPU using a 4-slot ring buffer of textures, FBOs, PBOs, and `GLsync` fences:

```cpp
GLuint m_fiTexture[4];
GLuint m_fiFramebuffer[4];
GLuint m_fiPbo[4];
GLsync m_fiFence[4];
int m_fiIdx = 0;
std::vector<int> m_fiQueue;

// Initialization:
glGenTextures(4, m_fiTexture);
glGenFramebuffers(4, m_fiFramebuffer);
glGenBuffers(4, m_fiPbo);
for (int i = 0; i < 4; i++)
{
    glBindTexture(GL_TEXTURE_2D, m_fiTexture[i]);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, 320, 180, 0, GL_RGBA, GL_UNSIGNED_BYTE, nullptr);

    glBindFramebuffer(GL_FRAMEBUFFER, m_fiFramebuffer[i]);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, m_fiTexture[i], 0);

    glBindBuffer(GL_PIXEL_PACK_BUFFER, m_fiPbo[i]);
    glBufferData(GL_PIXEL_PACK_BUFFER, 320 * 180 * 4, nullptr, GL_STREAM_READ);
}

// Step 1 (before capture setup): retrieve completed past captures:
while (!m_fiQueue.empty())
{
    const auto fiIdx = m_fiQueue.front();
    if (glClientWaitSync(m_fiFence[fiIdx], 0, 0) == GL_TIMEOUT_EXPIRED) break;
    glDeleteSync(m_fiFence[fiIdx]);
    glBindBuffer(GL_PIXEL_PACK_BUFFER, m_fiPbo[fiIdx]);
    auto ptr = glMapBufferRange(GL_PIXEL_PACK_BUFFER, 0, 320 * 180 * 4, GL_MAP_READ_BIT);
    FrameImage(ptr, 320, 180, m_fiQueue.size(), true);
    glUnmapBuffer(GL_PIXEL_PACK_BUFFER);
    m_fiQueue.erase(m_fiQueue.begin());
}

// Step 2 (right before swap buffers / present): async downscale + readback:
assert(m_fiQueue.empty() || m_fiQueue.front() != m_fiIdx);
glBindFramebuffer(GL_DRAW_FRAMEBUFFER, m_fiFramebuffer[m_fiIdx]);
glBlitFramebuffer(0, 0, res.x, res.y, 0, 0, 320, 180, GL_COLOR_BUFFER_BIT, GL_LINEAR);
glBindFramebuffer(GL_DRAW_FRAMEBUFFER, 0);
glBindFramebuffer(GL_READ_FRAMEBUFFER, m_fiFramebuffer[m_fiIdx]);
glBindBuffer(GL_PIXEL_PACK_BUFFER, m_fiPbo[m_fiIdx]);
glReadPixels(0, 0, 320, 180, GL_RGBA, GL_UNSIGNED_BYTE, nullptr);
glBindFramebuffer(GL_READ_FRAMEBUFFER, 0);
m_fiFence[m_fiIdx] = glFenceSync(GL_SYNC_GPU_COMMANDS_COMPLETE, 0);
m_fiQueue.emplace_back(m_fiIdx);
m_fiIdx = (m_fiIdx + 1) % 4;
```

For higher visual quality than `glBlitFramebuffer` (which often falls back to nearest-neighbor), blit to a full-size FBO with `GL_LINEAR_MIPMAP_LINEAR`, call `glGenerateMipmap`, and render a full-screen textured quad into the 320×180 FBO before readback.

**Table 6: Frame capture efficiency**

| Resolution | Naïve capture | Proper capture | High quality |
| --- | ---: | ---: | ---: |
| 1280 × 720 | 80 FPS | 4200 FPS | 2800 FPS |
| 2560 × 1440 | 23 FPS | 3300 FPS | 1600 FPS |

---

## 3.4 Marking Zones

RAII macros placed at the start of any scope:
- `ZoneScoped`: records function name, source file, and line.
- `ZoneScopedC(color)`: custom constant `0xRRGGBB` color (must not be runtime-parameterized).
- `ZoneScopedN(name)`: custom static string literal name.
- `ZoneScopedNC(name, color)`: custom name and color.

Annotating the currently active zone:
- `ZoneText(text, size)` / `ZoneTextF(fmt, ...)`: attach one or more text strings.
- `ZoneColor(uint32_t)`: override color dynamically per call.
- `ZoneValue(uint64_t)`: attach numeric value without string formatting cost.
- `ZoneIsActive`: returns `bool` whether current zone is active.
- `ZoneName(text, size)` / `ZoneNameF(fmt, ...)`: per-call display name (does **not** affect statistical grouping in Statistics/Find Zone windows).

> [!IMPORTANT]
> `ZoneScoped*` embeds static source-location structs in program code; the module must remain loaded for the entire program lifetime ([3.1.1](#311-program-data-lifetime)). For unloadable code, use [transient zones](#344-transient-zones).

### 3.4.1 Manual Management of Zone Scope

To start a zone in one function and end it in another, use the C API ([07-c-api-and-bindings.md](./07-c-api-and-bindings.md#3143-zone-markup)).

### 3.4.2 Multiple Zones in One Scope

`ZoneScoped*` creates a stack variable named `___tracy_scoped_zone`. To place multiple zones in one scope, use `ZoneNamed*` with a unique variable name and an `active` boolean:
- `ZoneNamed(varName, active)`, `ZoneNamedN(varName, name, active)`, `ZoneNamedC(varName, color, active)`, `ZoneNamedNC(varName, name, color, active)`.
- Modify via `ZoneTextV(var, text, size)`, `ZoneColorV(var, color)`, `ZoneValueV(var, val)`, `ZoneIsActiveV(var)`, `ZoneNameV(var, text, size)` (or `.Text()`, `.Color()`, `.Value()`, `.IsActive()`, `.Name()` methods). Zone objects cannot be moved or copied.

> [!WARNING]
> **Zone stack rule**: Only the zone currently on **top** of the implicit zone stack can be modified (`Text`, `Name`, etc.). If `Zone1` is open and `Zone2` is created inside it, you cannot modify `Zone1` until `Zone2` goes out of scope.

### 3.4.3 Filtering Zones

The `active` parameter in `ZoneNamed*` can be a runtime boolean or a compile-time constant expression (branchless zero-cost elimination when constant):

```cpp
enum SubSystems {
    Sys_Physics = 1 << 0,
    Sys_Rendering = 1 << 1,
};
#define SUBSYSTEMS (Sys_Physics)

void Physics::Process() {
    ZoneNamed(__tracy, SUBSYSTEMS & Sys_Physics); // always true, no runtime cost
}
void Graphics::Render() {
    ZoneNamed(__tracy, SUBSYSTEMS & Sys_Rendering); // compiled out
}
```

### 3.4.4 Transient Zones

`ZoneTransient(varName, active)` and `ZoneTransientN(varName, name, active)` copy source location strings into heap memory, relaxing the lifetime requirement for unloadable DLLs at higher memory cost. Follow all `ZoneNamed` stack rules.

### 3.4.5 Variable Shadowing

Nested `ZoneScoped` calls inside the same function (e.g., inside a `for` loop) shadow `___tracy_scoped_zone`. Tracy suppresses shadow warnings automatically on clang/GCC/MSVC; define `TRACY_ALLOW_SHADOW_WARNING` to opt out, or use `ZoneNamed` with distinct variable names.

### 3.4.6 Exiting Program from Within a Zone

Calling `exit()` from inside an active zone is unsupported and causes the application to hang waiting for open zones to finish. Workaround: throw a custom exception, catch it in `main()` after scopes unwind, then call `exit()`.

---

## 3.5 Marking Sections

High-level execution phases (e.g., Main Menu, Level 1) that may overlap:

```cpp
struct TracySection {
    explicit TracySection(const char* name) : idx(TracySectionEnter("%s", name)) {}
    ~TracySection() { TracySectionLeave(idx); }
    uint32_t idx;
};
```

- `TracySectionEnter(fmt, ...)` returns a `uint32_t` ID.
- `TracySectionLeave(id)` closes the section.

### 3.5.1 Section Categories

- `TracySectionEnterCategory(category, fmt, ...)` assigns a `uint16_t` category ID (`TracySectionEnter` uses category `0`).
- `TracySectionSetup(category, fmt, ...)` sets the display name for a category (defaults to `Category <id>`).

---

## 3.6 Marking Locks

Replace `std::mutex m_lock;` with:

```cpp
TracyLockable(std::mutex, m_lock);
// or custom global name:
TracyLockableN(std::mutex, m_lock, "Description");
```

- Rename an instance: `LockableName(varname, name, size)`.
- With pre-C++17 `lock_guard` / `unique_lock`: `std::lock_guard<LockableBase(std::mutex)> lock(m_lock);`.
- Optional acquisition location marker after locking: `LockMark(varname)`.
- Shared mutexes: `TracySharedLockable`, `TracySharedLockableN`, `SharedLockableBase` (supports `std::shared_mutex` and `std::shared_timed_mutex`, though timed wait operations are unsupported).

> [!TIP]
> `std::condition_variable` only accepts `std::mutex`. Use `std::condition_variable_any` with Tracy lockable wrappers.

### 3.6.1 Custom Locks

For custom lock instrumentation, inspect `LockableCtx`, `SharedLockableCtx`, `Lockable`, and `SharedLockable` in `TracyLock.hpp`.

---

## 3.7 Plotting Data

- `TracyPlot(name, value)`: emits a numeric sample over time.
- `TracyPlotConfig(name, format, step, fill, color)`:
  - `format`: `tracy::PlotFormatType::Number`, `Memory` (KB/MB), or `Percentage` (`100` = 100%).
  - `step`: `true` for staircase plot, `false` for smooth line.
  - `fill`: `true` to fill under the curve.
  - `color`: `0xRRGGBB` or `0` for auto-derived color from plot name.
  - Default no-op equivalent: `TracyPlotConfig(name, tracy::PlotFormatType::Number, false, true, 0)`.
- Pooled unique pointers for `name` are beneficial though not strictly required.

---

## 3.8 Message Log

- `TracyMessage(text, size)` / `TracyMessageL(text)` (Info severity).
- `TracyMessageC(text, size, color)` / `TracyMessageLC(text, color)`.
- Severity levels: `Trace`, `Debug`, `Info`, `Warning`, `Error`, `Fatal` via `TracyLogString(severity, color, callstackDepth, size, text)` / literal overload:

```cpp
std::string dynStr = "Trace using a dynamic string, blue color, no callstack";
TracyLogString(tracy::MessageSeverity::Trace, 0xFF, 0, dynStr.size(), dynStr.c_str());
TracyLogString(tracy::MessageSeverity::Warning, 0, TRACY_CALLSTACK, "Warning literal");
```

### 3.8.1 Application Information

Use `TracyAppInfo(text, size)` to attach metadata (git revision, `dev`/`prod` environment, etc.) shown in the Trace Information window.

---

## 3.9 Memory Profiling

Track allocations with `TracyAlloc(ptr, size)` and `TracyFree(ptr)`. Reporting order **must** match actual allocation/free order atomically (protect with a mutex):

```cpp
std::mutex memoryLock;

void* operator new(std::size_t count) {
    std::lock_guard lock(memoryLock);
    auto ptr = malloc(count);
    TracyAlloc(ptr, count);
    return ptr;
}

void operator delete(void* ptr) noexcept {
    std::lock_guard lock(memoryLock);
    TracyFree(ptr);
    free(ptr);
}
```

> [!IMPORTANT]
> Every `TracyFree(ptr)` must match an earlier `TracyAlloc(ptr, size)`. Mismatched `malloc`/`delete`, double-allocating the same address without an intervening free, double-freeing, or freeing untracked allocations from external libraries terminates the profiling session (unless `TRACY_ON_DEMAND` is enabled or `TRACY_IGNORE_MEMORY_FAULTS` is set).

For movable/non-stable addresses (GPU handles, defragmenting allocators), pass unique numeric IDs instead of pointers (disables memory map address visualization).

### 3.9.1 Memory Pools

- `TracyAllocN(ptr, size, name)` and `TracyFreeN(ptr, name)` track separate memory pools (`name` must be a pooled unique pointer per [3.1.2](#312-unique-pointers)).
- `TracyMemoryDiscard(name)` marks mass-deallocation resets in arena/linear allocators.

---

## 3.11 Fibers

Fibers, coroutines, and green threads require defining `TRACY_FIBERS` (adds small zone capture overhead).

- Call `TracyFiberEnter(fiber)` (or `TracyFiberEnterHint(fiber, groupHint)`) whenever a fiber starts or resumes (`fiber` must be a pooled unique `const char*` pointer).
- Call `TracyFiberLeave` when returning to the worker/non-fiber scheduler (optional when switching directly between fibers via consecutive `TracyFiberEnter` calls).

```cpp
const char* fiber = "job1";
TracyCZoneCtx zone;

int main() {
    std::thread t1([&] {
        TracyFiberEnter(fiber);
        TracyCZone(ctx, 1);
        zone = ctx;
        sleep(1);
        TracyFiberLeave;
    });
    t1.join();

    std::thread t2([&] {
        TracyFiberEnter(fiber);
        sleep(1);
        TracyCZoneEnd(zone);
        TracyFiberLeave;
    });
    t2.join();
}
```

All zones, messages, and events between `TracyFiberEnter` and `TracyFiberLeave` are attributed to the fiber's separate track, allowing zones to start on one OS thread and end on another.

---

## 3.19 Trace Parameters

Expose interactive controls in the GUI Connection Info popup ([10-capturing-and-cli-tools.md](./10-capturing-and-cli-tools.md#453-connection-information-pop-up)):

```cpp
void Callback(void* data, uint32_t idx, int32_t val);
TracyParameterRegister(callback, data);
TracyParameterSetup(idx, name, type, val);
```

Parameter types:
- `TracyParamTypeInt`: integer field.
- `TracyParamTypeBool`: checkbox.
- `TracyParamTypeTrigger`: button repeating initial `val`.

> [!IMPORTANT]
> Trace parameters make runs user-dependent and do **not** work in headless `tracy-capture`.

---

## 3.20 Source Contents Callback

Supply source files stored inside custom archives/VFS at the end of Tracy's discovery chain ([13-gui-memory-locks-source-and-cpu.md](./13-gui-memory-locks-source-and-cpu.md#5171-source-file-view)):

```cpp
char* Callback(void* data, const char* filename, size_t& size);
TracySourceCallbackRegister(callback, data);
```

- Return `nullptr` if unavailable.
- Otherwise set `size` and return a buffer allocated with `tracy::tracy_malloc_fast(size)` (free unused buffers with `tracy::tracy_free_fast(ptr)`). Files larger than ~256 KB are not transferred.

---

## 3.21 Connection Status

Check whether a server is currently connected using `TracyIsConnected` (returns `bool`).
