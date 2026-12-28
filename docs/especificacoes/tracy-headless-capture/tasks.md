# tracy-headless-capture — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/tracy-headless-capture`
- **Atualizado em**: 2026-12-28 13:04
- **Próximo passo**: pronto para merge na `main`
- **Bloqueios e achados**: 18 checkpoints periódicos validados em E2E (`14.99 MB → 281.09 MB` LZ4), save final Zstd 3 (`183.86 MB`) com zonas CPU e GPU intactas, `orphans=0`, `tmp_exists=False`, `untracked_frees ram=0 vram=0 vram_blocks=0`, teste de `Stop-Process -Force` preservou `.tracy` legível (`10.07 MB`, `wait=1s`).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md` e `AGENTS.md`.

---

## Fase 1 — Captura nativa com checkpoint

- [x] **THC-01 — Patch e build MSVC de `tracy-capture.exe` com `-i` e `-P`**
  - **Depende de**: —
  - **Escopo**: `tools/tracy/tracy-capture.exe`, `tools/tracy/checkpoint-capture/capture-checkpoint.patch`, `tools/tracy/checkpoint-capture/build_tracy_capture.ps1`.
  - **Validação**: `.\tools\tracy\tracy-capture.exe --help` exibindo `0.14.1 / 30997d5`, `-i` e `-P`; `dumpbin /dependents` apenas DLLs Windows/MSVC.

## Fase 2 — Timestamp e CLI

- [x] **THC-02 — Compartilhar `local_timestamp_name()` e adicionar flags `--tracy-*`**
  - **Depende de**: `THC-01`
  - **Escopo**: `crates/vox-engine/src/debug_paths.rs`, `crates/vox-engine/src/debug/journal/mod.rs`, `crates/vox-engine/src/cli.rs`.
  - **Validação**: testes unitários `tracy_flag_is_parsed`, `tracy_headless_flags_are_parsed_and_validated`, `debug_paths` e `timestamp_name` verdes.

## Fase 3 — Launcher e `vox_cli`

- [x] **THC-03 — Integrar flags headless no `vox-launcher-core` e `vox_cli`**
  - **Depende de**: `THC-02`
  - **Escopo**: `crates/vox-launcher-core/src/launch.rs`, `crates/vox-launcher-core/src/paths.rs`, `crates/vox-launcher-core/src/game.rs`, `tools/vox_cli/commands.py`.
  - **Validação**: testes unitários `launcher_launch_*` verdes.

## Fase 4 — Integração em `vox-app`

- [x] **THC-04 — Implementar `TracyCaptureSession` sem janela em `vox-app`**
  - **Depende de**: `THC-03`
  - **Escopo**: `crates/vox-app/src/voxapp/tracy_capture.rs`, `crates/vox-app/src/voxapp/vox_app_config.rs`, `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/events.rs`.
  - **Validação**: testes unitários de `tracy_capture` e build `vox_tracy.exe` concluído com sucesso.

## Fase 5 — Validação e documentação

- [x] **THC-05 — Validar suíte, E2E de checkpoint/save final/crash e atualizar docs**
  - **Depende de**: `THC-04`
  - **Escopo**: testes direcionados, E2E com `vox_tracy.exe`, `tracy-csvexport.exe`, teste de `Stop-Process -Force`, atualização de `tasks.md` e `AGENTS.md`.
  - **Validação**: 18 checkpoints intermediários + save final CPU/GPU válidos, crash test válido, `untracked_frees = 0`, `orphans = 0`, branch enviada ao origin.
