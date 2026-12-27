# mob-lifecycle — Plano

## 1. Objetivo

Mobs nascem por código ou por reprodução, crescem de filhote a adulto, envelhecem e morrem de forma visível e avisada.

Item `BLK-106` do backlog, seção `evolucao`. Atende a ENG-05 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Criar um mob completo pelo SDK.
- Idade, tamanho de filhote, vínculo com a mãe e vida máxima.
- Reprodução declarada em JSON, limitada por espaço, saciedade e população.
- Morte nativa quando a vida acaba, com animação e mensagem.

### Não escopo

- Comportamento de ataque (`mob-behavior-actions`) e itens deixados (`inventory-items`).
- Herança genética além de variação de cor.

## 3. Contratos e Arquitetura

### Situação atual

- `commands.spawn()` do SDK cria uma entidade vazia (`CMD_OP_SPAWN`). O mob completo só sai de `spawn_mob_entity` e `spawn_mob_with_commands` (`mob.rs`), que têm montagem duplicada.
- `MobVitals.health` pode chegar a zero por explosão ou por bloco perigoso, e nada acontece.
- `BoneTransform` já tem escala, usada por `mob_render.slang`, então filhotes não exigem shader novo.

### Proposta

- **Módulos**: `mob.rs`, novo `mob_lifecycle.rs`, `mob_anim.rs`, `mob_render.rs`, `wasm_ecs_runtime.rs`, `vox-mod-abi`, `vox-mod-sdk`, `world_save/living.rs`, `vox-save`.
- **ABI (aditiva)**: `CMD_OP_SPAWN_MOB` com espécie, posição, rotação e idade; componente `vox:mob_lifecycle` (idade, idade adulta, vida máxima, escala, mãe, próxima cria); mensagens `vox:mob_spawned`, `vox:mob_grew_up` e `vox:mob_died` (espécie, posição, causa, autor).
- **Formato**: `"lifecycle": {"baby_scale": 0.5, "adult_after_seconds": 600, "max_age_seconds": 0}` e `"reproduction": {"min_satiety": 0.7, "partner_radius": 8, "cooldown_seconds": 900, "litter": {"min": 1, "max": 2}, "max_per_area": 12}`.

### Invariantes e limites

- A criação por código respeita habitat, teto global e limite por módulo, e devolve o motivo da recusa.
- Morte em 3 passos: sair da IA, animar por até 1,5 s, remover. A mensagem sai uma única vez, e a morte por chunk descarregado não existe.
- Tempo passado longe conta para idade, mas não gera crias acumuladas.
- Mobs de saves antigos entram como adultos.

**Depende de**: [`mob-biome-spawning`](../mob-biome-spawning/plan.md).

## 4. Fases

- **Fase 1 — Criação e morte (`MLC-01`..`MLC-03`)**: unificar a montagem do mob; criar mob pelo SDK; implementar a morte.
- **Fase 2 — Crescimento e reprodução (`MLC-04`..`MLC-05`)**: implementar idade e filhotes; implementar a reprodução.
- **Fase 3 — Conteúdo (`MLC-06`)**: aplicar a uma espécie do `core` e documentar.
- **Fase 4 — Fechamento (`MLC-07`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Um filhote nasce, segue a mãe, cresce, é salvo e envelhece.
2. Mod antigo que remove a entidade por conta própria continua funcionando.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: `mob_lifecycle` até 0,1 ms com 150 mobs.
