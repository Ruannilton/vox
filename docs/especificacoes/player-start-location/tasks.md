# player-start-location — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: livre
- **Branch**: —
- **Atualizado em**: 2026-12-27
- **Próximo passo**: revisão do plano pelo Ruan; depois, `PSL-01`
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `a034873`; nada foi implementado nem medido. Depende de: [`mob-biome-spawning`](../mob-biome-spawning/plan.md) (`MBS-01`).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Busca

- [ ] **PSL-01 — Implementar a busca**
  - **Depende de**: —
  - **Escopo**: `player_start.rs`, regra no manifesto e zona Tracy `player_start_search`.
  - **Validação**: `vox test player_start`: 20 sementes, todas em chão seco.

- [ ] **PSL-02 — Usar no mundo novo e salvar o renascimento**
  - **Depende de**: `PSL-01`
  - **Escopo**: `spawn_player`, campo opcional em `PlayerState` e teleporte de renascimento.
  - **Validação**: `vox test world_save` e abertura de 5 mundos novos no PC.

## Fase 2 — Conteúdo

- [ ] **PSL-03 — Configurar o início do `core`**
  - **Depende de**: `PSL-02`
  - **Escopo**: Biomas e estruturas em `mods/core/mod.json`.
  - **Validação**: 10 sementes: todas a até 300 blocos de uma construção, quando `core` tiver casas.

## Fase 3 — Fechamento

- [ ] **PSL-04 — Medir no PC e documentar**
  - **Depende de**: `PSL-03`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName player-start-location` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
