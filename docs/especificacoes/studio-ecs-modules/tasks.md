# studio-ecs-modules — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-y94w6o`
- **Atualizado em**: 2026-12-26
- **Próximo passo**: nenhum
- **Bloqueios e achados**: conferido no Wine, onde o Studio não alcança `cargo`; a compilação dos módulos foi conferida fora da janela, com a mesma função. Falta clicar em `Compilar WASM` e `VS Code` no Windows. `core:tnt_event` e `coremorcego_voo_system` têm `.system.json` sem função Rust desde antes desta feature e continuam fora do registro.

---

## Fase 1 — Módulos

- [x] **SEM-01 — Separar `ecs/<mod>.rs` e gerar a raiz**
  - **Depende de**: —
  - **Escopo**: `ecs_modules.rs` e `ecs_codegen.rs`.
  - **Validação**: `vox test -p vox-mod-studio ecs_modules`.

- [x] **SEM-02 — Compilar, gravar e recarregar vários arquivos**
  - **Depende de**: `SEM-01`
  - **Escopo**: `wasm_compiler.rs`, `ide_project.rs` e o controle de arquivos em disco.
  - **Validação**: `vox test -p vox-mod-studio ide_project`.

- [x] **SEM-03 — Separar `mods/core`**
  - **Depende de**: `SEM-02`
  - **Escopo**: `mods/core/ecs/`.
  - **Validação**: `cargo build` do crate para `wasm32-unknown-unknown` e `vox test -p vox-engine wasm_ecs`.

## Fase 2 — Interface

- [x] **SEM-04 — Editar por arquivo e listar arquivos**
  - **Depende de**: `SEM-02`
  - **Escopo**: `ui/ecs_tab.rs`, `ui/ecs_files_tab.rs`, `ui/app_shell.rs` e `ui/app_shell_ecs.rs`.
  - **Validação**: `vox build` do Studio sem avisos novos.

- [x] **SEM-05 — Conferir na janela do Mod Studio**
  - **Depende de**: `SEM-04`
  - **Escopo**: abrir mod antigo, criar, renomear, excluir, salvar e reabrir.
  - **Validação**: executado em 2026-12-26 com uma cópia de `mods/core` (Wine).
