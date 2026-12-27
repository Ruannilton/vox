# vegetation-teleport-cost — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-veg2er`
- **Atualizado em**: 2026-12-27 04:35
- **Próximo passo**: `VTC-05`, no PC
- **Bloqueios e achados**:
  - Capturas da 0.1.144, 0.1.149 e 0.1.153, no teleporte distante: o p95 do quadro foi de 5,5 a 6,0 ms para 7,5 a 9,5 ms. O aumento está em `ecs_fixed_tick`, na thread principal, no trecho do controlador do jogador, e não em zonas de vegetação ou de água.
  - O replay levava o jogador a y = 96 em (2048, 2048), onde o chão gerado fica em y = 144. Em teste isolado, mover o jogador preso na rocha custou 1,1 a 1,6 ms por passo (mediana), contra cerca de 0,01 ms no chão. Por que o custo cresceu depois da 0.1.144 não foi isolado; nas capturas novas a thread de hidrologia trabalha durante quase toda a fase. Registrado em `BLK-94`.
  - O replay passou a usar y = 170 (160 é divisa de chunk, onde a câmera parada alterna de chunk): capturas anteriores não são comparáveis no quadro da fase `distant_teleport`.
  - Na nuvem, para os 24 chunks de raio em volta do destino: `resolve_tile` somou 502 ms contra 812 ms, com máximo de 2,5 ms contra 37,6 ms. As 11 áreas WFC (224 ms) saíram da worker.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

- [x] **VTC-01 — Preparar os dados das estruturas uma vez**
  - **Depende de**: —
  - **Escopo**: `wasm_runtime.rs`, `voxel_multiblock.rs`.
  - **Validação**: `cargo test -p vox-engine --lib wasm_ multiblock`; hash das edições igual em três regiões.

- [x] **VTC-02 — Reusar a memória das instâncias WASM**
  - **Depende de**: `VTC-01`
  - **Escopo**: `Cargo.toml` (`pooling-allocator`), `wasm_runtime.rs`.
  - **Validação**: `cargo test -p vox-engine --lib wasm_`.

- [x] **VTC-03 — Montar áreas WFC grandes em thread própria**
  - **Depende de**: —
  - **Escopo**: `voxel_large_areas.rs`, `voxel_multiblock.rs`, `voxel_worker.rs`, `voxel_engine.rs`.
  - **Validação**: teste `areas_built_in_the_background_match_areas_built_on_demand`.

- [x] **VTC-04 — Teleportar o replay acima do terreno**
  - **Depende de**: —
  - **Escopo**: `benchmark_replay.jsonl` da skill `vox-performance-analysis`.
  - **Validação**: altura gerada em (2048, 2048) conferida na CPU, com e sem rios: 144.

- [ ] **VTC-05 — Medir e validar no PC**
  - **Depende de**: `VTC-01`..`VTC-04`
  - **Escopo**: captura da `main` e da branch com o mesmo replay, `--validation` e `--full-teardown`.
  - **Validação**: `0 VUIDs`, `untracked_frees = 0`, `vegetation_resolve` menor e quadro sem regressão.
