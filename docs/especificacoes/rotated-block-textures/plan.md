# rotated-block-textures — Plano

## 1. Objetivo

Blocos com direção (porta, escada, tronco deitado, telhado) ficam certos quando colocados pelo jogador e quando a estrutura gira.

Item `BLK-08` do backlog, seção `evolucao`. Atende a CON-05 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Giro da textura junto com a malha, em 4 direções, e troncos deitados nos eixos `x` e `z`.
- Variantes de direção geradas pelo empacotador a partir de um só arquivo de bloco.
- Troca da variante quando a estrutura é girada.
- Direção escolhida ao colocar, conforme o jogador.

### Não escopo

- Giro livre e blocos de cabeça para baixo, salvo escada e laje de teto.

## 3. Contratos e Arquitetura

### Situação atual

- `BlockDefinition.rotation` existe e gira a malha (`render.slang`), mas nenhum bloco do pacote o define pelo JSON, e a textura por face não acompanha.
- `emit_static_voxels` gira a posição dos voxels de uma estrutura, e não os blocos: uma escada fica virada para o lado errado em 3 de 4 rotações.

### Proposta

- **Módulos**: `tools/vox_pack/builder.odin`, `vox-vpack`, `voxel_multiblock.rs`, `gameplay.rs`, `render.slang`, `heavy.slang`, `rt.slang`, `lib/ray_intersection.slang`, Mod Studio.
- **Formato**: `"orientation": "none" | "horizontal" | "axis" | "stairs"`. O empacotador cria `nome`, `nome@90`, `nome@180` e `nome@270`, ligados por uma tabela de giro.
- **Textura**: a face sorteada em espaço de mundo volta ao espaço do bloco antes de ler `albedo_faces`, com a UV do topo e da base girada.

### Invariantes e limites

- Cada variante gasta um ID. O G-buffer guarda 12 bits de bloco e reserva `4095` para mobs, então o empacotador avisa em 3.000 e recusa acima de 4.094.
- Bloco simétrico usa `none` e não gasta IDs. O nome sem sufixo continua sendo a direção original, para saves e mods existentes.
- Cubos inteiros girados continuam no caminho rápido do mesh shader.

**Depende de**: nenhum outro item.

## 4. Fases

- **Fase 1 — Formato (`RBT-01`)**: gerar variantes no empacotador.
- **Fase 2 — Desenho (`RBT-02`)**: girar as texturas.
- **Fase 3 — Mundo (`RBT-03`..`RBT-04`)**: girar blocos com a estrutura; escolher a direção ao colocar.
- **Fase 4 — Autoria (`RBT-05`)**: mostrar no Mod Studio.
- **Fase 5 — Fechamento (`RBT-06`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. A mesma casa fica correta nas 4 rotações, por fora e por dentro.
2. Mundos e pacotes atuais abrem iguais.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: `MeshDraw` sem diferença acima da variação entre capturas.
