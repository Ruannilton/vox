---
id: ADR-RG1
titulo: Arquitetura de Frame Graph (Render Graph) declarativo sobre Vulkan 1.4
tipo: decisao
status: aceita
specs_afetadas:
  - VS-00
  - VS-05
  - VS-16
  - VS-24
  - VS-25
  - VS-27
  - VS-28
  - VS-30
  - VS-31
  - VS-32
ultima_atualizacao: 2026-12-01
---

# ADR-RG1 — Arquitetura de Frame Graph (Render Graph) declarativo sobre Vulkan 1.4

## Contexto

A engine de renderização da Vox Engine evoluiu rapidamente até a `VS-31`, acumulando cerca de **26 operações GPU por frame** entre computação e rasterização (`apply_voxel_edits`, relight legado, builders/finalizes P1 e P2 das três filas, `depth_prepass_p1`/`p2`, `hiz_build_p1`/`p2`, `gbuffer_mrt`, `entity_light` + Light Grid 3D + ReSTIR DI + à-trous, `rt_trace`/`rt_accumulate`/`rt_denoise` + `composite`, `ui_pass` e readbacks).

Esse crescimento expôs cinco limitações estruturais da orquestração imperativa atual:

1. **Orquestração imperativa e >30 barreiras manuais:** a gravação do frame está espalhada por `src/main.odin`, `src/engine/voxel_render.odin`, `src/engine/voxel_hiz.odin`, `src/engine/voxel_rt.odin`, `src/engine/voxel_entity_light.odin` e `src/engine/ui_hud.odin`. Há barreiras globais `vk.MemoryBarrier2` e transições com `srcStageMask = {.ALL_COMMANDS}` que super-sincronizam o pipeline e dificultam auditorias de `SYNCHRONIZATION_VALIDATION`.
2. **Acoplamento implícito entre módulos:** `voxel_render_record` invoca `voxel_rt_record_composite`, que invoca `voxel_entity_light_record` no meio da gravação; o layout da pirâmide Hi-Z depende de flag booleana manual (`pyramid_layout_ready`); e o passe de UI depende de `visible_count > 0` para decidir `LOAD` vs `CLEAR` no swapchain.
3. **Gestão manual de resize fragmentada:** `recreate_swapchain()` (`src/engine/engine.odin`) precisa orquestrar manualmente `destroy_depth_buffer`/`create_depth_buffer`, `voxel_rt_resize()`, `voxel_hiz_resize()` e `voxel_entity_light_resize()`.
4. **Saturação de Descriptor Sets:** os 4 sets atuais (`Set 0` com 42 bindings, `Set 1` RT/GI, `Set 2` Hi-Z e `Set 3` Entity Light) já atingem o piso exigido em `maxBoundDescriptorSets >= 4`, travando a adição de novos passes (ex.: PBR completo `BLK-02`, transparência `BLK-29`, pós-processamento).
5. **Concorrência de submissão na fila de Compute (`BLK-38`):** `voxel_worker.odin` e `voxel_lod.odin` submetem diretamente em `app.queues[.Compute].queue`, enquanto limpezas de inicialização e `recreate_swapchain()` operam na thread principal sem um gestor central de filas.

## Requisitos relacionados

- `REQ-FG-01`..`REQ-FG-12` da [[VS-32-arquitetura-render-graph|VS-32]].
- Specs afetadas: `VS-00`, `VS-05`, `VS-16`, `VS-24`, `VS-25`, `VS-27`, `VS-28`, `VS-30`, `VS-31` e `VS-32`.

## Opções

### Opção A — Refatoração incremental das barreiras manuais sem DAG

Extrair helpers de barreira e reorganizar funções mantendo a gravação imperativa de passes sem grafo declarativo nem compilador de dependências.

- **Vantagens:** menor volume de código novo no curto prazo.
- **Desvantagens:** não oferece *Pass Culling* automático quando features como GI (`F10`) ou Hi-Z (`F4`) são desativadas; não habilita *Memory Aliasing* seguro sobre VMA nem sobreposição automática em *Async Compute*; mantém o acoplamento entre módulos e a necessidade de manter barreiras manualmente a cada novo passe.

### Opção B — Frame Graph com reescrita imediata de todos os 14 shaders Slang para BDA + Bindless (Big Bang)

Construir o Frame Graph já convertendo todos os buffers e imagens dos 14 shaders Slang existentes para *Buffer Device Address* (BDA) e descriptor indexing global numa única entrega.

- **Vantagens:** modelo teórico mais limpo desde o dia 1.
- **Desvantagens:** altíssimo risco de regressão visual, de layout/alinhamento Slang↔Odin e de estabilidade; mistura mudanças de shader com mudanças de sincronização, tornando falhas difíceis de isolar.

### Opção C (Escolhida) — Frame Graph declarativo em pacote desacoplado (`src/framegraph/`) com migração *Strangler Fig*

Adotar uma arquitetura de Frame Graph declarativo em **cinco frentes progressivas**:

1. **Núcleo desacoplado (`src/framegraph/`):** pacote independente (mesmo padrão de `src/ui/`, sem importar `engine` nem `vendor:glfw`), alocado em `context.temp_allocator` com handles `u32`, versionamento R/W (`v + 1` preservando `physical_id`), compilação por DFS pós-ordem reverso + *Pass Culling* + `has_side_effects`, **Dynamic Rendering declarativo no Executor (`add_graphics_pass`)** — onde cada nó declara attachments + `load_op`/`store_op`/`clear_value` e o Executor gerencia `vkCmdBeginRendering`/`vkCmdEndRendering`, `viewport`/`scissor` e infere `LOAD` vs `CLEAR` automaticamente na UI — e inferência automática de `Synchronization2` agrupada em uma `vkCmdPipelineBarrier2` por passe (com elisão de barreiras *Read-After-Read* sem mudança de layout).
2. **Migração inicial com recursos importados:** mover os ~26 passes existentes para nós declarativos do Frame Graph preservando 100% dos 14 shaders Slang e dos 4 Descriptor Sets (`Sets 0..3`), validando paridade visual, 0 VUIDs e observabilidade Tracy/`VS-05` antes de alterar alocação de memória.
3. **Pool Transiente único compartilhado entre frames (estilo Frostbite/Granite) com Memory Aliasing VMA (`CAN_ALIAS`):** manter um pool único compartilhado entre frames para alvos transientes GPU-only (`depth_buffer`, `gbuffer0..2`, `radiance`, `filtered_output`, `direct_radiance`, `direct_filtered`, os 6 buffers `hiz_rejected_*` e os buffers transientes da Light Grid `light_instances`, `light_id_table`, `light_grid_headers`, `light_grid_indices`), garantindo economia real de ~35–45% de VRAM sem multiplicar alvos de tela por `frames_in_flight` e **sem necessidade de replicar os Descriptor Sets 1/2/3**. Apenas buffers ring CPU↔GPU (`visible_chunks`, UBOs dinâmicos, `dynamic_entity_lights`, readbacks) permanecem indexados por `frame_in_flight`. O pool usa `vma.AllocateMemory` com `.CAN_ALIAS` + `VK_IMAGE_CREATE_ALIAS_BIT`, cache estável de `VkImage`/`VkImageView`/`VkBuffer` (vinculando `vma.Bind*Memory` uma única vez no offset `0` por objeto) empacotado no superset da resolução atual e re-empacotado **apenas em resize ou reinício** (toggles `F3`/`F4`/`F10` acionam *Pass Culling* instantâneo com zero `vkDeviceWaitIdle`), e transição `oldLayout = .UNDEFINED` na troca de dono (proteção DCC/HTILE). Na fila gráfica, a ordem intra-fila + barreiras protegem o reuso dos `Aliased_Memory_Block`s; no `.Async_Compute` (`RG-16`), o submit de compute do frame $N$ aguarda `app.timelineSemaphore` do frame $N-1$ antes de reutilizar blocos compartilhados lidos pela fila gráfica anterior. Recursos **persistentes inter-frame** (`voxel_hiz.pyramid_image`, `history_a`/`history_b`, `di_reservoirs_a`/`di_reservoirs_b`, pools de chunks/coarse/emitters e swapchain) permanecem importados sem aliasing intra-frame.
4. **Queue Manager thread-safe e Async Compute intra-frame:** serializar `vkQueueSubmit2` por fila em `src/engine/gpu_queues.odin` (resolvendo `BLK-38`) e habilitar execução multi-fila no executor via Timeline Semaphores. O primeiro workload `.Async_Compute` intra-frame será `light_collect_emitters` + `light_grid_build`, sobreposto a `depth_prepass`/`G-Buffer MRT` (com fallback transparente para fila gráfica única quando `!has_async_compute`).
5. **Camada extensível Vulkan 1.4 opt-in:** habilitar `bufferDeviceAddress` e `VK_KHR_push_descriptor` apenas como interface opt-in para **novos passes futuros**, mantendo os 14 shaders Slang atuais intactos.

## Decisão

**Opção C aceita em 2026-12-01** pelo mantenedor (confirmando `RG-17` como opt-in para novos passes futuros e `light_collect_emitters` + `light_grid_build` como alvo inicial de `.Async_Compute` em `RG-16`).

## Consequências

- **Positivas:**
  - Eliminação das barreiras manuais por frame e redução de *bubbles* de sincronização (`ALL_COMMANDS`, barreiras globais e RAR redundantes).
  - *Pass Culling* automático quando recursos não contribuem para o frame (ex.: passes RT quando `gi_enabled == false`).
  - Redução de VRAM device-local por *Memory Aliasing* entre alvos transientes de tempos de vida disjuntos (ex.: `depth_buffer` / `hiz_rejected_*` vs alvos RT/Light Grid).
  - Sobreposição de computação assíncrona intra-frame (`light_collect_emitters` + `light_grid_build`) em paralelo ao raster primário.
  - Resolução estrutural do risco de concorrência em submissões (`BLK-38`) e caminho limpo para futuros passes via BDA + *Push Descriptors* sem estourar `maxBoundDescriptorSets`.
- **Custos e riscos:**
  - Disciplina de espera de timeline inter-frame (`app.timelineSemaphore` do frame $N-1$ antes de reutilizar blocos aliased no `.Async_Compute` do frame $N$).
  - Necessidade de marcar corretamente `has_side_effects = true` em passes que escrevem estado inter-frame ou readbacks (`apply_voxel_edits`, `legacy_light_relight`, `hiz_build_p2`, `rt_accumulate`, readbacks).
  - Rigor obrigatório de validação contínua com portões rígidos (`VK_VALIDATION_FEATURE_ENABLE_SYNCHRONIZATION_VALIDATION_EXT`, `--full-teardown` com `untracked_frees = 0` e checagem Tracy) ao fim de cada fase crítica (F2 Cutover, F3 Aliasing e F4 Async Compute).

## Histórico

- 2026-12-01 — Opção C registrada e aceita pelo mantenedor.
- 2026-12-01 — Refinamento pós-alinhamento (grill-me): pool transiente único compartilhado entre frames (Frostbite/Granite), cache estável sem hitch em toggles, Dynamic Rendering declarativo no Executor e portões Tracy por fase (F2/F3/F4).
