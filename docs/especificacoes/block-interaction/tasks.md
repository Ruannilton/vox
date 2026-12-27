# block-interaction — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: livre
- **Branch**: —
- **Atualizado em**: 2026-12-27
- **Próximo passo**: revisão do plano pelo Ruan; depois, `BIN-01`
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `a034873`; nada foi implementado nem medido. Depende de: [`rotated-block-textures`](../rotated-block-textures/plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Ação

- [ ] **BIN-01 — Criar a ação de usar**
  - **Depende de**: —
  - **Escopo**: Evento, tecla, replay, alcance e indicação na tela.
  - **Validação**: `vox test events`, `python tools/sim/events_check.py` e replay com uso.

- [ ] **BIN-02 — Expor a mods**
  - **Depende de**: `BIN-01`
  - **Escopo**: Pré-evento, mensagem e SDK.
  - **Validação**: `vox test wasm_ecs`: módulo recusa e módulo reage.

## Fase 2 — Interações prontas

- [ ] **BIN-03 — Implementar a alternância ligada**
  - **Depende de**: `BIN-01`
  - **Escopo**: `block_interaction.rs`, lote único e verificação de espaço.
  - **Validação**: `vox test block_interaction`: porta de 2 blocos na divisa de chunks.

- [ ] **BIN-04 — Deixar mobs abrirem portas**
  - **Depende de**: `BIN-03`
  - **Escopo**: Tag `can_open_doors`, custo no A* e fechamento depois da passagem.
  - **Validação**: `vox test mob_nav`.

## Fase 3 — Conteúdo

- [ ] **BIN-05 — Criar porta, portão e lanterna**
  - **Depende de**: `BIN-03`
  - **Escopo**: Malhas, 4 direções e som quando houver áudio.
  - **Validação**: Conferência no PC, com `0 VUIDs`.

## Fase 4 — Fechamento

- [ ] **BIN-06 — Medir no PC e documentar**
  - **Depende de**: `BIN-02`, `BIN-04`, `BIN-05`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName block-interaction` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
