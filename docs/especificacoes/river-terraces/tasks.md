# river-terraces — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-74q2li`
- **Atualizado em**: 2026-12-25 18:20
- **Próximo passo**: integrar à `main` com o ok do Ruan; a documentação consolidada segue em `WRS-06`
- **Bloqueios e achados**: em encostas íngremes os patamares ficam em cânions, com paredes de 10 voxels ou mais. `untracked_frees ram=3` apareceu em uma execução feita junto com uma compilação e não se repetiu nas seguintes (`BLK-63`).

---

## Fase 1 — Leito em patamares

- [x] **RVT-01 — Dividir os rios em patamares com soleiras**
  - **Depende de**: —
  - **Escopo**: `voxel_river_terraces.rs`.
  - **Medidas** (mundo de 2048x2048): colunas de rio com água de 16% para 72%; colunas de lago com água de 66.393 para 66.193; nenhuma coluna pendurada; escavação mediana de 2 para 5 voxels.
  - **Validação**: `cargo test -p vox-engine --lib voxel_river_terraces`.

- [x] **RVT-02 — Aplicar antes do envio à GPU**
  - **Depende de**: `RVT-01`
  - **Escopo**: `voxel_gpu_uploads.rs`.
  - **Validação**: comparação do mirror com o terreno calculado na CPU em 456 chunks: nenhum voxel sólido só na CPU; os 8.908 sólidos só no mirror (0,5%) são compatíveis com árvores e blocos colocados.

## Fase 2 — Fechamento

- [x] **RVT-03 — Conferir no jogo e comparar o custo**
  - **Depende de**: `RVT-02`
  - **Resultado** (Tracy, perfil dev, mesmo replay): `FrameTotal` mediano na GPU de 7,71 para 7,68 ms; `river_terraces` soma 0,22 s ao carregamento.
  - **Validação**: replays nos rios de (-560, -976), (528, 880) e (-150, -110).
