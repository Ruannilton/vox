# block-provenance — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/terrain-adaptation-block-provenance` (as duas features na mesma branch, a pedido do Ruan)
- **Atualizado em**: 2026-12-27
- **Próximo passo**: `BPR-01` (registrar blocos do jogador em `block_provenance.rs`)
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `a034873`; nada foi implementado nem medido.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Marca

- [ ] **BPR-01 — Registrar blocos do jogador**
  - **Depende de**: —
  - **Escopo**: `block_provenance.rs`, entrada pela causa da edição e zona Tracy.
  - **Validação**: `vox test block_provenance`: colocar, trocar, quebrar e recarregar o chunk.

- [ ] **BPR-02 — Salvar as marcas**
  - **Depende de**: `BPR-01`
  - **Escopo**: Seção 7, escrita, leitura por região e descarte.
  - **Validação**: `cargo test -p vox-save -q` e `vox test world_save`.

## Fase 2 — Proteção

- [ ] **BPR-03 — Localizar estrutura por posição**
  - **Depende de**: `BPR-01`
  - **Escopo**: Caixa das instâncias ativas em `MultiblockRegistry`, sem exigir eventos.
  - **Validação**: `vox test voxel_multiblock`.

- [ ] **BPR-04 — Recusar edições da natureza**
  - **Depende de**: `BPR-01`, `BPR-03`
  - **Escopo**: Filtro na worker, exceções por tag e resposta ao ticker para não insistir.
  - **Validação**: `vox test voxel_worker` e simulação `tools/sim/edit_sim.py`.

## Fase 3 — Uso por mods

- [ ] **BPR-05 — Expor condição e consulta**
  - **Depende de**: `BPR-04`
  - **Escopo**: `player_built`, import do SDK e guia.
  - **Validação**: Módulo WASM de teste e 8 horas simuladas de floresta em volta de uma casa intacta.

## Fase 4 — Fechamento

- [ ] **BPR-06 — Medir no PC e documentar**
  - **Depende de**: `BPR-02`, `BPR-05`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName block-provenance` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
