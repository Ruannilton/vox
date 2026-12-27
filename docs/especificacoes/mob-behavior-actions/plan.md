# mob-behavior-actions — Plano

## 1. Objetivo

Mobs perseguem, caçam, seguem, dormem, bebem, alertam o grupo e voltam para casa com ações nativas configuradas em JSON.

Item `BLK-107` do backlog, seção `evolucao`. Atende a ENG-02 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Ações novas: ir até, perseguir, atacar, seguir, dormir, beber e voltar ao abrigo.
- Necessidades de sede, sono e companhia na escolha da ação.
- Predação por tag, alerta de grupo e coesão de rebanho.
- Uso das mesmas ações por mods, com alvo por posição ou entidade.

### Não escopo

- Combate do jogador e dano ao jogador (`player-vitals`).
- Táticas elaboradas de matilha.

## 3. Contratos e Arquitetura

### Situação atual

- Só há `IDLE`, `WANDER`, `GRAZE` e `FLEE` (`mob.rs`). O guia contorna a falta fugindo de um ponto espelhado, o que vira a cabeça para o lado errado.
- `MobDiet` só conhece tags de bloco. A dieta por tag de mob prevista na suíte padrão não existe na ABI.
- `MobBrainOverride` já leva `target_pos` e `target_entity_bits`, suficientes para as ações novas.

### Proposta

- **Módulos**: `mob_ai.rs` dividido em `mob_ai/` (escolha, ações, necessidades), `mob_nav.rs`, `mob_aerial.rs`, `mob_perception.rs`, `mob_anim.rs`, `vox-mod-abi`, SDK, Mod Studio.
- **ABI (aditiva)**: constantes `MOB_ACTION_GOTO = 4` a `MOB_ACTION_SHELTER = 10`; componentes `vox:mob_predation` (tags de presa, velocidade, alcance, dano, intervalo), `vox:mob_herd` (tag, raio, coesão, alcance do alerta), `vox:mob_needs` (sede, sono, companhia) e `vox:mob_home` (posição e raio); mensagens `vox:mob_attacked` e `vox:mob_alerted`.
- **Percepção**: além da ameaça mais próxima, a presa e o companheiro mais próximos, na mesma varredura do `SpatialEntityGrid`.
- **Navegação**: perseguir reusa o A* com alvo móvel e novo cálculo quando ele se afasta 2 blocos, dentro de `MAX_ASTAR_EXPANSIONS_PER_TICK = 512`.

### Invariantes e limites

- Ação ausente no `animation_map` usa a mais próxima (perseguir usa correr, dormir usa parado).
- Os valores das 4 ações atuais não mudam, e um mob sem componentes novos se comporta como hoje.
- Alvo morto, descarregado ou inalcançável por 3 s encerra a ação.

**Depende de**: [`mob-lifecycle`](../mob-lifecycle/plan.md).

## 4. Fases

- **Fase 1 — Base (`MBA-01`..`MBA-02`)**: separar a escolha da execução; implementar ir até, seguir e dormir.
- **Fase 2 — Relações (`MBA-03`..`MBA-05`)**: implementar caça e ataque; implementar alerta e rebanho; implementar necessidades e abrigo.
- **Fase 3 — Autoria e equilíbrio (`MBA-06`..`MBA-07`)**: expor no SDK e no Mod Studio; simular o ecossistema.
- **Fase 4 — Fechamento (`MBA-08`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Uma raposa caça um coelho, o grupo foge junto e a raposa saciada descansa.
2. Um mob vai a um ponto com a cabeça voltada para ele.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: IA e navegação com 150 mobs até 1 ms por tick no PC do Ruan.
