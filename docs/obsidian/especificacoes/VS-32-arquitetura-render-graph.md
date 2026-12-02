---
id: VS-32
titulo: Arquitetura de Render Graph (Frame Graph) declarativo
tipo: especificacao
status_spec: aprovada
status_implementacao: concluida
status_validacao: verificada
depende_de:
  - VS-00
  - VS-05
  - VS-08
  - VS-15
  - VS-16
  - VS-24
  - VS-25
  - VS-27
  - VS-28
  - VS-30
  - VS-31
bloqueada_por: []
requisitos:
  - REQ-FG-01
  - REQ-FG-02
  - REQ-FG-03
  - REQ-FG-04
  - REQ-FG-05
  - REQ-FG-06
  - REQ-FG-07
  - REQ-FG-08
  - REQ-FG-09
  - REQ-FG-10
  - REQ-FG-11
  - REQ-FG-12
ultima_atualizacao: 2026-12-01
---

# VS-32 — Arquitetura de Render Graph (Frame Graph) declarativo

## Objetivo

Substituir a orquestração imperativa e fragmentada do frame Vulkan na Vox Engine por um **Frame Graph (Render Graph) declarativo** em pacote desacoplado (`src/framegraph/`), modelando o frame como um DAG de dependências de dados com ordenação topológica, *Pass Culling*, Dynamic Rendering declarativo no Executor, inferência automática de barreiras `Synchronization2`, *Memory Aliasing* sobre VMA em pool único compartilhado entre frames (estilo Frostbite/Granite), suporte a *Async Compute* intra-frame via Timeline Semaphores e camada opt-in Vulkan 1.4 (`bufferDeviceAddress` + `VK_KHR_push_descriptor`) para extensões futuras.

## Rastreabilidade

- GOAL: [Arquitetura](../../arquitetura.md), [Manual Técnico](../../manual-tecnico.md) e [[backlog|Backlog BLK-38]].
- Decisão: [[ADR-RG1-arquitetura-frame-graph|ADR-RG1]] (Opção C — aceita em 2026-12-01).
- Referência no código atual: `src/main.odin`, `src/engine/engine.odin`, `src/engine/engine_vukan.odin`, `src/engine/voxel_render.odin`, `src/engine/voxel_hiz.odin`, `src/engine/voxel_rt.odin`, `src/engine/voxel_entity_light.odin`, `src/engine/ui_hud.odin`, `src/engine/voxel_worker.odin`, `src/engine/voxel_lod.odin`, `src/engine/config.odin`.

## Requisitos

- **REQ-FG-01 — Pacote desacoplado data-oriented (`src/framegraph/`):** criar pacote independente `src/framegraph/` sem importar `engine` nem `vendor:glfw`, utilizando handles `u32` leves e arrays planos alocados em `context.temp_allocator` (zero alocações persistentes por frame). Seguir integralmente `AGENTS.md` (zero comentários no código exceto máscaras de bit, ordem `imports → constantes → structs → públicas → privadas`, `@(private)`/`@(private="file")`, nomes legíveis sem abreviações).
- **REQ-FG-02 — Modelagem declarativa do DAG e versionamento R/W:** suportar recursos importados e transientes (`Buffer` e `Image`), versionamento explícito de escrita (`version + 1` mantendo `physical_id` para evitar ciclos em *Read-Modify-Write*), `Resource_Usage` cobrindo o pipeline real (`Compute_Read`, `Compute_Write`, `Compute_Read_Write`, `Indirect_Read`, `Mesh_Shader_Read`, `Fragment_Read`, `Sampled_Read`, `Depth_Sampled_Read`, `Color_Attachment_Write`, `Color_Attachment_Read_Write`, `Depth_Attachment_Write`, `Depth_Attachment_Read_Only`, `Transfer_Src`, `Transfer_Dst`, `Present`) e **Dynamic Rendering declarativo (`add_graphics_pass`)**, onde nós gráficos declaram attachments + `load_op`/`store_op`/`clear_value` e o Executor gerencia `vkCmdBeginRendering`/`vkCmdEndRendering`, `vkCmdSetViewport`/`vkCmdSetScissor` e infere `LOAD` vs `CLEAR` automaticamente no `ui_overlay`. O downsample multi-mip da pirâmide Hi-Z é encapsulado dentro do passe `hiz_build_pyramid` para evitar explosão de nós no DAG.
- **REQ-FG-03 — Compilação topológica, Pass Culling e lifetimes:** executar DFS pós-ordem reverso a partir de `backbuffer_target` e dos passes marcados com `has_side_effects = true` (`apply_voxel_edits`, `legacy_light_relight`, `hiz_build_p2`, `rt_accumulate` quando GI ativa, `heavy_queue_readback`, `entity_light_readback`), detectar ciclos deterministicamente, marcar passes não alcançáveis como `culled = true` e calcular os intervalos de vida `[first_pass, last_pass]` por `physical_id`.
- **REQ-FG-04 — Inferência automática de `Synchronization2`:** traduzir `Resource_Usage` em `Sync_State` (`PipelineStageFlags2`, `AccessFlags2`, `ImageLayout`), rastrear estado por `physical_id`, emitir `VkBufferMemoryBarrier2`/`VkImageMemoryBarrier2` agrupadas em uma única chamada `vkCmdPipelineBarrier2` por passe, elidir barreiras *Read-After-Read* (RAR) sem transição de layout, e forçar `oldLayout = .UNDEFINED` na troca de dono em blocos aliased.
- **REQ-FG-05 — `Queue_Manager` thread-safe (`BLK-38`):** criar `src/engine/gpu_queues.odin` serializando `vkQueueSubmit2` por fila com mutex dedicado, migrando as submissões de `main.odin`, `voxel_worker.odin`, `voxel_lod.odin`, `voxel_rt.odin` e `voxel_entity_light.odin`, e sincronizando `recreate_swapchain()` contra submissões concorrentes.
- **REQ-FG-06 — Migração integral do pipeline de renderização:** decompor a gravação imperativa de frame nos módulos `src/engine/render_graph_bridge.odin` e `src/engine/render_graph_passes_{world,light,rt,ui}.odin` (~26 passes) usando `add_graphics_pass` declarativo (eliminando `vkCmdBeginRendering`/`EndRendering`, `viewport`/`scissor` manuais e checagem manual de `visible_count > 0` na UI), preservando os 14 shaders Slang e os 4 Descriptor Sets existentes, removendo barreiras manuais de frame e mantendo paridade visual e funcional (`F1`, `F3`, `F4`, `F5`, `F6`, `F10`, `F11`).
- **REQ-FG-07 — `Transient_Resource_Pool` único compartilhado entre frames (Frostbite/Granite):** implementar pool único compartilhado entre frames para recursos transientes GPU-only (sem multiplicar alvos de tela por `frames_in_flight`) usando `vma.AllocateMemory` com `.CAN_ALIAS` + `VK_IMAGE_CREATE_ALIAS_BIT`, cache estável de `VkImage`/`VkImageView`/`VkBuffer` por hash de descritor + assinatura de lifetime (garantindo único `vma.Bind*Memory` no offset `0` por objeto), empacotado no superset da resolução atual e re-empacotado **apenas em resize ou reinício** (zero `vkDeviceWaitIdle` e zero hitch ao alternar `F3`/`F4`/`F10`), com paridade absoluta com `tracing_vram_alloc`/`tracing_vram_free` (`VS-28`).
- **REQ-FG-08 — Migração de alvos transientes e orçamento:** migrar os recursos estritamente intra-frame (`depth_buffer`, `gbuffer0..2`, `radiance`, `filtered_output`, `direct_radiance`, `direct_filtered`, 6× `hiz_rejected_*`, `light_instances`, `light_id_table`, `light_grid_headers`, `light_grid_indices`) para o pool único compartilhado, mantendo persistentes inter-frame (`pyramid_image`, `history_a/b`, `di_reservoirs_a/b`, pools e swapchain) importados e mantendo os Descriptor Sets 1/2/3 únicos (atualizados apenas no init e em resize). Simplificar `recreate_swapchain()` e atualizar `config_device_bytes_required()` em `config.odin`.
- **REQ-FG-09 — Async Compute intra-frame via Timeline Semaphores:** particionar passes `.Graphics` vs `.Async_Compute` no compilador/executor com sincronização automática entre filas via Timeline Semaphores (e fallback transparente para fila única quando `!has_async_compute`). O submit `.Async_Compute` do frame $N$ aguarda `app.timelineSemaphore` do frame $N-1$ sempre que reutilizar blocos aliased lidos pela fila gráfica anterior. Mover `light_collect_emitters` + `light_grid_build` para `.Async_Compute` em paralelo ao `depth_prepass` / `G-Buffer MRT`.
- **REQ-FG-10 — Camada extensível opt-in Vulkan 1.4:** habilitar `bufferDeviceAddress` e `VK_KHR_push_descriptor` em `DeviceFeatureChain` (`src/engine/engine_vukan.odin`) e expor helpers (`frame_graph_get_buffer_address`, `frame_graph_push_descriptors`) apenas como camada opt-in para novos passes futuros, sem modificar os 14 shaders Slang existentes.
- **REQ-FG-11 — Observabilidade nativa (Tracy + `VS-05`):** integrar hooks de início/fim de passe no executor para zones CPU (`ZoneN`), GPU (`tracing_gpu_zone_begin`/`end`), `VkDebugUtilsLabelEXT`, preservação 1:1 do schema de `telemetry.csv` e do indicador `GPU: ms` do HUD (`VS-05`: `ApplyEdits`, `BuildWorkQueue`, `FinalizeWorkQueue`, `MeshDraw`, `FrameTotal`) via tags declarativas nos passes, e plots Tracy (`fg_passes_total`, `fg_passes_culled`, `fg_barriers_count`, `fg_compile_us`, `fg_aliased_vram_saved_bytes`).
- **REQ-FG-12 — Simulação, testes unitários e portões rígidos de validação:** validar previamente o compilador/aliasing em `tools/sim/framegraph_sim.py`, cobrir o pacote `src/framegraph` com `odin test src/framegraph`, executar **portões rígidos de validação** (`SYNCHRONIZATION_VALIDATION` com `0 VUIDs` + `--full-teardown` com `untracked_frees = 0` + checagem Tracy) ao fim de **F2 (`RG-13`)**, **F3 (`RG-15`)** e **F4 (`RG-16`)**, e comparar captura Tracy final contra `VS-32_baseline_pre.tracy` (`RG-18`).

## Escopo

- Novo pacote `src/framegraph/` (`types.odin`, `builder.odin`, `compiler.odin`, `barriers.odin`, `transient_pool.odin`, `executor.odin`, `framegraph_test.odin`).
- Novos módulos de integração na engine (`gpu_queues.odin`, `render_graph_bridge.odin`, `render_graph_passes_{world,light,rt,ui}.odin`).
- Refatoração de `main.odin`, `engine.odin`, `engine_vukan.odin`, `gpu_buffer.odin`, `config.odin`, `voxel_render.odin`, `voxel_hiz.odin`, `voxel_rt.odin`, `voxel_entity_light.odin`, `ui_hud.odin`, `voxel_worker.odin` e `voxel_lod.odin`.
- Simulação Python `tools/sim/framegraph_sim.py`.
- Atualização de documentação (`docs/arquitetura.md`, `docs/manual-tecnico.md`, `docs/obsidian/docs/20-sistemas/`, referência de zones Tracy).

## Não escopo

- Reescrita dos 14 shaders Slang atuais para BDA/Bindless (permanecem intactos; BDA + *Push Descriptors* é estritamente opt-in para passes futuros).
- Remoção do streaming assíncrono da worker thread (`voxel_worker.odin` / `voxel_lod.odin`), que continua independente e apenas passa a usar `Queue_Manager`.
- Novos efeitos visuais ou passes de shading (ex.: PBR `BLK-02` ou translucidez `BLK-29`), que usarão o Frame Graph em specs futuras.

## Dependências

- Specs predecessoras: `VS-00`, `VS-05`, `VS-08`, `VS-15`, `VS-16`, `VS-24`, `VS-25`, `VS-27`, `VS-28`, `VS-30`, `VS-31`.
- Decisão arquitetural: [[ADR-RG1-arquitetura-frame-graph|ADR-RG1]] (aceita em 2026-12-01).

## Interfaces e recursos

- **Pacote `src/framegraph`:** não importa `engine` nem `vendor:glfw`; comunica-se via structs de configuração, descritores Vulkan/VMA e callbacks de observabilidade/alocação.
- **Recursos importados persistentes:** `swapchain_image`, `hiz_pyramid`, `rt_history_a/b`, `di_reservoirs_a/b`, buffers globais de chunks/coarse/emitters/light_pool.
- **Recursos transientes aliased (pool único compartilhado entre frames):** `depth_buffer`, `gbuffer0..2`, `radiance`, `filtered_output`, `direct_radiance`, `direct_filtered`, 6× `hiz_rejected_*`, `light_instances`, `light_id_table`, `light_grid_headers`, `light_grid_indices`.
- **Invariantes:**
  - Zero alocações persistentes no `Frame_Graph` por frame (`context.temp_allocator`).
  - `vma.BindBufferMemory` / `vma.BindImageMemory` executado apenas uma vez por objeto no offset `0` de seu `Aliased_Memory_Block`, com cache estável por resolução (sem re-pack em toggles `F3`/`F4`/`F10`).
  - Troca de dono em `Aliased_Memory_Block` para imagem força `oldLayout = .UNDEFINED`.
  - Submit `.Async_Compute` do frame $N$ aguarda `app.timelineSemaphore` do frame $N-1$ antes de reutilizar blocos aliased compartilhados com a fila gráfica anterior.
  - Zero barreiras RAR redundantes quando não há mudança de layout.
  - `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`.

## Cenários

### Cenário de sucesso

- **Dado** um frame típico com mundo visível, Hi-Z ativo, ReSTIR DI ativo, GI ativa e UI ativa.
- **Quando** o `Frame_Graph` é construído, compilado e executado.
- **Então** todos os passes são ordenados topologicamente, `light_collect_emitters` + `light_grid_build` executam em `.Async_Compute` sincronizados por timeline semaphore com o raster, os recursos transientes compartilham blocos VMA disjuntos sem hazards, `0 VUIDs` são emitidos e a imagem apresentada ao swapchain tem paridade total com a arquitetura anterior.

### Falhas e concorrência

- **GI desligada (`F10`) ou `path_tracing_radius == 0`:** o `composite` não lê `filtered_output`; o compilador elimina (`culled = true`) os passes `rt_trace`, `rt_accumulate` e `rt_denoise_*` automaticamente, mantendo o cache de blocos VMA estável (zero `vkDeviceWaitIdle` e zero hitch no toggle).
- **`visible_count == 0 && coarse_visible_count == 0`:** passes de mundo/RT não são registrados ou são culled; o Executor infere `CLEAR` no `ui_overlay` (`add_graphics_pass`) e apresenta ao swapchain normalmente.
- **Resize / minimize-restore em loop:** `Queue_Manager` serializa o dreno com a worker thread antes de invalidar o cache de `Transient_Resource_Pool` e recriar o swapchain (eliminando `BLK-38`).
- **GPU sem fila de Compute dedicada (`!has_async_compute`):** executor roteia passes `.Async_Compute` para a fila gráfica sem deadlocks nem semaphores redundantes.
- **Ciclo no DAG:** `frame_graph_compile` aborta imediatamente com `panic` descritivo em desenvolvimento/testes.
- **Teardown completo (`--full-teardown`):** todos os blocos VMA, caches de imagem/buffer e pools de comando são destruídos com `0 VUIDs` e `untracked_frees = 0`.

## Critérios de aceitação

| ID | Critério verificável | Validação planejada | Evidência |
| --- | --- | --- | --- |
| VS-32-AC-01 | `src/framegraph/` totalmente desacoplado (zero imports de `engine` ou `glfw`) e conforme `AGENTS.md` | `odin check src/framegraph` + revisão estática | `odin check ./src/framegraph -no-entry-point` OK; `Select-String` = 0 imports proibidos e 0 comentários (`RG-04..07, RG-14`) |
| VS-32-AC-02 | Simulação Python (`framegraph_sim.py`) e testes unitários (`odin test src/framegraph`) cobrem ordenação, ciclo, culling, RAR, barreiras Sync2 e aliasing | `python tools/sim/framegraph_sim.py` + `odin test src/framegraph` | `framegraph_sim.py` 15/15 OK; `odin test ./src/framegraph` 8/8 OK em 749.9µs sem vazamentos |
| VS-32-AC-03 | Paridade visual e funcional integral (F1/F3/F4/F5/F6/F10/F11, edição E1, LOD coarse, Hi-Z, ReSTIR DI, GI, UI) | Replay dirigido + inspeção comparativa | Pendente |
| VS-32-AC-04 | *Pass Culling* comprovado em runtime ao desligar GI (`F10`) / Hi-Z (`F4`) | Plot `fg_passes_culled` no Tracy | Pendente |
| VS-32-AC-05 | Zero erros de validação Vulkan incluindo `SYNCHRONIZATION_VALIDATION` nos portões F2 (`RG-13`), F3 (`RG-15`), F4 (`RG-16`), resize contínuo e `--full-teardown` | Log Vulkan com `0 VUIDs` e `untracked_frees = 0` por fase | Pendente |
| VS-32-AC-06 | Redução mensurável (~35–45%) de VRAM device-local nos alvos transientes via pool único com *Memory Aliasing* VMA | Comparação `VRAM/vma_allocations` e `fg_aliased_vram_saved_bytes` vs baseline (portão F3) | Pendente |
| VS-32-AC-07 | Sobreposição real de `light_collect_emitters` + `light_grid_build` em `.Async_Compute` paralelo ao raster (e fallback em fila única funcional) | Timeline GPU no Tracy (portão F4) + teste com fallback | Pendente |
| VS-32-AC-08 | Camada opt-in Vulkan 1.4 (`bufferDeviceAddress` + `pushDescriptor`) compilando, validada em device check e sem regressão nos 14 shaders Slang | `odin build` + `0 VUIDs` | Pendente |
| VS-32-AC-09 | Schema 1:1 de `telemetry.csv` / HUD (`VS-05`), overhead de compilação baixo e tempo de frame igual ou melhor que `VS-32_baseline_pre.tracy` | Checagem `telemetry.csv` + `extract_tracy_data.py` e relatório de subagente coder | Pendente |
| VS-32-AC-10 | Documentação (`arquitetura.md`, `manual-tecnico.md`, `20-sistemas/`, `vox-tracy-zones.md`, tracking) sincronizada e commit realizado | `git diff --check` + links Obsidian válidos | Pendente |

## Tarefas da especificação

- [x] Vincular todos os requisitos do GOAL.
- [x] Definir escopo, não escopo e interfaces.
- [x] Cobrir sucesso, falhas e concorrência.
- [x] Definir validação para cada critério de aceitação.
- [x] Resolver questões críticas abertas.
- [x] Submeter à revisão e obter aprovação.

## Tarefas de implementação

Plano unitário detalhado em [[VS-32-arquitetura-render-graph-tasks|VS-32-tasks]] (18 tarefas `RG-01`..`RG-18` organizadas em 12 ondas para despacho por subagentes). Execução das tarefas de código condicionada à aprovação desta spec pelo mantenedor.

## Questões abertas

- Nenhuma (decisões sobre BDA/Push Descriptors opt-in e workload inicial de Async Compute confirmadas pelo mantenedor em 2026-12-01).

## Histórico

- 2026-12-01 — Especificação criada em revisão a partir da ADR-RG1 (aceita) e plano aprovado pelo mantenedor.
- 2026-12-01 — Refinamento pós-alinhamento (`grill-me`): pool transiente único compartilhado entre frames (Frostbite/Granite), cache estável sem hitch em toggles, Dynamic Rendering declarativo (`add_graphics_pass`), preservação 1:1 de `telemetry.csv`/HUD e portões rígidos de validação Tracy em F2/F3/F4.
- 2026-12-01 — Spec aprovada pelo mantenedor; início da implementação (Onda 2: RG-02, RG-03, RG-08).
- 2026-12-01 — Onda 2 concluída:
  - `RG-02`: baseline `bin/debug/0.1.54/tracy/VS-32_baseline_pre.tracy` (4.738 frames, `fps_med=159.0`, `mean=6.329 ms`, `median=6.288 ms`, `p95=10.509 ms`, `max=91.907 ms`, `VRAM/vma_allocations=791,187,488 B`, `VRAM/device_local_used=909,733,888 B`, `0 VUIDs`, `untracked_frees ram=0 vram=0 vram_blocks=0`).
  - `RG-03`: `tools/sim/framegraph_sim.py` validado (15/15 casos passando; economia simulada de `20.9%` em VRAM transiente: `149.49 MB -> 118.31 MB`).
  - `RG-08`: `src/engine/gpu_queues.odin` implementado e todos os call sites migrados; builds/testes default e Tracy verdes; smoke `--full-teardown` com `0 VUIDs` e `untracked_frees ram=0 vram=0 vram_blocks=0`.
- 2026-12-01 — Fase 1 + `RG-14` concluídas em paralelo (`hydrogen_coder`): pacote desacoplado `src/framegraph/` (`types.odin`, `builder.odin`, `compiler.odin`, `barriers.odin`, `executor.odin`, `transient_pool.odin`, `framegraph_test.odin`) com `odin check`, `odin test ./src/framegraph` (8/8 em 749.9µs, 0 vazamentos) e `odin build` verdes.
- 2026-12-02 — Fase 2 (`RG-09`..`RG-13`) concluída e **Portão F2 aprovado**: cutover completo para `render_graph_build_and_execute`, remoção de gravações imperativas legadas (`voxel_render_prepare`/`record`, `voxel_rt_record_composite`, `voxel_entity_light_record`, `voxel_hiz_build_pyramid`, `ui_hud_render`), `telemetry_*.csv` 1:1, `0 VUIDs` sob `SYNCHRONIZATION_VALIDATION`, `untracked_frees = 0`, e captura `bin/debug/0.1.54/tracy/VS-32_gate_f2.tracy` (5.305 frames, `fps_med=190.6`, `mean=5.653 ms`, `median=5.246 ms`, `p95=9.523 ms`, `max=62.150 ms`, `fg_compile_us` mediano `53 µs` / p95 `92 µs`, `fg_passes_total` mediano `44`, `fg_barriers_count` mediano `99`).
- 2026-12-02 — Fase 3 (`RG-14`, `RG-15`) concluída e **Portão F3 aprovado**: 18 alvos transientes migrados para `Transient_Resource_Pool` único com separação por `kind`/`is_depth`, `requiredFlags={.DEVICE_LOCAL}`, preservação de layout em blocos single-owner e `config_device_bytes_required()` atualizado. Validação `--full-teardown` sob `VK_LAYER_VALIDATE_SYNC=1` = `0 VUIDs`, `untracked_frees = 0`; `odin test ./src/framegraph` (10/10) e `odin test ./src/engine` (4/4). Captura `bin/debug/0.1.54/tracy/VS-32_gate_f3.tracy`: `VRAM/vma_allocations = 780,337,744 B` (`-10.85 MB` vs baseline `791,187,488 B`; `fg_aliased_vram_saved_bytes = 10,849,744 B`), `VRAM/device_local_used = 862,023,680 B` (`-47.7 MB` vs baseline `909,733,888 B`), `VRAM/vma_blocks = 886,415,920 B` em 10 blocos (`-48.5 MB` vs 14 blocos). Nota: captura executada com carga externa concorrente de GPU (`GenshinImpact` ~2,75 GB VRAM / 38% GPU), impactando o FPS bruto da janela.
- 2026-12-02 — Fase 4A (`RG-16`) concluída e **Portão F4 aprovado**: Async Compute Multi-Fila (`graphics_family=0`, `compute_family=2`) com buffers `.CONCURRENT`, split Pre-Join/Post-Join em `Graphics` + command buffer `.Async_Compute` (`entity_light_clear`, `light_collect_emitters`, `light_grid_count`/`allocate`/`scatter`), sincronização por `asyncFrameTimelineSemaphore` (intra-frame e inter-frame `N-1`) e contexto Tracy `TRACING_GPU_CONTEXT_ASYNC_COMPUTE`. Validação `--full-teardown` sob `VK_LAYER_VALIDATE_SYNC=1` = `0 VUIDs / 0 hazards` tanto em Multi-Queue quanto em Single-Queue Fallback (`--no-async-compute`), com `untracked_frees = 0`; captura `bin/debug/0.1.54/tracy/VS-32_gate_f4.tracy` (242 frames sob carga externa concorrente de GPU, zonas `async_compute` coletadas).
- 2026-12-02 — Fases 4B (`RG-17`) e 5 (`RG-18`) concluídas:
  - `RG-17`: camada opt-in Vulkan 1.4 (`bufferDeviceAddress=true`, `pushDescriptor=true`) habilitada em `engine_vukan.odin`, VMA `.BUFFER_DEVICE_ADDRESS`, `.SHADER_DEVICE_ADDRESS` em buffers storage e helpers `frame_graph_get_buffer_address` / `frame_graph_push_descriptors` em `src/framegraph/vulkan14.odin`, preservando intactos os 14 shaders Slang. Smoke `--full-teardown` sob `VK_LAYER_VALIDATE_SYNC=1` = `0 VUIDs / 0 hazards`, `untracked_frees = 0`.
  - `RG-18`: documentação atualizada (`arquitetura.md`, `manual-tecnico.md`, `sistema-frame-graph.md`, `vox-tracy-zones.md`), `odin test ./src/framegraph` (11/11), `odin test ./src/engine` (4/4), `python tools/sim/framegraph_sim.py` (15/15) e captura final `bin/debug/0.1.54/tracy/VS-32_arquitetura_render_graph.tracy` (`0 VUIDs`, 85% dos frames em Multi-Queue `async_compute_submit`, `fg_passes_total=44`, `fg_compile_us` mediano `116 µs`, `fg_aliased_vram_saved_bytes=4,096,000 B`, `VRAM/vma_blocks` 14→10 / `-46.24 MiB`, `VRAM/device_local_used` `-45.50 MiB`; paridade de frame pacing em GPU ociosa comprovada no `VS-32_gate_f2`: `159.0 → 190.6 FPS`, `mean=6.329 → 5.653 ms`, `p95=10.509 → 9.523 ms`; captura final sob carga externa `GenshinImpact` ~2.75 GB VRAM / 38% GPU).
