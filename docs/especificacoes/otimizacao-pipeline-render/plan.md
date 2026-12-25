# otimizacao-pipeline-render — Plano

## 1. Objetivo

Reduzir o frame time de GPU da Vox Engine (baseline medido em `manual_tracy.tracy`: `22,87 ms` média / `24,63 ms` p50 / `29,83 ms` p95 a `lod.radius_full = 14`, 92% concentrado em geometria + RT GI/ReSTIR) para a casa de `<= 12 ms` sem regressão visual, corrigindo a telemetria GPU, eliminando a duplicação de geometria do `depth_prepass`, ativando otimização `-O3` nos shaders e otimizando os kernels quentes de mesh, ray tracing, iluminação direta e worker CPU.

## 2. Escopo

- Telemetria GPU fiel sem falsos overlaps (`timestamp_begin` com estágio apropriado) e zonas granulares por passe (`DepthPrepass*`/`DrawMesh*`, cada passe de `LightGrid*`, `DirectReSTIR*` e `Rt*`).
- Compilação Slang otimizada (`-O3` por padrão nos scripts de build e em `slang_linker.rs`, com modo debug `-g2 -O0` opcional) e remoção de cópias por valor de `ChunkHeader` (2.064 B) em `render.slang`.
- Pipeline **Two-Phase G-Buffer Direto**: eliminar o passe duplicado de geometria (`depth_prepass` separado), renderizando Fase 1 e Fase 2 diretamente em `gbuffer0/1/2 + depth_buffer` preservando Hi-Z Two-Phase Occlusion Culling.
- Otimização dos mesh shaders `build_brick_mesh` (cache de 7 words de solidez em `groupshared`, skip de ar via `occupancy_word`, leitura compartilhada de planos de material, `WavePrefixSum` e fast-path para cubos cheios) e `build_coarse_region_mesh` (backface culling por câmera nos 12 planos + `CullModeFlags::BACK`).
- Otimização de `VoxelRtGi` e `DirectLightingReSTIR`: cache de `(chunk_coordinate, slot)` no loop DDA (`trace_ray` / `trace_occluded`), `rt_trace` em checkerboard 1/2 resolução com correção da validação de histórico temporal, early-out em `DirectLightingReSTIR` quando `active_light_count == 0`, filtro à-trous direto em cruz de 5 taps e cache de `chunk_slot_at` no `voxel_ao` (`Composite`).
- Eliminação do busy-spin de `coarse_lod_update` na `voxel_worker` quando todos os batches coarse GPU estão ocupados.

### Não escopo

- Compactação de G-buffer com Reverse-Z (`D32` + reconstrução de posição por depth e normal octaédrica) — mudança estrutural de precisão a tratar em especificação futura.
- Normais/tangentes por atributo de vértice/primitiva (`BLK-09`) e PBR Cook-Torrance (`BLK-02`).
- Migração de `LightGridBuild` para fila `AsyncCompute` (custo real isolado deve ser medido após a Fase 1 antes de introduzir sincronização inter-fila).
- Substituição de `worldgen_gpu_probe` síncrono (tratada no contexto de `worldgen-noise-graphs`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - Build e linker: `run.bat`, `run_tracy.bat`, `.agents/skills/vox-performance-analysis/scripts/run_perf_capture.ps1`, `crates/vox-engine/src/slang_linker.rs`.
  - Telemetria e Frame Graph: `crates/vox-engine/src/telemetry.rs`, `crates/vox-engine/src/render_graph_bridge.rs`, `crates/vox-engine/src/voxel_gpu.rs`, `crates/vox-engine/src/voxel_gpu_pipelines.rs`, `crates/vox-app/src/main.rs`.
  - Shaders: `src/assets/shaders/{render,lod,rt,entity_light,lighting}.slang`, `src/assets/shaders/lib/{voxel_grid,ray_intersection,gpu_types}.slang`.
  - Worker CPU: `crates/vox-engine/src/voxel_worker.rs`, `crates/vox-engine/src/voxel_lod.rs`.
  - Simuladores: `tools/sim/{hiz_sim,render_sim,lod_coarse_sim,entity_light_sim,ao_sim}.py`.
- **Estruturas, layouts e interfaces**:
  - Pool de timestamps gráficos mantém `TELEMETRY_GFX_QUERY_COUNT = 64` (ou expande conforme necessário para acomodar até 32 pares begin/end por frame), sem alterar `DESCRIPTOR_SET_BINDING_COUNT` (`51`).
  - Pipelines de mesh (full, heavy e coarse) passam a ter variantes `phase0` (`MESH_PASS_PHASE = 0`, `LoadOp::CLEAR`, `depth_write = true`, `CompareOp::LESS`) e `phase1` (`MESH_PASS_PHASE = 1`, `LoadOp::LOAD`, `depth_write = true`, `CompareOp::LESS`) escrevendo diretamente nos 3 attachments do G-buffer + depth.
  - Histórico temporal de GI/ReSTIR: quando a validação temporal precisar de geometria do frame anterior, usar buffer/imagem dedicada (ping-pong de depth/normal ou histórico explícito) alocada via `GpuImage` (paridade VRAM Tracy), evitando comparar com `gbuffer0_image` do frame atual.
- **Invariantes e limites**:
  - Orçamento mesh shader preservado por construção (`256v/192t` no full, `192v/96t` no coarse `2³`, `64v/126t` no heavy — Regra 6 do `AGENTS.md`).
  - Layouts de grid preservados (Regra 8) e paridade estrita de VRAM/RAM no Tracy (`untracked_frees = 0`, Regra 14).
  - Transições de layout, barreiras `sync2` no `vox-framegraph` e reflexão `rspirv-reflect` com `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`).
  - Qualquer alteração de shader validada com `spirv-val --target-env vulkan1.4` e simulador Python antes da integração.

## 4. Fases

- **Fase 1 — Telemetria GPU Fiel, `-O3` e Remoção de Cópia `ChunkHeader` (`OPT-01`..`OPT-02`)**: timestamps sem sobreposição espúria com zonas granulares por passe, shaders compilados em `-O3` e eliminação das cópias de 2 KB de `ChunkHeader` em `render.slang`. Gate: nova captura Tracy com tempos individuais limpos e queda mensurável no `FrameTotal`.
- **Fase 2 — Two-Phase G-Buffer Direto (`OPT-03`..`OPT-04`)**: unificação de `depth_prepass`/`depth_prepass_p2` + `draw_mesh` em `draw_mesh_p1` e `draw_mesh_p2` gravando G-buffer + depth diretamente. Gate: `0 VUIDs`, `hiz_sim.py` verde e redução de ~45–50% no tempo total de geometria.
- **Fase 3 — Otimização dos Mesh Shaders Full e Coarse (`OPT-05`..`OPT-06`)**: cache de 7 words de solidez em `groupshared`, skip de ar, `WavePrefixSum` e fast-path de cubo em `build_brick_mesh`; backface culling de câmera + `CullModeFlags::BACK` em `build_coarse_region_mesh`. Gate: simuladores `render_sim.py`/`lod_coarse_sim.py`, `spirv-val`, `256v/192t` intacto e ganho mensurável no Tracy.
- **Fase 4 — Otimização de RT GI, ReSTIR DI e Composite (`OPT-07`..`OPT-08`)**: cache de chunk no DDA, `rt_trace` checkerboard 1/2 res + correção do histórico temporal, early-out sem luzes e à-trous 5 taps no `DirectLightingReSTIR`, e cache de slot no `voxel_ao`. Gate: `entity_light_sim.py`, `ao_sim.py`, `spirv-val` e queda no bloco `VoxelRtGi` + `DirectLightingReSTIR` + `Composite`.
- **Fase 5 — Worker CPU e Validação Final (`OPT-09`..`OPT-10`)**: remoção do busy-spin em `coarse_lod_update`, suíte completa de testes (`--workspace` + `--features tracy` + E2E), captura Tracy comparativa e atualização da documentação raiz.

## 5. Critérios de Aceite

1. Testes unitários (`cargo test --workspace` e `cargo test --workspace --features tracy`) verdes com 0 warnings.
2. Simuladores Python (`hiz_sim.py`, `render_sim.py`, `lod_coarse_sim.py`, `entity_light_sim.py`, `ao_sim.py`), `spirv-val --target-env vulkan1.4` e suíte E2E (`python tests/e2e_vs34/run_e2e.py`) passando sem regressão.
3. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` (`--full-teardown`).
4. Captura Tracy headless comparativa demonstrando redução efetiva de `FrameTotal`, geometria, RT/ReSTIR e CPU de `coarse_lod_update` em relação ao baseline (`manual_tracy.tracy` / captura da Fase 1).
