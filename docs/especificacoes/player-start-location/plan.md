# player-start-location — Plano

## 1. Objetivo

Um mundo novo começa em um lugar escolhido pelo mod: bioma acolhedor, chão seco e uma construção por perto.

Item `BLK-104` do backlog, seção `evolucao`. Atende a ENG-14 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Regra `worldgen.start` em `mod.json`: biomas aceitos, estruturas desejadas e distância máxima.
- Busca determinística pela semente, com alternativa quando nada serve.
- Ponto de renascimento salvo com o mundo.

### Não escopo

- Escolha do lugar pelo jogador no launcher.

## 3. Contratos e Arquitetura

### Situação atual

- `spawn_player` (`crates/vox-app/src/voxapp/events.rs`) usa sempre a coluna `(0, 0)`, mesmo em água ou penhasco.

### Proposta

- **Módulos**: novo `player_start.rs` na engine; `voxapp/events.rs`, `vox-save`, `vox-vpack`, empacotador.
- **Busca**: espiral de amostras a cada 32 blocos, até 4.096 de raio, com a consulta de bioma e as candidatas de estrutura calculadas na CPU, antes de carregar chunks.
- **Nota**: bioma, inclinação, distância da água e distância da estrutura. Vence a maior nota; empate pela ordem da espiral.

### Invariantes e limites

- `--replay` continua em `(0, 0)`. Mundo salvo usa a posição gravada.
- A busca tem teto de 200 ms; depois disso usa a melhor encontrada.

**Depende de**: [`mob-biome-spawning`](../mob-biome-spawning/plan.md) (`MBS-01`).

## 4. Fases

- **Fase 1 — Busca (`PSL-01`..`PSL-02`)**: implementar a busca; usar no mundo novo e salvar o renascimento.
- **Fase 2 — Conteúdo (`PSL-03`)**: configurar o início do `core`.
- **Fase 3 — Fechamento (`PSL-04`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Nenhum mundo novo começa em água, penhasco ou dentro de bloco.
2. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
3. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
4. Captura Tracy comparada com a `main`: abertura de mundo novo até 200 ms mais lenta.
