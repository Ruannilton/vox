# player-vitals — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: livre
- **Branch**: —
- **Atualizado em**: 2026-12-27
- **Próximo passo**: revisão do plano pelo Ruan; depois, `PVT-01`
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `a034873`; nada foi implementado nem medido. Depende de: [`mob-behavior-actions`](../mob-behavior-actions/plan.md), [`player-start-location`](../player-start-location/plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Dano

- [ ] **PVT-01 — Criar vida e pedido de dano**
  - **Depende de**: —
  - **Escopo**: `player_vitals.rs`, regras de recuperação e proteção.
  - **Validação**: `vox test player_vitals`.

- [ ] **PVT-02 — Ligar as causas**
  - **Depende de**: `PVT-01`
  - **Escopo**: Queda, ar, fluido, bloco, explosão e ataque de mob.
  - **Validação**: `vox test player_damage`: cada causa, e nenhuma em teleporte.

- [ ] **PVT-03 — Morrer, renascer e salvar**
  - **Depende de**: `PVT-01`
  - **Escopo**: Ponto de renascimento, `PlayerState` e modo pacífico.
  - **Validação**: `vox test world_save`.

## Fase 2 — Interface e mods

- [ ] **PVT-04 — Mostrar a vida**
  - **Depende de**: `PVT-01`
  - **Escopo**: Elemento em `ui_hud.rs`, escondido com vida cheia e no modo pacífico.
  - **Validação**: `python tools/sim/ui_sim.py` e captura em 3 resoluções.

- [ ] **PVT-05 — Expor ao SDK**
  - **Depende de**: `PVT-02`
  - **Escopo**: Componente, mensagens e pré-evento.
  - **Validação**: Módulo WASM que cura e módulo que cancela dano.

## Fase 3 — Fechamento

- [ ] **PVT-06 — Medir no PC e documentar**
  - **Depende de**: `PVT-03`, `PVT-04`, `PVT-05`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName player-vitals` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
