# living-foliage — Plano

## 1. Objetivo

Trocar o visual da vegetação, hoje em cubos (copas) e em planos cruzados (plantas), por formas cheias no estilo das referências do Ruan: copas com tufos de folhas que passam do cubo e plantas com modelo próprio.

## 2. Escopo

- Copas: cada face visível de folha ganha um tufo maior que o bloco, com giro e inclinação próprios.
- Plantas: modelos JSON com UV por espécie (touceira, arbusto, samambaia, flor, cogumelo, pendente, plantação) no lugar de `builtin:cross`.
- Variação por posição (giro, deslocamento e altura) e luz suave nas folhagens.
- Texturas de 16 pixels, com suporte a tamanhos mistos no mesmo pacote para trocar depois.
- Modelos e texturas originais para a vegetação do mod `core`.

### Não escopo

- Regras de nascimento (`vegetation-rules`), formato das árvores e dos troncos.
- Arquivos de luz e água do PR 65 (`wavefront_pt.slang`, `rt.slang`, `fluid_render.slang`).
- LOD coarse: continua em cubos de 4 blocos, com a textura nova.

## 3. Contratos e Arquitetura

- **Campo novo de bloco** `foliage`: `{"tufts": bool, "scatter": bool, "soft_light": bool}`, todos falsos por padrão. Blocos sem o campo não mudam. Vale para qualquer mod.
  - `tufts`: só em `builtin:cube`. Bit 10 de `BlockDefinition.flags`.
  - `scatter`: giro livre, deslocamento de até `0,18` e escala de `0,85` a `1,15`. Bit 11.
  - `soft_light`: normal do plano inclinada para cima. Nas copas a face de origem continua dominante, porque o Surface Cache e a exposição ao céu escolhem a face pelo eixo maior da normal. Bit 12.
- **Textura de tufo**: desenho de um ramo com contorno recortado. A face do cubo usa só o miolo (`0,28..0,72`), escurecido; o tufo usa a textura inteira.
- **Empacotador**: aceita vértices fora de `[0,1]³` até raio horizontal `0,88` do centro do bloco e altura de `-0,25` a `1,4`; amplia texturas menores por repetição de pixel até a maior do pacote (múltiplos inteiros).
- **Orçamento do mesh shader**: folha com tufos custa até `24` vértices e `12` triângulos (3 faces visíveis), dentro de `256v/192t` por 8 voxels. `voxel.slang` e `edit.slang` contam o dobro de triângulos para `tufts`. Modelos de planta seguem `32v/24t`.
- **Culling**: a caixa dos bricks com algum bloco não opaco cresce `0,7` bloco (`FOLIAGE_OVERHANG`); bricks só de blocos opacos ficam iguais. Chunks crescem sempre.
- **Distância**: o tufo encolhe entre `72` e `96` blocos e deixa de ser emitido depois disso.
- `BlockDefinition`, `MeshTemplate` e o formato `.vpack` não mudam de tamanho.

## 4. Fases

- **Fase 1 — Engine e empacotador (`FOL-01`..`FOL-04`)**: campo `foliage`, texturas mistas, shaders e simulação.
- **Fase 2 — Conteúdo (`FOL-05`..`FOL-06`)**: modelos, texturas e troca nos blocos do `core`.
- **Fase 3 — Validação (`FOL-07`..`FOL-08`)**: CI, imagens de antes e depois no jogo e custo.

## 5. Critérios de Aceite

1. CI do GitHub Actions verde (Windows e Linux).
2. Nenhuma planta ou folha do `core` com `builtin:cross` ou copa sem tufo, salvo cristais e teia.
3. Imagens de antes e depois na mesma câmera aprovadas pelo Ruan.
4. `0 VUIDs`, `untracked_frees = 0` e custo de GPU, memória e carga comparado com a `main`.
