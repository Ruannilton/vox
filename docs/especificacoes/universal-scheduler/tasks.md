# universal-scheduler — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/environment-jobs-migration`
- **Atualizado em**: 2026-12-30
- **Próximo passo**: validar `USC-01`..`USC-07` no CI do GitHub Actions (e investigar spike pontual de `ecs_stateful_sync` no teleporte fora deste escopo)
- **Bloqueios e achados**: build local `bin/vox_tracy.exe` (`0.1.241`, release + tracy) validado após correção de `mut engine_state` em `crates/vox-app/src/voxapp/events.rs`; testes unitários locais verdes (`vox-config`: 2/2, `vox-engine`: 46/46). Varredura Tracy de 6 cenários (`S1_performance`..`S6_balanced_v2`, 30 s replay, `0 VUIDs`, `untracked_frees ram=0 vram=0 vram_blocks=0`) confirmou que `Balanced` continua ótimo em throughput/worldgen (`3804` frames, `7,68 ms` média, `terreno 371,6 ms`, `agua 2770 ms`, `8` blocos). Maiores ganhos isolados: `biome_map_interval_ticks=2` + `biome_tiles_per_step=2` (`-78%` CPU em `job_biome_map_step`) e `fluid_substeps_per_tick=3` (`-22%` a `-28%` no tempo médio de `fluid_sim_step`). Spikes máximos de `220–419 ms` no teleporte em `S2/S3/S4/S6` vieram de `ecs_stateful_sync`, não do `JobSystem`. `mods/core/ecs/core.wasm` permanece intacto e fora dos commits.

## Regras de Execução

- Marcar `[x]` apenas após validação no CI do GitHub Actions.
- Respeitar as regras do `AGENTS.md` (zero comentários exceto máscara de bit e `// SAFETY:`, visibilidade mínima, organização de módulo e desacoplamento de `vox-ui`).

---

## Fase 1 — Configuração e Núcleo do Escalonador

- [ ] **USC-01 — Adicionar `[scheduler]`, presets e validação em `vox-config`**
  - **Depende de**: —
  - **Escopo**: `SchedulerPreset`, `SimulationSchedulerConfig`, parse INI (com retrocompatibilidade de `[fluids] sim_hz`), validação, persistência em `save_render_features` e testes unitários em `crates/vox-config/src/config.rs`.
  - **Validação**: CI verde nos testes de `vox-config`.

- [ ] **USC-02 — Criar `simulation_scheduler.rs` em `vox-engine`**
  - **Depende de**: `USC-01`
  - **Escopo**: `ScheduledSystem`, `SystemScheduleRule`, `SimulationScheduler` (staggering + regras customizadas), `on_scheduled_system` e testes unitários.
  - **Validação**: CI verde em `simulation_scheduler::tests`.

---

## Fase 2 — Reconfiguração Live dos Subsistemas

- [ ] **USC-03 — Suportar limite dinâmico de `Background` no `JobSystem`**
  - **Depende de**: `USC-02`
  - **Escopo**: `background_worker_limit: AtomicUsize` e `set_background_worker_limit` em `crates/vox-engine/src/job_system.rs`, com teste unitário.
  - **Validação**: CI verde em `job_system::tests`.

- [ ] **USC-04 — Conectar subsistemas de ambiente, `ecs.rs`, `chunk_ticker.rs` e `voxel_engine.rs`**
  - **Depende de**: `USC-03`
  - **Escopo**: `apply_scheduler_config` / cadência dinâmica em `wind_field.rs`, `wind.rs`, `voxel_fluid_worker.rs`, `voxel_water_settlement.rs`, `voxel_hydrology_stream.rs`, `voxel_large_areas.rs`, `voxel_biome_map.rs`, `atmosphere.rs`, `ecs.rs`, `chunk_ticker.rs` e `voxel_engine.rs`.
  - **Validação**: CI verde em build e testes do workspace.

---

## Fase 3 — UI In-Game e Sincronização Live

- [ ] **USC-05 — Adicionar aba `Simulacao` em `ui_hud.rs`**
  - **Depende de**: `USC-01`
  - **Escopo**: `SettingsMenuTab`, seletor de presets, sliders por subsistema formatados em ticks/Hz e botão `Restaurar Padroes` em `crates/vox-engine/src/ui_hud.rs`.
  - **Validação**: CI verde em build e testes.

- [ ] **USC-06 — Sincronizar `SimulationSchedulerConfig` ao vivo em `voxapp.rs` e `events.rs`**
  - **Depende de**: `USC-04`, `USC-05`
  - **Escopo**: aplicar config no startup, em `reconfigure_streaming_runtime` e imediatamente ao alterar controles na aba `Simulacao`.
  - **Validação**: CI verde em build e testes.

---

## Fase 4 — Documentação e Push

- [ ] **USC-07 — Atualizar documentação consolidada e enviar branch**
  - **Depende de**: `USC-06`
  - **Escopo**: atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md`, `tasks.md` e executar `git push`.
  - **Validação**: auditoria estática limpa e branch atualizada no remoto.
