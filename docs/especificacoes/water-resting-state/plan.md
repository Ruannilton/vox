# water-resting-state — Plano

## 1. Objetivo

A água gerada pelo mundo já nasce em repouso, dentro ou fora da bolha de simulação, e a água movida pelo jogador nivela sozinha entre vasos comunicantes.

## 2. Escopo

- Verificação de toda a água gerada na thread de fluidos ao abrir o mundo, com cálculo do estado de repouso por coluna.
- Uso desse resultado na hidratação, na leitura por gameplay e na malha de água distante.
- Chunks que saem da bolha continuam simulando até a água adormecer.
- Plano de nivelamento por vasos comunicantes acionado quando a água adormece desnivelada.

### Não escopo

- Leitos de rio em degraus que segurem água em encostas.
- Água além de 1024 blocos da origem.
- Nivelamento de corpos com mais de 32.768 células.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `voxel_water_settlement.rs`, `voxel_fluid_worker.rs`, `voxel_fluid.rs`, `voxel_fluid_equilibrium.rs`, `voxel_fluid_gpu.rs`, `voxel_hydrology.rs`, `voxel_engine.rs`, `render_graph_bridge.rs`, `fluid_render.slang`, `gpu_types.slang`.
- **Estruturas, componentes e interfaces**:
  - `settle_generated_water(tiles, sea_level, sample_height) -> Vec<Arc<SettledWaterTile>>`: o oceano ocupa toda coluna conectada abaixo do nível do mar; a água de terra escorre pelo mapa de drenagem e enche as bacias com o próprio volume.
  - `SettledWaterTile.surfaces`: `u16` por coluna, bits 0..14 com o nível em 1/64 de voxel e bit 15 para oceano.
  - `FluidGlobals.settled_surfaces_address`: buffer de 8 MB com os 16 tiles; endereço `0` até o cálculo terminar.
  - Malha macro: 16 grupos por coluna de chunks, 8x8 células de 1 voxel perto da câmera e de 4 voxels longe, no máximo 256 vértices e 128 triângulos.
  - `EquilibriumPlanRunner`: recebe os bricks que adormeceram e aplica no máximo 48 unidades de massa por célula e por substep.
- **Invariantes e limites**: uma camada vertical de chunk é desenhada pela malha macro ou pela simulada, nunca pelas duas; a massa simulada só muda por edição ou pelo oceano; só chunks adormecidos fora da bolha podem ser descartados, e apenas quando restam menos de 1/4 das páginas.

## 4. Fases

- **Fase 1 — Nivelamento (`WRS-01`)**: vasos comunicantes em jogo.
- **Fase 2 — Água gerada em repouso (`WRS-02`..`WRS-04`)**: cálculo, simulação e desenho.
- **Fase 3 — Fechamento (`WRS-05`..`WRS-06`)**: conferência no jogo e documentação.

## 5. Critérios de Aceite

1. `cargo test -p vox-engine --lib` verde com 0 warnings.
2. `python tools/sim/water_settlement_sim.py` e `spirv-val --target-env vulkan1.4` sem erro.
3. Nenhuma coluna de água acima de um vizinho livre mais baixo no mundo gerado.
4. `0 VUIDs` e `untracked_frees = 0` com `--full-teardown`.
