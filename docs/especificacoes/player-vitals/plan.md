# player-vitals — Plano

## 1. Objetivo

O jogador tem vida, sofre dano, se recupera e renasce, com um modo pacífico para quem só quer passear.

Item `BLK-113` do backlog, seção `evolucao`. Atende a ENG-07 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Vida, recuperação com o tempo e renascimento.
- Dano de queda, afogamento, fluido perigoso, bloco perigoso, explosão e mob.
- Vida na tela, com retorno visual do dano.
- Leitura e alteração pelo SDK.

### Não escopo

- Fome, armadura, efeitos e perda de itens.

## 3. Contratos e Arquitetura

### Situação atual

- Um mob ou explosão pode empurrar o jogador, mas não ferir. O dano radial em `ecs.rs` só atinge `MobVitals`.
- `FLUID_FLAG_DAMAGING` existe no formato do fluido e não é lido pela engine.

### Proposta

- **Módulos**: novo `player_vitals.rs`; `ecs.rs`, `player.rs`, `physics_world.rs`, `ui_hud.rs`, `vox-save`, `vox-mod-abi`, SDK, `vox-config`.
- **`PlayerVitals`**: vida, vida máxima, ar, tempo sem dano. Todo dano passa por um único `DamageRequest` com valor, causa e autor.
- **ABI (aditiva)**: componente `vox:player_vitals`, mensagens `vox:player_damaged` e `vox:player_died`, pré-evento que pode reduzir ou cancelar o dano.
- **Configuração**: `[gameplay] peaceful = true | false`, por mundo.

### Invariantes e limites

- Dano só no passo fixo da simulação, com meio segundo de proteção por causa.
- Jogador congelado por chunk ausente, teleporte e carregamento de save não causam dano de queda.
- Save antigo entra com vida cheia e em modo pacífico.

**Depende de**: [`mob-behavior-actions`](../mob-behavior-actions/plan.md), [`player-start-location`](../player-start-location/plan.md).

## 4. Fases

- **Fase 1 — Dano (`PVT-01`..`PVT-03`)**: criar vida e pedido de dano; ligar as causas; morrer, renascer e salvar.
- **Fase 2 — Interface e mods (`PVT-04`..`PVT-05`)**: mostrar a vida; expor ao SDK.
- **Fase 3 — Fechamento (`PVT-06`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Todas as causas ferem fora do modo pacífico e nenhuma fere nele.
2. Morrer e renascer não deixa o jogador preso nem perde o mundo.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: sem custo mensurável por quadro.
