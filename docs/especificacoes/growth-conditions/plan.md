# growth-conditions — Plano

## 1. Objetivo

Plantas crescem em ritmo diferente conforme luz, água, solo, bioma e hora, e uma área distante volta com todo o tempo perdido aplicado.

Item `BLK-109` do backlog, seção `evolucao`. Atende a ENG-11, ENG-12 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Condições novas: água por perto, nível de luz e bioma.
- Multiplicadores de ritmo por condição, sem duplicar regras.
- Recuperação de vários estágios na mesma visita.
- Condições aceitas em todos os tickers de planta.

### Não escopo

- Umidade simulada no solo e fertilizante como item.

## 3. Contratos e Arquitetura

### Situação atual

- `WorldCondition` conhece bloco vizinho, sólido, céu aberto, contagem por tag, espaço livre e altitude. O `light_level` do plano da suíte padrão não foi implementado.
- `condition` só é lida em `stage_transform`, `phase_change` e `sapling_growth`; expansão e regras de superfície a ignoram.
- Ao voltar a um chunk, cada planta avança no máximo um estágio por visita (`growth_clock.rs`).
- A luz completa vive só na GPU. A CPU conhece o mirror, os blocos emissores e a hora.

### Proposta

- **Módulos**: `world_conditions.rs`, `growth_clock.rs`, `flora_tickers.rs`, `vox-vpack`, empacotador, Mod Studio.
- **Formato**: condições `{"water_nearby": {"radius": 4}}`, `{"light_level": {"min": 8}}` e `{"biome": ["…"]}`; e `"rate": [{"when": <condição>, "multiplier": 1.5}]` no ticker.
- **Luz na CPU**: estimativa de 0 a 15 por céu visível em 5 direções, vezes a hora, e distância a emissores em até 8 blocos. Serve às regras, não ao desenho, e o guia diz isso.
- **Tempo perdido**: o tempo desde a última visita é gasto estágio a estágio, com sorteio exponencial, até acabar ou chegar a 8 estágios.

### Invariantes e limites

- Os orçamentos de `growth_clock.rs` continuam: 256 mudanças por passo. O que sobra do tempo perdido fica guardado para a próxima visita.
- `mean_interval_seconds` sem `rate` mantém a média atual. O multiplicador final fica entre 0 e 8.
- Condição que depende de chunk não carregado conta como falsa e não consome tempo.

**Depende de**: [`day-night-cycle`](../day-night-cycle/plan.md), [`mob-biome-spawning`](../mob-biome-spawning/plan.md) (`MBS-01`).

## 4. Fases

- **Fase 1 — Condições (`GRC-01`..`GRC-02`)**: adicionar água, luz e bioma; aceitar condição e ritmo em todos os tickers.
- **Fase 2 — Tempo perdido (`GRC-03`..`GRC-04`)**: simular a recuperação de estágios; recuperar vários estágios.
- **Fase 3 — Autoria (`GRC-05`)**: editar no Mod Studio e aplicar ao `core`.
- **Fase 4 — Fechamento (`GRC-06`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Trigo ao lado da água amadurece mais rápido que longe dela.
2. Uma muda plantada antes de 1 hora de ausência está crescida na volta.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: passo de crescimento até 10% mais lento que o atual.
