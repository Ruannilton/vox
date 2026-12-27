# seasons — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: livre
- **Branch**: —
- **Atualizado em**: 2026-12-27
- **Próximo passo**: revisão do plano pelo Ruan; depois, `SEA-01`
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `a034873`; nada foi implementado nem medido. Depende de: [`day-night-cycle`](../day-night-cycle/plan.md), [`biome-tint`](../biome-tint/plan.md), [`growth-conditions`](../growth-conditions/plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Estado

- [ ] **SEA-01 — Calcular a estação**
  - **Depende de**: —
  - **Escopo**: `SeasonState`, `[world] season_length_days` (0 desliga) e mensagem `vox:season_changed`.
  - **Validação**: `vox test season`: virada de estação e de ano.

- [ ] **SEA-02 — Aceitar estação nas regras**
  - **Depende de**: `SEA-01`
  - **Escopo**: Condição `season`, `vox-pack` e SDK.
  - **Validação**: `vox test world_conditions` e `python tools/sim/placement_rules_sim.py`.

## Fase 2 — Aparência

- [ ] **SEA-03 — Misturar os tons da estação**
  - **Depende de**: `SEA-01`
  - **Escopo**: Variações no formato do bioma, 2 conjuntos de cor na GPU e fator em `LightGlobals`.
  - **Validação**: Avançar 1 ano em 1 minuto sem degrau de cor.

## Fase 3 — Conteúdo

- [ ] **SEA-04 — Criar uma estação completa em 1 bioma**
  - **Depende de**: `SEA-02`, `SEA-03`
  - **Escopo**: Folhas, florada e frutos de um bioma do `core` nas 4 estações.
  - **Validação**: 4 capturas do mesmo lugar, aprovadas pelo Ruan.

## Fase 4 — Fechamento

- [ ] **SEA-05 — Medir no PC e documentar**
  - **Depende de**: `SEA-04`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName seasons` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
