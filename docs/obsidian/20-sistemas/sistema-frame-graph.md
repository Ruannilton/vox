---
id: DOC-SYS-FRAME-GRAPH
titulo: Sistema de Frame Graph (Render Graph)
tipo: docs
ultima_atualizacao: 2026-12-02
---

# Sistema de Frame Graph (Render Graph)

O **Frame Graph** (`src/framegraph/`) substitui a gravação imperativa e barreiras manuais do frame por um grafo acíclico dirigido (DAG) declarado a cada frame pela ponte da engine (`src/engine/render_graph_bridge.odin`) e compilado em tempo linear antes da submissão Vulkan.

Decisões arquiteturais registradas em [[ADR-RG1-arquitetura-frame-graph|ADR-RG1]] e especificadas em [[VS-32-arquitetura-render-graph|VS-32]].

## 1. Pacote desacoplado (`src/framegraph/`)

O pacote `framegraph` não importa `engine` nem `vendor:glfw`:
- `types.odin`: handles `u32` (`Resource_Handle`, `Pass_Handle`), `Resource_Usage`, `Render_Pass_Node`, `Transient_Resource_Pool` e `Frame_Graph`.
- `builder.odin`: alocação em `context.temp_allocator`, importação de recursos persistentes (`frame_graph_import_buffer`/`image`), declaração de alvos transientes (`frame_graph_create_buffer`/`image`), passes compute/transfer (`frame_graph_add_pass`) e passes gráficos Dynamic Rendering (`frame_graph_add_graphics_pass`, `frame_graph_attach_color`/`depth`), com versionamento SSA (`v+1` preservando `physical_id`).
- `compiler.odin`: ordenação topológica DFS pós-ordem reversa a partir de `backbuffer_target` e passes com `has_side_effects`, Pass Culling automático de passes inalcançáveis (ex.: GI ou Hi-Z desligados), partição `.Graphics` vs `.Async_Compute`, e cálculo de lifetimes `[first_pass, last_pass]`.
- `barriers.odin`: tradução `usage_to_sync_state`, rastreamento de `pending_write_sync` e `synced_readers_stage` por `physical_id`, elisão de RAR sem mudança de layout, inferência de `LOAD` vs `CLEAR` em attachments, sincronização inter-frame e de troca de dono aliased (`oldLayout = .UNDEFINED`).
- `executor.odin`: gravação em ordem topológica com `vkCmdPipelineBarrier2` agrupada por passe, `vkCmdBeginRendering`/`EndRendering`, `viewport`/`scissor`, hooks Tracy/`VS-05` e execução dividida `frame_graph_find_first_cross_queue_consumer_index` / `frame_graph_execute_graphics_range`.
- `transient_pool.odin`: pool único compartilhado entre frames (modelo Frostbite/Granite) com `vma.AllocateMemory` (`.CAN_ALIAS`, `.DEVICE_LOCAL`), blocos separados por `kind` (`Buffer`/`Image`) e `is_depth`, cache estável por hash de descritor invalidado apenas em resize/sobreposição e callbacks de paridade VRAM (`VS-28`).
- `vulkan14.odin`: utilitários Vulkan 1.4 (`frame_graph_get_buffer_address` e `frame_graph_push_descriptors`) usados pelos passes de mundo, Hi-Z, iluminação e RT/composite.

## 2. Integração na Engine, Vulkan 1.4 e Multi-Fila

- `src/engine/gpu_queues.odin`: `GpuQueueManager` thread-safe com mutex por fila e `gpu_queue_submit2` / `gpu_queue_present` / `gpu_device_wait_idle`.
- `src/engine/frame_submit.odin`: encapsula `render_graph_submit_frame` (submissão Async Compute + Graphics split/non-split) e `tracing_plot_wait_timeline`, removendo boilerplate `vendor:vulkan` de `src/main.odin`.
- `src/engine/render_graph_bridge.odin`: declara os passes de mundo (`render_graph_passes_world.odin`, `render_graph_passes_culling.odin`, `render_graph_passes_raster.odin`), iluminação (`render_graph_passes_light.odin`), RT/composite (`render_graph_passes_rt.odin`) e UI (`render_graph_passes_ui.odin`), mantendo os alvos transientes no `render_graph_transient_pool` (com `hiz_rejected_*` dimensionados em 1×, economizando **32,14 MiB** de VRAM transiente: `102,04 → 69,89 MiB` não-aliased e `98,13 → 65,99 MiB` aliased na captura `VS-32_vulkan14_cleanup.tracy`).
- **Contrato Vulkan 1.4 (2 Sets + BDA + `shaderInt64`)**:
  - **Set 0** (`DESCRIPTOR_SET_BINDING_COUNT = 46`): buffers e texturas persistentes do mundo (incluindo `sparse_*` nos bindings `42..45`).
  - **Set 1** (`framePushDescriptorSetLayout`, `VK_DESCRIPTOR_SET_LAYOUT_CREATE_PUSH_DESCRIPTOR_BIT`, 12 bindings `0..11`): imagens transientes/histórico, `hiz_pyramid_sampled` e UBOs `rt_globals` (192 B, com 8 endereços BDA de `entity_light_*`) e `hiz_globals` (160 B, com 6 endereços BDA de `hiz_rejected_*`), eliminando `sync_transient_handles()`, `gpu_device_wait_idle()` por geração e pools estáticos de RT/Hi-Z/Entity Light.
  - **`hizPipelineLayout`**: layout standalone para `hiz.slang` com 3 Push Descriptors (binding 0 `depth_buffer_sampled`, binding 1 `hiz_src_mip`, binding 2 `hiz_dst_mip`) e 16 B de push constants.
- **Async Compute (`RG-16`)**: quando há fila dedicada de compute e `edit_job_count == 0` (e `--no-async-compute` não foi passado), os passes de construção do Light Grid (`entity_light_clear`, `light_collect_emitters`, `light_grid_count`/`allocate`/`scatter`) rodam em `.Async_Compute` sobrepondo-se a `depth_prepass`/`gbuffer_mrt` em `.Graphics`, sincronizados por `asyncFrameTimelineSemaphore` e buffers `.CONCURRENT`.
