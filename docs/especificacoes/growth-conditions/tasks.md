# growth-conditions — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: livre
- **Branch**: —
- **Atualizado em**: 2026-12-27
- **Próximo passo**: revisão do plano pelo Ruan; depois, `GRC-01`
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `a034873`; nada foi implementado nem medido. Depende de: [`day-night-cycle`](../day-night-cycle/plan.md), [`mob-biome-spawning`](../mob-biome-spawning/plan.md) (`MBS-01`).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Condições

- [ ] **GRC-01 — Adicionar água, luz e bioma**
  - **Depende de**: —
  - **Escopo**: `WorldCondition`, leitura do JSON e avaliação com a `FluidBridge` e o `BiomeLookup`.
  - **Validação**: `vox test world_conditions` e `python tools/sim/placement_rules_sim.py`.

- [ ] **GRC-02 — Aceitar condição e ritmo em todos os tickers**
  - **Depende de**: `GRC-01`
  - **Escopo**: `condition` e `rate` em voxel, superfície e estrutura.
  - **Validação**: `vox test flora_tickers`: média medida dentro de 5% da pedida.

## Fase 2 — Tempo perdido

- [ ] **GRC-03 — Simular a recuperação de estágios**
  - **Depende de**: —
  - **Escopo**: `tools/sim/chunk_ticker_sim.py` com ausência de 1 minuto a 10 horas.
  - **Validação**: Distribuição igual à de quem ficou no lugar, com erro de até 5%.

- [ ] **GRC-04 — Recuperar vários estágios**
  - **Depende de**: `GRC-03`
  - **Escopo**: `growth_clock.rs` e `flora_tickers.rs`, com saldo por chunk salvo em `SECTION_CHUNK_TICKS`.
  - **Validação**: `vox test growth_clock` e `vox test world_save`.

## Fase 3 — Autoria

- [ ] **GRC-05 — Editar no Mod Studio e aplicar ao `core`**
  - **Depende de**: `GRC-02`, `GRC-04`
  - **Escopo**: Campos nos tickers; ritmo por água e luz em `oak_sapling` e `cana`.
  - **Validação**: Duas mudas em ambientes diferentes crescem em ritmos diferentes no PC.

## Fase 4 — Fechamento

- [ ] **GRC-06 — Medir no PC e documentar**
  - **Depende de**: `GRC-05`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName growth-conditions` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
