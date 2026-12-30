# universal-scheduler — Plano

## 1. Objetivo

Implementar um escalonador universal configurável por arquivo (`vox.ini`, seção `[scheduler]`) e pela interface in-game (`Configuracoes` → aba `Simulacao`), permitindo ajustar ao vivo a cadência (em ticks @ 60 Hz), orçamentos por passo e concorrência de `Background` no `JobSystem`, com presets prontos (`Performance`, `Equilibrado`, `Alta Fidelidade`) e persistência direta em `vox.ini`.

## 2. Escopo

- Configuração `[scheduler]` (`SchedulerPreset`, `SimulationSchedulerConfig`) em `crates/vox-config/src/config.rs`, com validação, retrocompatibilidade com `[fluids] sim_hz` e persistência em `save_render_features`.
- Novo módulo extensível `crates/vox-engine/src/simulation_scheduler.rs` com `ScheduledSystem`, `SystemScheduleRule`, `SimulationScheduler` (fases escalonadas automaticamente + suporte a regras customizadas) e condição ECS `on_scheduled_system`.
- Reconfiguração ao vivo (`apply_scheduler_config` / `set_background_worker_limit`) em `JobSystem`, `WindFieldTracker`/`WindState`, `FluidSimulationHandle`, `HydrologyJobHandle`, `LargeAreaStream`, `VoxelBiomeMap`/`WorldAtmosphere`, `EcsWorld`, `VoxelEngine` e `ChunkTickerRegistry`.
- Aba `Simulacao` na janela `Configuracoes` (`crates/vox-engine/src/ui_hud.rs`) com presets, sliders formatados em ticks/Hz e botão `Restaurar Padroes`, aplicada ao vivo em `crates/vox-app/src/voxapp.rs`.
- Testes unitários em `vox-config`, `simulation_scheduler` e `job_system`.

### Não escopo

- Alterar o comportamento determinístico dos replays quando os padrões (`Equilibrado`) estão ativos.
- Expor widgets de UI dentro de `vox-ui` (regra 13 do `AGENTS.md`).

## 3. Contratos e Arquitetura

- **Seção `[scheduler]` em `vox.ini`**: `preset` (`performance|balanced|high_fidelity`) e 14 chaves numéricas validadas (`background_workers`, `wind_interval_ticks`, `wind_pages_per_tick`, `fluid_interval_ticks`, `fluid_audit_interval_ticks`, `fluid_substeps_per_tick`, `biome_map_interval_ticks`, `biome_tiles_per_step`, `collider_interval_ticks`, `collider_dispatch_budget`, `hydrology_interval_ticks`, `hydrology_settlement_rows_per_band`, `large_areas_interval_ticks`, `chunk_ticker_interval_ticks`).
- **Staggering**: fases padrão `0..7` por `ScheduledSystem`, normalizadas por `% period_ticks`.
- **Invariantes**: defaults de `Equilibrado` idênticos aos padrões da `0.1.239`; zero dependências externas novas; regras 0, 9, 10, 11, 13 e 17 do `AGENTS.md`.

## 4. Fases

- **Fase 1 (`USC-01`..`USC-02`)**: `SimulationSchedulerConfig` em `vox-config` e `SimulationScheduler` em `vox-engine`.
- **Fase 2 (`USC-03`..`USC-04`)**: reconfiguração ao vivo no `JobSystem`, subsistemas de ambiente, `ecs.rs`, `chunk_ticker.rs` e `voxel_engine.rs`.
- **Fase 3 (`USC-05`..`USC-06`)**: aba `Simulacao` em `ui_hud.rs` e sincronização live em `voxapp.rs`/`events.rs`.
- **Fase 4 (`USC-07`)**: documentação consolidada, auditoria estática e `git push` para o CI.

## 5. Critérios de Aceite

1. Pipeline do GitHub Actions verde em build e testes (Windows e Linux, com e sem `--features tracy`).
2. Defaults de `Equilibrado` preservam o comportamento da `0.1.239`.
3. Alterações na aba `Simulacao` têm efeito imediato em runtime e são persistidas em `[scheduler]` ao clicar em `Salvar no vox.ini`.
