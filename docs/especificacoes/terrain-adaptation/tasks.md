# terrain-adaptation — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/terrain-adaptation-block-provenance` (as duas features na mesma branch, a pedido do Ruan)
- **Atualizado em**: 2026-12-27
- **Próximo passo**: `TAD-01` (simular o ajuste do relevo em `tools/sim/terrain_fit_sim.py`)
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `a034873`; nada foi implementado nem medido.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Assentamento

- [ ] **TAD-01 — Simular o ajuste do relevo**
  - **Depende de**: —
  - **Escopo**: `tools/sim/terrain_fit_sim.py`: preencher, cortar, suavizar e recusar terreno íngreme.
  - **Validação**: `python tools/sim/terrain_fit_sim.py`.

- [ ] **TAD-02 — Ler `terrain_fit` e `carve_air`**
  - **Depende de**: `TAD-01`
  - **Escopo**: Empacotador, `vox-vpack` e definição de estrutura.
  - **Validação**: `vox test vpack` e pacote antigo igual.

- [ ] **TAD-03 — Aplicar em estruturas estáticas e procedurais**
  - **Depende de**: `TAD-02`
  - **Escopo**: `structure_terrain_fit.rs` chamado na montagem do blueprint, em full e coarse.
  - **Validação**: `vox test terrain_fit`: costura entre chunks e resultado igual em qualquer ordem.

- [ ] **TAD-04 — Aplicar em áreas WFC**
  - **Depende de**: `TAD-03`
  - **Escopo**: Nivelar a área inteira ou cada peça `surface`, na thread `vox-large-areas`.
  - **Validação**: `vox test structure_wfc` e 100 povoados em relevo variado sem peça flutuando.

## Fase 2 — Caminhos

- [ ] **TAD-05 — Traçar e carimbar caminhos**
  - **Depende de**: `TAD-04`
  - **Escopo**: `structure_roads.rs`: pontos de saída, rota, largura, bloco por bioma e ponte.
  - **Validação**: `vox test structure_roads`: determinismo, rota contínua entre regiões.

- [ ] **TAD-06 — Afastar a vegetação**
  - **Depende de**: `TAD-03`
  - **Escopo**: Colunas de estrutura, margem e caminho saem da disputa em `voxel_vegetation.rs`.
  - **Validação**: `python tools/sim/vegetation_sim.py` e `vox test voxel_vegetation`.

## Fase 3 — Autoria

- [ ] **TAD-07 — Mostrar o ajuste no Mod Studio**
  - **Depende de**: `TAD-02`
  - **Escopo**: Campos na aba Estruturas e pré-visualização em encosta.
  - **Validação**: Abrir, salvar e reabrir sem perda.

## Fase 4 — Fechamento

- [ ] **TAD-08 — Medir no PC e documentar**
  - **Depende de**: `TAD-05`, `TAD-06`, `TAD-07`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName terrain-adaptation` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
