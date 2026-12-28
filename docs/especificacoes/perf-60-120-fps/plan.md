# perf-60-120-fps — Plano

## 1. Objetivo

Eliminar os erros VUID ativos e os picos de CPU da `0.1.183` para manter **60+ FPS estáveis** sem alterar configurações visuais do usuário, e reduzir o custo contínuo de GPU e CPU para aproximar o desempenho de **120 FPS** (1600×900, RTX 3050 Laptop).

## 2. Escopo

- **Baseline medido (`0.1.183`, sem `--validation`, `bin/profiles/debug/vox.ini`)**: `mean=9.39 ms`, `P50=8.77 ms`, `P95=15.71 ms`, `P99=21.11 ms`, `max=34.02 ms`, `>8.33ms=57.9%`, `>16.67ms=4.01%`.
  - GPU `FrameTotal`: `P50=8.25 ms`, `P95=10.89 ms`, `max=14.88 ms`.
  - GPU `Composite`: `P50=1.88 ms`; `Wavefront PT + Denoise`: `P50=4.00 ms`.
  - CPU spikes: `rapier_sync_chunks` (`P95=5.52 ms`, `max=12.81 ms`), `mob_utility_ai` (`P95=5.11 ms`, `max=21.11 ms`).
  - CPU contínuo: `render_frame` (`P50=1.36 ms`).
- **Entregas incluídas (do menor risco para o maior risco)**:
  - Fase 1: correção dos 3 VUIDs ativos, otimização de `mob_utility_ai`/`LocalNavWindow` e prioridade baixa na thread de hidrologia.
  - Fase 2: construção assíncrona dos colliders Rapier fora da main thread e otimizações locais de shaders (`RtDenoise`, `DirectAtrous`, skip de ReSTIR DI sem emissores, `voxel_ao` e `MobShadowDisc` distance fade).
  - Fase 3 (planejada após revisão do checkpoint): cache do `FrameGraph`, `sun_shadow_pass` em compute e direção/fast-path do Wavefront PT.

### Não escopo

- Alterar configurações visuais do usuário (`vox.ini`).
- Alterar algoritmos de geração de terreno ou iluminação visível ao jogador.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados (Fases 1 e 2)**:
  - `crates/vox-engine/src/vulkan/context.rs`, `buffer.rs`, `mod.rs`
  - `crates/vox-engine/src/voxel_clouds.rs`, `voxel_particles.rs`
  - `crates/vox-engine/src/voxel_fluid_worker.rs`, `mob_nav.rs`, `mob_ai/actions.rs`, `mob_ai/mod.rs`
  - `crates/vox-engine/src/voxel_hydrology_stream.rs`
  - `crates/vox-engine/src/physics_world.rs`, `ecs.rs`
  - `src/assets/shaders/lighting.slang`, `entity_light.slang`, `rt.slang`, `render.slang`, `particles.slang`
- **Invariantes e limites**:
  - Manter `VoxelColliderCache::sync_from_mirror` síncrono para não quebrar testes existentes; usar `sync_from_mirror_async` em `ecs.rs`.
  - Layout y-contíguo (`y | (z << 5) | (x << 10)`) ao ler `MirrorChunkPage.ids` e `solid`.
  - Encerramento limpo (`Drop` + `join()`) da thread worker do Rapier para garantir `untracked_frees = 0`.
  - `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`).

## 4. Fases

- **Fase 1 — Risco Mínimo (`P60-01`..`P60-03`)**: correção dos 3 VUIDs, redução de `mob_utility_ai` e prioridade baixa em hidrologia.
- **Fase 2 — Risco Baixo (`P60-04`..`P60-05`)**: Rapier off-thread e otimizações locais de shaders.
- **Fase 3 — Risco Médio (`P60-06`..`P60-09`)**: `FrameGraph` cache, `sun_shadow_pass` compute e otimizações de Wavefront PT (após checkpoint de medição).

## 5. Critérios de Aceite

1. Testes unitários (`python tools/vox_cli test`) verdes com 0 warnings novos.
2. Shaders `.spv` alterados validados com `spirv-val --target-env vulkan1.4`.
3. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` (`--validation --full-teardown`).
4. Captura Tracy limpa comparada ao baseline `0.1.183` sem regressão e com redução clara dos gargalos alvo.
