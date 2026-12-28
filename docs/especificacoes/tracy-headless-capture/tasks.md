# tracy-headless-capture — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/tracy-headless-capture`
- **Atualizado em**: 2026-12-28 12:48
- **Próximo passo**: `THC-01` (clonar Tracy `30997d5`, inspecionar `capture.cpp` e `TracyWorker::Write`, aplicar patch `-i`/`-P` e compilar com MSVC)
- **Bloqueios e achados**: —

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md` e `AGENTS.md`.

---

## Fase 1 — Captura nativa com checkpoint

- [ ] **THC-01 — Patch e build MSVC de `tracy-capture.exe` com `-i` e `-P`**
  - **Depende de**: —
  - **Escopo**: `tools/tracy/tracy-capture.exe`, `tools/tracy/checkpoint-capture/capture-checkpoint.patch`, `tools/tracy/checkpoint-capture/build_tracy_capture.ps1`.
  - **Validação**: `.\tools\tracy\tracy-capture.exe --help` exibindo `0.14.1 / 30997d5`, `-i` e `-P`; `dumpbin /dependents` sem DLLs MinGW.

## Fase 2 — Timestamp e CLI

- [ ] **THC-02 — Compartilhar `local_timestamp_name()` e adicionar flags `--tracy-*`**
  - **Depende de**: `THC-01`
  - **Escopo**: `crates/vox-engine/src/debug_paths.rs`, `crates/vox-engine/src/debug/journal/mod.rs`, `crates/vox-engine/src/cli.rs`.
  - **Validação**: testes unitários de `debug_paths` e `cli`.

## Fase 3 — Launcher e `vox_cli`

- [ ] **THC-03 — Integrar flags headless no `vox-launcher-core` e `vox_cli`**
  - **Depende de**: `THC-02`
  - **Escopo**: `crates/vox-launcher-core/src/launch.rs`, `crates/vox-launcher-core/src/paths.rs`, `crates/vox-launcher-core/src/game.rs`, `tools/vox_cli/commands.py`.
  - **Validação**: testes unitários de `vox-launcher-core` e `cargo build --workspace --bin vox-launcher`.

## Fase 4 — Integração em `vox-app`

- [ ] **THC-04 — Implementar `TracyCaptureSession` sem janela em `vox-app`**
  - **Depende de**: `THC-03`
  - **Escopo**: `crates/vox-app/src/voxapp/tracy_capture.rs`, `crates/vox-app/src/voxapp/vox_app_config.rs`, `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/events.rs`.
  - **Validação**: testes unitários de `tracy_capture` e build com e sem `--features tracy`.

## Fase 5 — Validação e documentação

- [ ] **THC-05 — Validar suíte, E2E de checkpoint/save final/crash e atualizar docs**
  - **Depende de**: `THC-04`
  - **Escopo**: testes do workspace, E2E com `vox_tracy.exe`, `tracy-csvexport.exe`, teste de `Stop-Process -Force`, atualização de `00-especificacao-raiz.md`, `arquitetura.md`, `manual-tecnico.md` e `AGENTS.md`.
  - **Validação**: `0` falhas nos testes, checkpoint intermediário e save final válidos (CPU + GPU), `0 VUIDs`, `untracked_frees = 0`, push da branch.
