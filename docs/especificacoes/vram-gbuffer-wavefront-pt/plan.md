# vram-gbuffer-wavefront-pt — Plano

## 1. Objetivo

Eliminar a saturação e paginação de VRAM em `1920×1080` (hoje `~532 MiB` apenas em buffers de tela, provocando queda de `~140 FPS` em 720p para `~12 FPS` em 1080p na RTX 3050 de 4 GiB) reduzindo o orçamento de buffers de tela para `<= 180 MiB` na Fase 1 e `<= 240 MiB` na Fase 2, além de elevar ocupação e throughput de GPU migrando o G-Buffer atual para um **G-Buffer mínimo de guias** e o megakernel `rt_trace` para **Wavefront Path Tracing + ReSTIR GI** com aliasing transiente no `vox-framegraph`.

## 2. Escopo

- **Unificação de `RenderTargets` e correção de alocações mortas**: substituir `Vec<RenderTargets>` (`frames_in_flight` cópias) por uma única instância global de `RenderTargets` (eliminando as 2 cópias ociosas de `gbuffer0/1` e corrigindo a leitura de `prev_gbuffer0/1`), corrigir `DIRECT_RESERVOIR_BYTES` de `32` para `16` (`uint4*` já usado nos shaders) e calcular o valor real de `config.provisioned_device_bytes`.
- **Compactação de intermediários HDR e aliasing transiente**: migrar `rt_radiance`, `rt_filtered_output`, `direct_radiance` e `direct_filtered` para `B10G11R11_UFLOAT_PACK32` (4 B/px, fallback `RGBA16F`), dimensionar `rt_radiance` em meia largura (`ceil(w/2) × h`) e ativar aliasing de blocos VMA transientes no `vox-framegraph`.
- **G-Buffer Mínimo de Guias**: eliminar `gbuffer0` (`RGBA32F`) e `gbuffer1` (`RGBA16F`), substituindo-os por `depth_buffer[2]` (`D32_SFLOAT` ping-pong + reconstrução de `world_position` via `inv_view_projection`), `guide_normal_block[2]` (`R32_UINT` ping-pong: normal octaédrica 20 bits + `block_id` 12 bits) e `albedo_roughness` (`R8G8B8A8_UNORM`, 1×).
- **Wavefront Path Tracing (`wavefront_pt.slang`)**: desmembrar o megakernel `rt_trace` em `wf_raygen`, `wf_finalize_*`, `wf_intersect`, `wf_hit_shade` e `wf_shadow_traverse` com filas compactadas via `WavePrefixSum` + `vkCmdDispatchIndirect` e buffers aliased no `vox-framegraph`.
- **ReSTIR GI (1/2 res)**: substituir a acumulação temporal fixa (`alpha = 0.08`) por reservatórios espaço-temporais (`gi_restir_temporal`, `gi_restir_spatial`) + `rt_denoise` em cruz de 5 taps guiado por `depth` e `guide_normal_block`, mantendo toggles runtime (`F10` GI on/off, `F12` debug views).

### Não escopo

- **Fase 3 — Visibility Buffer na passagem primária (`R32G32_UINT` → Material Resolve)**: registrada no backlog como **`BLK-49`** para adoção quando `BLK-02` (PBR Cook-Torrance) e `BLK-09` (normais/tangentes por atributo) tornarem o shading primário pesado.
- Alocação por buckets de `material_plane_pool` e alocação sob demanda de `special_voxel_records` (pools de mundo).
- Multi-bounce especular e transmissão/refração (`BLK-29` translucidez real).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - App: `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/{engine_state.rs,events.rs}`.
  - Frame Graph: `crates/vox-framegraph/src/{lib.rs,transient_pool.rs,types.rs}`.
  - Engine: `crates/vox-engine/src/{config.rs,render_graph_bridge.rs,voxel_gpu.rs,voxel_gpu_pipelines.rs,voxel_rt.rs,voxel_entity_light.rs,voxel_types.rs,telemetry.rs}`.
  - Shaders: `src/assets/shaders/{render.slang,rt.slang,wavefront_pt.slang,entity_light.slang,lighting.slang}` e `src/assets/shaders/lib/{bindings.slang,gpu_types.slang,restir_reservoir.slang}`.
  - Simuladores: `tools/sim/{gbuffer_guides_sim.py,wavefront_pt_sim.py}`.
- **Estruturas, componentes e interfaces**:
  - `RenderTargets` único global (sem duplicação por `frames_in_flight`):
    - `depth_buffer: [GpuImage; 2]` (`D32_SFLOAT`, `DEPTH_STENCIL_ATTACHMENT | SAMPLED`).
    - `guide_normal_block: [GpuImage; 2]` (`R32_UINT`: `bits 0..10` oct_x, `bits 10..20` oct_y, `bits 20..32` `block_id`).
    - `albedo_roughness: GpuImage` (`R8G8B8A8_UNORM`).
    - Intermediários HDR `B10G11R11_UFLOAT_PACK32` (fallback `RGBA16F` se `STORAGE_IMAGE_BIT` indisponível); `rt_radiance` com largura `width.div_ceil(2)`.
  - `DIRECT_RESERVOIR_BYTES = 16` (`uint4`, alinhado a `entity_di_reservoirs_a/b_ptr()`).
  - `RtGlobals`: expandido com `inv_view_projection_matrix`, `prev_inv_view_projection_matrix` e ponteiros BDA das filas Wavefront (`wf_ray_queue_address`, `wf_hit_queue_address`, `wf_shadow_queue_address`, `wf_counters_address`, `gi_reservoirs_a_address`, `gi_reservoirs_b_address`), preservando `DESCRIPTOR_SET_BINDING_COUNT = 51` no Set 0.
  - Structs compactas Wavefront (alinhadas `#[repr(C)]` com testes ABI):
    - `WfRayItem` (24 B): `origin: [f32; 3]`, `oct_dir: u32`, `pixel_and_flags: u32`, `throughput_rgb9e5: u32`.
    - `WfHitItem` (24 B): `hit_position: [f32; 3]`, `t: f32`, `normal_block: u32`, `pixel_and_flags: u32`.
    - `WfShadowRayItem` (28 B): `origin: [f32; 3]`, `oct_dir: u32`, `t_max: f32`, `radiance_rgb9e5: u32`, `pixel_and_flags: u32`.
    - `GiReservoir` (24 ou 32 B por pixel em 1/2 res): posição/normal do hit secundário, radiância `RGB9E5`, peso `weight_y`, `M` e `age`.
- **Invariantes e limites**:
  - Orçamento mesh shader `256v/192t` (full), `192v/96t` (coarse `2³`) e `64v/126t` (heavy) preservado por construção (Regra 6).
  - Layouts de grid preservados (Regra 8) e paridade estrita de memória VRAM/RAM no Tracy (`untracked_frees = 0`, Regra 14).
  - Transições de layout e barreiras `sync2` gerenciadas pelo `vox-framegraph` com `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`).
  - Toda mudança de shader validada por simulador Python (`tools/sim/`) e `spirv-val --target-env vulkan1.4` antes da integração.

## 4. Fases

- **Fase 1 — Redução de VRAM de Tela e G-Buffer Mínimo de Guias (`WPT-01`..`WPT-04`)**: unificação global de `RenderTargets`, correção de `DIRECT_RESERVOIR_BYTES = 16`, `provisioned_device_bytes` real, intermediários `B10G11R11_UFLOAT_PACK32` + `rt_radiance` 1/2 largura + aliasing transiente VMA no `vox-framegraph`, e migração para o G-Buffer mínimo de guias (`depth[2]` + `guide_normal_block[2]` + `albedo_roughness`). Gate: VRAM de tela em 1080p `<= 180 MiB` (`-340+ MiB`), `0 VUIDs`, `untracked_frees = 0` e eliminação do colapso de 70–90 ms em 1080p.
- **Fase 2 — Wavefront Path Tracing e ReSTIR GI (`WPT-05`..`WPT-09`)**: simulador `wavefront_pt_sim.py`, buffers de filas aliased no Frame Graph, kernels `wf_raygen` / `wf_finalize_*` / `wf_intersect` / `wf_hit_shade` / `wf_shadow_traverse` com zonas Tracy GPU granulares, ReSTIR GI em 1/2 res (`gi_restir_temporal`, `gi_restir_spatial`) + `rt_denoise` 5-tap guiado, validação final e documentação. Gate: VRAM de tela em 1080p `<= 240 MiB`, `0 VUIDs`, `untracked_frees = 0` e ganho mensurável em `Rt*` e `FrameTotal` (720p e 1080p).

## 5. Critérios de Aceite

1. Testes unitários (`cargo test --workspace` e `cargo test --workspace --features tracy`) verdes com 0 warnings.
2. Simuladores Python (`gbuffer_guides_sim.py`, `wavefront_pt_sim.py`, `hiz_sim.py`, `entity_light_sim.py`) e `spirv-val --target-env vulkan1.4` passando sem regressão.
3. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` (`--full-teardown`).
4. Capturas Tracy comparativas em 720p (`vox_profiling.ini`) e 1080p demonstrando VRAM de tela dentro do orçamento (`<= 180 MiB` na Fase 1, `<= 240 MiB` na Fase 2) e redução de `FrameTotal` e `Rt*` sem regressão visual.
