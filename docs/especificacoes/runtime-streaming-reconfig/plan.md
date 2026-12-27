# runtime-streaming-reconfig — Plano

## 1. Objetivo

Permitir reconfigurar raios de streaming e LOD (incluindo `vision_limit`, presets gráficos com mudança de `vision_limit` e raios individuais via `StreamingReconfigRequest`) em runtime sem reiniciar a aplicação, drenando workers, preservando edições/estruturas/fluidos em memória, redimensionando apenas os pools GPU dependentes de streaming e recarregando o mundo.

## 2. Escopo

- API extensível em `vox-config`: `StreamingPoolSignature`, `StreamingReconfigRequest`, `Config::streaming_pool_signature`, `Config::reconfigure_streaming`, `Config::apply_pending_vision_limit` e `Config::has_pending_streaming_reconfig`.
- Redimensionamento in-place dos buffers GPU dependentes de streaming/LOD/hidrologia em `VoxelGpu`, `VoxelHiZ`, `VoxelFluidGpu` e reset do `VoxelSkyExposure`, sem recompilar shaders ou pipelines e sem recriar `descriptor_pool`.
- Captura do estado vivo em memória (`InitialEdits`: edições, estruturas e fluidos) via `VoxelEngine::capture_for_reload`, preparação do `EcsWorld` (colisores, `MirrorHandle`, desidratação de entidades/mobs) e troca segura do `WorldDebugPort` no `DebugApi`.
- Orquestração em runtime no `VoxApp` no início do `render_frame` (flag `pending_streaming_reconfig`), com rollback atômico se validação ou orçamento de VRAM falhar.
- Atualização do texto na UI (`ui_hud.rs`) removendo o aviso de reinício para `Limite de Visao`.

### Não escopo

- Alterar `compute.chunks_per_batch`, `compute.batches_in_flight` ou `sync.frames_in_flight` em runtime.
- Recarregar `.vpack`/mods/shaders em runtime (`BLK-17`).
- Recriar o `SwapchainState` ou pipelines gráficos durante a reconfiguração de streaming.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `crates/vox-config/src/config.rs`, `crates/vox-config/src/lib.rs`
  - `crates/vox-engine/src/voxel_gpu_uploads.rs`
  - `crates/vox-engine/src/voxel_gpu_pipelines.rs`
  - `crates/vox-engine/src/voxel_gpu.rs`
  - `crates/vox-engine/src/voxel_hiz.rs`
  - `crates/vox-engine/src/voxel_sky_exposure.rs`
  - `crates/vox-engine/src/voxel_engine.rs`
  - `crates/vox-engine/src/ecs.rs`
  - `crates/vox-engine/src/debug/api/mod.rs`
  - `crates/vox-engine/src/ui_hud.rs`
  - `crates/vox-app/src/voxapp.rs`
- **Estruturas, componentes e interfaces**:
  - `StreamingPoolSignature`: assinatura dos campos efetivos que dimensionam pools GPU/worker/mirror/hidrologia.
  - `StreamingReconfigRequest`: campos `Option<u32>` para `vision_limit` e raios individuais.
  - `VoxelGpu::recreate_streaming_buffers(&mut self, gpu: &GpuContext, config: &Config, assets: &VoxelAssets)`.
  - `VoxelEngine::capture_for_reload(&self) -> InitialEdits`.
  - `EcsWorld::prepare_for_streaming_reload(&mut self)`.
  - `DebugApi::replace_world_port(&self, world: Arc<WorldDebugPort>)`.
- **Invariantes e limites**:
  - Sequência obrigatória: `capture_for_reload()` → `stop_workers()` → `gpu.wait_idle()` → `ecs.prepare_for_streaming_reload()` → `transient_pool.destroy_vulkan()` → `recreate_streaming_buffers()` / `recreate_rejected_buffers()` / reset de caches RT/luz/sky → `VoxelEngine::start(...)` → `debug_api.replace_world_port(...)`.
  - Destruir buffers antigos antes de alocar os novos correspondentes para evitar pico de 2× VRAM.
  - Paridade Tracy VRAM/RAM (`untracked_frees = 0` em `RAM`, `VRAM`, `VRAM_Blocks`).
  - Zero VUIDs (incluindo `SYNCHRONIZATION_VALIDATION`).
  - Rollback atômico em `Config`: se `reconfigure_streaming` falhar, `self.config.vision_limit` volta para `self.config.applied_vision_limit` sem parar os workers.

## 4. Fases

- **Fase 1 — Contratos e API de Configuração (`RSR-01`)**: `StreamingPoolSignature`, `StreamingReconfigRequest` e métodos em `Config` com testes unitários.
- **Fase 2 — Redimensionamento de Pools GPU (`RSR-02`)**: extrair helpers de upload/descriptor set e implementar `recreate_streaming_buffers`, `recreate_rejected_buffers` e `reset`.
- **Fase 3 — Captura e Reset de Estado Vivo (`RSR-03`)**: `capture_for_reload`, `prepare_for_streaming_reload` e `replace_world_port`.
- **Fase 4 — Orquestração Runtime e UI (`RSR-04`)**: wiring no `VoxApp` via `pending_streaming_reconfig` e atualização do texto em `ui_hud.rs`.
- **Fase 5 — Validação e Documentação (`RSR-05`..`RSR-07`)**: testes unitários/`--tracy`, validação Vulkan com `--full-teardown`, captura Tracy e atualização de docs.

## 5. Critérios de Aceite

1. Testes unitários (`vox test` e `vox test --tracy`) verdes com 0 warnings.
2. Troca de `vision_limit` em runtime sem reiniciar a aplicação, preservando edições/estruturas/fluidos.
3. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` (`--full-teardown`).
4. Captura Tracy sem regressão de frame time no steady-state.
