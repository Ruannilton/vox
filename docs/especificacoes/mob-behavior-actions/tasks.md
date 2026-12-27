# mob-behavior-actions — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-afeiep`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: `vox test mob_ai` no PC, depois conferir no jogo e `MBA-08`
- **Bloqueios e achados**: A engine, os shaders e o pacote do `core` compilaram na nuvem depois da integração da `main` `39d3efd`; os testes Rust foram escritos mas não executados e o Mod Studio não foi compilado. Código em `mob_ai/` e `mob_herd.rs`; `ecosystem_sim.py` e `mob_predation_sim.py` passam. O simulador do Mod Studio não trata `SPAWN_MOB`. O guia de modding cobre as 11 ações; os exemplos novos não foram compilados com `check.py`. Documentação geral pronta (0.1.171); falta a medição no PC.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Base

- [ ] **MBA-01 — Separar a escolha da execução**
  - **Depende de**: —
  - **Escopo**: `mob_ai/` com uma tabela de ações, sem mudar comportamento.
  - **Validação**: `vox test mob_ai` e `python tools/sim/mob_ai_sim.py` iguais antes e depois.

- [ ] **MBA-02 — Implementar ir até, seguir e dormir**
  - **Depende de**: `MBA-01`
  - **Escopo**: Ações, posição e entidade como alvo, animações e olhar.
  - **Validação**: `vox test mob_actions`.

## Fase 2 — Relações

- [ ] **MBA-03 — Implementar caça e ataque**
  - **Depende de**: `MBA-02`
  - **Escopo**: `vox:mob_predation`, fome, perseguição, dano por `MobVitals` e desistência.
  - **Validação**: `tools/sim/mob_predation_sim.py` e cenário lobo e ovelha do guia sem código.

- [ ] **MBA-04 — Implementar alerta e rebanho**
  - **Depende de**: `MBA-02`
  - **Escopo**: `vox:mob_herd`, propagação com limite de saltos e coesão no passeio.
  - **Validação**: `vox test mob_herd`: 12 mobs reagem a 1 susto sem reação infinita.

- [ ] **MBA-05 — Implementar necessidades e abrigo**
  - **Depende de**: `MBA-02`
  - **Escopo**: Sede, sono pela hora do mundo e volta ao abrigo.
  - **Validação**: `vox test mob_needs`: 1 dia simulado passa por todas as ações.

## Fase 3 — Autoria e equilíbrio

- [ ] **MBA-06 — Expor no SDK e no Mod Studio**
  - **Depende de**: `MBA-03`, `MBA-04`, `MBA-05`
  - **Escopo**: Enumeração de ações, formulários e atualização do guia de modding.
  - **Validação**: Exemplos compilam com `check.py` do portal e o Studio salva sem perda.

- [x] **MBA-07 — Simular o ecossistema**
  - **Depende de**: `MBA-06`
  - **Escopo**: `tools/sim/ecosystem_sim.py`: presa, predador e planta por 8 horas.
  - **Validação**: Nenhuma espécie some nem passa do limite em 10 sementes.

## Fase 4 — Fechamento

- [ ] **MBA-08 — Medir no PC e documentar**
  - **Depende de**: `MBA-07`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName mob-behavior-actions` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
