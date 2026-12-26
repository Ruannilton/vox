# vegetation-editor — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-j832yq`
- **Atualizado em**: 2026-12-26 16:35
- **Próximo passo**: conferir a janela no Wine (`VGE-04` e `VGE-05`)
- **Bloqueios e achados**: `BLK-84` acrescenta uma faixa de profundidade ao mesmo formato em outra branch; conferir a `main` antes de integrar.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` da raiz e de `tools/vox-mod-studio/`.

---

## Fase 1 — Base

- [x] **VGE-01 — Compartilhar condições, clima e água com o Studio**
  - **Depende de**: —
  - **Escopo**: `crates/vox-vpack/src/{vegetation,noise_graph,hydrology}.rs`, `crates/vox-engine/src/voxel_hydrology.rs`.
  - **Validação**: `cargo test -p vox-vpack -p vox-engine --lib`.

- [x] **VGE-02 — Editar o documento da espécie sem perder conteúdo**
  - **Depende de**: `VGE-01`
  - **Escopo**: `tools/vox-mod-studio/src/{vegetation_model,model,io,item_folders,presets}.rs`.
  - **Validação**: testes de ida e volta, de campo desconhecido, de renomear e de validação.

## Fase 2 — Mapa

- [x] **VGE-03 — Calcular e desenhar o mapa**
  - **Depende de**: `VGE-02`
  - **Escopo**: `tools/vox-mod-studio/src/{vegetation_preview,noise_preview}.rs`.
  - **Validação**: testes com as espécies de `mods/core` (todas nascem no próprio mapa), com bioma de outro mod e com o mapa deslocado.

## Fase 3 — Interface

- [ ] **VGE-04 — Lista e formulário**
  - **Depende de**: `VGE-02`
  - **Escopo**: `tools/vox-mod-studio/src/ui/{vegetation_tab,vegetation_form,app_shell_vegetation,app_shell,folder_list}.rs`.
  - **Validação**: janela aberta no Wine, criar, editar, renomear, excluir e salvar.

- [ ] **VGE-05 — Mapa na aba**
  - **Depende de**: `VGE-03`, `VGE-04`
  - **Escopo**: os mesmos arquivos de `VGE-04`.
  - **Validação**: janela aberta no Wine com `mods/core`, nos dois escopos.

## Fase 4 — Fechamento

- [ ] **VGE-06 — Documentação e conferência**
  - **Depende de**: `VGE-05`
  - **Escopo**: `tools/vox-mod-studio/AGENTS.md`, `CLAUDE.md`, `docs/tracking/backlog.md`, `docs/especificacoes/00-especificacao-raiz.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md`, `docs/sdk/estrutura-mod-vmod.md`.
  - **Validação**: revisão e capturas de tela.
