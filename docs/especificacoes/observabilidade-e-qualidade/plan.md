# observabilidade-e-qualidade — Plano

## 1. Objetivo

Fechar os 7 itens do backlog de **Observabilidade e Qualidade** (`BLK-04`, `BLK-23`, `BLK-24`, `BLK-26`, `BLK-27`, `BLK-42`, `BLK-48`), entregando GPU zones nativas no Tracy, telemetria completa (`EMPTY` + contadores de hardware GPU opt-in), diagnóstico pós-mortem de `ERROR_DEVICE_LOST`, isolamento total de input em replays, validação de readback em chunks de superfície e guarda contra texturas pequenas sem mipmaps.

## 2. Escopo

- **`BLK-27`**: Guard completo de input live (teclado, mouse, scroll e foco) enquanto `--replay` estiver ativo.
- **`BLK-26`**: Exportar `empty_chunks_active` e `slots_saved_total` no CSV e no snapshot JSON de telemetria.
- **`BLK-48`**: GPU zones nativas no `tracy-client` (`TracyGpuContext` / `GpuSpan`) sobre os timestamps Vulkan de `Telemetry` e `render_graph_bridge`.
- **`BLK-04`**: Validação de readback GPU ↔ Mirror forçando seleção de chunk de superfície (com sólidos e ar).
- **`BLK-42`**: Guarda de validação/mip-chain segura para texturas pequenas (`< 16×16` ou 1-mip) evitando `DEVICE_LOST` em minificação extrema.
- **`BLK-23`**: Contadores de hardware GPU via `VK_KHR_performance_query` (opt-in em `vox.ini`, com degradação limpa).
- **`BLK-24`**: Crash dumps GPU via `VK_NV_device_diagnostic_checkpoints` + `VK_EXT_device_fault` + detecção dinâmica opcional de `GFSDK_Aftermath_Lib.x64.dll` ao ocorrer `ERROR_DEVICE_LOST`.

### Não escopo

- Redistribuir binários proprietários do Nsight Aftermath SDK no repositório.
- Alterar shaders de renderização/iluminação fora de instrumentação ou validação.
- Habilitar `VK_KHR_performance_query` por padrão em execução normal.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `crates/vox-tracy/src/gpu.rs`, `crates/vox-tracy/src/lib.rs`
  - `crates/vox-engine/src/events.rs`, `crates/vox-engine/src/config.rs`, `crates/vox-engine/src/cli.rs`
  - `crates/vox-engine/src/telemetry.rs`, `crates/vox-engine/src/voxel_engine.rs`, `crates/vox-engine/src/voxel_worker.rs`, `crates/vox-engine/src/voxel_mirror.rs`
  - `crates/vox-engine/src/voxel_assets.rs`, `crates/vox-engine/src/voxel_gpu.rs`, `crates/vox-engine/src/texture_mips.rs`
  - `crates/vox-engine/src/vulkan/context.rs`, `crates/vox-engine/src/render_graph_bridge.rs`
  - Novos módulos: `crates/vox-engine/src/gpu_perf_counters.rs`, `crates/vox-engine/src/gpu_crash_dump.rs`
  - `crates/vox-app/src/main.rs`
- **Estruturas, componentes e interfaces**:
  - `EventBus::is_replay_active(&self) -> bool`: bloqueia `KeyboardInput`, `MouseInput`, `MouseWheel`, `MouseMotion` e `Focused(false)` (`clear_pressed_keys`) em `main.rs` durante replay, preservando `CloseRequested` e `Resized`.
  - `WorldSnapshotMeta`: adicionar `empty_chunks_active: u32` e `slots_saved_total: u64`, preenchidos em `publish_world` e exportados em `Telemetry` (CSV + JSON).
  - `TracyGpuContext` (`crates/vox-tracy/src/gpu.rs`): encapsula `tracy_client::GpuContext` (`GpuContextType::Vulkan`, no-op sem `--features tracy`), calibrado no startup (com `VK_EXT_calibrated_timestamps` opcional ou query inicial one-time) e alimentado em `Telemetry::collect_graphics` com `GpuSpan` por passe (`FrameTotal`, `ApplyEdits`, `BuildWorkQueue`, `FinalizeWorkQueue`, `MeshDraw`, `HiZ`, `EntityLight`, `VoxelRt`, `UiPass`).
  - `validate_surface_chunk_readback` (`voxel_mirror.rs`) + `--validate-surface-readback` (`cli.rs`): seleciona chunk materializado com `0 < solid_count < 32768` e valida paridade bit-a-bit de `ids`, `solid` e `heights`.
  - Guarda `BLK-42` (`voxel_assets.rs` / `voxel_gpu.rs` / `texture_mips.rs`): garante dimensão mínima segura ou mip-chain completa válida em `Texture2DArray` antes de criar samplers `NEAREST`/trilinear com anisotropia.
  - `GpuPerfCounters` (`gpu_perf_counters.rs`): opt-in via `[telemetry] hardware_counters = false` no `vox.ini`; consulta `VK_KHR_performance_query`, adquire profiling lock com segurança, exporta contadores para CSV/JSON + plots Tracy e faz fallback limpo quando indisponível.
  - `GpuCrashDump` (`gpu_crash_dump.rs`): breadcrumbs por passe via `ExecutorHooks` (`cmd_set_checkpoint_nv` quando `VK_NV_device_diagnostic_checkpoints` ativo) e dump estruturado `bin/debug/<version>/telemetry/gpu_crash_<timestamp>.json` em `ERROR_DEVICE_LOST` (incluindo `VK_EXT_device_fault` e detecção dinâmica opcional de `GFSDK_Aftermath_Lib.x64.dll`).
- **Invariantes e limites**:
  - Zero impacto ou falha quando extensões opcionais (`VK_KHR_performance_query`, `VK_NV_device_diagnostic_checkpoints`, `VK_EXT_device_fault`, `VK_EXT_calibrated_timestamps`) ou DLLs externas estiverem ausentes.
  - `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`.
  - Compatibilidade integral com `tests/e2e_vs34/` e `extract_tracy_data.py`.

## 4. Fases

- **Fase 1 — Isolamento de Replay e Telemetria `EMPTY` (`OQ-01`..`OQ-03`)**: implementar `BLK-27`, `BLK-26` e validar com testes unitários + E2E.
- **Fase 2 — Tracy GPU Zones (`OQ-04`..`OQ-06`)**: implementar `BLK-48` (`TracyGpuContext` + calibração + wiring em `Telemetry` e Frame Graph) e validar `Zonas GPU coletadas > 0` via `extract_tracy_data.py`.
- **Fase 3 — Qualidade de Readback e Guarda de Texturas (`OQ-07`..`OQ-09`)**: implementar `BLK-04` e `BLK-42` com testes unitários e validação Vulkan.
- **Fase 4 — Diagnóstico GPU Avançado e Fechamento (`OQ-10`..`OQ-14`)**: implementar `BLK-23` e `BLK-24`, rodar Gate E2E Tier 4, captura Tracy A/B e atualizar documentação integrada.

## 5. Critérios de Aceite

1. `cargo test --workspace` e `cargo test --workspace --features tracy` 100% verdes com 0 warnings.
2. `python -u tests/e2e_vs34/run_e2e.py --tier 4` 6/6 PASS (`0 VUIDs`, `0 SYNC-HAZARDS`, `untracked_frees = 0` em `--full-teardown`).
3. `extract_tracy_data.py` sobre captura release reportando `Zonas GPU coletadas > 0` e seção de zonas GPU preenchida, sem regressão de frame time.
4. CSV e JSON de telemetria contendo `empty_chunks_active` e `slots_saved_total`; input live completamente bloqueado durante `--replay`.
5. `00-especificacao-raiz.md`, `backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md` atualizados.
