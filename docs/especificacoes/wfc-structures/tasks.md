# wfc-structures — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-3geiul`
- **Atualizado em**: 2026-12-25 22:30 UTC
- **Próximo passo**: conferir a aba Estruturas no Windows (`WFC-09`, `WFC-10`) e a masmorra no jogo (`WFC-11`)
- **Bloqueios e achados**: o Studio e a engine só rodam no Windows; `WFC-09` a `WFC-12` precisam do computador do Ruan. A masmorra de exemplo já está no `mods/core`, ligada ao bioma planícies; falta conferir no jogo. As ferramentas Odin compilam e rodam no Linux. O Studio também compila no Linux com `cargo build -p vox-mod-studio --target x86_64-pc-windows-gnu` e os testes rodam no Wine; lá, só falham os 8 que chamam `cargo`, `rustc`, `clang` ou `slangc`.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`; na interface, também `tools/vox-mod-studio/AGENTS.md`.

---

## Fase 1 — Solver

- [x] **WFC-01 — Resolver uma grade 3D com regras de encaixe**
  - **Depende de**: —
  - **Escopo**: `crates/vox-vpack/src/wfc.rs`: `WfcRules`, validação, variantes por rotação, propagação e novas tentativas com semente derivada.
  - **Validação**: `cargo test -p vox-vpack --lib wfc` (encaixes sempre válidos, mesma semente = mesmo resultado, regras impossíveis = erro que nomeia a causa).

- [x] **WFC-02 — Borda e quantidade mínima e máxima por peça**
  - **Depende de**: `WFC-01`
  - **Escopo**: `wfc.rs`.
  - **Validação**: `cargo test -p vox-vpack --lib wfc`.

- [x] **WFC-03 — Descartar áreas isoladas pelas passagens**
  - **Depende de**: `WFC-01`
  - **Escopo**: `wfc.rs`: só a maior área conectada permanece.
  - **Validação**: `cargo test -p vox-vpack --lib wfc`.

## Fase 2 — Formato e empacotamento

- [x] **WFC-04 — Ler, validar e montar os voxels do `kind: "wfc"`**
  - **Depende de**: `WFC-03`
  - **Escopo**: documento JSON em `vox-vpack` e montagem dos voxels das peças rotacionadas, com `carve_air`.
  - **Validação**: `cargo test -p vox-vpack --lib wfc`.

- [x] **WFC-05 — Empacotar em `.vmod` e `.vpack` v12**
  - **Depende de**: `WFC-04`
  - **Escopo**: `tools/vpack`, `tools/vox_mod`, `tools/vox_pack`, `format.rs`, `voxel_assets.rs`.
  - **Validação**: `.vpack` gerado pelo Odin lido pelo Rust com as mesmas regras; `.vpack` v11 ainda carrega.

## Fase 3 — Engine

- [x] **WFC-06 — Gerar a área no `MultiblockRegistry`**
  - **Depende de**: `WFC-05`
  - **Escopo**: `voxel_multiblock.rs`, com zone Tracy `wfc_solve`.
  - **Validação**: `cargo test -p vox-engine --lib voxel_multiblock`.

- [x] **WFC-07 — Posicionar áreas maiores que 32 voxels**
  - **Depende de**: `WFC-06`
  - **Escopo**: grade própria para áreas grandes e lote de stamps sem perda de voxels.
  - **Validação**: teste que gera os chunks em ordens diferentes e compara voxel a voxel com a área inteira.

## Fase 4 — Studio

- [x] **WFC-08 — Modelo, leitura, gravação e validação do projeto**
  - **Depende de**: `WFC-04`
  - **Escopo**: `model.rs`, `io.rs`.
  - **Validação**: `cargo test -p vox-mod-studio wfc`.

- [ ] **WFC-09 — Editar peças e encaixes na aba Estruturas**
  - **Depende de**: `WFC-08`
  - **Escopo**: `structures_tab.rs` e componentes de `controls.rs`.
  - **Validação**: conferência na tela contra o checklist de `tools/vox-mod-studio/AGENTS.md`.

- [ ] **WFC-10 — Gerar, trocar a semente e salvar como estrutura estática**
  - **Depende de**: `WFC-09`
  - **Escopo**: preview no viewport; falha mostra qual encaixe ficou sem par.
  - **Validação**: a mesma semente dá o mesmo resultado no Studio e na engine.

## Fase 5 — Conteúdo e fechamento

- [ ] **WFC-11 — Masmorra de exemplo no `mods/core`**
  - **Depende de**: `WFC-07`
  - **Validação**: conferência no jogo.

- [ ] **WFC-12 — Documentação, Tracy e fechamento**
  - **Depende de**: `WFC-11`
  - **Escopo**: `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md`, `manual-tecnico.md`.
  - **Validação**: captura Tracy com `0 VUIDs` e `untracked_frees = 0`.
