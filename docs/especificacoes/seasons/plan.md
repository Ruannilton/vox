# seasons — Plano

## 1. Objetivo

O ano tem 4 estações que mudam cores, floradas, frutos e o comportamento das plantas.

Item `BLK-100` do backlog, seção `evolucao`. Atende a VID-14 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Estação derivada do dia do mundo, com duração configurável (padrão de 7 dias por estação).
- Cores de grama, folhagem e céu por estação, com transição gradual.
- Condição de estação nas regras de crescimento e de nascimento, e leitura pelo SDK.
- Troca de folhas e floradas usando os tickers que já existem.

### Não escopo

- Neve que cai do céu e temperatura do jogador.
- Regenerar terreno ou trocar biomas.

## 3. Contratos e Arquitetura

### Situação atual

- Não existe. A base vem de `WorldClock.day_index()` e do mapa de tons por bioma.

### Proposta

- **Módulos**: `world_clock.rs`, `world_conditions.rs`, `voxel_biome_map.rs`, `vox-config`, `vox-mod-sdk`; empacotador.
- **`SeasonState`**: estação atual e avanço de 0 a 1, função pura do dia e da duração.
- **Bioma**: `atmosphere.seasons` com variações opcionais dos tons. A GPU recebe duas cores e um fator de mistura, sem refazer o mapa a cada dia.
- **Regras**: condição `{"season": ["spring", "summer"]}`, aceita onde `time_of_day` é aceita.

### Invariantes e limites

- Sem `atmosphere.seasons`, o bioma fica igual o ano todo. Desertos e oceanos podem optar por isso.
- A troca de blocos por estação passa pelos orçamentos de `growth_clock.rs`, então acontece aos poucos.

**Depende de**: [`day-night-cycle`](../day-night-cycle/plan.md), [`biome-tint`](../biome-tint/plan.md), [`growth-conditions`](../growth-conditions/plan.md).

## 4. Fases

- **Fase 1 — Estado (`SEA-01`..`SEA-02`)**: calcular a estação; aceitar estação nas regras.
- **Fase 2 — Aparência (`SEA-03`)**: misturar os tons da estação.
- **Fase 3 — Conteúdo (`SEA-04`)**: criar uma estação completa em 1 bioma.
- **Fase 4 — Fechamento (`SEA-05`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. As 4 estações são reconhecidas no mesmo lugar sem recarregar o mundo.
2. Salvar e reabrir mantém a estação.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: nenhum quadro acima do p99 atual na virada da estação.
