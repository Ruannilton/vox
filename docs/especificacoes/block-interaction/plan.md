# block-interaction — Plano

## 1. Objetivo

O jogador usa blocos: abre portas e portões, acende lanternas e aciona o que os mods criarem.

Item `BLK-112` do backlog, seção `evolucao`. Atende a ENG-07 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Ação de usar em tecla própria, com indicação na tela.
- Interações prontas em JSON: alternar entre blocos e alternar um conjunto de voxels, como a porta.
- Mensagem e recusa por mods.
- Mobs autorizados podem abrir portas.

### Não escopo

- Baús e telas de item (`inventory-items`) e sentar ou deitar.

## 3. Contratos e Arquitetura

### Situação atual

- `mouse_press_at_body_with_rules` (`gameplay.rs`) só coloca e quebra. Mods reagem a essas duas ações por `BeforeBlockPlace` e `BeforeBlockBreak`.
- Não há porta, portão ou alavanca no `core`.

### Proposta

- **Módulos**: `gameplay.rs`, `events.rs`, `event_handlers.rs`, `ecs.rs`, novo `block_interaction.rs`, `ui_hud.rs`, `vox-mod-abi`, SDK, empacotador.
- **Entrada**: tecla `F` por padrão, produzida como evento e gravada em replay. `UseBlockAction` usa o alvo que a mira já calcula.
- **Formato**: `"interaction": {"kind": "toggle", "next_block": "…", "linked": [[0, 1, 0]], "prompt": "Abrir"}`. `linked` lista os voxels que mudam juntos.
- **ABI (aditiva)**: `BeforeBlockUseEvent` com o mesmo veredito dos outros pré-eventos, e mensagem `vox:block_used` (posição, bloco, face, autor).

### Invariantes e limites

- Cada parte da porta é um voxel de 1 unidade, com malha dentro de `[0, 1]³` (regra 2).
- Os voxels ligados mudam no mesmo lote de edição ou nenhum muda. Porta não fecha sobre jogador ou mob.
- Física, luz e A* veem a porta aberta no mesmo tick em que o mirror a vê.

**Depende de**: [`rotated-block-textures`](../rotated-block-textures/plan.md).

## 4. Fases

- **Fase 1 — Ação (`BIN-01`..`BIN-02`)**: criar a ação de usar; expor a mods.
- **Fase 2 — Interações prontas (`BIN-03`..`BIN-04`)**: implementar a alternância ligada; deixar mobs abrirem portas.
- **Fase 3 — Conteúdo (`BIN-05`)**: criar porta, portão e lanterna.
- **Fase 4 — Fechamento (`BIN-06`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Porta de 2 blocos abre, fecha, bloqueia e é salva.
2. Replay com uso de blocos repete o mesmo resultado.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: sem custo por quadro quando ninguém usa nada.
