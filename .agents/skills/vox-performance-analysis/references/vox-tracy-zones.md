# Referência Tracy do Vox Engine

Mapa de instrumentação CPU, GPU, plots e locks do motor (`src/main.odin`, `src/engine/*.odin`) para uso conjunto com a skill `tracy-profiling`.

## 1. Zonas CPU

### Thread `main`
- **Loop principal (`src/main.odin`)**:
  - `frame`: corpo completo do frame (delimitado por `FrameMark()` ao final).
  - `events_drain`: alimentação de replay (`replay_cursor`) e drenagem de eventos (`drain`).
  - `engine_update`: `Update()`, serviço de telemetria, `player_update`, `player_track_jump_apex`, `player_sync_camera`, `gameplay_update`, `gameplay_target_update`, `voxel_engine_request_frame`.
  - `frame_wait`: engloba `wait_timeline`, `acquire_image`, `publish_visible` (`wait_published_lock`, `copy_published_ring`, `light.globals_update`), `ui_hud` (`ui_begin`, `ui_hud_build`, `ui_end_translate`) e `edit_flush`.
  - `render_record`: gravação do command buffer gráfico (`apply_edits_record`, `light.relight_record`, `barriers_record`, `lod_barriers_record`, `lod_builder_record`, `lod_finalize_record`, `builder_record`, `finalize_record`, `heavy_builder_record`, `heavy_finalize_record`, `hiz_build_p1`, `build_work_queue_p2_record`, `lod_build_work_queue_p2_record`, `build_heavy_queue_p2_record`, `depth_prepass_p2_record`, `hiz_build_p2`, `mesh_draw_record`, `lod_draw_record`, `light_collect_emitters_record`, `light_grid_build_record`, `light_direct_restir_record`, `light_direct_denoise_record`, `rt_trace_record`, `rt_accumulate_record`, `rt_denoise_record`, `composite_record`, `ui_render_record`).
  - `gfx_queue_submit`: `vkQueueSubmit2` da fila gráfica.
  - `present`: `engine.Present()`.
- **Startup e gameplay/física na main**:
  - `biomes_load` (ocorre antes de `TracingStartup()`, no-op quando `TRACY_DELAYED_INIT` está ativo), `assets_texture_decode`, `assets_texture_mip_generate` (`src/engine/texture_mips.odin`), `assets_texture_mip_upload` (`src/engine/voxel_gpu.odin`).
  - `gameplay_target_update` (chama `physics_raycast`), `gameplay_place_block`, `gameplay_remove_block`, `gameplay_jump`.

### Thread `voxel_worker`
- `worker_iteration`: iteração do worker de streaming.
  - `service_completions`: coleta resultados de compute concluídos e libera slots de ring.
  - `streaming_slice`: seleção/enfileiramento de chunks full dentro do orçamento por fatia.
  - `mirror_service`: sincronização de páginas do mirror CPU-side.
  - `claim_batch`: reserva de lote de tasks sob `queue_mutex`.
  - `wait_batch_slot`: espera de slot de compute (`tracing_gpu_collect_compute()`, `wait_compute_timeline`).
  - `submit_batch`: `build_jobs` + submit do lote compute (`generate` / `pack`).
  - `lod_completion`, `lod_streaming`, `lod_claim_batch`, `lod_wait_batch_slot`, `lod_publish`, `wait_coarse_timeline`.
  - `light.grid_recenter`, `light.jobs_build`.
  - `publish_world`: engloba `publish_full`, `publish_coarse`, `publish_light`.

### Thread `physics`
- `physics_tick`: passo da thread dedicada de física (`physics_body_step`, `physics_ground_probe`, `physics_fastpath_scan`, `physics_freeze`).

## 2. Zonas GPU (`src/engine/tracing_gpu.odin`)

Ambos os contextos são calibrados via `vkCmdWriteTimestamp2` + `GpuNewContext` (`timestampPeriod`) e ressincronizados a cada `60` coletas (`TRACING_GPU_SYNC_INTERVAL`), com query pool de `4096` slots por fila. Sob pressão do ring (`TRACING_GPU_RING_MARGIN = 64`), novas zonas são omitidas com warning único.

- **Contexto 0 (`graphics`)**:
  - `apply_edits`
  - `light_relight` (agregando `light_seed` e `light_propagate`)
  - `lod_build_work_queue`, `lod_finalize_work_queue`
  - `build_work_queue`, `finalize_work_queue`
  - `build_heavy_queue`, `finalize_heavy_queue`
  - `depth_prepass` (`mesh_prepass`, `heavy_mesh_prepass`, `coarse_mesh_prepass`)
  - `hiz_build_p1` (`voxel_hiz.odin`)
  - `build_work_queue_p2`, `lod_build_work_queue_p2`, `build_heavy_queue_p2`
  - `depth_prepass_p2`
  - `hiz_build_p2` (`voxel_hiz.odin`)
  - `draw_mesh` (`mesh_draw`, `heavy_mesh_draw`)
  - `lod_draw_mesh`
  - `light_collect_emitters`, `light_grid_build`, `light_direct_restir`, `light_direct_denoise` (`voxel_entity_light.odin`)
  - `rt_trace`, `rt_accumulate`, `rt_denoise` (`rt_denoise_pass0`, `rt_denoise_pass1`, `rt_denoise_pass2`), `composite`
  - `ui_pass`
- **Contexto 1 (`compute`)**:
  - `generate`, `pack` (`voxel_worker.odin`)
  - `lod_generate` (`voxel_lod.odin`)
- **Contexto 2 (`async_compute`, `src/engine/render_graph_bridge.odin`)**:
  - `entity_light_clear`, `light_collect_emitters`, `light_grid_count`, `light_grid_allocate`, `light_grid_scatter` (quando `async_frame_graph_enabled` e `edit_job_count == 0`).

## 3. Plots Tracy (`PlotInt` e `PlotConfig`)

Todos os plots são emitidos apenas quando `TracingIsConnected()` é verdadeiro:

- **Memória RAM e VRAM (`src/engine/tracing_memory.odin`, 1×/frame via `tracing_memory_plot_frame`)**:
  - `.Memory`: `RAM/odin_heap`, `RAM/process_working_set`, `RAM/process_private` (amostrados via `GetProcessMemoryInfo` a cada 250 ms), `VRAM/vma_allocations`, `VRAM/vma_blocks`, `VRAM/device_local_used`, `VRAM/device_local_budget` (via `vma.GetHeapBudgets` no heap `DEVICE_LOCAL`)
  - `.Number`: `RAM/odin_alloc_count`, `VRAM/vma_allocation_count`, `VRAM/vma_block_count`
- **Frame / Fila Gráfica (`src/main.odin`, `src/engine/engine.odin`, `src/engine/render_graph_bridge.odin`)**:
  - `wait_timeline_us`, `wait_timeline_delta`, `in_flight_frames`, `gfx_wait_compute_pending`
  - `visible_chunks`, `work_items`, `empty_chunks`
  - `fg_compile_us`, `fg_passes_total`, `fg_passes_culled`, `fg_barriers_count`, `fg_aliased_vram_saved_bytes`, `fg_transient_blocks`, `fg_transient_aliased_bytes`, `fg_transient_unaliased_bytes`
- **Worker / Streaming Full & Mirror (`voxel_worker.odin`, `voxel_engine.odin`)**:
  - `full_pending_tasks`, `full_oldest_task_ms`, `full_export_pending`, `full_batches_in_flight`, `full_queue_depth`, `full_batches_submitted`
  - `ram_mirror_pages_live`
  - `wait_published_lock_us`, `wait_compute_timeline_delta`, `wait_compute_timeline_us`
- **LOD Coarse (`voxel_lod.odin`)**:
  - `lod_chunks_cached`, `lod_chunks_generating`, `lod_pending_tasks`, `coarse_pending_tasks`, `coarse_oldest_task_ms`, `lod_slots_free`, `lod_stale_completions`, `lod_queue_depth`, `coarse_batches_submitted`, `lod_transitions_active`, `lod_stale_edits`, `wait_coarse_timeline_delta`, `wait_coarse_timeline_us`
- **Iluminação, RT e Oclusão Hi-Z (`voxel_light.odin`, `voxel_entity_light.odin`, `voxel_rt.odin`, `voxel_render.odin`)**:
  - `light_jobs_pending`, `light_jobs_selected`, `light_jobs_near`, `light_jobs_far`, `light_active_instances`, `light_dynamic_entities`, `light_instances_overflow`, `light_grid_nonempty_cells`, `gi_history_valid`, `hiz_valid`
- **Física e UI (`physics.odin`, `ui_hud.odin`)**:
  - `physics_steps`, `physics_bodies`, `physics_contacts`, `physics_voxel_queries`, `physics_pending_requests`
  - `ui_elements`, `ui_draw_calls`, `ui_overflow`

## 4. Pools de Memória Tracy (`src/engine/tracing_memory.odin`)

Controlados pelas flags `TRACY_MEMORY_ENABLE` (padrão `TRACY_ENABLE`) e `TRACY_MEMORY_CALLSTACK` (padrão `tracy.TRACY_CALLSTACK` quando `TRACY_ENABLE` é `true`, senão `0`), com tabelas-sombra thread-safe (`MemoryShadowPool` em `TracingMemoryRegistry`) e flush automático em `tracing_memory_on_startup()`:

- **Pool padrão (sem nome — RAM)**: intercepta `context.allocator` via `tracing_memory_init` / `tracing_allocator_proc` (`.Alloc`, `.Alloc_Non_Zeroed`, `.Free`, `.Resize`, `.Resize_Non_Zeroed`).
- **`"VRAM"` (`TRACY_POOL_VRAM`)**: alocações lógicas VMA com tamanho alinhado real (`vma.AllocationInfo.size`) via `tracing_vram_alloc` / `tracing_vram_free`, cobrindo `engine` e `src/ui/backend.odin`.
- **`"VRAM_Blocks"` (`TRACY_POOL_VRAM_BLOCKS`)**: blocos físicos `vk.DeviceMemory` rastreados via `vma.DeviceMemoryCallbacks` (`tracing_vma_device_memory_callbacks_ptr`).

## 5. Locks Instrumentados (`src/engine/tracing.odin`)

- `queue_mutex` (`voxel_engine.odin`)
- `results_mutex` (`telemetry.odin`)
- `frame_mutex` (`voxel_engine.odin`)
- `command_mutex` (`physics.odin`)
- `mirror_mutex` (`voxel_mirror.odin`)
- `edit_mutex` (`voxel_edit.odin`)

## 6. Guia Rápido de Diagnóstico no Vox Engine

1. **Stall em `wait_timeline` (`wait_timeline_us` alto)**:
   - Se `in_flight_frames` está no teto (`frames_in_flight` de `vox_profiling.ini`, padrão `2`), a GPU gráfica está saturada — inspecione `draw_mesh`, `lod_draw_mesh`, `rt_trace`, `rt_denoise` e `light_relight`.
   - Se `gfx_wait_compute_pending > 0` é alto, a thread gráfica está esperando publicação/compute (`generate`, `pack`, `lod_generate`).
2. **Gargalo de geração / streaming (`warmup_streaming`, `walk_sprint`, `distant_teleport`)**:
   - `full_pending_tasks` ou `lod_pending_tasks` altos com `full_batches_in_flight` no teto (`batches_in_flight`) indicam saturação de compute ou granularidade alta de `chunks_per_batch`.
   - `generate` bimodal (mediana <1 ms com cauda >20 ms) sugere preemption/agendamento WDDM por passes gráficos pesados (`light_relight` / RT) ou contenção de GPU.
3. **Saturação de relight (`block_edits` / streaming)**:
   - `light_relight` alto todo frame com `light_jobs_pending` crescente e `light_jobs_selected` pinado em `lighting.max_jobs_per_frame` (32 em `vox_profiling.ini`) indica backlog de iluminação saturando a fila gráfica.
4. **Validation layers ativas e build sem `-o:speed`**:
   - A engine só ativa `VK_LAYER_KHRONOS_validation` com `--validation` (que `run_perf_capture.ps1` passa, exceto com `-DisableValidation`), e `run_perf_capture.ps1` compila sem `-o:speed` (com `-define:TRACY_CALLSTACK=10`). Para isolar overhead de validation/CPU não otimizada, compare com `-DisableValidation` e/ou `-OdinOptimization speed` e registre explicitamente o modo no relatório.
5. **Fast-exit e teardown**:
   - Sem `--full-teardown`, o app encerra com `TracingShutdown(false)` e `os.exit(0)` (BLK-39) para evitar bloqueio de 30–60 s em `vkDestroyDevice` no driver NVIDIA; o flush CPU do Tracy ocorre normalmente e preserva as zonas até o fim do replay.
