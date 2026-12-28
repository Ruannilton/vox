# linux-compatibility — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/linux-compatibility`
- **Atualizado em**: 2026-12-28 15:10
- **Próximo passo**: `LNX-01` (backend EGL offscreen no Vox Mod Studio)
- **Bloqueios e achados**: `docs/tracking/backlog.md` possui modificação não commitada do usuário na `main` e deve permanecer fora de todos os commits desta branch.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Nunca incluir `docs/tracking/backlog.md` em commits desta branch.

---

## Fase 1 — Compilação, Vox Mod Studio e Base Multiplataforma

- [ ] **LNX-01 — Adicionar backend EGL offscreen no Vox Mod Studio**
  - **Depende de**: —
  - **Escopo**: `tools/vox-mod-studio/Cargo.toml` (`libloading = "0.8"` sob `cfg(target_os = "linux")`) e refatoração de `tools/vox-mod-studio/src/gl_context.rs` com `PlatformGlContext` (WGL no Windows, EGL headless no Linux, fallback em outros alvos).
  - **Validação**: `cargo test --workspace offscreen_gl_context`.

- [ ] **LNX-02 — Tornar descoberta de ferramentas e caminhos multiplataforma no Studio**
  - **Depende de**: `LNX-01`
  - **Escopo**: `slang_validator.rs`, `io.rs`, `wasm_compiler.rs`, `ide_project.rs` e `ui/app_shell.rs` (`XDG_CONFIG_HOME` / `HOME/.config`).
  - **Validação**: `cargo test --workspace` no módulo `vox-mod-studio`.

- [ ] **LNX-03 — Criar wrapper `./vox`, `.gitattributes`, normalizar `pre-commit` e ajustar `slang_linker.rs` / `voxel_multiblock.rs`**
  - **Depende de**: —
  - **Escopo**: `vox` (`+x`, LF), `.gitattributes`, `tools/git-hooks/pre-commit` (LF), `crates/vox-engine/src/slang_linker.rs` e `crates/vox-engine/src/voxel_multiblock.rs`.
  - **Validação**: `python tools/vox_cli test slang_linker` e `git ls-files -s vox`.

- [ ] **LNX-04 — Adicionar job Linux (`ubuntu-24.04`) ao CI**
  - **Depende de**: `LNX-01`, `LNX-02`, `LNX-03`, `LNX-09`
  - **Escopo**: `.github/workflows/ci.yml` com job `build-test-linux`.
  - **Validação**: revisão de sintaxe YAML e execução do CI após push.

---

## Fase 2 — Paridade Funcional do Launcher, Engine e Tracy

- [ ] **LNX-05 — Implementar Lixeira, `local_time` Unix e VRAM Linux no Launcher**
  - **Depende de**: —
  - **Escopo**: `crates/vox-launcher-core/Cargo.toml`, `crates/vox-launcher-core/src/worlds.rs`, `tools/vox-launcher/Cargo.toml`, `tools/vox-launcher/src/video_memory.rs` e `tools/vox-launcher/src/worlds_screen.rs`.
  - **Validação**: `python tools/vox_cli test --no-fail-fast` (incluindo testes `local_time` e `parse_vram_total_bytes`).

- [ ] **LNX-06 — Endurecer swapchain, instância Vulkan, captura de mouse e prioridade de thread**
  - **Depende de**: —
  - **Escopo**: `crates/vox-engine/src/vulkan/swapchain.rs`, `crates/vox-engine/src/vulkan/context.rs`, `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/events.rs`, `crates/vox-engine/src/voxel_hydrology_stream.rs` e `crates/vox-app/Cargo.toml`.
  - **Validação**: `python tools/vox_cli test select_composite_alpha` e build completo.

- [ ] **LNX-07 — Implementar `sample_process_memory_bytes()` Linux em `vox-tracy`**
  - **Depende de**: —
  - **Escopo**: `crates/vox-tracy/src/memory.rs` (leitura de `/proc/self/status` com helper puro `parse_linux_proc_status_memory`).
  - **Validação**: `python tools/vox_cli test parse_linux_proc_status_memory`.

- [ ] **LNX-08 — Validar build, testes, `0 VUIDs`, `untracked_frees = 0` e captura Tracy no Windows**
  - **Depende de**: `LNX-01`, `LNX-02`, `LNX-03`, `LNX-05`, `LNX-06`, `LNX-07`, `LNX-10`
  - **Escopo**: rodar `vox build`, `cargo build --workspace`, `cargo build --workspace --features tracy`, `vox test`, `vox test --tracy`, `vox perf -OutputName linux_compat_check` e `--full-teardown`.
  - **Validação**: saída verde dos comandos, `0 VUIDs` e `untracked_frees = 0`.

---

## Fase 3 — Ferramentas Auxiliares, Profiling e E2E

- [ ] **LNX-09 — Criar scripts de build Linux para `vox2vmesh` e `tracy-capture`**
  - **Depende de**: —
  - **Escopo**: `tools/vox2vmesh/build.sh` e `tools/tracy/checkpoint-capture/build_tracy_capture.sh` (ambos LF e `+x`).
  - **Validação**: checagem de modo no git e sintaxe `sh -n` / `bash -n`.

- [ ] **LNX-10 — Portar `run_perf_capture` para Python e tornar `vox_cli` e `extract_tracy_data.py` multiplataforma**
  - **Depende de**: —
  - **Escopo**: `.agents/skills/vox-performance-analysis/scripts/run_perf_capture.py`, `tools/vox_cli/engine.py`, `.agents/skills/vox-performance-analysis/scripts/extract_tracy_data.py` e `tools/vox_cli/tests/test_vox_cli.py`.
  - **Validação**: `python tools/vox_cli/tests/test_vox_cli.py` e `python tools/vox_cli perf -OutputName linux_compat_check`.

- [ ] **LNX-11 — Remover `.exe` fixos em `tests/e2e_vs34/` e `tools/sim/ab_*`**
  - **Depende de**: —
  - **Escopo**: `tests/e2e_vs34/common.py`, `tier1_features.py`, `tier2_boundaries.py`, `tier3_combinations.py`, `tier4_scenarios.py`, `tools/sim/ab_analyze.py` e `tools/sim/ab_test.sh`.
  - **Validação**: `python -m py_compile` em todos os arquivos Python modificados.
