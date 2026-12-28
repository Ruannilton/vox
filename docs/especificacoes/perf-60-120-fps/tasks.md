# perf-60-120-fps — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/perf-60-120-fps`
- **Atualizado em**: 2026-12-28
- **Próximo passo**: Concluído — pronto para revisão/merge na `main`.
- **Bloqueios e achados**: Todas as fases implementadas e validadas na `0.1.185` (`0 VUIDs` incluindo `SYNCHRONIZATION_VALIDATION`, `untracked_frees ram=0 vram=0 vram_blocks=0`, 6 `.spv` OK no `spirv-val --target-env vulkan1.4`, testes `vox-framegraph` 15/15, `subvoxel` 14/14, `biome_map`, `physics_world`, `mob`, `nav`, `hydrology`, `voxel_rt` verdes). Capturas limpas com `bin/profiles/debug/vox.ini` + `benchmark_replay.jsonl` (RTX 3050 Laptop, 1600×900, `MAILBOX`, sem alterar configurações visuais):

| Métrica | Baseline `0.1.183` (dev) | Fase 1+2 `0.1.184` (dev) | Fase 3 `0.1.185` (dev) | Fase 3 `0.1.185` (release) | Δ Release vs Baseline |
| --- | ---: | ---: | ---: | ---: | ---: |
| Frames (`n`) | 3.114 | 3.680 | 3.561* | 3.725 | +19,6% |
| FPS médio | 104,3 | 123,2 | 121,1* | **124,9** | **+19,8%** |
| FPS mediano | 114,0 | 120,9 | 121,1 | **123,1** | **+8,0%** |
| Frame `mean` (ms) | 9,393 | 8,117 | 8,258* | **8,008** | **-14,7%** |
| Frame `P50` (ms) | 8,769 | 8,274 | 8,258 | **8,125** | **-7,3%** |
| Frame `P95` (ms) | 15,710 | 11,603 | 12,228 | **11,728** | **-25,3%** |
| Frame `P99` (ms) | 21,114 | 14,673 | 17,223 | **14,658** | **-30,6%** |
| Frame `max` (ms) | 34,019 | 33,284 | 61,677* | 65,931 | — |
| `> 8,33 ms` (120 FPS) | 57,9% | 48,4% | 47,6% | **45,5%** | -12,4 p.p. |
| `> 16,67 ms` (60 FPS) | 4,01% | 0,57% | 1,24% | **0,64%** | **-84,0%** |
| `> 33,33 ms` (30 FPS) | 0,03% | 0,00% | 0,03% | 0,08% | — |
| CPU `render_frame` mean/P50 (ms) | 1,349 / 1,356 | 1,180 / 1,187 | **1,003 / 1,003** | **0,865 / 0,852** | **-35,9%** |
| CPU `ecs_fixed_step` mean/max (ms) | 1,392 / 24,820 | 0,686 / 6,439 | 0,806 / 7,556 | **0,668 / 13,229** | **-52,0%** |
| CPU `mob_utility_ai` mean/max (ms) | 0,747 / 21,107 | 0,150 / 5,646 | 0,194 / 5,786 | **0,125 / 3,153** | **-83,3%** |
| CPU `rapier_sync_chunks` mean/max (ms) | 0,850 / 12,809 | 0,041 / 1,822 | 0,044 / 1,633 | **0,035 / 0,751** | **-95,9%** |
| GPU `FrameTotal` mean/P50 (ms) | — / 8,248 | 7,296 / 8,089 | 7,266 / 8,131 | 7,318 / 8,050 | — |
| GPU `Composite` mean/P50 (ms) | 1,719 / 1,880 | 1,533 / 1,789 | 1,548 / 1,777 | **1,527 / 1,806** | **-11,2%** |
| GPU `WfIntersect` mean/P50 (ms) | 1,294 / 1,481 | 1,187 / 1,454 | 1,184 / 1,444 | **1,002 / 1,246** | **-22,6%** |
| GPU `RtDenoise` mean/P50 (ms) | 0,599 / 0,663 | 0,583 / 0,679 | 0,592 / 0,682 | **0,584 / 0,680** | **-2,5%** |

_\* Sem 1 frame de startup (`447,93 ms`). Com todos os frames: `n=3.562`, `avg_fps=119,3`, `mean=8,382 ms`._

**Hipóteses testadas e descartadas por regressão GPU (revertidas):**
1. `groupshared` tile cache em `rt_denoise_0` (`rt.slang`): `RtDenoise P50` subiu de `0,663` para `0,752 ms` (+13,4%).
2. `sun_shadow_pass` em compute separado (`R8_UNORM` full-res): `SunShadow + Composite` = `1,792 ms mean / 2,106 ms P50` vs `1,533 / 1,789 ms` inline (+0,259 ms mean / +0,317 ms P50) por banda e leituras duplicadas de G-buffer/`sky_exposure_at_surface`.
3. `wf_sort_rays` global por 16 bins de direção (`wavefront_pt.slang`) + cache de brick em registradores (`ray_intersection.slang`/`rt.slang`): `WfSortRays + WfIntersect` = `3,700 ms mean / 5,108 ms P50` (3,1× mais lento que `1,187 / 1,454 ms`) por perda de coerência espacial 2D e pressão de registradores.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir Fase 1 + Fase 2, executar checkpoint de medição Tracy e revisão do plano antes da Fase 3.

---

## Fase 1 — Risco Mínimo

- [x] **P60-01 — Corrigir os 3 erros VUID da `0.1.183`**
  - **Depende de**: —
  - **Escopo**: `crates/vox-engine/src/vulkan/context.rs` (`bindings[25]` com `MESH_EXT` e `shader_float16`), `buffer.rs`/`mod.rs` (`upload_bytes_to_device_buffer_graphics`), `voxel_clouds.rs`, `voxel_particles.rs`, `src/assets/shaders/particles.slang`.
  - **Validação**: `python tools/vox_cli build --tracy --output vox_tracy` e execução com `--validation --full-teardown` confirmando `0 VUIDs` e `untracked_frees = 0`.

- [x] **P60-02 — Eliminar picos de `mob_utility_ai`**
  - **Depende de**: `P60-01`
  - **Escopo**: `crates/vox-engine/src/voxel_fluid_worker.rs` (`FluidBridge::snapshot`), `mob_nav.rs` (iteração por chunk y-contíguo, `is_standable_in_mirror`, `WANDER_NAV_WINDOW_RADIUS_XZ`), `mob_ai/actions.rs` (`wander`), `mob_ai/mod.rs` (`MobAiBudgetCursor` round-robin).
  - **Validação**: `python tools/vox_cli test mob` e `python tools/vox_cli test nav`.

- [x] **P60-03 — Reduzir prioridade da thread de hidrologia**
  - **Depende de**: —
  - **Escopo**: `crates/vox-engine/src/voxel_hydrology_stream.rs` (`THREAD_PRIORITY_BELOW_NORMAL` no Windows).
  - **Validação**: `python tools/vox_cli test hydrology`.

## Fase 2 — Risco Baixo

- [x] **P60-04 — Construir colliders Rapier fora da main thread**
  - **Depende de**: `P60-03`
  - **Escopo**: `crates/vox-engine/src/physics_world.rs` (`VoxelColliderBuilderWorker`, `sync_from_mirror_async` com `Drop` limpo) e `ecs.rs`.
  - **Validação**: teste unitário de `sync_from_mirror_async`, `python tools/vox_cli test physics_world` e `python tools/vox_cli test mob`.

- [x] **P60-05 — Otimizações locais de shaders (`RtDenoise`, `DirectAtrous`, skip DI, `voxel_ao` fade)**
  - **Depende de**: `P60-01`
  - **Escopo**: `src/assets/shaders/lighting.slang`, `entity_light.slang`, `rt.slang`, `render.slang`.
  - **Validação**: build de shaders + `spirv-val --target-env vulkan1.4` + simuladores Python + `python tools/vox_cli test`.

- [x] **P60-CHK — Checkpoint Fase 1 + Fase 2**
  - **Depende de**: `P60-01`..`P60-05`
  - **Escopo**: captura Tracy limpa + `--validation --full-teardown` + comparação com baseline `0.1.183`.
  - **Validação**: `0 VUIDs`, `untracked_frees = 0`, ganhos medidos registrados em `tasks.md`.

## Fase 3 — Risco Médio

- [x] **P60-06 — Reuso zero-alloc do `FrameGraph` por frame**
  - **Depende de**: `P60-CHK`
  - **Escopo**: `crates/vox-framegraph/src/{types,builder,transient_pool,lib}.rs` (`Cow<'static, str>`, `FrameGraph::reset_for_frame`, scratch `Vec`s no `TransientResourcePool`, tuplas `(usize, u64)` em `plan_aliasing_cpu`), `crates/vox-engine/src/render_graph_bridge.rs`, `crates/vox-app/src/voxapp/engine_state.rs`, `crates/vox-app/src/voxapp.rs`.
  - **Validação**: 15/15 testes `vox-framegraph` + captura dev (`render_frame` `1,180→1,003 ms`, -15,0%) e release (`0,865 ms` mean / `0,852 ms` P50).

- [x] **P60-07 — Avaliar `sun_shadow_pass` compute e adiar load de `occupancy_word` no DDA**
  - **Depende de**: `P60-CHK`
  - **Escopo**: `sun_shadow_pass` separado foi implementado, medido (+0,259 ms mean / +0,317 ms P50) e revertido por regressão de banda; mantido apenas o adiamento zero-registradores do load de `occupancy_word` para dentro de `if (brick_has_ray_candidates(...))` em `src/assets/shaders/lib/ray_intersection.slang`.
  - **Validação**: `spirv-val --target-env vulkan1.4` OK em `render.spv`, `entity_light.spv`, `surface_cache.spv`; `Composite` mantido em `1,527 ms` mean (release).

- [x] **P60-08 — Avaliar binning direcional no `Wavefront PT` e adiar `occupancy_word` em `trace_ray`**
  - **Depende de**: `P60-CHK`
  - **Escopo**: `wf_sort_rays` global (16 bins de direção) + cache de brick em registradores foram implementados, medidos (3,1× mais lentos por perda de coerência espacial 2D) e revertidos; mantido apenas o adiamento zero-registradores do load de `occupancy_word` em `src/assets/shaders/rt.slang::trace_ray`.
  - **Validação**: `spirv-val --target-env vulkan1.4` OK em `rt.spv` e `wavefront_pt.spv`; `WfIntersect` caiu para `1,184 ms` (dev) / `1,002 ms` mean (release).

- [x] **P60-09 — Correção `VUID-vkCmdCopyBuffer-pRegions-12482`, validação final (dev + release) e documentação**
  - **Depende de**: `P60-06`..`P60-08`
  - **Escopo**: deduplicação `dst_offset` (last-write-wins) em `crates/vox-engine/src/subvoxel_pool.rs` e `crates/vox-engine/src/voxel_biome_map.rs`; validação `--validation --full-teardown`; capturas Tracy limpas em `dev` e `--release`; atualização de `tasks.md`, `00-especificacao-raiz.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: `0 VUIDs`, `untracked_frees ram=0 vram=0 vram_blocks=0`, testes unitários verdes (`vox-framegraph`, `subvoxel`, `biome_map`, `physics_world`, `voxel_rt`), `124,9 FPS` médios em `--release` (`P99=14,658 ms`).

- [x] **P60-10 — Otimização de `DrawFluid` (culling bitwise, solid culling e `DEVICE_LOCAL`)**
  - **Depende de**: `P60-09`
  - **Escopo**: `tools/sim/fluid_culling_sim.py` (`4.096 → 128` workgroups, -96,9% em lago submerso), `src/assets/shaders/fluid_render.slang` (culling bitwise de bricks/quartos submersos, culling contra terreno sólido, `meso_corner_top_height` sob demanda), `crates/vox-engine/src/voxel_fluid_gpu.rs` (`macro_water_chunks` e `settled_surfaces` em `DEVICE_LOCAL` com staging + plots `fluid_active_gpu_slots` / `fluid_suppressed_coords`), `crates/vox-engine/src/render_graph_bridge.rs` (leituras declarativas `occupancy_pool`/`chunk_headers`).
  - **Validação**: `fluid_culling_sim.py` (1.000 casos aleatórios) + `fluid_shading_sim.py` OK, `spirv-val --target-env vulkan1.4 bin/fluid_render.spv` OK, 38/38 testes `fluid`, `0 VUIDs`, `untracked_frees ram=0 vram=0 vram_blocks=0`; no replay (`perf_fluid_culling_dev.tracy`): `DrawFluid mean 0,177 → 0,159 ms` (-10,2%), `FluidBuildWq max 0,196 → 0,050 ms` (-74,5%); em gameplay real (`core_v2_after_op_fluid.tracy`, 256/256 slots): `DrawFluid` caiu de `35,45 ms` / `41,33 ms` máx. para `1,65 ms` / `5,10 ms` máx. (-87,7%).

- [x] **P60-11 — Prioridade das threads background e lookup `O(1)` em `build_macro_fluid_mesh`**
  - **Depende de**: `P60-10`
  - **Escopo**: `pub(crate) fn lower_background_thread_priority()` em `voxel_hydrology_stream.rs` aplicada a `vox-hydrology` (e filhas do `thread::scope`), `water_settlement` (`MAX_HEIGHT_THREADS: 8 → 4` + folga de 2 cores), `vox-fluid-sim`, `vox-wind-field`, `vox-biome-map`, `vox-large-areas`, `vegetation_pipeline` e `vox-rapier-build`; substituição de `fluid_chunk_slots` por `macro_simulated_layers` (`DEVICE_LOCAL` + staging) em `voxel_fluid_gpu.rs` e `voxel_gpu_uploads.rs`, eliminando a varredura linear `O(N)` de `simulated_chunks` em `build_macro_fluid_mesh` (`fluid_render.slang`).
  - **Validação**: `fluid_culling_sim.py` (`OK macro_simulated_layers (O(1) == O(N))`) + `fluid_shading_sim.py` OK, `spirv-val --target-env vulkan1.4 bin/fluid_render.spv` OK, `--validation --full-teardown` com `0 VUIDs` e `untracked_frees ram=0 vram=0 vram_blocks=0`; em gameplay real (`core_v2_after_op_fluid_2.tracy`, 200 s, 14.733 frames, `256/256` slots + `165` suprimidos): pior janela 10 s subiu de `53,7` para **`62,6 FPS`** (zero janelas < 60 FPS; demais `69–84 FPS`; mediana `82,7 FPS` em `dev`), `DrawFluid` caiu para **`0,60 ms` mean / `0,56 ms` P50 / `0,93 ms` P95**, `mob_pose_upload` máx. `26,04 → 2,28 ms` (-91,2%) e `ecs_update` máx. `26,15 → 6,01 ms` (-77,0%).
