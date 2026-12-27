# mob-lifecycle — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-afeiep`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: implementar a partir de `MLC-01`; build só quando todo o código das 4 features estiver escrito
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `a034873`; nada foi implementado nem medido. Depende de: [`mob-biome-spawning`](../mob-biome-spawning/plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Criação e morte

- [ ] **MLC-01 — Unificar a montagem do mob**
  - **Depende de**: —
  - **Escopo**: Um só caminho para jogo, tickers, save e SDK.
  - **Validação**: `vox test mob` sem mudança de comportamento.

- [ ] **MLC-02 — Criar mob pelo SDK**
  - **Depende de**: `MLC-01`
  - **Escopo**: Comando, `commands.spawn_mob(...)`, limites e entidade temporária utilizável no mesmo lote.
  - **Validação**: `vox test wasm_ecs`: módulo cria mob que anda, come e é salvo.

- [ ] **MLC-03 — Implementar a morte**
  - **Depende de**: `MLC-01`
  - **Escopo**: `mob_lifecycle.rs`, animação `death` opcional e mensagem com causa.
  - **Validação**: `vox test mob_lifecycle`: explosão, bloco perigoso e dano por mod.

## Fase 2 — Crescimento e reprodução

- [ ] **MLC-04 — Implementar idade e filhotes**
  - **Depende de**: `MLC-01`
  - **Escopo**: Escala na pose e na caixa de colisão, seguir a mãe, virar adulto e persistir.
  - **Validação**: `vox test world_save` e `vox test mob_anim`.

- [ ] **MLC-05 — Implementar a reprodução**
  - **Depende de**: `MLC-02`, `MLC-04`
  - **Escopo**: Par saciado e seguro, vaga na área, intervalo e ninhada.
  - **Validação**: `tools/sim/mob_population_sim.py`: a população de 4 estabiliza no limite.

## Fase 3 — Conteúdo

- [ ] **MLC-06 — Aplicar a uma espécie do `core` e documentar**
  - **Depende de**: `MLC-03`, `MLC-05`
  - **Escopo**: Regra em um herbívoro, trocar `morte.rs` do guia pela morte nativa.
  - **Validação**: Ciclo completo observado na API de debug e no journal.

## Fase 4 — Fechamento

- [ ] **MLC-07 — Medir no PC e documentar**
  - **Depende de**: `MLC-06`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName mob-lifecycle` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
