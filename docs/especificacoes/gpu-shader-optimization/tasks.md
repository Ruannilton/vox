# gpu-shader-optimization — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/gpu-shader-optimization` (derivada de `antigravity/profiling-suite` `881a23f` para comparar com `0.1.246`)
- **Atualizado em**: 2026-12-30 12:55
- **Próximo passo**: Concluído e enviado ao remoto (`origin/antigravity/gpu-shader-optimization`). Opcional: investigar `RtDenoise` (`0,769 ms` vs `0,672 ms`, possível efeito térmico/early-out) e `GiSpatialVisibility`.
- **Bloqueios e achados**:
  - v1 com tiles `groupshared` em `rt_denoise_0/1/2` regrediu `RtDenoise` (`0,672 → 1,468 ms`, `+118,4%`) por pressão de SMEM/barreiras em pixels inválidos na RTX 3050 Laptop GPU.
  - v2 reverteu `groupshared` mantendo `rt_denoise_scratch` half-res + early-outs sem SMEM e moveu `sky_exposure_at_surface` em `sun_shadow_trace` para rodar apenas quando `normal_dot_sun > 0 && shadow_fade < 1`.
  - Resultado v2 (`0.1.249`) vs baseline (`0.1.246`): `fps_med` `128,8 → 138,6 FPS` (`+7,6%`), `global_frame_median_ms` `7,765 → 7,217 ms` (`-7,1%`), `gpu:FrameTotal` `7,009 → 6,695 ms` (`-4,5%`), `gpu:Composite` `1,313 → 0,718 ms` (`-45,3%`), `SunShadowTrace` `0,319 ms` (`Composite + SunShadowTrace = 1,037 ms`, **-21,0%** líquido vs `Composite` baseline), `gpu:WfIntersect` `0,966 → 0,798 ms` (`-17,4%`), `gpu:RtDenoise` `0,672 → 0,769 ms` (`+14,4%`).
  - Gates: `0 VUIDs` (com `SYNCHRONIZATION_VALIDATION`), `untracked_frees ram=0 vram=0 vram_blocks=0`, `VRAM/Stage/Other = 0,0 MiB`.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit e `// SAFETY:`, visibilidade mínima, organização de módulo e paridade Tracy).
- Não tocar em `mods/core/ecs/core.wasm`.

---

## Fase 1 — Spec e Simulador

- [x] **GSO-01 — Criar branch e especificação (`plan.md` e `tasks.md`)**
  - **Depende de**: —
  - **Escopo**: branch `antigravity/gpu-shader-optimization`, `docs/especificacoes/gpu-shader-optimization/{plan.md,tasks.md}`.
  - **Validação**: commit `efb5814`.

- [x] **GSO-02 — Criar e validar simulador Python `tools/sim/gpu_opt_sim.py`**
  - **Depende de**: `GSO-01`
  - **Escopo**: `tools/sim/gpu_opt_sim.py`.
  - **Validação**: `OK: gpu_opt_sim passed all 4 checks`.

## Fase 2 — `Composite` Quick Wins

- [x] **GSO-03 — Eliminar recomputações em `lighting.slang` e `render.slang`**
  - **Depende de**: `GSO-02`
  - **Escopo**: `shade_surface_precomputed(...)` em `lighting.slang`; `render.slang` reutilizando `camera_delta`, `camera_distance`, `view_dir`, `sky_exposure` e `out_own_voxel`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/render.spv` OK.

## Fase 3 — `RtDenoise` Scratch Half-Res + Early-Outs sem SMEM

- [x] **GSO-04 — Reduzir `rt_denoise_scratch` e aplicar early-outs em `rt_denoise_0/1/2`**
  - **Depende de**: `GSO-02`
  - **Escopo**: `crates/vox-engine/src/render_graph_bridge/mod.rs` (`half_screen_extent`), `src/assets/shaders/rt.slang` (tiles `groupshared` revertidos após v1 regredir ocupação; adicionados early-outs `depth` discontinuity e `position_weight <= 1e-4`).
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/rt.spv` OK.

## Fase 4 — `WfIntersect`

- [x] **GSO-05 — Empacotar `own_voxel`, binning por octante e `trace_ray_diffuse`**
  - **Depende de**: `GSO-02`
  - **Escopo**: `src/assets/shaders/wavefront_pt.slang`, `src/assets/shaders/rt.slang`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/wavefront_pt.spv` e `bin/rt.spv` OK (`-17,4%` em `WfIntersect`).

## Fase 5 — Pass `sun_shadow_trace`

- [x] **GSO-06 — Adicionar compute `sun_shadow_trace` e variante `Composite` 3**
  - **Depende de**: `GSO-03`, `GSO-04`, `GSO-05`
  - **Escopo**: `src/assets/shaders/rt.slang`, `render.slang`, `tools/vox_cli/shaders.py`, `crates/vox-engine/src/voxel_gpu.rs`, `voxel_gpu_pipelines.rs`, `voxel_rt.rs`, `render_graph_bridge/mod.rs`, `render_graph_bridge/commands.rs`, `crates/vox-app/src/voxapp.rs`.
  - **Validação**: build + `spirv-val` + `0 VUIDs` (`SunShadowTrace = 0,319 ms`, `Composite = 0,718 ms`).

## Fase 6 — Validação e Comparação Local

- [x] **GSO-07 — Validar SPIR-V, teardown, VUIDs e testes unitários**
  - **Depende de**: `GSO-06`
  - **Escopo**: `spirv-val`, `vox_tracy.exe --validation --full-teardown`, `tools/sim/gpu_opt_sim.py`, `tools/vox_cli/tests/test_vox_cli.py`.
  - **Validação**: `0 VUIDs`, `untracked_frees ram=0 vram=0 vram_blocks=0`, `gpu_opt_sim.py` 4/4 OK, `test_vox_cli.py` 28/28 OK.

- [x] **GSO-08 — Capturar profiling `release` e comparar com `0.1.246`**
  - **Depende de**: `GSO-07`
  - **Escopo**: `gpu_shader_opt_v2_release.tracy`, `extract_tracy_data.py`, `compare_perf.py`, `bench_summary.json`.
  - **Validação**: `fps_med` `128,8 → 138,6 FPS` (`+7,6%`), `FrameTotal` `7,009 → 6,695 ms` (`-4,5%`).
