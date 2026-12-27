# coarse-foliage — Plano

## 1. Objetivo

Árvores vistas no LOD coarse mostram a copa, com tamanho e cor próximos dos vistos no detalhe completo (`BLK-85`).

## 2. Escopo

- Blocos recortados (`TRANSPARENT`, sólidos, sem `TRANSLUCENT`, `FULL_CUBE`), como folhas e grades, passam a ocupar células coarse.
- O mesmo critério vale nos três caminhos que preenchem a grade: agregação do slot full, stamps de estruturas e vegetação, e edições do jogador.

### Não escopo

- Blocos translúcidos (vidro, gelo), plantas em cruz e malhas que não são cubos: continuam fora do coarse.
- Frestas entre o terreno perto e o distante (`BLK-86`).
- Espessura do tronco: um tronco de 1 voxel continua ocupando uma célula de 4.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `voxel_multiblock.rs`, `voxel_types.rs`, `worldgen_lod.slang`, `lod.slang`, `render.slang`, `lib/constants.slang`, `tools/sim/lod_coarse_sim.py`.
- **Cobertura do bloco**: `Opaque` (sólido, `FULL_CUBE`, oclui luz), `Cutout` (recortado) ou nenhuma. Calculada igual em Rust e em Slang.
- **Célula ocupada**: 1 voxel `Opaque`, ou `COARSE_CUTOUT_MIN_VOXELS = 6` dos 64 voxels `Cutout`. O material é o bloco mais frequente da célula, com desempate pelo menor ID.
- **Palavra do stamp coarse**: bits `0..8` = célula, bit `9` = só escreve em célula vazia, bits `16..31` = bloco. Folhas usam o bit `9` para não trocar o material do terreno.
- **Desenho opaco**: vértices coarse levam o bit `19` de `MeshVertex.transition`, e `shade_voxel` não descarta por alfa quando ele está ligado. Assim a face do terreno escondida atrás de uma célula de folhas pode continuar sendo removida.
- **Invariantes e limites**: grade, buffers, bindings e filas não mudam; o mesh shader continua limitado a 192v/96t por região. `MAX_COARSE_STAMP_CELLS_PER_BATCH` já comporta todas as células do lote.

### Escolha do limiar

Medido nas 13 espécies com folhas do `mods/core`, 12 árvores de cada. "Topo" é a área vista de cima no coarse dividida pela área real.

| Limiar | Topo no carvalho grande | Topo no pinheiro alto | Árvores sem nenhuma célula de folha |
|---|---|---|---|
| 1 | 1,40 | 1,66 | nenhuma |
| 6 | 1,22 | 1,33 | nenhuma |
| 8 | 1,15 | 1,26 | algumas do deserto |
| 16 | 0,99 | 1,00 | parte de 3 espécies |

`6` é o maior valor medido que mantém copa em todas as árvores.

## 4. Fases

- **Fase 1 — Implementação (`CFL-01`..`CFL-03`)**: simulação, shaders e CPU. Gate: testes e `spirv-val`.
- **Fase 2 — Conferência (`CFL-04`..`CFL-05`)**: jogo no PC, medidas e documentação.

## 5. Critérios de Aceite

1. Testes de `vox-engine` e `lod_coarse_sim.py` verdes, sem warnings novos.
2. `spirv-val --target-env vulkan1.4` limpo em `lod`, `render` e `worldgen_lod`.
3. No jogo, árvores além de `radius_full` aparecem com copa, sem buracos no terreno atrás delas.
4. `0 VUIDs` e `untracked_frees = 0`.
5. Captura Tracy comparada com a `main`.
