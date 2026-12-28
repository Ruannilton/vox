# perf-60-120-fps — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/perf-60-120-fps`
- **Atualizado em**: 2026-12-28 01:05
- **Próximo passo**: `P60-01` (corrigir os 3 erros VUID da `0.1.183`).
- **Bloqueios e achados**: Baseline `0.1.183` (sem validation, `bin/profiles/debug/vox.ini`): `mean=9.39ms`, `P50=8.77ms`, `P95=15.71ms`, `P99=21.11ms`, `max=34.02ms`, `>16.67ms=4.01%`, GPU `FrameTotal P50=8.25ms / P95=10.89ms`, `Composite P50=1.88ms`, `Wavefront PT+Denoise P50=4.00ms`, `render_frame P50=1.36ms`, `rapier_sync_chunks P95=5.52ms / max=12.81ms`, `mob_utility_ai P95=5.11ms / max=21.11ms`.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir Fase 1 + Fase 2, executar checkpoint de medição Tracy e revisão do plano antes da Fase 3.

---

## Fase 1 — Risco Mínimo

- [ ] **P60-01 — Corrigir os 3 erros VUID da `0.1.183`**
  - **Depende de**: —
  - **Escopo**: `crates/vox-engine/src/vulkan/context.rs` (`bindings[25]` com `MESH_EXT` e `shader_float16`), `buffer.rs`/`mod.rs` (`upload_bytes_to_device_buffer_graphics`), `voxel_clouds.rs`, `voxel_particles.rs`, `src/assets/shaders/particles.slang`.
  - **Validação**: `python tools/vox_cli build --tracy --output vox_tracy` e execução com `--validation --full-teardown` confirmando `0 VUIDs` e `untracked_frees = 0`.

- [ ] **P60-02 — Eliminar picos de `mob_utility_ai`**
  - **Depende de**: `P60-01`
  - **Escopo**: `crates/vox-engine/src/voxel_fluid_worker.rs` (`FluidBridge::snapshot`), `mob_nav.rs` (iteração por chunk y-contíguo, `is_standable_in_mirror`, `WANDER_NAV_WINDOW_RADIUS_XZ`), `mob_ai/actions.rs` (`wander`), `mob_ai/mod.rs` (`MobAiBudgetCursor` round-robin).
  - **Validação**: `python tools/vox_cli test mob` e `python tools/vox_cli test nav`.

- [ ] **P60-03 — Reduzir prioridade da thread de hidrologia**
  - **Depende de**: —
  - **Escopo**: `crates/vox-engine/src/voxel_hydrology_stream.rs` (`THREAD_PRIORITY_BELOW_NORMAL` no Windows).
  - **Validação**: `python tools/vox_cli test hydrology`.

## Fase 2 — Risco Baixo

- [ ] **P60-04 — Construir colliders Rapier fora da main thread**
  - **Depende de**: `P60-03`
  - **Escopo**: `crates/vox-engine/src/physics_world.rs` (`VoxelColliderBuilderWorker`, `sync_from_mirror_async` com `Drop` limpo) e `ecs.rs`.
  - **Validação**: teste unitário de `sync_from_mirror_async`, `python tools/vox_cli test physics_world` e `python tools/vox_cli test mob`.

- [ ] **P60-05 — Otimizações locais de shaders (`RtDenoise`, `DirectAtrous`, skip DI, `voxel_ao` fade)**
  - **Depende de**: `P60-01`
  - **Escopo**: `src/assets/shaders/lighting.slang`, `entity_light.slang`, `rt.slang`, `render.slang`.
  - **Validação**: build de shaders + `spirv-val --target-env vulkan1.4` + simuladores Python + `python tools/vox_cli test`.

- [ ] **P60-CHK — Checkpoint Fase 1 + Fase 2**
  - **Depende de**: `P60-01`..`P60-05`
  - **Escopo**: captura Tracy limpa + `--validation --full-teardown` + comparação com baseline `0.1.183`.
  - **Validação**: `0 VUIDs`, `untracked_frees = 0`, ganhos medidos registrados em `tasks.md`.

## Fase 3 — Risco Médio (detalhar após `P60-CHK`)

- [ ] **P60-06 — Cache do `FrameGraph` compilado**
- [ ] **P60-07 — Extrair `sun_shadow_pass` para compute shader dedicado**
- [ ] **P60-08 — Fast-path / direction binning em `Wavefront PT`**
- [ ] **P60-09 — Validação final e atualização de documentação**
