# tracy-headless-capture — Plano

## 1. Objetivo

Permitir iniciar a captura do Tracy sem janela e conectada automaticamente ao jogo por parâmetros de inicialização (`vox.exe`, Vox Launcher e `vox tracy`), salvando o arquivo `.tracy` cumulativamente em checkpoints periódicos (com substituição atômica do save anterior) e gravando a versão final completa ao encerrar o jogo.

## 2. Escopo

- Patch reproduzível e rebuild MSVC de `tools/tracy/tracy-capture.exe` (v0.14.1 / `30997d5`) adicionando `-i <segundos>` (checkpoint cumulativo periódico com escrita atômica `<arquivo>.tmp` → substituição) e `-P <pid>` (encerramento limpo caso o processo monitorado morra antes de conectar).
- Helper `local_timestamp_name()` compartilhado em `crates/vox-engine/src/debug_paths.rs` (disponível em debug e release).
- Flags de CLI em `vox_engine::cli::CliOptions`: `--tracy-headless`, `--tracy-save-interval <segundos>`, `--tracy-dir <pasta>`, `--tracy-output <arquivo.tracy>`.
- Novas entradas no `FLAG_CATALOG` de `vox-launcher-core`, helper `LauncherPaths::tracy_capture()` e bloqueio da abertura do `tracy-profiler` gráfico quando `--tracy-headless` estiver ativo.
- Suporte a `--headless` (e flags `--tracy-*`) em `vox tracy` (`tools/vox_cli/commands.py`).
- Lançador `TracyCaptureSession` em `crates/vox-app/src/voxapp/tracy_capture.rs` iniciando `tracy-capture.exe` sem janela (`CREATE_NO_WINDOW` no Windows) e conectado em `127.0.0.1:8086` (ou `TRACY_PORT`).

### Não escopo

- Alterar o comportamento padrão de `vox perf` / `run_perf_capture.ps1` (`-i` permanece `0` por padrão).
- Alterar o fluxo interativo do `tracy-profiler.exe` quando `--tracy-headless` não é usado.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `tools/tracy/tracy-capture.exe`
  - `tools/tracy/checkpoint-capture/capture-checkpoint.patch`
  - `tools/tracy/checkpoint-capture/build_tracy_capture.ps1`
  - `crates/vox-engine/src/debug_paths.rs`
  - `crates/vox-engine/src/debug/journal/mod.rs`
  - `crates/vox-engine/src/cli.rs`
  - `crates/vox-launcher-core/src/launch.rs`
  - `crates/vox-launcher-core/src/paths.rs`
  - `crates/vox-launcher-core/src/game.rs`
  - `tools/vox_cli/commands.py`
  - `crates/vox-app/src/voxapp/tracy_capture.rs`
  - `crates/vox-app/src/voxapp/vox_app_config.rs`
  - `crates/vox-app/src/voxapp.rs`
  - `crates/vox-app/src/voxapp/events.rs`
- **Estruturas, componentes e interfaces**:
  - `DEFAULT_TRACY_SAVE_INTERVAL_SECS = 30`, faixa `1..=3600`.
  - Nome padrão por sessão: `debug/<versão>/tracy/capture_<YYYYMMDD_HHMMSS>.tracy`.
  - `TracyCaptureSession` guarda `child`, `output_path` e `allow_finish_on_drop`.
- **Invariantes e limites**:
  - Checkpoints usam `<output>.tmp` + substituição atômica (`MoveFileExW(..., MOVEFILE_REPLACE_EXISTING)` no Windows / `rename` em POSIX) para não corromper o último `.tracy` válido.
  - Em `shutdown`, quando já houve conexão (`allow_finish_on_drop == true`), não matar `tracy-capture.exe` para permitir o flush final após o fechamento do socket.

## 4. Fases

- **Fase 1 — Captura nativa com checkpoint (`THC-01`)**: patch e build MSVC de `tools/tracy/tracy-capture.exe` (`-i` e `-P`) + script reproduzível.
- **Fase 2 — Timestamp e CLI (`THC-02`)**: `local_timestamp_name()` compartilhado e flags `--tracy-headless`, `--tracy-save-interval`, `--tracy-dir`, `--tracy-output`.
- **Fase 3 — Launcher e `vox_cli` (`THC-03`)**: `FLAG_CATALOG`, `tracy_capture()`, supressão do profiler gráfico em headless e `vox tracy --headless`.
- **Fase 4 — Integração em `vox-app` (`THC-04`)**: `TracyCaptureSession` sem janela e ciclo de vida integrado ao `VoxApp`.
- **Fase 5 — Validação e documentação (`THC-05`)**: testes unitários, E2E com verificação de checkpoint intermediário, save final e crash forçado, `0 VUIDs`, `untracked_frees = 0` e atualização da documentação.

## 5. Critérios de Aceite

1. `.\tools\tracy\tracy-capture.exe --help` reporta `0.14.1 / 30997d5` com `-i` e `-P`, sem dependências de DLLs MinGW.
2. `python tools/vox_cli test --no-fail-fast` e `python tools/vox_cli test --tracy --no-fail-fast` verdes.
3. Build `vox_tracy`, `vox` (sem feature `tracy`) e `vox-launcher` compilam limpos.
4. E2E confirma criação e atualização periódica do `.tracy` durante a execução, checkpoint intermediário legível por `tracy-csvexport.exe`, save final com zonas CPU e GPU intactas, ausência de `.tmp` e `tracy-capture.exe` órfãos, `0 VUIDs` e `untracked_frees = 0`.
5. Teste de fechamento forçado (`Stop-Process -Force`) preserva o último checkpoint legível e encerra `tracy-capture.exe`.
