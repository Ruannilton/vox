# studio-item-folders — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-y94w6o`
- **Atualizado em**: 2026-12-26
- **Próximo passo**: nenhum
- **Bloqueios e achados**: módulos que usam `gpui_kit::*` trocam o `#[test]` do Rust pelo do gpui; nos testes, importar os nomes um a um em vez de `use super::*`.

---

## Fase 1 — Pastas

- [x] **SIF-01 — Gravar pastas no `mod.json`**
  - **Depende de**: —
  - **Escopo**: `item_folders.rs`, leitura e gravação em `io.rs`.
  - **Validação**: `vox test -p vox-mod-studio item_folders`.

- [x] **SIF-02 — Mostrar e editar pastas na lista**
  - **Depende de**: `SIF-01`
  - **Escopo**: `controls.rs`, `ui/folder_list.rs` e as abas `Blocos`, `Biomas`, `Estruturas` e `Mobs`.
  - **Validação**: `vox test -p vox-mod-studio folder_list`.

- [x] **SIF-03 — Conferir na janela do Mod Studio**
  - **Depende de**: `SIF-02`
  - **Escopo**: criar, renomear, arrastar para dentro e para fora, mover itens filtrados, salvar e reabrir.
  - **Validação**: executado em 2026-12-26 com uma cópia de `mods/core` (Wine).
