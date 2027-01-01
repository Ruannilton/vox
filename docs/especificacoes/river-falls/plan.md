# river-falls — Plano

## 1. Objetivo

A água aparece escorrendo e caindo de um patamar para o outro nos rios em encosta (`BLK-60`).

## 2. Escopo

- Trilha de água sobre o leito seco entre um patamar que transborda e a água mais baixa seguinte.
- Lençol vertical em cada degrau da trilha, animado, com espuma.
- A trilha some quando o patamar de origem é esvaziado, e a coluna alterada pelo jogador deixa de mostrar água.
- Plantas de terra firme não nascem na trilha.

### Não escopo

- Empurrão, nado, som e respingos na queda.
- Água da trilha como fluido simulado: a água gerada continua em repouso.
- Queda além do raio em que os chunks são desenhados por inteiro.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `voxel_river_falls.rs` (novo), `voxel_water_settlement.rs`, `voxel_fluid_gpu.rs`, `voxel_gpu.rs`, `voxel_gpu_pipelines.rs`, `render_graph_bridge/commands.rs`, `voxel_vegetation.rs`, `voxel_types.rs`, `fluid_render.slang`, `lib/gpu_types.slang`.
- **Estruturas, componentes e interfaces**:
  - `find_river_falls(field, spillways) -> Vec<RiverFall>`, chamado depois de assentar a água do bloco. `Spillway` liga a coluna seca da soleira à coluna de água que a alimenta.
  - `RiverFallBlock` (88 B): área de 4×4 colunas, máscara das colunas com água, direção por coluna e níveis de 6×6 colunas em 1/64 de voxel.
  - `FluidGlobals` passa de 144 para 160 B: endereço e quantidade dos blocos e raio de desenho.
  - Mesh shader `build_river_fall_mesh` (um grupo por bloco) e fragment `shade_river_fall`, no passe `draw_fluid`.
- **Invariantes e limites**:
  - A trilha só desce ou segue no mesmo nível, fica dentro do rio ou do lago gerado e sempre chega a uma água mais baixa ou, entre dois patamares do mesmo nível, ao outro patamar.
  - `settled_surfaces` e `SettledColumn` não mudam: para a simulação, a física e os mobs a trilha continua seca.
  - Máximo por grupo: 16 quads de topo e 40 de queda, `224v/112t`.
  - Até 4096 blocos por quadro, os mais próximos primeiro; o buffer só é reescrito quando a câmera muda de chunk ou a água muda.

## 4. Fases

- **Fase 1 — Cálculo e desenho (`RVF-01`..`RVF-04`)**: trilha, envio à GPU, malha e simulação.
- **Fase 2 — Fechamento (`RVF-05`)**: conferência no PC, custo e documentação.

## 5. Critérios de Aceite

1. CI verde no Windows e no Linux.
2. Simulação `tools/sim/river_falls_sim.py` sem trilha sem saída, sem furo entre topo e queda e dentro do limite da malha.
3. Queda visível nos rios de (-560, -976), (528, 880) e (-150, -110), com a mesma câmera antes e depois.
4. `0 VUIDs`, `untracked_frees = 0` e custo de GPU, memória e carga comparado com a `main`.
