# water-streaming — Plano

## 1. Objetivo

Rios, lagos e mar existem em qualquer distância da origem (`BLK-61`), lagos grandes ficam nivelados (`BLK-62`) e o ID da água não muda quando o pacote tem outros líquidos (`BLK-72`).

## 2. Escopo

- Cálculo da hidrologia e do repouso da água em blocos fixos de 4×4 regiões, conforme a câmera se move.
- Janela toroidal de regiões na GPU, com reuso seguro das posições.
- Espera do streaming full, coarse, da vegetação e da simulação pelas regiões que ainda não ficaram prontas.
- Plano de equilíbrio por colunas de bits.
- IDs de fluidos estáveis no `vox-pack`.

### Não escopo

- Rios e lagos contínuos entre blocos: a divisa a cada 2048 colunas vira margem natural.
- Queda-d'água entre patamares (`BLK-60`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `voxel_hydrology_stream.rs`, `voxel_hydrology_window.rs`, `voxel_river_terraces.rs`, `voxel_water_settlement.rs`, `voxel_fluid_worker.rs`, `voxel_fluid_gpu.rs`, `voxel_fluid_equilibrium.rs`, `voxel_worker.rs`, `voxel_lod.rs`, `voxel_vegetation.rs`, `voxel_multiblock.rs`, `vox-config`, `lib/hydrology_table.slang`, `worldgen_api.slang`, `fluid_render.slang`, `tools/vox_pack`.
- **Estruturas, componentes e interfaces**: `HydrologyStream` publica `HydrologySnapshot` com um número de revisão; `RegionTileTable` associa a região `(x, z)` à posição `x mod lado + (z mod lado) × lado`; `HydrologyTableHeader.window_side` substitui `slot_mask`; o buffer de superfícies assentadas começa com a própria tabela de regiões.
- **Invariantes e limites**:
  - O resultado de um bloco depende só da coordenada e da seed.
  - Uma posição da janela só recebe outra região depois de invalidada, sem lotes em voo que a leiam e depois da timeline gráfica passar pelo quadro da invalidação.
  - Um chunk só é gerado com todas as regiões até `HYDROLOGY_CHUNK_REACH` prontas, na CPU e na GPU.
  - A worker thread continua dona do mundo e é a única que troca as regiões usadas pelas estruturas.

## 4. Fases

- **Fase 1 — Correções isoladas (`WST-01`, `WST-02`)**: IDs de fluidos e nivelamento de corpos grandes.
- **Fase 2 — Água em todo o mundo (`WST-03`..`WST-06`)**: cálculo, janela na GPU, streaming e simulação.
- **Fase 3 — Validação no jogo (`WST-07`)**: execução no PC com GPU.

## 5. Critérios de Aceite

1. Testes de `vox-engine`, `vox-vpack` e `vox-launcher-core` verdes.
2. `water_settlement_sim.py`, `hydrology_sim.py` e `fluid_sim.py` passando.
3. `0 VUIDs` e `untracked_frees = 0` com `--full-teardown`.
4. Água visível e estável em posições além de 1024 colunas da origem, inclusive depois de teleporte.
