# gpu-shader-optimization — Plano

## 1. Objetivo

Reduzir o tempo de GPU dos três passes mais caros identificados no profiling `0.1.246` (`Composite` 1,313 ms, `WfIntersect` 0,966 ms e `RtDenoise` 0,672 ms) sem perda visual e mantendo `0 VUIDs` e `untracked_frees = 0`.

## 2. Escopo

- Quick wins no `Composite` (`lighting.slang` + `render.slang`): eliminar chamadas redundantes de `sky_exposure_at_surface`, `camera_distance`/`view_dir` e `compute_voxel_ray_origin`.
- Otimização do `RtDenoise` (`rt.slang` + `render_graph_bridge/mod.rs`): redução de `rt_denoise_scratch` de `screen_extent` para `half_screen_extent` e early-outs sem SMEM (`depth` discontinuity + `position_weight <= 1e-4`), após o profiling v1 comprovar que tiles `groupshared` regrediram ocupação na RTX 3050 (`0,672 → 1,468 ms`).
- Otimização do `WfIntersect` (`wavefront_pt.slang` + `rt.slang`): empacotar `own_voxel` delta em `WfRayItem.throughput_rgb9e5`, binning por octante de direção em `groupshared` no `wf_raygen`, e caminho rápido `trace_ray_diffuse` (DDA hierárquico 32→8→brick→voxel).
- Novo pass de compute `sun_shadow_trace` (`rt.slang`, `render.slang`, `voxel_gpu*.rs`, `voxel_rt.rs`, `render_graph_bridge/*.rs`, `voxapp.rs`, `tools/vox_cli/shaders.py`): máscara de sombra solar em checkerboard metade da resolução gravada em `history_b_image` e variante `COMPOSITE_SPEC_VARIANT == 3u` com resolve bilateral 4-tap sem `trace_occluded` no fragment shader.
- Simulador Python `tools/sim/gpu_opt_sim.py` e comparação local contra a baseline `0.1.246`.

### Não escopo

- Alterações no `DirectInitialTemporal` ou `DrawMeshP1`.
- Mudanças no layout de voxel, paleta ou streaming B1.

## 3. Contratos e Arquitetura

- **Shaders**: `src/assets/shaders/lighting.slang`, `render.slang`, `rt.slang`, `wavefront_pt.slang`.
- **Rust**: `crates/vox-engine/src/voxel_gpu.rs`, `voxel_gpu_pipelines.rs`, `voxel_rt.rs`, `render_graph_bridge/mod.rs`, `render_graph_bridge/commands.rs`, `crates/vox-app/src/voxapp.rs`.
- **Ferramentas**: `tools/vox_cli/shaders.py`, `tools/sim/gpu_opt_sim.py`.
- **Invariantes**:
  - `GroupMemoryBarrierWithGroupSync()` nunca pode ficar após `return` condicional.
  - `COMPOSITE_SPEC_VARIANT` expandido de `[vk::Pipeline; 3]` para `[vk::Pipeline; 4]`.
  - `TELEMETRY_TAG_SUN_SHADOW_TRACE = 48` (slots `98, 99`, `"SunShadowTrace"`).
  - `0 VUIDs` (com `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0`.

## 4. Fases

- **Fase 1 — Spec e Simulador (`GSO-01`..`GSO-02`)**: branch, spec e `tools/sim/gpu_opt_sim.py`.
- **Fase 2 — Quick Wins `Composite` (`GSO-03`)**: `shade_surface_precomputed` e reuso de `out_own_voxel`.
- **Fase 3 — `RtDenoise` `groupshared` (`GSO-04`)**: tiles cooperativos `10×12`, `12×16`, `10×10` e scratch half-res.
- **Fase 4 — `WfIntersect` (`GSO-05`)**: packing `own_voxel`, binning por octante e `trace_ray_diffuse`.
- **Fase 5 — `sun_shadow_trace` (`GSO-06`)**: compute half-res checkerboard + variante `Composite` 3.
- **Fase 6 — Validação e Comparação (`GSO-07`..`GSO-08`)**: `spirv-val`, captura Tracy `release`, `--bench`, `--validation --full-teardown` e `compare_perf.py`.

## 5. Critérios de Aceite

1. `python tools/sim/gpu_opt_sim.py` retorna `OK`.
2. `spirv-val --target-env vulkan1.4` passa para `render.spv`, `rt.spv` e `wavefront_pt.spv`.
3. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees ram=0 vram=0 vram_blocks=0`.
4. Comparação Tracy `release` vs `0.1.246/profiling_suite_release` documentada com ganhos reais nos passes `Composite`, `WfIntersect` e `RtDenoise`.
