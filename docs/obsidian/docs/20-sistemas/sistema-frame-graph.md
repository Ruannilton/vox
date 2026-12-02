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
- `vulkan14.odin`: camada extensível opt-in (`frame_graph_get_buffer_address` e `frame_graph_push_descriptors`) preservando intactos os 14 shaders Slang e Sets 0..3.

## 2. Integração na Engine e Multi-Fila

- `src/engine/gpu_queues.odin`: `GpuQueueManager` thread-safe com mutex por fila e `gpu_queue_submit2` / `gpu_queue_present` / `gpu_device_wait_idle`.
- `src/engine/render_graph_bridge.odin`: declara os ~26 passes de mundo (`render_graph_passes_world.odin`), iluminação (`render_graph_passes_light.odin`), RT/composite (`render_graph_passes_rt.odin`) e UI (`render_graph_passes_ui.odin`), mantendo os 18 alvos transientes no `render_graph_transient_pool`.
- **Async Compute (`RG-16`)**: quando há fila dedicada de compute e `edit_job_count == 0` (e `--no-async-compute` não foi passado), os passes de construção do Light Grid (`entity_light_clear`, `light_collect_emitters`, `light_grid_count`/`allocate`/`scatter`) rodam em `.Async_Compute` sobrepondo-se a `depth_prepass`/`gbuffer_mrt` em `.Graphics`, sincronizados por `asyncFrameTimelineSemaphore` e buffers `.CONCURRENT`.
