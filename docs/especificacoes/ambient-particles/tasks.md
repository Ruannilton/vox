# ambient-particles — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-lobe0s` (as quatro features na mesma branch, a pedido do Ruan)
- **Atualizado em**: 2026-12-27
- **Próximo passo**: falta compilar e testar o código já juntado com a `main` 0.1.168 (com o Ruan), conferir no jogo e medir (Tracy, `0 VUIDs`, custo de GPU)
- **Bloqueios e achados**: Código completo. Condição de hora pronta; a de estação fica para `seasons` (BLK-100). Efeitos no `.vpack` v15, seção `50`.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Formato

- [ ] **APT-01 — Definir e empacotar `particles/*.json`**
  - **Depende de**: —
  - **Escopo**: Novo `VmodEntryKind`, seção do `.vpack`, leitura em Rust e validação de limites.
  - **Validação**: `python tools/sim/pack_sim.py` e `vox test particles_format`.

## Fase 2 — GPU

- [x] **APT-02 — Simular o pool e os emissores**
  - **Depende de**: `APT-01`
  - **Escopo**: `tools/sim/particles_sim.py`: anel, reaproveitamento pela borda e limites.
  - **Validação**: `python tools/sim/particles_sim.py`.

- [ ] **APT-03 — Atualizar e desenhar na GPU**
  - **Depende de**: `APT-02`
  - **Escopo**: `particles.slang`, passes `particles_update` e `draw_particles`, zonas Tracy e buffers com paridade.
  - **Validação**: `spirv-val --target-env vulkan1.4`, `framegraph_sim.py` e `--validation --full-teardown`.

## Fase 3 — Emissores

- [ ] **APT-04 — Emitir por bioma, bloco e mob**
  - **Depende de**: `APT-03`
  - **Escopo**: Campo `particles` nos três tipos de recurso; condições de hora e estação.
  - **Validação**: `vox test particle_emitters` e capturas de cerejeira, chaminé e clareira.

- [ ] **APT-05 — Emitir pelo SDK**
  - **Depende de**: `APT-03`
  - **Escopo**: Import `particles_emit` com limite por módulo e por tick.
  - **Validação**: Módulo WASM de teste, com excesso recusado sem quarentena.

## Fase 4 — Conteúdo e opções

- [ ] **APT-06 — Criar 6 efeitos no `core` e a opção de densidade**
  - **Depende de**: `APT-04`
  - **Escopo**: Pétalas, folhas, pólen, esporos, brilho de fada e fumaça; `[graphics] particles = off | low | full`.
  - **Validação**: Capturas aprovadas pelo Ruan e `vox test config`.

## Fase 5 — Fechamento

- [ ] **APT-07 — Medir no PC e documentar**
  - **Depende de**: `APT-05`, `APT-06`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName ambient-particles` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
