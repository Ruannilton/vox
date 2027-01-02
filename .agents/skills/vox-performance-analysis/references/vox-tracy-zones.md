# Referência Tracy do Vox Engine

Mapa de instrumentação CPU, GPU, plots e pools de memória do motor em Rust (`crates/vox-tracy`, `crates/vox-engine`, `crates/vox-app`, `crates/vox-framegraph`, `crates/vox-ui`).

## 1. Zonas CPU e Feature `tracy-sampling`

- `vox_tracy::zone_span(name)` e `TracyGpuContext::begin_span(name)` usam `#[track_caller]` (`Location::caller()`) para reportar o arquivo e a linha reais do chamador.
- `vox_tracy::message(text)` emite marcadores textuais no trace (eventos `Marker` do replay emitem `phase:<nome>`).
- A feature opcional `tracy-sampling` (`--features tracy,tracy-sampling` ou `vox tracy --sampling` / `vox perf --sampling`) habilita `sampling`, `system-tracing`, `context-switch-tracing` e `callstack-inlines` no `tracy-client` com profundidade de callstack `10` nas zonas.

### Principais Threads
- **Main (`crates/vox-app/src/voxapp.rs`)**: `render_frame`, `ecs_ingest_events`, `drain`, `replay_cursor`, `performance_measurement_save`.
- **Worker de streaming (`crates/vox-engine/src/voxel_worker.rs`)**: ciclo de geração full, LOD coarse, vegetação, iluminação e publicação sem bloqueio (`PublishSnapshotSlot`).
- **Job System (`crates/vox-engine/src/job_system.rs`)**: jobs de CPU em paralelo.

## 2. Zonas GPU (`crates/vox-engine/src/telemetry.rs` e `crates/vox-app/src/voxapp.rs`)

Coletadas via `vkCmdWriteTimestamp2` no pool de `128` queries por slot de frame (`frames_in_flight`) e publicadas no contexto Tracy `VulkanGraphics` com `upload_monotonic_gpu_spans` e `sync_gpu_time`.

Passes principais: `FrameTotal`, `ApplyEdits`, `BuildWorkQueue`, `FinalizeWorkQueue`, `DrawMeshP1`, `LodWorkQueue`, `HeavyWorkQueue`, `HiZBuildP1`, `DrawMeshP2`, `HiZBuildP2`, `EntityLightClear`, `LightCollectEmitters`, `LightGridCount`, `LightGridAllocate`, `LightGridScatter`, `DirectInitialTemporal`, `DirectSpatial`, `DirectAtrous`, `WfRayGen`, `WfIntersect`, `WfHitShade`, `WfShadowTraverse`, `GiRestirTemporal`, `GiRestirSpatial`, `GiSpatialVisibility`, `RtDenoise`, `ScMarkVisible`, `ScBuildSchedule`, `ScWfRayGen`, `ScWfIntersect`, `ScWfHitShade`, `ScWfShadow`, `ScLuxelIntegrate`, `ScDenoiseCoplanar`, `FluidBuildWq`, `DrawTranslucent`, `DrawFluid`, `UpscaleScene`, `SkyExposure`, `SubvoxelCull`, `SubvoxelDrawOpaque`, `SubvoxelDrawTranslucent`, `SubvoxelHashBuild`, `CloudLayer`, `ParticlesUpdate`, `DrawParticles`, `Composite`, `UiPass`. No modo compute da geometria há também `ExpandGeometryP1`, `ExpandGeometryP2`, `ExpandMobs`, `ExpandTranslucent` e `ExpandFluid`, que montam as listas antes dos passes de desenho.

## 3. Plots e Pools de Memória (`crates/vox-tracy/src/memory.rs`)

- **Pools Tracy**: pool padrão (RAM via `TracingGlobalAllocator`), `"VRAM"` (alocações lógicas VMA) e `"VRAM_Blocks"` (blocos físicos). Todos exigem `untracked_frees = 0` no teardown.
- **Plots globais**: `RAM/WorkingSetMiB`, `RAM/PrivateMiB`, `VRAM/TrackedMiB`, `VRAM/VmaAllocatedMiB`, `VRAM/VmaBlocksMiB`, `VRAM/Heap0UsedMiB`, `VRAM/Heap0BudgetMiB`.
- **Plots por subsistema (`VramCategory`)**:
  - `VRAM/Stage/ChunksFull`
  - `VRAM/Stage/ChunksCoarseLod`
  - `VRAM/Stage/Lighting`
  - `VRAM/Stage/RayTracing`
  - `VRAM/Stage/Fluids`
  - `VRAM/Stage/Subvoxels`
  - `VRAM/Stage/Textures`
  - `VRAM/Stage/Atmosphere`
  - `VRAM/Stage/FrameGraphTransient`
  - `VRAM/Stage/Ui`
  - `VRAM/Stage/Staging`
  - `VRAM/Stage/Other`

## 4. Artefatos da Captura

Cada execução de `vox perf` gera em `bin/debug/<VERSION>/tracy/`:
- `<nome>.tracy` — trace completo.
- `<nome>.tracy.meta.json` — versão (`crates/vox-app/VERSION`), perfil (`release`/`dev`), validation, sampling, snapshots `nvidia-smi` (antes/depois) e `thermal_throttle_warning`.
- `<nome>.tracy.capture.log` — saída do `tracy-capture`.
- `<nome>_exports/` — CSVs exportados, `summary.md` e **`metrics.json`** (compatível com `compare_perf.py`).
