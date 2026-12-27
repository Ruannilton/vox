# water-streaming — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-fqgl2f`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: nenhum; linha fina na água em `BLK-89`
- **Bloqueios e achados**:
  - `spirv-val` do Ubuntu recusa todos os mesh shaders compilados como módulo único (`VUID-PrimitiveTriangleIndicesEXT-07054`), inclusive os que não mudaram; compilados por ponto de entrada, os de `fluid_render` passam.

---

## Fase 1 — Correções isoladas

- [x] **WST-01 — Fixar o ID da água e preservar os IDs de fluidos** (`BLK-72`)
  - **Depende de**: —
  - **Escopo**: `tools/vox_pack` (`resolver.odin`, `builder.odin`, `main.odin`).
  - **Validação**: `cargo test -p vox-launcher-core identifier`, com `bin/vox-pack` compilado.
- [x] **WST-02 — Nivelar corpos grandes por colunas** (`BLK-62`)
  - **Depende de**: —
  - **Escopo**: `voxel_fluid_equilibrium.rs`.
  - **Validação**: `cargo test -p vox-engine --lib voxel_fluid`.

## Fase 2 — Água em todo o mundo (`BLK-61`)

- [x] **WST-03 — Calcular a hidrologia por blocos independentes**
  - **Depende de**: —
  - **Escopo**: `voxel_hydrology_stream.rs`, `voxel_river_terraces.rs`, `voxel_water_settlement.rs`.
  - **Validação**: `cargo test -p vox-engine --lib hydrology_`.
- [x] **WST-04 — Janela de regiões na GPU**
  - **Depende de**: `WST-03`
  - **Escopo**: `voxel_hydrology_window.rs`, `voxel_fluid_gpu.rs`, `vox-config`, `lib/hydrology_table.slang`, `worldgen_api.slang`, `fluid_render.slang`.
  - **Validação**: `cargo test -p vox-engine --lib hydrology_window` e `spirv-val --target-env vulkan1.4`.
- [x] **WST-05 — Streaming e vegetação esperam o terreno**
  - **Depende de**: `WST-04`
  - **Escopo**: `voxel_worker.rs`, `voxel_lod.rs`, `voxel_vegetation.rs`, `voxel_multiblock.rs`.
  - **Validação**: `cargo test -p vox-engine --lib`.
- [x] **WST-06 — Simulação acompanha as regiões**
  - **Depende de**: `WST-03`
  - **Escopo**: `voxel_fluid_worker.rs`.
  - **Validação**: `cargo test -p vox-engine --lib voxel_fluid_worker`.

## Fase 3 — Validação no jogo

- [x] **WST-07 — Conferir no PC com GPU**
  - **Depende de**: `WST-06`
  - **Escopo**: água além de 1024 colunas, nas emendas, depois de teleporte e em lago grande; captura Tracy comparada com a `main`.
  - **Roteiro**: `vox run --replay ../tests/e2e_vs34/fixtures/water_streaming_replay.jsonl`; passa pela divisa em `x = 1024`, pelo lago em `(1728, 576)`, nível 152, e pelo lago em `(11200, -5824)`, nível 153, e volta ao primeiro.
  - **Lago grande**: com um canal em `x 1664..1683`, `y 149..152`, `z 622..626`, o nível cai primeiro perto da saída e se espalha sem degrau na borda dos chunks; na simulação com o relevo real, 200 s depois `(1688, 616)` está em 150,6, `(1720, 608)` em 151,4 e o outro lado do lago ainda em 152.
  - **Achados**: plantas e corais ocupavam páginas da simulação em qualquer distância e não as devolviam, até acabarem as 256; `%` com operando negativo no shader escondia a água de coordenada negativa.
  - **Validação**: `--validation` com `0 VUIDs`, `--full-teardown` com `untracked_frees=0` e captura em `bin/debug/<versão>/tracy/`.
  - **Resultado (0.1.147, RTX do Ruan)**: 0 VUIDs, 0 `SYNC-HAZARD`, `untracked_frees=0`; água contínua na origem, no mar e nos lagos `(1728, 576)` e `(11200, -5824)`; desnível de no máximo 0,04 bloco na borda dos chunks do lago com canal. Depois de refazer a margem, conferido só em simulação: o volume se conserva e o nível converge aos poucos.
  - **Tracy contra a `main` 0.1.144** (2 e 3 capturas): CPU 4,42 contra 4,15 ms e p95 7,65 contra 7,17 ms; GPU 4,27 contra 4,10 ms; VRAM máxima 1028,9 contra 964,9 MiB; `fluid_sim_step` total 2,5 contra 22,8 s. A maior diferença está no teleporte para `(2048, 2048)`, onde a `main` não tinha água.
