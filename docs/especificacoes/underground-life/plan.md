# underground-life — Plano

## 1. Objetivo

O subsolo tem cavernas com biomas próprios, plantas no chão, no teto e nas paredes, e mobs que vivem ali.

Item `BLK-111` do backlog, seção `evolucao`. Atende a ENG-13 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Cavernas no gerador do `core`, com entradas naturais.
- Biomas subterrâneos por profundidade e clima.
- Vegetação de caverna com regras no mesmo formato da superfície.
- Nascimento de mobs em caverna.

### Não escopo

- Lagos subterrâneos gerados e minérios.
- Cavernas no LOD distante.

## 3. Contratos e Arquitetura

### Situação atual

- O terreno tem uma altura por coluna. Um gerador Slang já pode cavar embaixo dela, mas nenhum do `core` faz isso.
- As candidatas de vegetação são calculadas por coluna de superfície na GPU (`vegetation_candidates.slang`), e o nascimento de mobs procura chão aberto.

### Proposta

- **Módulos**: `mods/core/worldgen/layered_biome.slang`, `worldgen_api.slang`, novo `voxel_cave_life.rs`; `vox-vpack/src/vegetation.rs`, `mob_spawning.rs`, empacotador, Mod Studio.
- **Cavernas**: dois ruídos 3D cruzados, com teto mínimo de 8 blocos sob a superfície, exceto nas entradas, e nunca sob leito de rio, lago ou mar.
- **Vegetação**: `"layer": "surface" | "cave_floor" | "cave_ceiling" | "cave_wall"`. Depois que a página do mirror chega, a worker procura faces expostas sem céu, sorteia por semente e posição e aplica pela fila de edições como vegetação, fora do save.
- **Bioma**: `"underground": true` com faixa de profundidade. O `BiomeLookup` ganha consulta com `y`.

### Invariantes e limites

- A altura da superfície não muda, então água, estruturas e LOD coarse ficam iguais, salvo nas entradas.
- O resultado independe da ordem dos chunks: plantas só olham o próprio chunk e o vizinho já pronto; borda sem vizinho espera.
- Orçamento por quadro próprio, abaixo da vegetação de superfície.

**Depende de**: [`mob-biome-spawning`](../mob-biome-spawning/plan.md), [`biome-tint`](../biome-tint/plan.md).

## 4. Fases

- **Fase 1 — Cavernas (`UGL-01`..`UGL-02`)**: simular o formato das cavernas; cavar no gerador do `core`.
- **Fase 2 — Vida (`UGL-03`..`UGL-05`)**: adicionar biomas subterrâneos; gerar vegetação de caverna; criar mobs em caverna.
- **Fase 3 — Conteúdo (`UGL-06`)**: criar 2 biomas de caverna no `core`.
- **Fase 4 — Fechamento (`UGL-07`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. É possível entrar, andar e sair de uma caverna em 5 sementes.
2. Editar a entrada não apaga a vegetação interna.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: geração de chunk até 15% mais lenta e sem perda no p99 em teleporte.
