# environment-jobs-migration — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/environment-jobs-migration`
- **Atualizado em**: 2026-12-29
- **Próximo passo**: acompanhar CI do GitHub Actions na branch `antigravity/environment-jobs-migration` e marcar `EJM-01`..`EJM-09` como `[x]` após o pipeline verde
- **Bloqueios e achados**: código, testes unitários, auditoria estática de threads e documentação de `EJM-01`..`EJM-08` concluídos na branch. Alteração pré-existente em `mods/core/ecs/core.wasm` mantida intacta e fora dos commits. Builds e testes locais não foram executados (regra 17 do `AGENTS.md`).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar no CI do GitHub Actions.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit e `// SAFETY:`, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Pool de Jobs

- [ ] **EJM-01 — Evoluir `JobSystem` com `submit_after`, retorno `bool` e `parallel_for_each_mut`**
  - **Depende de**: —
  - **Escopo**: adicionar `DelayedJob`, `submit_after`, retorno `bool` em `submit`/`submit_after`, `push_front` para helpers de `parallel_*`, `parallel_for_each_mut`, `DEFAULT_MIN_WORKER_COUNT = 2` e testes unitários em `crates/vox-engine/src/job_system.rs`.
  - **Validação**: CI verde nos testes de `job_system::tests`.

---

## Fase 2 — Vento, Fluidos e Hidrologia

- [ ] **EJM-02 — Migrar `wind_field.rs` (`vox-wind-field`) para o `JobSystem`**
  - **Depende de**: `EJM-01`
  - **Escopo**: substituir a thread dedicada de `WindFieldSolver` por execução single-flight coalescida sobre `JobSystem`, expor `configure_job_system`/`stop_jobs` em `wind_field.rs` e `wind.rs`, e adicionar teste com `JobSystem`.
  - **Validação**: CI verde em `wind_field::tests`.

- [ ] **EJM-03 — Migrar `voxel_fluid_worker.rs` (`vox-fluid-sim`) para o `JobSystem`**
  - **Depende de**: `EJM-01`
  - **Escopo**: substituir a thread `vox-fluid-sim` por `FluidSimulationHandle`/`FluidDriver` single-flight com `submit_after` e wake hook via `Weak` em `FluidBridge` e `HydrologyStream`; atualizar testes em `voxel_fluid_worker.rs` e `world_save/tests.rs`.
  - **Validação**: CI verde em `voxel_fluid_worker::tests` e `world_save::tests`.

- [ ] **EJM-04 — Migrar hidrologia, terraços e assentamento para o `JobSystem`**
  - **Depende de**: `EJM-01`
  - **Escopo**: substituir `vox-hydrology` e os `thread::scope` de `voxel_hydrology_stream.rs`, `voxel_river_terraces.rs` e `voxel_water_settlement.rs` por `HydrologyJobHandle`, `parallel_map` e `parallel_for_each_mut` na fila `Background`.
  - **Validação**: CI verde em `voxel_hydrology_stream::tests`, `voxel_river_terraces::tests` e `voxel_water_settlement::tests`.

---

## Fase 3 — Biomas, Áreas Grandes, Física e Vegetação

- [ ] **EJM-05 — Migrar `voxel_biome_map.rs` (`vox-biome-map`) e `atmosphere.rs`**
  - **Depende de**: `EJM-01`
  - **Escopo**: substituir a thread `vox-biome-map` por execução single-flight sobre `JobSystem` e adicionar `WorldAtmosphere::stop_background_jobs`.
  - **Validação**: CI verde em `voxel_biome_map::tests`.

- [ ] **EJM-06 — Migrar `voxel_large_areas.rs`, `physics_world.rs` e `voxel_vegetation_gpu.rs`**
  - **Depende de**: `EJM-01`
  - **Escopo**: migrar `vox-large-areas`, `vox-rapier-build` e `vegetation_pipeline` para o `JobSystem`, propagando `job_system` por `VoxelGpu::create` e `init_pipelines_and_descriptors`, e atualizando os testes em `voxel_multiblock.rs` e `physics_world.rs`.
  - **Validação**: CI verde em `voxel_multiblock::tests` e `physics_world::tests`.

---

## Fase 4 — Ciclo de Vida, Documentação e Validação

- [ ] **EJM-07 — Promover `Arc<JobSystem>` para `EngineState` e unificar teardown**
  - **Depende de**: `EJM-02`, `EJM-03`, `EJM-04`, `EJM-05`, `EJM-06`
  - **Escopo**: criar `Arc<JobSystem>` em `EngineState::new`, propagar para `VoxelGpu`, `WorldAtmosphere`, `VoxelEngine` e `EcsWorld`, preservar o pool em `reconfigure_streaming_runtime` e chamar `shutdown()` ordenado em `shutdown_engine`.
  - **Validação**: CI verde em compilação e testes do workspace.

- [ ] **EJM-08 — Auditar threads restantes e atualizar documentação**
  - **Depende de**: `EJM-07`
  - **Escopo**: confirmar estaticamente ausência de threads de ambiente em `crates/vox-engine/src/` e atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md` e `docs/tracking/backlog.md` (`BLK-120`).
  - **Validação**: auditoria estática limpa e documentação consistente.

- [ ] **EJM-09 — Enviar branch e validar CI no GitHub Actions**
  - **Depende de**: `EJM-08`
  - **Escopo**: commitar, executar `git push -u origin antigravity/environment-jobs-migration` e acompanhar o pipeline até ficar verde em Windows e Linux (com e sem `--features tracy`).
  - **Validação**: pipeline do GitHub Actions verde.
