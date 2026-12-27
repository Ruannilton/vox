# rotated-block-textures — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: livre
- **Branch**: —
- **Atualizado em**: 2026-12-27
- **Próximo passo**: revisão do plano pelo Ruan; depois, `RBT-01`
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `a034873`; nada foi implementado nem medido.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Formato

- [ ] **RBT-01 — Gerar variantes no empacotador**
  - **Depende de**: —
  - **Escopo**: `orientation`, tabela de giro, aviso de limite de IDs e leitura em Rust.
  - **Validação**: `python tools/sim/pack_sim.py` e `vox test vpack`.

## Fase 2 — Desenho

- [ ] **RBT-02 — Girar as texturas**
  - **Depende de**: `RBT-01`
  - **Escopo**: Remapeamento por face nos caminhos raster, heavy, coarse, path tracing e Surface Cache.
  - **Validação**: `python tools/sim/render_sim.py`, `spirv-val` e captura de um cubo com 6 faces marcadas em 4 direções.

## Fase 3 — Mundo

- [ ] **RBT-03 — Girar blocos com a estrutura**
  - **Depende de**: `RBT-01`
  - **Escopo**: Tabela de giro em `emit_static_voxels`, peças WFC e estruturas procedurais.
  - **Validação**: `vox test voxel_multiblock`: casa igual nas 4 rotações.

- [ ] **RBT-04 — Escolher a direção ao colocar**
  - **Depende de**: `RBT-01`
  - **Escopo**: Pela face e pelo olhar do jogador, com pré-visualização.
  - **Validação**: `vox test gameplay`.

## Fase 4 — Autoria

- [ ] **RBT-05 — Mostrar no Mod Studio**
  - **Depende de**: `RBT-02`, `RBT-03`
  - **Escopo**: Direção na aba Blocos e no editor de estruturas.
  - **Validação**: Abrir, salvar e reabrir sem perda.

## Fase 5 — Fechamento

- [ ] **RBT-06 — Medir no PC e documentar**
  - **Depende de**: `RBT-04`, `RBT-05`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName rotated-block-textures` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
