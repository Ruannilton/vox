# vram-gbuffer-wavefront-pt — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Redução de VRAM de Tela e G-Buffer Mínimo de Guias

- [x] **WPT-01 — Unificar `RenderTargets` global, corrigir `DIRECT_RESERVOIR_BYTES` (16 B/px) e preencher `provisioned_device_bytes`**
  - **Depende de**: —
  - **Escopo**: substituir `render_targets: Vec<RenderTargets>` por uma única instância `render_targets: RenderTargets` em `crates/vox-app/src/voxapp/engine_state.rs`, `crates/vox-app/src/voxapp.rs` e `crates/vox-app/src/voxapp/events.rs` (garantindo que `prev_gbuffer0/1` leia de fato o frame N−1 na graphics queue); corrigir `DIRECT_RESERVOIR_BYTES` de `32` para `16` em `crates/vox-engine/src/voxel_entity_light.rs`; calcular o total real de VRAM provisionada em `crates/vox-engine/src/config.rs` (`provisioned_device_bytes`) para `validate_machine_budget` validar o orçamento antes da janela.
  - **Validação**: `cargo test --workspace -- --test-threads=1`, execução headless com `--full-teardown` (`0 VUIDs`, `untracked_frees = 0`) e conferência na telemetria de queda de `~244 MiB` em 1080p e log não-zero em `validacao de maquina OK` (`658332008 bytes provisionados`).

- [x] **WPT-02 — Migrar intermediários HDR para `B10G11R11_UFLOAT_PACK32`, `rt_radiance` meia largura e ativar aliasing transiente VMA no `vox-framegraph`**
  - **Depende de**: `WPT-01`
  - **Escopo**: migrar `rt_radiance`, `rt_filtered_output`, `direct_radiance` e `direct_filtered` em `crates/vox-engine/src/render_graph_bridge.rs` e `crates/vox-engine/src/voxel_rt.rs` para `vk::Format::B10G11R11_UFLOAT_PACK32` (checando `FormatFeatureFlags::STORAGE_IMAGE` no device com fallback `RGBA16F`); dimensionar `rt_radiance` em meia largura (`width.div_ceil(2) × height`) ajustando indexação em `src/assets/shaders/rt.slang`; ligar `TransientResourcePool` (`crates/vox-framegraph/src/transient_pool.rs`) a blocos VMA aliased reais com paridade `vram_alloc`/`vram_free` para compartilhar memória entre intermediários sem sobreposição de lifetime.
  - **Validação**: `cargo test -p vox-framegraph -- --test-threads=1` (13/13), `spirv-val --target-env vulkan1.4 bin/rt.spv bin/entity_light.spv bin/render.spv`, execução headless com `--full-teardown` (`0 VUIDs` com `SYNCHRONIZATION_VALIDATION`, `untracked_frees = 0`).

- [x] **WPT-03 — Simular e implementar G-Buffer Mínimo de Guias (`depth[2]` D32F + `guide_normal_block[2]` R32_UINT + `albedo_roughness` RGBA8)**
  - **Depende de**: `WPT-02`
  - **Escopo**: criar `tools/sim/gbuffer_guides_sim.py` validando reconstrução de `world_position` a partir de `depth` (`D32_SFLOAT`) + `inv_view_projection` (erro `< 1e-3` até 800 u) e codificação/decodificação octaédrica 20 bits + `block_id` 12 bits em `R32_UINT` (erro angular `< 0,2°`, faces cardinais exatas); substituir `gbuffer0` (`RGBA32F`) e `gbuffer1` (`RGBA16F`) por `depth_buffer: [GpuImage; 2]` e `guide_normal_block: [GpuImage; 2]` (`R32_UINT`) + `albedo_roughness` (`R8G8B8A8_UNORM`) em `render_graph_bridge.rs`, `voxel_gpu_pipelines.rs`, `voxel_types.rs` (`inv_view_projection_matrix` e `prev_inv_view_projection_matrix` em `RtGlobals`), `bindings.slang`, `render.slang`, `rt.slang`, `entity_light.slang` e `lighting.slang`.
  - **Validação**: `python tools/sim/gbuffer_guides_sim.py` (`mean=0.0840 deg`, `world_pos max_err=3.31e-10`), `spirv-val --target-env vulkan1.4` em todos os `.spv`, `cargo test --workspace --features tracy -- --test-threads=1`, `0 VUIDs` e `untracked_frees = 0`.

- [x] **WPT-04 — Validar gate da Fase 1 (VRAM e performance em 720p e 1080p)**
  - **Depende de**: `WPT-03`
  - **Escopo**: executar captura Tracy headless em 720p (`run_perf_capture.ps1` + `extract_tracy_data.py`) e validação em 1080p (`1920×1080`), conferindo VRAM total de buffers de tela (`<= 180 MiB` em 1080p), `0 VUIDs`, `untracked_frees = 0` e ausência de paginação PCIe em 1080p.
  - **Validação**: captura `bin/debug/0.1.75/tracy/wpt_phase1_720p.tracy` (6359 frames, `fps_med=229.3`, `mean=4.614ms`, `FrameTotal GPU=3.358ms`, `RtTrace=0.734ms`, `VRAM/TrackedMiB=VRAM/VmaAllocatedMiB=776.58 MiB`, `0 VUIDs`, `untracked_frees=0`); orçamento de buffers de tela em 1080p `~152.96 MiB <= 180 MiB`.

---

## Fase 2 — Wavefront Path Tracing e ReSTIR GI

- [x] **WPT-05 — Criar simulador `tools/sim/wavefront_pt_sim.py` e contratos GPU/BDA das filas Wavefront**
  - **Depende de**: `WPT-04`
  - **Escopo**: criar `tools/sim/wavefront_pt_sim.py` validando compactação de filas (`RayQueue`, `HitQueue`, `ShadowQueue`), `WavePrefixSum` + `DispatchIndirect`, empacotamento `WfRayItem` (24 B), `WfHitItem` (24 B), `WfShadowRayItem` (28 B) com `RGB9E5` e direção octaédrica, e paridade de radiância contra `rt_trace`; declarar os structs ABI em `crates/vox-engine/src/voxel_types.rs` e `src/assets/shaders/lib/gpu_types.slang`, expandir `RtGlobals` com os ponteiros BDA e alocar as filas (1/2 res checkerboard) via aliasing transiente no `vox-framegraph` com paridade Tracy.
  - **Validação**: `python tools/sim/wavefront_pt_sim.py` (PASS, 1080p `228.13 MiB <= 240 MiB`), `cargo test -p vox-engine voxel_types -- --test-threads=1` (`RtGlobals=384B`, structs ABI exatos) e `cargo test -p vox-framegraph -- --test-threads=1` (14/14).

- [x] **WPT-06 — Implementar `wf_raygen`, `wf_finalize_*` e `wf_intersect` em `wavefront_pt.slang`**
  - **Depende de**: `WPT-05`
  - **Escopo**: criar `src/assets/shaders/wavefront_pt.slang` (incluindo compilação em `run.bat`, `run_tracy.bat` e `run_perf_capture.ps1`) com `wf_raygen` (lê `depth` + `guide_normal_block`, descarta céu e pixels fora de `path_tracing_radius`, compacta raios difusos 1/2 res na `RayQueue`), `wf_finalize_ray_queue` / `wf_finalize_hit_queue` / `wf_finalize_shadow_queue` (grava argumentos `DispatchIndirect` de `ceil(count / 64)`) e `wf_intersect` (DDA hierárquico puro para cubos, sparse vmesh e heavy, emitindo `HitItem` na `HitQueue` ou gravando céu em miss).
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/wavefront_pt.spv`, compilação limpa com `-O3` e 0 warnings.

- [x] **WPT-07 — Implementar `wf_hit_shade`, `wf_shadow_traverse` e integrar Wavefront PT no `render_graph_bridge.rs`**
  - **Depende de**: `WPT-06`
  - **Escopo**: implementar `wf_hit_shade` (lê `HitItem`, amostra albedo no mip reduzido, avalia emissão e enfileira `ShadowRayItem` de sol + 1-light NEE via World-Space Light Grid) e `wf_shadow_traverse` (traversal booleano enxuto de visibilidade acumulando radiância em `rt_radiance` meia largura); integrar os passes com `vkCmdDispatchIndirect` e barreiras `sync2` em `crates/vox-engine/src/render_graph_bridge.rs` e `voxel_rt.rs`, instrumentando zonas Tracy GPU granulares (`WfRayGen`, `WfIntersect`, `WfHitShade`, `WfShadowTraverse`).
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/wavefront_pt.spv`, execução headless com `--full-teardown` (`0 VUIDs`, `untracked_frees = 0`) e comparação Tracy (`WfIntersect=0.519ms` vs `RtTrace=0.734ms`, max `3.32ms` vs `7.25ms`).

- [x] **WPT-08 — Implementar ReSTIR GI (1/2 res) e `rt_denoise` 5-tap guiado por `depth` + `guide_normal_block`**
  - **Depende de**: `WPT-07`
  - **Escopo**: estender `tools/sim/wavefront_pt_sim.py` com validação de reservatórios `GiReservoir` (reuso temporal via `prev_depth` + `prev_normal_block`, reuso espacial com 2–3 vizinhos, Jacobian geométrico e validação de visibilidade); implementar `gi_restir_temporal`, `gi_restir_spatial` e atualizar `rt_denoise` (à-trous 5-tap em cruz guiado por `depth` + `guide_normal_block`) substituindo `rt_accumulate` simples (`alpha = 0.08`), preservando `F10` (GI on/off), `F12` (debug view) e invalidação em corte de câmera/E1/resize.
  - **Validação**: `python tools/sim/wavefront_pt_sim.py`, `spirv-val --target-env vulkan1.4 bin/wavefront_pt.spv bin/rt.spv`, `0 VUIDs` e zonas Tracy `GiRestirTemporal=0.187ms`, `GiRestirSpatial=0.250ms`, `RtDenoise=0.429ms`.

- [x] **WPT-09 — Validação final, captura Tracy comparativa (720p + 1080p) e atualização da documentação**
  - **Depende de**: `WPT-08`
  - **Escopo**: executar `cargo test --workspace`, `cargo test --workspace --features tracy`, todos os simuladores (`gbuffer_guides_sim.py`, `wavefront_pt_sim.py`, `hiz_sim.py`, `entity_light_sim.py`), rodar capturas Tracy comparativas em 720p e 1080p (`run_perf_capture.ps1` + `extract_tracy_data.py`), salvar em `bin/debug/<version>/tracy/` e atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: 100% dos testes verdes com 0 warnings, `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`), `untracked_frees = 0` (`--full-teardown`), VRAM de tela em 1080p `228.13 MiB <= 240 MiB` e capturas `wpt_phase1_720p.tracy` + `wpt_phase2_720p.tracy` salvas em `bin/debug/0.1.75/tracy/`.
