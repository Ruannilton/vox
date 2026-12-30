# environment-jobs-migration — Plano

## 1. Objetivo

Eliminar as threads dedicadas de sistemas de ambiente, simulação e geração de mundo CPU em `crates/vox-engine` (`vox-wind-field`, `vox-fluid-sim`, `vox-hydrology` e seus `thread::scope` em `build_carved_tiles`/`terrace_river_beds`/`settle_generated_water`, `vox-biome-map`, `vox-large-areas`, `vox-rapier-build` e `vegetation_pipeline`) e unificá-las sobre um único `Arc<JobSystem>` compartilhado no `EngineState`.

Permanecem dedicadas apenas a thread principal (`main`), a `voxel_worker` (ownership exclusivo do mundo — regra 12 do `AGENTS.md`), o pool `vox-job-<n>` e as threads de I/O bloqueante (`world_save`, `debug/api`, `vox-journal`).

## 2. Escopo

- Evoluir `crates/vox-engine/src/job_system.rs` com `submit_after`, retorno `bool` em `submit`/`submit_after`, `parallel_for_each_mut`, `push_front` para helpers de `parallel_*` e mínimo de 2 workers em `default_for_machine`.
- Migrar `wind_field.rs` (`vox-wind-field`) e expor configuração/parada em `wind.rs`.
- Migrar `voxel_fluid_worker.rs` (`vox-fluid-sim`) para execução single-flight sobre `JobSystem` + `submit_after` + wake hook em `FluidBridge` e `HydrologyStream` usando `Weak`.
- Migrar `voxel_hydrology_stream.rs` (`vox-hydrology` e `thread::scope`), `voxel_river_terraces.rs` e `voxel_water_settlement.rs` para `JobSystem` (`parallel_map` / `parallel_for_each_mut`).
- Migrar `voxel_biome_map.rs` (`vox-biome-map`) e `atmosphere.rs`.
- Migrar `voxel_large_areas.rs` (`vox-large-areas`), `physics_world.rs` (`vox-rapier-build`) e `voxel_vegetation_gpu.rs` (`vegetation_pipeline`).
- Promover `Arc<JobSystem>` para `EngineState` (`vox-app`), propagar para `VoxelGpu`, `WorldAtmosphere`, `VoxelEngine` e `EcsWorld`, ajustar `reconfigure_streaming_runtime` e ordem de teardown em `shutdown_engine`.
- Atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md` e `docs/tracking/backlog.md` (`BLK-120`).

### Não escopo

- Paralelização interna do solver de fluidos (`step_simulation_with_seeder`) em 2 fases, `audit_sleeping_frontiers`, `solid_sources.snapshot`, `chunk_ticker`, `flora_tickers`, `voxel_sky_exposure`/`voxel_light`/`voxel_entity_light` (continuam registrados em `BLK-120`).
- `slang_linker.rs` (link de shaders na inicialização).
- Threads de I/O bloqueante (`world_save/catalog.rs`, `world_save/writer.rs`, `debug/api/mod.rs`, `vox-journal`).

## 3. Contratos e Arquitetura

- **Módulos afetados**:
  - `crates/vox-engine/src/job_system.rs`
  - `crates/vox-engine/src/wind_field.rs`, `crates/vox-engine/src/wind.rs`
  - `crates/vox-engine/src/voxel_fluid_worker.rs`
  - `crates/vox-engine/src/voxel_hydrology_stream.rs`, `crates/vox-engine/src/voxel_river_terraces.rs`, `crates/vox-engine/src/voxel_water_settlement.rs`
  - `crates/vox-engine/src/voxel_biome_map.rs`, `crates/vox-engine/src/atmosphere.rs`
  - `crates/vox-engine/src/voxel_large_areas.rs`, `crates/vox-engine/src/voxel_multiblock.rs` (teste)
  - `crates/vox-engine/src/physics_world.rs`
  - `crates/vox-engine/src/voxel_vegetation_gpu.rs`, `crates/vox-engine/src/voxel_gpu_pipelines.rs`, `crates/vox-engine/src/voxel_gpu.rs`
  - `crates/vox-engine/src/voxel_engine.rs`, `crates/vox-engine/src/ecs.rs`
  - `crates/vox-engine/src/world_save/tests.rs`
  - `crates/vox-app/src/voxapp/engine_state.rs`, `crates/vox-app/src/voxapp/events.rs`, `crates/vox-app/src/voxapp.rs`
- **Invariantes e limites**:
  - Sem novas dependências externas (`std` + `parking_lot`).
  - Wake hooks registrados em `FluidBridge` e `HydrologyStream` capturam `Weak` para evitar ciclos de `Arc`.
  - `VoxelEngine::stop_workers()` não desliga o `JobSystem` compartilhado (para preservar `reconfigure_streaming_runtime()`); `job_system.shutdown()` é chamado em `voxapp.rs::shutdown_engine()` após parar `EcsWorld`, `WorldAtmosphere` e `VoxelEngine`, e antes de `gpu.wait_idle()` / `vox_tracy::tracing_shutdown()`.
  - Todo job single-flight ou com contador `in_flight` usa `Drop` guard para liberar estado mesmo em pânico e checa o retorno `bool` de `submit`/`submit_after`.
  - `JobSystem::worker_loop` faz handoff de timer quando há `DelayedJob` pendente e `timer_waiter_deadline == None`.
  - Regras 0, 9, 10, 11, 14 e 17 do `AGENTS.md`.

## 4. Fases

- **Fase 1 — Pool (`EJM-01`)**: evoluir `JobSystem` com `submit_after`, retorno `bool`, `parallel_for_each_mut`, `push_front` e mínimo de 2 workers.
- **Fase 2 — Vento, Fluidos e Hidrologia (`EJM-02`..`EJM-04`)**: migrar `wind_field`, `voxel_fluid_worker`, `voxel_hydrology_stream`, `voxel_river_terraces` e `voxel_water_settlement`.
- **Fase 3 — Biomas, Áreas Grandes, Física e Vegetação (`EJM-05`..`EJM-06`)**: migrar `voxel_biome_map`, `voxel_large_areas`, `physics_world` e `voxel_vegetation_gpu`.
- **Fase 4 — Ciclo de Vida e Validação (`EJM-07`..`EJM-09`)**: unificar `Arc<JobSystem>` no `EngineState`, auditar threads, atualizar documentação e validar no CI do GitHub Actions.

## 5. Critérios de Aceite

1. Pipeline do GitHub Actions (`.github/workflows/ci.yml`) verde em build e testes (Windows e Linux, com e sem `--features tracy`), sem warnings novos.
2. Auditoria estática confirma ausência de threads dedicadas de sistemas de ambiente em `crates/vox-engine/src/`.
3. Teardown ordenado sem travamentos nem `untracked_frees`.
