# linux-compatibility — Plano

## 1. Objetivo

Garantir que todo o ecossistema do Vox — engine (`vox-engine`, `vox-app`, `vox-ui`, `vox-save`), Vox Mod Studio (`vox-mod-studio`), Vox Launcher (`vox-launcher`, `vox-launcher-core`), ferramentas auxiliares (`vox2vmesh`, `tracy-capture`), CLI (`vox`), profiling e suíte E2E — compile e opere corretamente em Linux (X11 e Wayland), mantendo paridade com o Windows.

## 2. Escopo

- Backend OpenGL offscreen EGL headless para o Vox Mod Studio no Linux (`gl_context.rs`), preservando WGL no Windows.
- Descoberta multiplataforma de ferramentas e caminhos no Studio, na engine (`slang_linker.rs`) e no CLI (`vox`).
- Wrapper `./vox` POSIX, `.gitattributes` com `eol=lf` para scripts/hooks e normalização LF de `tools/git-hooks/pre-commit`.
- Job `build-test-linux` (`ubuntu-24.04`) em `.github/workflows/ci.yml`.
- Paridade funcional do Launcher no Linux: Lixeira FreeDesktop (`trash`), `local_time` via `localtime_r` e detecção de VRAM via Vulkan/sysfs.
- Robustez Vulkan/Wayland/X11 na engine e app: seleção segura de `composite_alpha`, `VK_EXT_debug_utils` opcional, `CursorGrabMode::Locked` sem `center_cursor`, prioridade de thread Linux e remoção de `windows-sys` órfã em `vox-app`.
- Métrica de memória do processo (`sample_process_memory_bytes`) via `/proc/self/status` no `vox-tracy`.
- Scripts de build Linux (`tools/vox2vmesh/build.sh` e `tools/tracy/checkpoint-capture/build_tracy_capture.sh`), captura de performance em Python (`run_perf_capture.py`) e remoção de sufixos `.exe` fixos na suíte E2E e scripts `ab_*`.

### Não escopo

- Alterar renderização, shaders Slang, formato `.vpack` ou ABI de mods `.wasm`.
- Empacotamento/instaladores (AppImage, Flatpak, `.deb`) — fica para trabalho futuro.
- Validação física em hardware Linux real Wayland/X11 nesta máquina Windows (registrada em `## Estado` de `tasks.md` e coberta por CI `ubuntu-24.04`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `tools/vox-mod-studio/`: `Cargo.toml`, `src/gl_context.rs`, `src/slang_validator.rs`, `src/io.rs`, `src/wasm_compiler.rs`, `src/ide_project.rs`, `src/ui/app_shell.rs`.
  - `crates/vox-launcher-core/`: `Cargo.toml`, `src/worlds.rs`.
  - `tools/vox-launcher/`: `Cargo.toml`, `src/video_memory.rs`, `src/worlds_screen.rs`.
  - `crates/vox-engine/`: `src/slang_linker.rs`, `src/vulkan/swapchain.rs`, `src/vulkan/context.rs`, `src/voxel_hydrology_stream.rs`, `src/voxel_multiblock.rs`.
  - `crates/vox-app/`: `Cargo.toml`, `src/voxapp.rs`, `src/voxapp/events.rs`.
  - `crates/vox-tracy/`: `src/memory.rs`.
  - Base/CI/ferramentas: `vox`, `.gitattributes`, `tools/git-hooks/pre-commit`, `.github/workflows/ci.yml`, `tools/vox2vmesh/build.sh`, `tools/tracy/checkpoint-capture/build_tracy_capture.sh`, `.agents/skills/vox-performance-analysis/scripts/run_perf_capture.py`, `.agents/skills/vox-performance-analysis/scripts/extract_tracy_data.py`, `tools/vox_cli/engine.py`, `tools/vox_cli/tests/test_vox_cli.py`, `tests/e2e_vs34/*.py`, `tools/sim/ab_analyze.py`, `tools/sim/ab_test.sh`.
- **Estruturas, componentes e interfaces**:
  - `OffscreenGlContext` delega criação, `make_current` e destruição a `PlatformGlContext` (`#[cfg(windows)]` WGL / `#[cfg(target_os = "linux")]` EGL / fallback em outros alvos), mantendo toda a API pública e o FBO compartilhados.
  - `vox` na raiz delega para `python3 "$(dirname "$0")/tools/vox_cli" "$@"`.
  - `run_perf_capture.py` aceita flags legadas PowerShell (`-OutputName`, `-DisableValidation`, etc.) e flags `--kebab-case`, preservando as linhas finais `TRACE_PATH=...`, `TRACE_BYTES=...`, `LOG_PATH=...`, `CAPTURE_LOG_PATH=...`, `VERSION=...`, `CONFIG_PATH=...`, `REPLAY_PATH=...`.
- **Invariantes e limites**:
  - Nenhuma quebra de comportamento no Windows.
  - Manter paridade Tracy (`untracked_frees = 0`) e `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`).
  - Zero comentários no código Rust (exceto máscara de bit).

## 4. Fases

- **Fase 1 — Compilação, Vox Mod Studio e Base Multiplataforma (`LNX-01`..`LNX-04`)**: backend EGL offscreen no Studio, descoberta multiplataforma de ferramentas/caminhos, wrapper `./vox`, `.gitattributes`, `slang_linker.rs`, teste `voxel_multiblock.rs` e job Linux no CI.
- **Fase 2 — Paridade Funcional do Launcher, Engine e Tracy (`LNX-05`..`LNX-08`)**: lixeira FreeDesktop, `local_time` Unix, VRAM via Vulkan/sysfs, `composite_alpha` com fallback, `VK_EXT_debug_utils` opcional, captura de cursor `Locked`, prioridade de thread Linux, memória `/proc/self/status` e validação no Windows.
- **Fase 3 — Ferramentas Auxiliares, Profiling e E2E (`LNX-09`..`LNX-11`)**: scripts de build Linux (`vox2vmesh` e `tracy-capture`), `run_perf_capture.py`, atualização do `vox_cli`, `extract_tracy_data.py`, `tests/e2e_vs34/` e `tools/sim/ab_*`.

## 5. Critérios de Aceite

1. `python tools/vox_cli build`, `cargo build --workspace` e `cargo build --workspace --features tracy` verdes com 0 warnings novos.
2. `python tools/vox_cli test --no-fail-fast`, `python tools/vox_cli test --tracy --no-fail-fast` e `python tools/vox_cli/tests/test_vox_cli.py` verdes.
3. Captura Tracy via `python tools/vox_cli perf -OutputName linux_compat_check` com `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `--full-teardown` com `untracked_frees = 0`.
4. Scripts Python validados com `python -m py_compile` e job `build-test-linux` pronto em `.github/workflows/ci.yml`.
