# river-falls — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-o7ffqu`
- **Atualizado em**: 2027-01-01
- **Próximo passo**: `RVF-05`, à espera da vez no PC do Ruan (PR 67, CI verde em 17bd257)
- **Bloqueios e achados**: medido em Python com o relevo real em dois trechos de 1024×1024: 62% dos patamares e lagos transbordam, e a maioria dos degraus tem 1 voxel; os maiores têm 10. Cálculo aproximado, sem o relevo fino dos biomas; bons lugares para conferir: (-512, -400), queda de 10 voxels, e (416, 144), vários patamares seguidos.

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
  - **Validação**: teste `falling_water_counts_as_shallow_water` no CI.

## Fase 2 — Fechamento

- [ ] **RVF-05 — Conferir no jogo e comparar o custo**
  - **Depende de**: `RVF-04`
  - **Escopo**: imagens de antes e depois na mesma câmera; quebrar a soleira e esvaziar um patamar; captura Tracy contra a `main`.
  - **Validação**: `--validation` com `0 VUIDs`, `--full-teardown` com `untracked_frees=0` e captura em `bin/debug/<versão>/tracy/`.
