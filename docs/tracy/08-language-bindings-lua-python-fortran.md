> Manual sections: 3.13 (3.13.1–3.13.3), 3.15 (3.15.1–3.15.2), 3.17 (3.17.1–3.17.10) (pp. 55–56, 62–64, 67–71) | Back to [INDEX.md](./INDEX.md)

# Language Bindings: Lua, Python & Fortran

## 3.13 Lua Support

Include `public/tracy/TracyLua.hpp` in your C++ Lua wrapper and register bindings with `tracy::LuaRegister(lua_State*)`.

Lua instrumentation API:
- `tracy.ZoneBegin()` / `tracy.ZoneBeginN(name)` (keep `name` constant for statistical grouping)
- `tracy.ZoneEnd()` — **must** be called manually on **all** return paths (Lua has no deterministic scope destructors)
- `tracy.ZoneText(text)`
- `tracy.Message(text)`
- `tracy.ZoneName(text)` (per-call display name)

Lua instrumentation allocates dynamic source locations, roughly doubling data collection cost compared to C++ zones.

### 3.13.1 Call Stacks

Use `tracy.ZoneBeginS(depth)` or `tracy.ZoneBeginNS(name, depth)` (or define `TRACY_CALLSTACK` globally). Requires platform support for native call stacks. `depth` applies to both Lua and native stacks:

$$\text{Cost}_{\text{total}}(\text{depth}) = \begin{cases} \text{Cost}_{\text{Lua}}(\text{depth}) + \text{Cost}_{\text{native}}(\text{depth}) & \text{when } \text{depth} \le 13 \\ \text{Cost}_{\text{Lua}}(\text{depth}) + \text{Cost}_{\text{native}}(13) & \text{when } \text{depth} > 13 \end{cases}$$

**Table 8: Median times of Lua zone capture with call stack** (x64, 13 native frames)

| Depth | Time |
| ---: | ---: |
| 1 | 707 ns |
| 2 | 699 ns |
| 3 | 624 ns |
| 4 | 727 ns |
| 5 | 836 ns |
| 10 | 1.77 µs |
| 15 | 2.44 µs |
| 20 | 2.51 µs |
| 25 | 2.98 µs |
| 30 | 3.6 µs |
| 35 | 4.33 µs |
| 40 | 5.17 µs |
| 45 | 6.01 µs |
| 50 | 6.99 µs |
| 55 | 8.11 µs |
| 60 | 9.17 µs |

### 3.13.2 Instrumentation Cleanup

When `TRACY_ENABLE` is off, Lua calls still incur VM no-op overhead. Call `tracy::LuaRemove(char* script)` before executing scripts to replace `tracy.*` calls with whitespace (no-op when Tracy is enabled).

### 3.13.3 Automatic Instrumentation

Automatically instrument Lua function calls/returns using `tracy::LuaHook(lua_State*, lua_Debug*)` with `LUA_MASKCALL | LUA_MASKRET`:

```cpp
lua_sethook(L, tracy::LuaHook, LUA_MASKCALL | LUA_MASKRET, 0);
// or call tracy::LuaHook(L, ar) inside an existing hook
```

---

## 3.15 Python API

Python bindings use `pybind11` over a shared `TracyClient` library, allowing unified traces across Python and C/C++ extensions that link to the same shared `TracyClient`.

### 3.15.1 Bindings Example

```python
#!/usr/bin/env python3
# -*- coding: utf-8 -*-

from time import sleep
import numpy as np
import tracy_client as tracy

@tracy.ScopedFrameDecorator("framed")
@tracy.ScopedZoneDecorator(name="work", color=tracy.ColorType.Red4)
def work():
    sleep(0.05)

def main():
    assert tracy.program_name("MyApp")
    assert tracy.app_info("this is a python app")
    tracy.thread_name("python")

    plot_id = tracy.plot_config("plot", tracy.PlotFormatType.Number)
    assert plot_id is not None
    mem_id = None
    index = 0

    while True:
        with tracy.ScopedZone(name="test", color=tracy.ColorType.Coral) as zone:
            index += 1
            tracy.frame_mark()

            inner = tracy.ScopedZone(depth=5, color=tracy.ColorType.Coral)
            inner.color(index % 5)
            inner.name(str(index))
            inner.enter()

            if index % 2:
                tracy.alloc(44, index)
            else:
                tracy.free(44)

            if not index % 2:
                if mem_id is None:
                    mem_id = tracy.alloc(1337000000, index, name="named", depth=4)
                    assert mem_id is not None
                else:
                    tracy.alloc(1337000000, index, id=mem_id, depth=4)
            else:
                tracy.free(1337000000, mem_id, 4)

            with tracy.ScopedFrame("custom"):
                image = np.full([400, 400, 4], index, dtype=np.uint8)
                assert tracy.frame_image(image.tobytes(), 400, 400)

            inner.exit()
            zone.text(index)

            assert tracy.message(f"we are at index {index}")
            assert tracy.message(f"we are at index {index}", tracy.ColorType.Coral)
            assert tracy.plot(plot_id, index)
            work()
            sleep(0.1)

if __name__ == "__main__":
    main()
```

Note how returned IDs (`plot_id`, `mem_id`) satisfy Tracy's unique-pointer requirements ([04-markup-core.md](./04-markup-core.md#312-unique-pointers)).

### 3.15.2 Building the Python Package

```sh
cd ../python
pip wheel .
# With CMake overrides:
pip wheel . --config-settings cmake.define.TRACY_ENABLE=OFF
```

Python-specific CMake options:
- `BUFFER_SIZE` (default `128`): size of global never-freed pointer buffer for frame marks, plots, and memory pool names.
- `NAME_LENGTH` (default `128`): max name length stored in that buffer.
- `EXTERNAL_PYBIND11`: skip downloading `pybind11` when embedded in a project that already provides it.

---

## 3.17 Fortran API

Exposed via the `tracy` Fortran module (FORTRAN 77 unsupported; locks and GPU zones unsupported). Requires a C++ compiler and linking the C++ standard library; mixed Fortran/C++ projects must use the same compiler family/version for both.

### 3.17.1 First Steps

#### 3.17.1.1 CMake Integration
```cmake
option(TRACY_ENABLE "" ON)
option(TRACY_Fortran "" ON)
option(TRACY_MANUAL_LIFETIME "" ON)
add_subdirectory(3rdparty/tracy)

target_link_libraries(<TARGET> PUBLIC Tracy::TracyClientF90)
# For LTO, link both (must use same compiler vendor+version for all languages):
target_link_libraries(<TARGET> PUBLIC Tracy::TracyClient Tracy::TracyClientF90)
```
Also works via `FetchContent` (`TracyClientF90` / `TracyClient`).

#### 3.17.1.2 `tracy` Module & 3.17.1.3 Manual Start/Stop
Call `tracy_startup_profiler()` at start and `tracy_shutdown_profiler()` on all exit branches; query status with `tracy_profiler_started()`. Guard calls with `#ifdef TRACY_ENABLE`. (Tip: `stop` and `error stop` can be intercepted at `exit` on Unix.)

#### 3.17.1.4 Example Usage
```fortran
program main
#ifdef TRACY_ENABLE
    use tracy
#endif
    implicit none

#ifdef TRACY_ENABLE
    if (.not. tracy_profiler_started()) call tracy_startup_profiler()
    do while (.not. tracy_connected())
        call sleep(1) ! GNU extension
    end do
#endif

    ! do something useful

#ifdef TRACY_ENABLE
    call tracy_shutdown_profiler()
#endif
end program main
```

### 3.17.2 – 3.17.10 Fortran API Reference

- **Thread names**: `tracy_set_thread_name(name)`
- **Zones**: `ctx = tracy_zone_begin(...)` accepting either `type(tracy_source_location_data)` (null-terminated strings) or `integer(c_int64_t)` ID from `tracy_alloc_srcloc(line, source, function_name, zone_name, color)`; end with `tracy_zone_end(ctx)` (automatic finalizers unsupported before GCC 10). Set properties with `tracy_zone_set_properties(ctx, text, name, color, value)`. Disable manual zone validation with `TRACY_NO_VERIFY`.
- **Frames**: `tracy_frame_mark(name)`, `tracy_frame_start(name)`, `tracy_frame_end(name)` (`name` optional or null-terminated constant string); `tracy_image(image, w, h, offset, flip)` (also supports 2D `integer(c_int32_t)` matrices).
- **Memory**: `tracy_memory_alloc(ptr, size, name, depth)`, `tracy_memory_free(ptr, name, depth)` (cannot hook `allocate`/`deallocate` directly; useful for stack/tape allocators; optional null-terminated pool `name`).
- **Plots & Messages**: `tracy_message(msg, color, depth)`, `tracy_plot(name, val)`, `tracy_plot_config(name, type, step, fill, color)`, `tracy_appinfo(info)` (`name` must be null-terminated constant string).
- **Fibers**: `tracy_fiber_enter(name)`, `tracy_fiber_leave()` (`name` null-terminated constant string).
- **Connection status**: `tracy_connected()`.
- **Call stacks**: pass optional `depth` parameter.
- **Colors**: `TracyColors%COLOR` (e.g., `TracyColors%Red`, `TracyColors%Blue`).
