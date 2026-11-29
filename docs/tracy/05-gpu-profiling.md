> Manual sections: 3.10 (3.10.1–3.10.11) (pp. 44–50) | Back to [INDEX.md](./INDEX.md)

# GPU Profiling

Tracy supports GPU execution profiling for **OpenGL**, **Vulkan**, **Direct3D 11**, **Direct3D 12**, **Metal**, **OpenCL**, **CUDA**, **WebGPU**, and **ROCm**.

- CPU and GPU clocks may drift unless using a **calibrated context**. Uncalibrated context drift can be adjusted manually or auto-measured in the profiler Options menu ([11-gui-timeline-and-options.md](./11-gui-timeline-and-options.md#54-options-menu)).
- Each GPU context receives an 8-bit process-wide ID (`0–255`), limiting a process to **256 GPU contexts**.

> [!TIP]
> **Check command buffer scope**: GPU zone RAII destructors must execute *while* the command buffer is still recording:
> ```cpp
> {
>     vkBeginCommandBuffer(cmd, &beginInfo);
>     {
>         TracyVkZone(ctx, cmd, "Render");
>         // ... record commands ...
>     } // destructor runs BEFORE vkEndCommandBuffer
>     vkEndCommandBuffer(cmd);
> }
> ```

> [!WARNING]
> **Driver & hardware timer caveats (`Caveat emptor`)**:
> - **Linux Intel GPU driver**: Reports 64-bit timestamps while hardware only provides 36-bit precision with mismatched virtual timer period, causing periodic mid-cycle jumps that only driver updates can fix.
> - **Linux AMD GPUs**: Entering low-power states resets the GPU timestamp register (potentially every frame without VSync). Workaround: navigate to `/sys/devices/pci*/*/*/` for the GPU and set `power_dpm_force_performance_level` to `manual` and `pp_power_profile_mode` to the `COMPUTE` profile number.

---

## 3.10.1 OpenGL

Include `public/tracy/TracyOpenGL.hpp`.

- Create context (max one context per thread, no context migration): `TracyGpuContext`
- Name context: `TracyGpuContextName(name, size)`
- Mark GPU zone: `TracyGpuZone(name)` / `TracyGpuZoneC(name, color)` (`name` must be a string literal)
- Collect events (call periodically, e.g., after swap buffers): `TracyGpuCollect`

**Caveats**:
- Unsupported on macOS and iOS.
- Nvidia drivers produce inconsistent timings when two OpenGL contexts run simultaneously.
- `TracyGpuCollect` takes a couple of microseconds.

**Calibrated context**: OpenGL contexts are uncalibrated by default (aligned once at creation). Define `TRACY_OPENGL_AUTO_CALIBRATION` before including `TracyOpenGL.hpp` to recalibrate ~once per second via `glGetInteger64v(GL_TIMESTAMP)` (causes a CPU/GPU pipeline stall each time).

---

## 3.10.2 Vulkan

Include `public/tracy/TracyVulkan.hpp`.

- Create context: `TracyVkContext(physdev, device, queue, cmdbuf)` (returns `TracyVkCtx`)
  - `queue` must support graphics or compute; `cmdbuf` must be in initial state and resettable (Tracy records/submits it during init and leaves it executable).
- Destroy context: `TracyVkDestroy(ctx)`
- Name context: `TracyVkContextName(ctx, name, size)`
- Mark zone: `TracyVkZone(ctx, cmdbuf, name)` / `TracyVkZoneC(ctx, cmdbuf, name, color)` (`cmdbuf` must be recording and associated with `ctx`'s queue)
- Collect events: `TracyVkCollect(ctx, cmdbuf)` (`cmdbuf` must be recording and **outside** a render pass; considerably faster than OpenGL's `TracyGpuCollect`)

**Calibrated context**: Enable `VK_EXT_calibrated_timestamps`, fetch `vkGetPhysicalDeviceCalibrateableTimeDomainsEXT` and `vkGetCalibratedTimestampsEXT`, and use:

```cpp
TracyVkContextCalibrated(physdev, device, queue, cmdbuf,
                         vkGetPhysicalDeviceCalibrateableTimeDomainsEXT,
                         vkGetCalibratedTimestampsEXT)
```

**Vulkan 1.2 (`VK_EXT_host_query_reset`)**: Reset query pools without a command buffer or queue using `TracyVkContextHostCalibrated(...)` (pass `vkResetQueryPool` + the two calibrated timestamp function pointers instead of `queue`/`cmdbuf`) and collect via `TracyVkCollectHost(ctx)`. Requires `vkGetPhysicalDeviceCalibrateableTimeDomainsEXT` to report both `VK_TIME_DOMAIN_DEVICE_EXT` and either `VK_TIME_DOMAIN_CLOCK_MONOTONIC_RAW_EXT` (Unix) or `VK_TIME_DOMAIN_QUERY_PERFORMANCE_COUNTER_EXT` (Windows).

**Dynamic symbol loading**: Define `TRACY_VK_USE_SYMBOL_TABLE` to adjust `TracyVkContext*` signatures to take `VkInstance`, `PFN_vkGetInstanceProcAddr`, and `PFN_vkGetDeviceProcAddr`, eliminating Vulkan loader trampoline overhead.

---

## 3.10.3 Direct3D 11

Include `public/tracy/TracyD3D11.hpp`. (D3D11 command lists are unsupported.)

- Create / destroy: `TracyD3D11Context(device, devicecontext)` -> `TracyD3D11Ctx`, cleanup `TracyD3D11Destroy(ctx)`
- Name context: `TracyGpuContextName(name, size)`
- Mark zone: `TracyD3D11Zone(name)` / `TracyD3D11ZoneC(name, color)`
- Collect events: `TracyD3D11Collect` (e.g., after `Present`)

---

## 3.10.4 Direct3D 12

Include `public/tracy/TracyD3D12.hpp`. Direct3D 12 contexts are **always calibrated**.

- Create / destroy: `TracyD3D12Context(device, queue)` -> `TracyD3D12Ctx`, cleanup `TracyD3D12Destroy(ctx)` (any queue type supported; multiple contexts allowed)
- Name context: `TracyD3D12ContextName(ctx, name, size)`
- Mark zone: `TracyD3D12Zone(ctx, cmdList, name)` / `TracyD3D12ZoneC(ctx, cmdList, name, color)` (`cmdList` must be open)
- Collect events: `TracyD3D12Collect(ctx)` (after `ID3D12CommandQueue::Wait` or `IDXGISwapChain::Present`)

> [!WARNING]
> Dynamic GPU frequency scaling can skew timings. `ID3D12Device::SetStablePowerState()` stabilizes clocks during profiling, but **only** works when Windows Developer Mode is enabled (otherwise the OS removes the device). Never ship it in release builds.

---

## 3.10.5 Metal

Include `public/tracy/TracyMetal.hmm` in **Objective-C** code with **ARC** enabled.

- Create / destroy: `TracyMetalContext(device)` -> `tracy::MetalCtx`, cleanup `TracyMetalDestroy(context)`
- Name context: `TracyMetalContextName(name, namelen)`
- Mark zone: `TracyMetalZone(name, encoderDescriptor)` / `TracyMetalZoneC(name, encoderDescriptor, color)`
  - Must be placed **before** creating the command encoder (timestamps wrap the entire encoder because not all Apple hardware supports per-command timestamps).
  - Callstack (`S`) and transient Metal zones are currently unsupported.
- Collect events: `TracyMetalCollect(ctx)` (after synchronous waits, present drawable calls, or inside command buffer completion handlers).

---

## 3.10.6 OpenCL

Include `public/tracy/TracyOpenCL.hpp`. Create all OpenCL queues with `CL_QUEUE_PROFILING_ENABLE`.

- Create / destroy: `TracyCLContext(context, device)` -> `TracyCLCtx`, cleanup `TracyCLDestroy(ctx)`
- Name context: `TracyCLContextName(ctx, name, size)`
- Mark zone: `TracyCLZone(ctx, name)`, then call `TracyCLZoneSetEvent(event)` inside the zone scope with a valid `cl_event`.
- Collect events: `TracyCLCollect(ctx)` (e.g., after `clFinish`).

---

## 3.10.7 CUDA

Include `public/tracy/TracyCUDA.hpp`. Requires **NVIDIA CUDA Toolkit v12.4+** and CUPTI (`CUDA_INSTALLATION_PATH/extras/CUPTI`).

- Create / destroy: `TracyCUDAContext()` (singleton reference-counted `tracy::CUDACtx` instrumenting all CUDA contexts/streams) and `TracyCUDAContextDestroy(ctx)`.
- Name context: `TracyCUDAContextName(ctx, name, size)`
- Start / stop automatic instrumentation (kernels, memcpy, sync, CUDA Graphs, Driver API memory): `TracyCUDAStartProfiling(ctx)` / `TracyCUDAStopProfiling(ctx)`.
- A background collector thread runs automatically (disable by defining `TRACY_CUDA_ENABLE_COLLECTOR_THREAD 0` before including `TracyCUDA.hpp`, in which case call `TracyCUDACollect(ctx)` periodically).
- **CUDA Graph conditional nodes (IF/WHILE)**: Default `CUPTI_ACTIVITY_KIND_CONCURRENT_KERNEL` may fault in CUPTI. Define `TRACY_CUDA_FORCE_KERNEL_SERIAL_EXECUTION 1` before including `TracyCUDA.hpp` to use `CUPTI_ACTIVITY_KIND_KERNEL` (serializes kernel execution; kernels inside conditional graph bodies are dropped without timestamps).

---

## 3.10.8 WebGPU

Include `public/tracy/TracyWebGPU.hpp` (supports both **Dawn** and **wgpu-native**).

- Before device creation: call `TracyWebGPUSetupDeviceDescriptor()` so Tracy requests required features/extensions.
- After device creation: `TracyWebGPUContext()` -> `WebGPUQueueCtx`, cleanup `TracyWebGPUDestroy()`, name `TracyWebGPUContextName()`.
- Mark zone: `TracyWebGPU*Zone*()` macros (**pass-level granularity**; pass the WebGPU pass descriptor *before* creating the pass encoder).
- Collect events: `TracyWebGPUCollect()` (after waits, `wgpuInstanceProcessEvents`, `wgpuSurfacePresent`, or inside `wgpuQueueOnSubmittedWorkDone`).

---

## 3.10.9 ROCm

On Linux with `rocprofiler-sdk` installed (set `rocprofiler-sdk_DIR` in CMake if needed), Tracy automatically traces GPU dispatches and collects hardware counters:
- List available counters: `rocprofv3 -L`
- Select counters via environment variable: `TRACY_ROCPROF_COUNTERS=counter1,counter2,...`

**Troubleshooting**:
- Long-capture drift: enable CMake option `TRACY_ROCPROF_CALIBRATION` (~1 Hz resync) and/or disable network time synchronization (zero runtime cost).
- Zeroed counters on some GPUs: set performance level via `sudo amd-smi set -g 0 -l stable_std`.

---

## 3.10.10 Multiple GPU Zones in One Scope

GPU zone macros declare a variable named `___tracy_gpu_zone`. To place multiple GPU zones in the same scope, use the `*NamedZone` variants passing a variable name as the first argument:
- `TracyGpuNamedZone`
- `TracyVkNamedZone`
- `TracyD3D11NamedZone` / `TracyD3D12NamedZone`
- `TracyMetalNamedZone`
- `TracyWebGPUNamedZone`

---

## 3.10.11 Transient GPU Zones

Transient zones ([04-markup-core.md](./04-markup-core.md#344-transient-zones)) are available for OpenGL, Vulkan, Direct3D 11/12, and WebGPU, but **not** for Metal.
