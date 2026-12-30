# gpu-shader-optimization — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/gpu-shader-optimization` (derivada de `antigravity/profiling-suite` `881a23f` para comparar com `0.1.246`)
- **Atualizado em**: 2026-12-30 12:15
- **Próximo passo**: Executar `GSO-02` (`tools/sim/gpu_opt_sim.py`) e iniciar implementação dos shaders.
- **Bloqueios e achados**: —

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit e `// SAFETY:`, visibilidade mínima, organização de módulo e paridade Tracy).
- Não tocar em `mods/core/ecs/core.wasm`.

---

## Fase 1 — Spec e Simulador

- [x] **GSO-01 — Criar branch e especificação (`plan.md` e `tasks.md`)**
  - **Depende de**: —
  - **Escopo**: branch `antigravity/gpu-shader-optimization`, `docs/especificacoes/gpu-shader-optimization/{plan.md,tasks.md}`.
  - **Validação**: arquivos criados e commitados na branch.

- [ ] **GSO-02 — Criar e validar simulador Python `tools/sim/gpu_opt_sim.py`**
  - **Depende de**: `GSO-01`
  - **Escopo**: `tools/sim/gpu_opt_sim.py` cobrindo indexação `groupshared` (`10×12`, `12×16`, `10×10`), packing de `own_voxel` delta, binning por octante em workgroup 64 e resolve bilateral 4-tap checkerboard.
  - **Validação**: `python tools/sim/gpu_opt_sim.py`.

## Fase 2 — `Composite` Quick Wins

- [ ] **GSO-03 — Eliminar recomputações em `lighting.slang` e `render.slang`**
  - **Depende de**: `GSO-02`
  - **Escopo**: `shade_surface_precomputed(...)` em `lighting.slang`; `render.slang` reutilizando `camera_delta`, `camera_distance`, `view_dir`, `sky_exposure` e `out_own_voxel`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/render.spv`.

## Fase 3 — `RtDenoise` `groupshared` + Scratch Half-Res

- [ ] **GSO-04 — Implementar tiles `groupshared` em `rt_denoise_0/1/2` e reduzir `rt_denoise_scratch`**
  - **Depende de**: `GSO-02`
  - **Escopo**: `crates/vox-engine/src/render_graph_bridge/mod.rs` (`half_screen_extent`), `src/assets/shaders/rt.slang`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/rt.spv`.

## Fase 4 — `WfIntersect`

- [ ] **GSO-05 — Empacotar `own_voxel`, binning por octante e `trace_ray_diffuse`**
  - **Depende de**: `GSO-02`
  - **Escopo**: `src/assets/shaders/wavefront_pt.slang`, `src/assets/shaders/rt.slang`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/wavefront_pt.spv` e `bin/rt.spv`.

## Fase 5 — Pass `sun_shadow_trace`

- [ ] **GSO-06 — Adicionar compute `sun_shadow_trace` e variante `Composite` 3**
  - **Depende de**: `GSO-03`, `GSO-04`, `GSO-05`
  - **Escopo**: `src/assets/shaders/rt.slang`, `render.slang`, `tools/vox_cli/shaders.py`, `crates/vox-engine/src/voxel_gpu.rs`, `voxel_gpu_pipelines.rs`, `voxel_rt.rs`, `render_graph_bridge/mod.rs`, `render_graph_bridge/commands.rs`, `crates/vox-app/src/voxapp.rs`.
  - **Validação**: build + `spirv-val` + `0 VUIDs`.

## Fase 6 — Validação e Comparação Local

- [ ] **GSO-07 — Validar SPIR-V, teardown, VUIDs e testes unitários**
  - **Depende de**: `GSO-06`
  - **Escopo**: `spirv-val`, `vox_tracy.exe --validation --full-teardown`, `tools/sim/gpu_opt_sim.py`, `tools/vox_cli/tests/test_vox_cli.py`.
  - **Validação**: `0 VUIDs`, `untracked_frees ram=0 vram=0 vram_blocks=0`, testes verdes.

- [ ] **GSO-08 — Capturar profiling `release` e comparar com `0.1.246`**
  - **Depende de**: `GSO-07`
  - **Escopo**: `vox perf`, `extract_tracy_data.py`, `compare_perf.py`, `--bench`.
  - **Validação**: relatório antes/depois salvo e branch enviada ao remoto.
