# otimizacao-pipeline-render — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Telemetria GPU Fiel, `-O3` e Remoção de Cópia `ChunkHeader`

- [x] **OPT-01 — Corrigir estágio de timestamp GPU e separar zonas granulares de geometria, luz e RT**
  - **Depende de**: —
  - **Escopo**: ajustar `Telemetry::timestamp_begin` em `crates/vox-engine/src/telemetry.rs` para eliminar sobreposição espúria de `TOP_OF_PIPE`; adicionar `TELEMETRY_TAG_*` granulares em `crates/vox-engine/src/render_graph_bridge.rs` e `crates/vox-app/src/main.rs` cobrindo `DepthPrepass`, `DepthPrepassP2`, `DrawMesh`, cada passe de `LightGrid*` (`EntityLightClear`, `LightCollectEmitters`, `LightGridCount`, `LightGridAllocate`, `LightGridScatter`), `DirectReSTIR*` (`DirectInitialTemporal`, `DirectSpatial`, `DirectAtrous`) e `Rt*` (`RtTrace`, `RtAccumulate`, `RtDenoise`), respeitando `TELEMETRY_GFX_QUERY_COUNT`.
  - **Validação**: `cargo test --workspace --features tracy`, execução headless com `--full-teardown` (`0 VUIDs`, `untracked_frees = 0`) e inspeção de `gpu_zones_unwrapped.csv` via `extract_tracy_data.py` confirmando ausência de sobreposição artificial entre `LightGrid*` e `DrawMesh`.

- [x] **OPT-02 — Ativar `-O3` na compilação Slang e remover cópia por valor de `ChunkHeader` em `render.slang`**
  - **Depende de**: `OPT-01`
  - **Escopo**: atualizar `run.bat`, `run_tracy.bat`, `.agents/skills/vox-performance-analysis/scripts/run_perf_capture.ps1` e `crates/vox-engine/src/slang_linker.rs` para compilar shaders com `-O3` por padrão (mantendo opção explícita para `-g2 -O0`); substituir `ChunkHeader header = chunk_headers[slot]` por `read_block_identifier_fast` em `build_brick_mesh` e leitura direta de `chunk_headers[slot].flags` em `build_work_queue` (`src/assets/shaders/render.slang`).
  - **Validação**: `spirv-val --target-env vulkan1.4` em todos os `.spv` compilados, `cargo test -p vox-engine slang_linker -- --test-threads=1` e captura Tracy comparativa contra o baseline de `OPT-01`.

---

## Fase 2 — Two-Phase G-Buffer Direto

- [x] **OPT-03 — Unificar `depth_prepass` e `draw_mesh` em `draw_mesh_p1` e `draw_mesh_p2` gravando G-buffer direto**
  - **Depende de**: `OPT-02`
  - **Escopo**: criar pipelines `phase0` e `phase1` com `shade_voxel` e `depth_write = true` (`CompareOp::LESS`) para full, heavy e coarse em `crates/vox-engine/src/voxel_gpu_pipelines.rs` e `crates/vox-engine/src/voxel_gpu.rs` (removendo pipelines de prepass redundantes e `depth_prepass` em `render.slang`); atualizar `crates/vox-engine/src/render_graph_bridge.rs` para executar `draw_mesh_p1` (`CLEAR` G-buffer + depth) → `hiz_build_p1` → culling P2 → `draw_mesh_p2` (`LOAD` G-buffer + depth, `HIZ_P2_INDIRECT_X_WORD`) → `hiz_build_p2`, atualizando as tags de telemetria correspondentes.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/render.spv bin/heavy.spv bin/lod.spv`, `cargo build --bin vox --features tracy` e execução headless com `VK_LAYER_KHRONOS_validation` + `SYNCHRONIZATION_VALIDATION` (`0 VUIDs`).

- [x] **OPT-04 — Validar culling Hi-Z Two-Phase e ganho de geometria no Tracy**
  - **Depende de**: `OPT-03`
  - **Escopo**: estender/executar `tools/sim/hiz_sim.py` verificando equivalência de cobertura entre Fase 1 + Fase 2 no G-buffer direto; rodar captura Tracy headless e comparar tempos de `DrawMeshP1 + DrawMeshP2` contra `DepthPrepass + DrawMesh` da Fase 1.
  - **Validação**: `python tools/sim/hiz_sim.py`, `0 VUIDs`, `untracked_frees = 0` e redução mensurável (~45–50%) no tempo total de geometria.

---

## Fase 3 — Otimização dos Mesh Shaders Full e Coarse

- [x] **OPT-05 — Otimizar `build_brick_mesh` com cache de 7 words de solidez, skip de ar, `WavePrefixSum` e fast-path de cubo**
  - **Depende de**: `OPT-04`
  - **Escopo**: estender `tools/sim/render_sim.py` para cobrir cache de 7 words de solidez (`SOLID_WORD_BASE` do brick + 6 vizinhos) e fast-path de `TEMPLATE_FLAG_FULL_CUBE` preservando orçamento `256v/192t`; aplicar em `src/assets/shaders/render.slang` e `src/assets/shaders/lib/voxel_grid.slang` (incluindo skip de voxels vazios via `occupancy_word`, leitura compartilhada dos `material_plane_pool` words do brick e prefix sum via `WavePrefixSum`).
  - **Validação**: `python tools/sim/render_sim.py`, `spirv-val --target-env vulkan1.4 bin/render.spv`, teste visual/replay sem buracos em fronteiras de chunks e comparação Tracy de `DrawMeshP1`.

- [x] **OPT-06 — Adicionar backface culling por câmera e `CullModeFlags::BACK` no pipeline coarse**
  - **Depende de**: `OPT-04`
  - **Escopo**: validar orientação e visibilidade de face em `tools/sim/lod_coarse_sim.py`; adicionar teste `camera_sees_face` por plano em `build_coarse_region_mesh` (`src/assets/shaders/lod.slang`) e habilitar `vk::CullModeFlags::BACK` nos pipelines coarse em `crates/vox-engine/src/voxel_gpu_pipelines.rs`.
  - **Validação**: `python tools/sim/lod_coarse_sim.py`, `spirv-val --target-env vulkan1.4 bin/lod.spv`, execução headless (`0 VUIDs`) e verificação visual de que não há faces invertidas no anel coarse e na transição dither.

---

## Fase 4 — Otimização de RT GI, ReSTIR DI e Composite

- [x] **OPT-07 — Otimizar `rt.slang` com cache de chunk no DDA, checkerboard 1/2 res e histórico temporal correto**
  - **Depende de**: `OPT-04`
  - **Escopo**: cachear `(chunk_coordinate, slot)` no loop DDA de `trace_ray` (`src/assets/shaders/rt.slang`) e `trace_occluded` (`src/assets/shaders/lib/ray_intersection.slang`); implementar checkerboard 1/2 resolução em `rt_trace` (`((pixel.x ^ pixel.y ^ frame_index) & 1u)`) com reconstrução em `rt_accumulate`/`rt_denoise`; corrigir a comparação temporal em `rt_accumulate` e `try_temporal_reservoir_reuse` (`entity_light.slang`) para usar geometria do frame anterior em vez de `gbuffer0_image` do frame atual (com recurso ping-pong contabilizado na VRAM Tracy).
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/rt.spv bin/entity_light.spv`, `0 VUIDs`, `untracked_frees = 0` e redução mensurável em `RtTrace` / `VoxelRtGi` na captura Tracy.

- [x] **OPT-08 — Otimizar `DirectLightingReSTIR` e `voxel_ao` (`Composite`)**
  - **Depende de**: `OPT-07`
  - **Escopo**: adicionar early-out em `light_direct_initial_temporal`, `light_direct_spatial` e `atrous_filter_direct` (`src/assets/shaders/entity_light.slang`) quando `active_light_count == 0` (limpando saída apenas quando necessário ou pulando o dispatch via flag/estado), reduzir o filtro à-trous direto para cruz de 5 taps, e cachear `chunk_slot_at` em `voxel_ao` (`src/assets/shaders/lighting.slang`).
  - **Validação**: `python tools/sim/entity_light_sim.py`, `python tools/sim/ao_sim.py`, `spirv-val --target-env vulkan1.4 bin/entity_light.spv bin/render.spv` e redução mensurável em `DirectReSTIR*` e `Composite` no Tracy.

---

## Fase 5 — Worker CPU e Validação Final

- [x] **OPT-09 — Eliminar busy-spin de `coarse_lod_update` na `voxel_worker`**
  - **Depende de**: `OPT-01`
  - **Escopo**: ajustar o critério de continuação sem espera em `crates/vox-engine/src/voxel_worker.rs` e `CoarseLodManager::has_work` em `crates/vox-engine/src/voxel_lod.rs` para só girar imediatamente quando houver trabalho despachável (cursor ativo ou batch coarse livre), evitando chamadas ociosas a ~290 Hz enquanto a fila GPU coarse está saturada.
  - **Validação**: `cargo test -p vox-engine -- --test-threads=1` e captura Tracy confirmando queda expressiva em `counts` e `total_ms` de `coarse_lod_update` sem aumento de latência de carregamento coarse.

- [x] **OPT-10 — Validação final, captura Tracy comparativa e atualização da documentação**
  - **Depende de**: `OPT-05`, `OPT-06`, `OPT-08`, `OPT-09`
  - **Escopo**: executar `cargo test --workspace`, `cargo test --workspace --features tracy`, `python tests/e2e_vs34/run_e2e.py`, rodar captura Tracy headless (`run_perf_capture.ps1` + `extract_tracy_data.py`), salvar em `bin/debug/<version>/tracy/` e atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: 100% dos testes verdes com 0 warnings, `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`), `untracked_frees = 0` (`--full-teardown`) e relatório comparativo Tracy comprovando os ganhos.
