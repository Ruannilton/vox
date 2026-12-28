# linux-compatibility — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/linux-compatibility`
- **Atualizado em**: 2026-12-28 15:25
- **Próximo passo**: dar push na branch para acionar o job `build-test-linux` (`ubuntu-24.04`) no CI e, quando houver máquina Linux física, validar captura de mouse em Wayland/X11.
- **Bloqueios e achados**:
  - `docs/tracking/backlog.md` possui modificação não commitada do usuário na `main` e foi mantido fora de todos os commits desta branch.
  - Validação completa executada no Windows: `python tools/vox_cli/tests/test_vox_cli.py` (18 testes OK), `python tools/vox_cli test --no-fail-fast` (0 falhas) e `python tools/vox_cli perf -OutputName linux_compat_check` (3056 frames, `untracked_frees ram=0 vram=0 vram_blocks=0`, `TRACE_BYTES=219032502`).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Nunca incluir `docs/tracking/backlog.md` em commits desta branch.

---

## Fase 1 — Compilação, Vox Mod Studio e Base Multiplataforma

- [x] **LNX-01 — Adicionar backend EGL offscreen no Vox Mod Studio**
  - **Depende de**: —
  - **Escopo**: `tools/vox-mod-studio/Cargo.toml` (`libloading = "0.8"` sob `cfg(target_os = "linux")`) e refatoração de `tools/vox-mod-studio/src/gl_context.rs` com `PlatformGlContext` (WGL no Windows, EGL headless no Linux, fallback em outros alvos).
  - **Validação**: `cargo test --workspace offscreen_gl_context` (passou no `vox test --no-fail-fast`).

- [x] **LNX-02 — Tornar descoberta de ferramentas e caminhos multiplataforma no Studio**
  - **Depende de**: `LNX-01`
  - **Escopo**: `slang_validator.rs`, `io.rs`, `wasm_compiler.rs`, `ide_project.rs` e `ui/app_shell.rs` (`XDG_CONFIG_HOME` / `HOME/.config`).
  - **Validação**: `python tools/vox_cli test --no-fail-fast` (`vox-mod-studio` verde).

- [x] **LNX-03 — Criar wrapper `./vox`, `.gitattributes`, normalizar `pre-commit` e ajustar `slang_linker.rs` / `voxel_multiblock.rs`**
  - **Depende de**: —
  - **Escopo**: `vox` (`+x`, LF), `.gitattributes`, `tools/git-hooks/pre-commit` (LF), `crates/vox-engine/src/slang_linker.rs` e `crates/vox-engine/src/voxel_multiblock.rs`.
  - **Validação**: `python tools/vox_cli test --no-fail-fast` e `git update-index --chmod=+x vox`.

- [ ] **LNX-04 — Adicionar job Linux (`ubuntu-24.04`) ao CI**
  - **Depende de**: `LNX-01`, `LNX-02`, `LNX-03`, `LNX-09`
  - **Escopo**: `.github/workflows/ci.yml` com job `build-test-linux`.
  - **Validação**: arquivo atualizado; falta execução real no GitHub Actions após push.

---

## Fase 2 — Paridade Funcional do Launcher, Engine e Tracy

- [x] **LNX-05 — Implementar Lixeira, `local_time` Unix e VRAM Linux no Launcher**
  - **Depende de**: —
  - **Escopo**: `crates/vox-launcher-core/Cargo.toml`, `crates/vox-launcher-core/src/worlds.rs`, `tools/vox-launcher/Cargo.toml`, `tools/vox-launcher/src/video_memory.rs` e `tools/vox-launcher/src/worlds_screen.rs`.
  - **Validação**: `python tools/vox_cli test --no-fail-fast` (`local_time` e `parse_vram_total_bytes` verdes).

- [x] **LNX-06 — Endurecer swapchain, instância Vulkan, captura de mouse e prioridade de thread**
  - **Depende de**: —
  - **Escopo**: `crates/vox-engine/src/vulkan/swapchain.rs`, `crates/vox-engine/src/vulkan/context.rs`, `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/events.rs`, `crates/vox-engine/src/voxel_hydrology_stream.rs` e `crates/vox-app/Cargo.toml`.
  - **Validação**: `python tools/vox_cli test --no-fail-fast` e `python tools/vox_cli perf -OutputName linux_compat_check`.

- [x] **LNX-07 — Implementar `sample_process_memory_bytes()` Linux em `vox-tracy`**
  - **Depende de**: —
  - **Escopo**: `crates/vox-tracy/src/memory.rs` (leitura de `/proc/self/status` com helper puro `parse_linux_proc_status_memory`).
  - **Validação**: `python tools/vox_cli test --no-fail-fast` (`parse_linux_proc_status_memory` verde).

- [x] **LNX-08 — Validar build, testes, `0 VUIDs`, `untracked_frees = 0` e captura Tracy no Windows**
  - **Depende de**: `LNX-01`, `LNX-02`, `LNX-03`, `LNX-05`, `LNX-06`, `LNX-07`, `LNX-10`
  - **Escopo**: `python tools/vox_cli test --no-fail-fast` e `python tools/vox_cli perf -OutputName linux_compat_check`.
  - **Validação**: 0 falhas nos testes, captura Tracy de 3056 frames (208.83 MB), `untracked_frees ram=0 vram=0 vram_blocks=0`.

---

## Fase 3 — Ferramentas Auxiliares, Profiling e E2E

- [x] **LNX-09 — Criar scripts de build Linux para `vox2vmesh` e `tracy-capture`**
  - **Depende de**: —
  - **Escopo**: `tools/vox2vmesh/build.sh` e `tools/tracy/checkpoint-capture/build_tracy_capture.sh` (LF e `+x`).
  - **Validação**: scripts criados e marcados executáveis no índice git.

- [x] **LNX-10 — Portar `run_perf_capture` para Python e tornar `vox_cli` e `extract_tracy_data.py` multiplataforma**
  - **Depende de**: —
  - **Escopo**: `.agents/skills/vox-performance-analysis/scripts/run_perf_capture.py`, `tools/vox_cli/engine.py`, `.agents/skills/vox-performance-analysis/scripts/extract_tracy_data.py` e `tools/vox_cli/tests/test_vox_cli.py`.
  - **Validação**: `python tools/vox_cli/tests/test_vox_cli.py` (18/18 OK) e `python tools/vox_cli perf -OutputName linux_compat_check` (OK).

- [x] **LNX-11 — Remover `.exe` fixos em `tests/e2e_vs34/` e `tools/sim/ab_*`**
  - **Depende de**: —
  - **Escopo**: `tests/e2e_vs34/common.py`, `tools/sim/ab_analyze.py` e `tools/sim/ab_test.sh`.
  - **Validação**: `python -m py_compile` executado com sucesso nos scripts Python.
