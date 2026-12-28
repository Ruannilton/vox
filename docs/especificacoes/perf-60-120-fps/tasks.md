# perf-60-120-fps — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/perf-60-120-fps`
- **Atualizado em**: 2026-12-28 01:48
- **Próximo passo**: `P60-06` (Fase 3: cache do `FrameGraph`, `sun_shadow_pass` compute, Wavefront PT).
- **Bloqueios e achados**: Fase 1 + Fase 2 validadas na `0.1.184` (`0 VUIDs`, `untracked_frees ram=0 vram=0 vram_blocks=0`, todos os testes `mob`/`nav`/`hydrology`/`physics_world` verdes e 7 `.spv` OK no `spirv-val`). Captura limpa (`perf_phase12_clean.tracy`, 3.680 frames, sem validation): **123,2 FPS médios / 123,9 FPS mediana** (era 104,3 / 114,0 na `0.1.183`), `mean=7.950ms` (-15,4%), `P95=11.781ms` (-25,0%), `P99=13.791ms` (-34,7%), `max=25.178ms` (-26,0%), `>16.67ms=0.27%` (era 4,01%), `>33.33ms=0.00%`. `rapier_sync_chunks`: `0.850→0.041ms` (-95,2%); `mob_utility_ai`: `0.747→0.150ms` (-79,9%); `Composite`: `1.719→1.533ms` (-10,8%). `groupshared` em `rt_denoise_0` foi revertido após regressão (+13% P50); revertido ficou `RtDenoise mean=0.583ms` (-2,7%).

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

## Fase 3 — Risco Médio (detalhar após `P60-CHK`)

- [ ] **P60-06 — Cache do `FrameGraph` compilado**
- [ ] **P60-07 — Extrair `sun_shadow_pass` para compute shader dedicado**
- [ ] **P60-08 — Fast-path / direction binning em `Wavefront PT`**
- [ ] **P60-09 — Validação final e atualização de documentação**
