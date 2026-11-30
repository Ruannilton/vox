---
id: REF-VOXEL-RENDER
titulo: "Referência: voxel_render — gravação do CB do frame + pipeline mesh"
tipo: referencia
ultima_atualizacao: 2026-11-29
---

# Referência: `voxel_render` — gravação do CB do frame + pipeline mesh

Você chegou ao módulo que **escreve o command buffer gráfico de cada frame**. Se você veio de [[sistema-renderizacao]] (a narrativa principal — leia primeiro se ainda não leu), já sabe o *quê* a GPU executa: edições, relight, builders P1/P2 (full, coarse e heavy), `depth_prepass` em duas fases, pirâmide Hi-Z (`voxel_hiz.odin`), G-buffer MRT único e path tracing / composite. Este documento mostra o *como* no código Odin — cada comando que é gravado, em que ordem, com que barreiras e esperando o quê.

O módulo é `src/engine/voxel_render.odin` (package `engine`), apoiado pelos recursos Hi-Z em `src/engine/voxel_hiz.odin` (`voxel_hiz`). É chamado **duas vezes por frame** a partir de `main.odin`, além de `voxel_render_pipeline_create`, que roda uma única vez no init.

---

## Constante

| Símbolo | Valor | Papel |
| --- | --- | --- |
| `PUSH_CONSTANT_STAGES_GRAPHICS` | `{.MESH_EXT, .FRAGMENT}` | Estágios dos push constants na pipeline gráfica (o compute usa só `.COMPUTE`). Deve espelhar os `push_constant` de [[ref-shaders|render.slang]]. |

Se "push constants" é termo novo: são um bloco pequeno de dados (aqui, 92 bytes) que a CPU grava direto no command buffer com um único comando, sem precisar de buffer nem descriptor — o caminho mais rápido de passar dados por frame (matriz VP, posição da câmera, offsets do ring). Veremos o comando exato (`CmdPushConstants`) mais abaixo.

---

## Quando roda (frame N, na main)

Ambas as procedures de gravação são chamadas dentro da zona `render_record` de `main.odin`, e a ordem importa — memorize a linha do tempo:

1. `BeginCommandBuffer`.
2. **`voxel_render_prepare(cmd, camera.position, visible_count, coarse_visible_count, frame_index, edit_job_count, light_job_count)`** — atualiza `HiZGlobals`, reseta buffers de rejeitados/filas, aplica edições E1 e relight e grava os builders Fase 1 (`full`, `coarse`, `heavy`).
3. **`voxel_render_record(cmd, camera.position, visible_count, coarse_visible_count, frame_index, swapchain_frame)`** — gerencia internamente os render passes dinâmicos de `depth_prepass` Fase 1, build da pirâmide Hi-Z P1 (`voxel_hiz_build_pyramid`), dispatches indiretos Fase 2 + `depth_prepass_p2`, rebuild Hi-Z P2 (`hiz_build_p2`), o **único** G-buffer MRT pass (`shade_voxel`) e o pipeline RT/composite (`voxel_rt_record_composite`).
4. Passe da UI (`ui_hud`) + barreira da swapchain para `PRESENT_SRC_KHR`, submit.

**Sincronização de entrada** (feita por quem chama, fora deste módulo, mas é contrato de entendimento): o submit gráfico espera `computeTimelineSemaphore` (e `coarse_lod.timeline_semaphore`) com `stageMask = {.COMPUTE_SHADER, .MESH_SHADER_EXT}`. Em termos de tutorial: *antes de gravar qualquer coisa, a main garante que a fila de compute já terminou os lotes de geração/pack daquele mundo*. Depois, o submit sinaliza a `timelineSemaphore` gráfica no valor do frame — é o que a worker usa para saber que o ring de `frames_in_flight` pode ser reescrito. Detalhes em [[sistema-renderizacao]] e [[sistema-streaming-mundo]].

`voxel_render_pipeline_create` é a exceção já anunciada: roda **uma vez** no init, como último passo dos pipelines dentro de `voxel_gpu_init` ([[ref-voxel-gpu]]).

---

## `voxel_render_pipeline_create` — pipelines de pre-pass (P1/P2) e G-buffer MRT

Cria 9 pipelines gráficos (destruídos em `voxel_gpu_destroy`):
- **Full (`render.slang`):** `mesh_prepass_pipeline` (`build_brick_mesh` + `depth_prepass`), `mesh_prepass_p2_pipeline` (mesmos estágios com specialization constant `constantID = 0` = `1` para `MESH_PASS_PHASE`), `mesh_pipeline` (`build_brick_mesh` + `shade_voxel`).
- **Heavy (`heavy.slang`):** `heavy_mesh_prepass_pipeline`, `heavy_mesh_prepass_p2_pipeline` (`MESH_PASS_PHASE = 1`) e `heavy_mesh_pipeline`.
- **Coarse LOD (`lod.slang`):** `coarse_mesh_prepass_pipeline`, `coarse_mesh_prepass_p2_pipeline` (`MESH_PASS_PHASE = 1`) e `coarse_mesh_pipeline`.

Configuração comum (dynamic rendering):
- **Dynamic rendering**: os pre-passes têm `colorAttachmentCount = 0` e `depthAttachmentFormat = app.depthBuffer.format`; os passes principais escrevem 3 color attachments do G-buffer (`RT_GBUFFER0_FORMAT`, `RT_GBUFFER1_FORMAT`, `RT_GBUFFER2_FORMAT`).
- **Rasterização**: `polygonMode = FILL`, `cullMode = {}` (**NONE**) — o culling por face é por tags no mesh shader (`compute_visible_face_mask`), não por winding (regra 5 do AGENTS.md: nunca assumir culling direcional). `lineWidth = 1.0`.
- **Multisample**: 1 amostra.
- **Depth**: pre-passes usam `depthTestEnable = true`, `depthWriteEnable = true`, `depthCompareOp = .LESS`; passes G-buffer usam `depthTestEnable = true`, `depthWriteEnable = false`, `depthCompareOp = .LESS_OR_EQUAL` (sobre o depth já preenchido pela Fase 1 + Fase 2).
- **Blend**: sem color blend nos pre-passes; write-mask RGBA sem blending no G-buffer (alpha-test nos fragmentos `depth_prepass` e `shade_voxel`).
- **Dynamic states**: viewport e scissor — setados por frame em `voxel_render_record`.
- **Layout**: `app.graphicsPipelineLayout` (Sets 0, 1, 2 e 3; push constants `PUSH_CONSTANTS_SIZE = 92`).

---

## `voxel_render_prepare` — HiZGlobals → reset → edições/relight → builders Fase 1

Esta procedure roda **fora** do render pass e prepara todas as filas do frame:

### 1. Validade do Hi-Z, UBO dinâmico e bindings (Set 0 + Set 1 + Set 2)

- Calcula `hiz_valid`: zera quando `!config.occlusion_hiz` ou quando o deslocamento da câmera excede `RT_CAMERA_CUT_DISTANCE_SQUARED`.
- Chama `voxel_hiz_update_globals(frame_index, hiz_active)` (escreve `HiZGlobals` 128 B no slot `frame_index % frames_in_flight`) e emite o plot Tracy `hiz_valid` (`1` ou `0`).
- **Early-out**: `visible_count == 0 && coarse_visible_count == 0 && edit_job_count == 0 && light_job_count == 0` → retorna sem gravar comandos GPU.
- Faz bind dos 4 descriptor sets (`voxel_gpu.descriptor_set`, `voxel_gpu.descriptor_set_rt`, `voxel_hiz.descriptor_set`, `voxel_entity_light.descriptor_set`) com 4 dynamic offsets (`target_highlight`, `light_globals`, `rt_globals`, `hiz_globals`) no `computePipelineLayout` + `CmdPushConstants` (92 B).
- Garante a transição inicial da pirâmide Hi-Z (`UNDEFINED` → `SHADER_READ_ONLY_OPTIMAL`) quando `!voxel_hiz.pyramid_layout_ready`.
- Zera as 8 words de estado (`HIZ_REJECTED_STATE_WORDS * 4 = 32 B`) do slot do frame nos **6 buffers de rejeitados** (`rejected_full_chunks`, `rejected_full_bricks`, `rejected_coarse_chunks`, `rejected_coarse_regions`, `rejected_heavy_chunks`, `rejected_heavy_items`) via `CmdFillBuffer` + barreira `CLEAR/TRANSFER_WRITE → COMPUTE_SHADER/{READ,WRITE}`.

### 2. Edições pendentes (E1) e Relight (VS-23)

- Se `edit_job_count > 0`: zone `apply_edits_record` / GPU `apply_edits` (timestamps 2→3), `edit_pipeline` + `CmdDispatch(edit_job_count, 1, 1)` + barreira compute→compute (`MemoryBarrier2`).
- Se `light_job_count > 0`: zone `light.relight_record` / GPU `light_relight` (`light_seed` + 15× `light_propagate`) sobre `light_jobs` e `light_pool`, restaurando os push constants padrão em seguida.

### 3. Builders Fase 1 (Coarse LOD, Full e Heavy)

- **Coarse LOD** (se `coarse_visible_count > 0`): zera `coarse_work_queue` (8 words de estado), roda `coarse_build_queue_pipeline` (`lod_builder_record` / `lod_build_work_queue`) e `coarse_finalize_queue_pipeline` (`lod_finalize_record` / `lod_finalize_work_queue`) + barreiras.
- **Full** (se `visible_count > 0`): zera `work_queue` (8 words), roda `build_work_queue_pipeline` (`builder_record` / `build_work_queue`, timestamps 4→5) e `finalize_work_queue_pipeline` (`finalize_record` / `finalize_work_queue`, timestamps 6→7) + barreiras.
- **Heavy** (se `visible_count > 0`): zera `heavy_queue_state`, roda `build_heavy_queue_pipeline` (`heavy_builder_record` / `build_heavy_queue`) e `finalize_heavy_queue_pipeline` (`heavy_finalize_record` / `finalize_heavy_queue`) + barreiras.

Cada builder Fase 1 grava os sobreviventes em `[0 .. phase1_count)` e os candidatos rejeitados por Hi-Z nos respectivos buffers do Set 2 (`hiz_rejected_*`), com o comando indireto dos rejeitados preparado pelo `finalize_*` correspondente.

---

## `voxel_render_record` — Two-Phase Depth Pre-pass → Pirâmide Hi-Z → G-buffer único → RT/Composite

Early-out: se `visible_count == 0 && coarse_visible_count == 0`, marca `voxel_hiz.hiz_valid = false` e retorna.

1. **Setup comum**: seta viewport/scissor dinâmicos, faz bind dos 3 sets (`graphicsPipelineLayout`, 4 offsets dinâmicos) e grava `VoxelPushConstants` (`PUSH_CONSTANT_STAGES_GRAPHICS`).
2. **`depth_prepass` Fase 1** (timestamps pool início em 8, `CmdBeginRendering` sem color attachments, `depth` com `loadOp = .CLEAR` `1.0`, `storeOp = .STORE`, zone GPU `depth_prepass`):
   - `mesh_prepass_pipeline` (`mesh_prepass`) lendo `work_queue` (`WORK_QUEUE_INDIRECT_X_WORD`).
   - `heavy_mesh_prepass_pipeline` (`heavy_mesh_prepass`) lendo `heavy_queue_state`.
   - `coarse_mesh_prepass_pipeline` (`coarse_mesh_prepass`) lendo `coarse_work_queue`.
3. **Pirâmide Hi-Z P1**: transiciona `app.depthBuffer` (`DEPTH_ATTACHMENT_OPTIMAL` → `SHADER_READ_ONLY_OPTIMAL`) e, se `config.occlusion_hiz`, executa `voxel_hiz_build_pyramid(cmd, frame_index, "hiz_build_p1")` (`hiz_build_mip0` + `hiz_downsample` por mip com barreiras `GENERAL`→`GENERAL`, finalizando em `SHADER_READ_ONLY_OPTIMAL`).
4. **Fase 2 (somente quando `hiz_active == true`)**:
   - Barreira nos 6 buffers `hiz_rejected_*` + filas principais (`work_queue`, `coarse_work_queue`, `heavy_queue_state`, `heavy_queue_items`).
   - **Builders P2 indiretos (`vkCmdDispatchIndirect` sobre `HIZ_REJECTED_INDIRECT_X_WORD`)**:
     - Full (`build_work_queue_p2_record` / GPU `build_work_queue_p2`): `build_work_queue_p2_chunks_pipeline` → `build_work_queue_p2_bricks_pipeline` → `finalize_work_queue_p2_pipeline`.
     - Coarse (`lod_build_work_queue_p2_record` / GPU `lod_build_work_queue_p2`): `coarse_build_queue_p2_chunks_pipeline` → `coarse_build_queue_p2_regions_pipeline` → `coarse_finalize_queue_p2_pipeline`.
     - Heavy (`build_heavy_queue_p2_record` / GPU `build_heavy_queue_p2`): `build_heavy_queue_p2_chunks_pipeline` → `build_heavy_queue_p2_items_pipeline` → `finalize_heavy_queue_p2_pipeline`.
     - Cada `finalize_*_p2` escreve a contagem incremental `phase2_count` em `HIZ_P2_INDIRECT_X_WORD` (word 5) e atualiza `WORK_QUEUE_INDIRECT_X_WORD` (word 2) com `total_count`.
   - **`depth_prepass_p2`**: transiciona `app.depthBuffer` → `DEPTH_ATTACHMENT_OPTIMAL`, abre `CmdBeginRendering` (`loadOp = .LOAD`, `storeOp = .STORE`, zone CPU `depth_prepass_p2_record` / GPU `depth_prepass_p2`) e emite `CmdDrawMeshTasksIndirectEXT` em `HIZ_P2_INDIRECT_X_WORD` usando `mesh_prepass_p2_pipeline`, `heavy_mesh_prepass_p2_pipeline` e `coarse_mesh_prepass_p2_pipeline` (`MESH_PASS_PHASE = 1`, que soma `phase1_count` ao `SV_GroupID`).
   - **Pirâmide Hi-Z P2**: transiciona `app.depthBuffer` → `SHADER_READ_ONLY_OPTIMAL` e chama `voxel_hiz_build_pyramid(cmd, frame_index, "hiz_build_p2")` para o frame N+1.
5. **G-buffer MRT único (`render_pass`)**:
   - Transiciona `app.depthBuffer` (`SHADER_READ_ONLY_OPTIMAL` → `DEPTH_READ_ONLY_OPTIMAL`) e `gbuffer0..2` (`UNDEFINED` → `COLOR_ATTACHMENT_OPTIMAL`, `loadOp = .CLEAR`).
   - Abre `CmdBeginRendering` com 3 color attachments + depth read-only (`loadOp = .LOAD`, `storeOp = .DONT_CARE`) e emite **um único draw indireto por fila** sobre `WORK_QUEUE_INDIRECT_X_WORD` (`[0 .. total_count)`): `mesh_pipeline` (`mesh_draw`), `heavy_mesh_pipeline` (`heavy_mesh_draw`) dentro de `draw_mesh`/`mesh_draw_record`, e `coarse_mesh_pipeline` (`lod_draw_mesh`/`lod_draw_record`). Fecha timestamp 9.
6. **Iluminação unificada + RT/Composite**: atualiza `voxel_hiz.previous_view_projection = vp`, `voxel_hiz.previous_camera_position = camera_position`, `voxel_hiz.hiz_valid = config.occlusion_hiz`, e chama `voxel_rt_record_composite(...)`, que dispara `voxel_entity_light_record` (coleta por `chunk_emitter_masks` + `dynamic_entity_lights`, Light Grid 3D, ReSTIR DI + à-trous ou fallback Top-K) imediatamente antes de `rt_trace` (NEE) e `composite` (com rebind dos 4 sets e `CmdPushConstants` no `graphicsPipelineLayout`).

---

## Helpers privados

- `heavy_state_offset_for(frame_index)` — offset em bytes da fatia do frame em `heavy_queue_state`.
- `transition_depth_buffer(...)` / `buffer_barrier(...)` — auxiliares de `vk.CmdPipelineBarrier2` para transições do `depthBuffer` e barreiras de fila entre dispatches.

---

## Tabela rápida — telemetria e Tracy por passagem (VS-05 / VS-16 / VS-30)

| Passagem | Label | Timestamps (gfx pool) | Zone CPU | Zone GPU (`graphics`) |
| --- | --- | --- | --- | --- |
| Edições | `apply_voxel_edits` | 2 → 3 | `apply_edits_record` | `apply_edits` |
| Relight | `light_relight` | — | `light.relight_record` | `light_relight` (`light_seed`, `light_propagate`) |
| Builder Coarse P1 | `lod_build_work_queue` | — | `lod_builder_record` | `lod_build_work_queue` |
| Finalize Coarse P1 | `lod_finalize_work_queue` | — | `lod_finalize_record` | `lod_finalize_work_queue` |
| Builder Full P1 | `build_work_queue` | 4 → 5 | `builder_record` | `build_work_queue` |
| Finalize Full P1 | `finalize_work_queue` | 6 → 7 | `finalize_record` | `finalize_work_queue` |
| Builder Heavy P1 | `build_heavy_queue` | — | `heavy_builder_record` | `build_heavy_queue` |
| Finalize Heavy P1 | `finalize_heavy_queue` | — | `heavy_finalize_record` | `finalize_heavy_queue` |
| Depth Pre-pass P1 | `depth_prepass` | 8 (início) | — | `depth_prepass` (`mesh_prepass`, `heavy_mesh_prepass`, `coarse_mesh_prepass`) |
| Pirâmide Hi-Z P1 | `hiz_build_p1` | — | `hiz_build_p1` | `hiz_build_p1` |
| Builder Full P2 | `build_work_queue_p2` | — | `build_work_queue_p2_record` | `build_work_queue_p2` |
| Builder Coarse P2 | `lod_build_work_queue_p2` | — | `lod_build_work_queue_p2_record` | `lod_build_work_queue_p2` |
| Builder Heavy P2 | `build_heavy_queue_p2` | — | `build_heavy_queue_p2_record` | `build_heavy_queue_p2` |
| Depth Pre-pass P2 | `depth_prepass_p2` | — | `depth_prepass_p2_record` | `depth_prepass_p2` |
| Pirâmide Hi-Z P2 | `hiz_build_p2` | — | `hiz_build_p2` | `hiz_build_p2` |
| G-buffer MRT | `render_pass` | 9 (fim) | `mesh_draw_record` / `lod_draw_record` | `draw_mesh` (`mesh_draw`, `heavy_mesh_draw`) / `lod_draw_mesh` |

Plot emitido em `voxel_render_prepare`: `hiz_valid` (`0` ou `1`). (Fechamento do frame com timestamp 0 e total em `main.odin`; passagens da fila de compute — `generate`, `pack`, `lod_generate` — são gravadas pela worker.)

---

## Vizinhos

- [[ref-voxel-gpu]] — pipelines, filas (`work_queue`, `coarse_work_queue`, `heavy_queue_*`) e buffers principais; `src/engine/voxel_hiz.odin` (`voxel_hiz`, `HiZGlobals`, pirâmide `R32_SFLOAT` e buffers `hiz_rejected_*`).
- [[ref-shaders]] — `render.slang`, `lod.slang`, `heavy.slang`, `hiz.slang` e `common.slang` (Set 2 e `aabb_occluded_by_hiz`).
- [[ref-engine]] — `app` (`hizDescriptorSetLayout`, `device_sampler_filter_minmax_supported`, `depthBuffer`), `VoxelPushConstants`, `PUSH_CONSTANTS_SIZE`.
- [[ref-voxel-types]] — `WORK_QUEUE_STATE_WORDS`, `WORK_QUEUE_INDIRECT_X_WORD`, `VisibleChunk`.
- Specs: [[VS-02-task-mesh-templates|VS-02]], [[VS-06-culling-frustum|VS-06]], [[VS-20-gameplay-selecao-construcao-pulo|VS-20]], [[VS-21-texturas-nearest-flip-stb-faces|VS-21]], [[VS-24-path-tracing-gi|VS-24]], [[VS-27-lod-renderizacao-voxels|VS-27]], [[VS-30-oclusao-hiz|VS-30]] + [[ADR-HIZ1-oclusao-hiz-two-phase|ADR-HIZ1]], [[VS-05-telemetria-profiling|VS-05]].
- Narrativa: [[sistema-renderizacao]] (por que existe e como se coordena), [[visao-geral]] (pipeline de um frame).
