# observabilidade-e-qualidade — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Isolamento de Replay e Telemetria `EMPTY`

- [x] **OQ-01 — Guard completo de input live durante `--replay` (`BLK-27`)**
  - **Depende de**: —
  - **Escopo**: adicionar `EventBus::is_replay_active(&self) -> bool` em `crates/vox-engine/src/events.rs`; em `crates/vox-app/src/main.rs`, ignorar `WindowEvent::KeyboardInput`, `WindowEvent::MouseInput`, `WindowEvent::MouseWheel`, `WindowEvent::Focused(false)` (`clear_pressed_keys`) e `DeviceEvent::MouseMotion` enquanto `is_replay_active()` for verdadeiro, preservando `CloseRequested` e `Resized`.
  - **Validação**: teste unitário em `events.rs` confirmando estado `is_replay_active()` antes/durante/após replay + `cargo test --workspace`.

- [x] **OQ-02 — Exportar contadores `EMPTY` no CSV e JSON de telemetria (`BLK-26`)**
  - **Depende de**: —
  - **Escopo**: adicionar `empty_chunks_active: u32` e `slots_saved_total: u64` em `WorldSnapshotMeta` (`crates/vox-engine/src/voxel_engine.rs`), populá-los em `publish_world` (`crates/vox-engine/src/voxel_worker.rs`), passá-los para `Telemetry::service` e `Telemetry::snapshot` (`crates/vox-engine/src/telemetry.rs` + `crates/vox-app/src/main.rs`) e incluir as colunas no CSV e campos no JSON.
  - **Validação**: atualizar `telemetry_csv_and_json_format` em `telemetry.rs` cobrindo as novas colunas/campos + `cargo test -p vox-engine`.

- [x] **OQ-03 — Gate Fase 1**
  - **Depende de**: `OQ-01`, `OQ-02`
  - **Escopo**: compilar `bin/vox.exe` e validar que replays E2E e telemetria funcionam sem regressão.
  - **Validação**: `cargo test --workspace` verde (0 warnings) e `python -u tests/e2e_vs34/run_e2e.py --tier 4 --filter T4_S2` PASS.

---

## Fase 2 — Tracy GPU Zones (`BLK-48`)

- [x] **OQ-04 — Implementar `TracyGpuContext` em `vox-tracy`**
  - **Depende de**: `OQ-03`
  - **Escopo**: implementar `TracyGpuContext` em `crates/vox-tracy/src/gpu.rs` (e reexportar em `lib.rs`) usando `tracy_client::GpuContext` (`GpuContextType::Vulkan`), `span_alloc` / `end_zone` / `upload_timestamp_start` / `upload_timestamp_end` e `sync_gpu_time` sob `#[cfg(feature = "tracy")]`, com implementação no-op quando `tracy` estiver desabilitado.
  - **Validação**: teste unitário em `crates/vox-tracy` + `cargo test -p vox-tracy` e `cargo test -p vox-tracy --features tracy`.

- [x] **OQ-05 — Calibração Vulkan e upload de GPU zones em `Telemetry` e `render_graph_bridge`**
  - **Depende de**: `OQ-04`
  - **Escopo**: detectar opcionalmente `VK_EXT_calibrated_timestamps` em `crates/vox-engine/src/vulkan/context.rs` (com fallback por query inicial one-time), inicializar `TracyGpuContext` em `Telemetry::create`, expandir `TELEMETRY_GFX_QUERY_COUNT` e `ExecutorHooks` em `main.rs`/`render_graph_bridge.rs` para cobrir `FrameTotal`, `ApplyEdits`, `BuildWorkQueue`, `FinalizeWorkQueue`, `MeshDraw`, `HiZ`, `EntityLight`, `VoxelRt` e `UiPass`, enviando cada par de timestamps coletado em `Telemetry::collect_graphics` para o Tracy.
  - **Validação**: `cargo test --workspace --features tracy` verde (0 warnings) e `T4_S6 --full-teardown` com `0 VUIDs` e `untracked_frees = 0`.

- [x] **OQ-06 — Gate Fase 2 (Validação de GPU zones no `.tracy`)**
  - **Depende de**: `OQ-05`
  - **Escopo**: rodar captura Tracy curta e verificar exportação real de zonas GPU via `extract_tracy_data.py`.
  - **Validação**: `extract_tracy_data.py` reportando `Zonas GPU coletadas > 0` e tabela da Seção 5 (`Zonas GPU (Globais)`) preenchida.

---

## Fase 3 — Qualidade de Readback e Guarda de Texturas

- [x] **OQ-07 — Validação de readback em chunk de superfície (`BLK-04`)**
  - **Depende de**: `OQ-03`
  - **Escopo**: implementar `validate_surface_chunk_readback` em `crates/vox-engine/src/voxel_mirror.rs` selecionando explicitamente página materializada com sólidos e ar (`0 < solid_count < 32768`) e verificando paridade de `ids`, `solid` e `heights`; expor flag CLI opt-in `--validate-surface-readback` em `crates/vox-engine/src/cli.rs` e `crates/vox-app/src/main.rs`.
  - **Validação**: teste unitário em `voxel_mirror.rs` confirmando rejeição de chunk 100% sólido e validação bem-sucedida em chunk de superfície + `cargo test -p vox-engine`.

- [x] **OQ-08 — Guarda contra texturas minúsculas sem mipmaps (`BLK-42`)**
  - **Depende de**: `OQ-03`
  - **Escopo**: adicionar validação e mitigação determinística em `crates/vox-engine/src/voxel_assets.rs`, `crates/vox-engine/src/texture_mips.rs` e `crates/vox-engine/src/voxel_gpu.rs` garantindo que camadas de `Texture2DArray` com dimensão `< 16` ou 1 nível de mip tenham mip-chain/sampler seguros sem risco de `DEVICE_LOST` em minificação extrema.
  - **Validação**: teste unitário em `texture_mips.rs` / `voxel_assets.rs` cobrindo dimensões `4×4` e `16×16` + `cargo test -p vox-engine`.

- [x] **OQ-09 — Gate Fase 3**
  - **Depende de**: `OQ-07`, `OQ-08`
  - **Escopo**: validar compilação, testes unitários e execução limpa com `--validate-surface-readback`.
  - **Validação**: `cargo test --workspace` + `--features tracy` 100% verdes (0 warnings) e smoke com `--validate-surface-readback` sem erros ou VUIDs.

---

## Fase 4 — Diagnóstico GPU Avançado e Fechamento

- [x] **OQ-10 — Contadores de hardware GPU via `VK_KHR_performance_query` (`BLK-23`)**
  - **Depende de**: `OQ-06`
  - **Escopo**: sondar extensão opcional `VK_KHR_performance_query` em `crates/vox-engine/src/vulkan/context.rs`; adicionar `[telemetry] hardware_counters = false` em `crates/vox-engine/src/config.rs`; criar `crates/vox-engine/src/gpu_perf_counters.rs` com enumeração de contadores, aquisição segura do profiling lock, coleta por frame quando habilitado, exportação em `Telemetry` + plots Tracy e degradação limpa quando indisponível.
  - **Validação**: teste unitário em `config.rs` e `gpu_perf_counters.rs` (incluindo fallback indisponível) + `cargo test --workspace`.

- [x] **OQ-11 — Crash dumps GPU (`VK_NV_device_diagnostic_checkpoints` / `VK_EXT_device_fault` / Aftermath, `BLK-24`)**
  - **Depende de**: `OQ-06`
  - **Escopo**: sondar extensões opcionais `VK_NV_device_diagnostic_checkpoints` e `VK_EXT_device_fault` em `crates/vox-engine/src/vulkan/context.rs`; criar `crates/vox-engine/src/gpu_crash_dump.rs` com inserção de breadcrumbs por passe via `ExecutorHooks`, detecção dinâmica opcional de `GFSDK_Aftermath_Lib.x64.dll` e geração automática de `bin/debug/<version>/telemetry/gpu_crash_<timestamp>.json` em `vk::Result::ERROR_DEVICE_LOST` (`main.rs`).
  - **Validação**: teste unitário de serialização de `gpu_crash_*.json` e fallback sem extensão/DLL + `cargo test --workspace`.

- [x] **OQ-12 — Gate E2E Tier 4 Completo**
  - **Depende de**: `OQ-09`, `OQ-10`, `OQ-11`
  - **Escopo**: recompilar `bin/vox.exe` e `bin/vox_tracy.exe` e rodar a suíte E2E Tier 4 completa.
  - **Validação**: `cargo test --workspace` + `--features tracy` 100% verdes (0 warnings) e `python -u tests/e2e_vs34/run_e2e.py --tier 4` 6/6 PASS (`0 VUIDs`, `0 SYNC-HAZARDS`, `untracked_frees = 0`).

- [x] **OQ-13 — Captura Tracy Release A/B (`observabilidade_final` vs `ecs_rapier3d_final`)**
  - **Depende de**: `OQ-12`
  - **Escopo**: rodar `powershell -ExecutionPolicy Bypass -File .agents/skills/vox-performance-analysis/scripts/run_perf_capture.ps1 -OutputName observabilidade_final -BuildProfile release -KillExisting` e analisar com `extract_tracy_data.py`.
  - **Validação**: `Zonas GPU coletadas > 0`, sem regressão de frame time médio/p95/p99, `0 VUIDs` e `untracked_frees = 0`.

- [x] **OQ-14 — Atualizar Documentação Integrada e Fechar Backlog**
  - **Depende de**: `OQ-13`
  - **Escopo**: remover os 7 itens concluídos de `docs/obsidian/tracking/backlog.md`, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md` com os novos recursos de observabilidade e resultados de benchmark.
  - **Validação**: revisão final das referências e links sem pendências quebradas.
