# river-falls — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-o7ffqu`
- **Atualizado em**: 2027-01-02
- **Próximo passo**: nenhum; defeitos pequenos conhecidos em `BLK-129` e `BLK-130`
- **Bloqueios e achados**: a API de debug não mostra a água da queda; conferir por imagem. Câmera boa: (514.5, 157, 889.5) para (504.5, 155, 872). Antes, medido em Python com o relevo real em dois trechos de 1024×1024: 62% dos patamares e lagos transbordam, e a maioria dos degraus tem 1 voxel; os maiores têm 10. Cálculo aproximado, sem o relevo fino dos biomas; bons lugares para conferir: (-512, -400), queda de 10 voxels, e (416, 144), vários patamares seguidos.

---

## Fase 1 — Cálculo e desenho

- [x] **RVF-01 — Encontrar a trilha da água entre patamares**
  - **Depende de**: —
  - **Escopo**: `voxel_river_falls.rs`, `voxel_water_settlement.rs`.
  - **Validação**: testes `voxel_river_falls` no CI.

- [x] **RVF-02 — Enviar os blocos próximos à GPU**
  - **Depende de**: `RVF-01`
  - **Escopo**: `voxel_fluid_gpu.rs`, `voxel_types.rs`.
  - **Validação**: teste `river_falls_follow_the_simulated_water` no CI.

- [x] **RVF-03 — Desenhar a trilha e a queda**
  - **Depende de**: `RVF-02`
  - **Escopo**: `fluid_render.slang`, `lib/gpu_types.slang`, `voxel_gpu.rs`, `voxel_gpu_pipelines.rs`, `render_graph_bridge/commands.rs`.
  - **Validação**: `python tools/sim/river_falls_sim.py` e compilação dos shaders no CI.

- [x] **RVF-04 — Tirar as plantas de terra da trilha**
  - **Depende de**: `RVF-01`
  - **Escopo**: `voxel_vegetation.rs`.
  - **Validação**: teste `overflowing_basin_feeds_a_fall_into_the_next_one` no CI.

- [x] **RVF-06 — Tirar as plantas de caverna da trilha**
  - **Depende de**: `RVF-01`
  - **Escopo**: `voxel_cave_life.rs`, `voxel_worker.rs`. Em desfiladeiro fundo, a beirada da queda contava como caverna e recebia samambaias e cogumelos.
  - **Validação**: teste `cave_plants_stay_out_of_the_falling_water` no CI.

## Fase 2 — Fechamento

- [x] **RVF-05 — Conferir no jogo e comparar o custo**
  - **Depende de**: `RVF-04`
  - **Escopo**: imagens de antes e depois na mesma câmera; quebrar a soleira e esvaziar um patamar; captura Tracy contra a `main`.
  - **Validação**: `--validation` com `0 VUIDs`, `--full-teardown` com `untracked_frees=0` e captura em `bin/debug/<versão>/tracy/`. Conferido em 2027-01-01: 9 pares de imagens da `main` 0.1.280 e da 0.1.283, repetidos em parte na 0.1.286; `0 VUIDs` e `untracked_frees=0`; GPU perto de uma queda de 20 blocos de 8,6 para 9,1 ms (passe de fluidos de 0,5 para 0,9 ms) e sem diferença clara na vista ampla e na viagem; 0,19 s a mais por região no cálculo em segundo plano.
