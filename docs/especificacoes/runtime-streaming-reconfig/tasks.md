# runtime-streaming-reconfig — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/runtime-streaming-reconfig`
- **Atualizado em**: 2026-12-27 02:30
- **Próximo passo**: `RSR-05` / `RSR-06` (validação `--validation --full-teardown` e captura Tracy)
- **Bloqueios e achados**: —

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Contratos e API de Configuração

- [x] **RSR-01 — Adicionar `StreamingPoolSignature`, `StreamingReconfigRequest` e métodos em `Config`**
  - **Depende de**: —
  - **Escopo**: `crates/vox-config/src/config.rs` e `crates/vox-config/src/lib.rs` — adicionar `StreamingPoolSignature`, `StreamingReconfigRequest`, `streaming_pool_signature()`, `reconfigure_streaming()`, `apply_pending_vision_limit()` e `has_pending_streaming_reconfig()`; adicionar testes unitários cobrindo redução, ampliação, restauração para `0`, erro de validação e ajuste de orçamento.
  - **Validação**: `.\vox test config::tests` (19 passed, 0 failed, 0 warnings)

## Fase 2 — Redimensionamento de Pools GPU

- [x] **RSR-02 — Implementar redimensionamento in-place dos buffers de streaming**
  - **Depende de**: `RSR-01`
  - **Escopo**: `crates/vox-engine/src/voxel_gpu_uploads.rs`, `voxel_gpu_pipelines.rs`, `voxel_gpu.rs`, `voxel_hiz.rs` e `voxel_sky_exposure.rs` — extrair `upload_hydrology_header_and_biome_globals` e `update_descriptor_set`; implementar `VoxelGpu::recreate_streaming_buffers`, `VoxelHiZ::recreate_rejected_buffers` e `VoxelSkyExposure::reset`.
  - **Validação**: compilado via `.\vox test config::tests` (0 warnings)

## Fase 3 — Captura e Reset de Estado Vivo

- [x] **RSR-03 — Implementar captura de reload, reset ECS/física e troca do `WorldDebugPort`**
  - **Depende de**: `RSR-02`
  - **Escopo**: `crates/vox-engine/src/voxel_engine.rs`, `ecs.rs` e `debug/api/mod.rs` — implementar `capture_for_reload()`, `prepare_for_streaming_reload()` e `replace_world_port()`.
  - **Validação**: compilado via `.\vox test config::tests` (0 warnings)

## Fase 4 — Orquestração Runtime e UI

- [x] **RSR-04 — Integrar reconfiguração em runtime no `VoxApp` e atualizar `ui_hud.rs`**
  - **Depende de**: `RSR-03`
  - **Escopo**: `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/engine_state.rs` e `crates/vox-engine/src/ui_hud.rs` — adicionar `active_streaming_signature` e `pending_streaming_reconfig`, método `reconfigure_streaming_runtime()` no início do `render_frame`, rollback em erro e remoção do aviso de reinício na UI.
  - **Validação**: compilado via `.\vox test config::tests` (0 warnings)

## Fase 5 — Validação e Documentação

- [ ] **RSR-05 — Validar testes do workspace (`--tracy` incluído)**
  - **Depende de**: `RSR-04`
  - **Escopo**: executar `.\vox test` e `.\vox test --tracy`.
  - **Validação**: 100% verdes, 0 warnings.

- [ ] **RSR-06 — Validar runtime com `--validation --full-teardown` e captura Tracy**
  - **Depende de**: `RSR-05`
  - **Escopo**: validar troca de `vision_limit` em runtime, `0 VUIDs`, `untracked_frees = 0` e captura Tracy via `.\vox perf -OutputName runtime_streaming_reconfig`.
  - **Validação**: trace salvo em `bin/debug/<version>/tracy/`, `0 VUIDs`, `untracked_frees = 0`.

- [ ] **RSR-07 — Atualizar documentação consolidada**
  - **Depende de**: `RSR-06`
  - **Escopo**: atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`, e marcar `## Estado` como concluída.
  - **Validação**: revisão final e commit na branch.
