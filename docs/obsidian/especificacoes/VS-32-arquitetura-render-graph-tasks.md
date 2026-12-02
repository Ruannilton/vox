---
id: VS-32-TASKS
titulo: Tarefas — arquitetura de Render Graph (Frame Graph)
tipo: tarefas
spec: VS-32
status: concluida
ultima_atualizacao: 2026-12-02
---

# VS-32 — Tarefas de implementação

Plano unitário de migração da [[VS-32-arquitetura-render-graph|VS-32]] (derivada da [[ADR-RG1-arquitetura-frame-graph|ADR-RG1]], Opção C aceita em 2026-12-01; implementação em código condicionada à aprovação da spec pelo mantenedor). Regras do projeto (`AGENTS.md`): zero comentários no código (exceto máscaras de bit), ordem `imports → constantes → structs → públicas → privadas`, funções não usadas fora do módulo com `@(private)` e fora do arquivo com `@(private="file")`, nomes descritivos sem abreviações, `src/framegraph/` desacoplado (zero import de `engine` ou `vendor:glfw`), e paridade `tracing_vram_alloc`/`tracing_vram_free` (`VS-28`).

## Progresso

- [x] F0 — Governança e Baseline (`RG-01`..`RG-02`)
  - [x] `RG-01` — ADR-RG1, Spec VS-32, Tasks e Tracking Obsidian
  - [x] `RG-02` — Baseline Tracy e Replay de Regressão
- [x] F1 — Núcleo Desacoplado do Frame Graph (`RG-03`..`RG-07`)
  - [x] `RG-03` — Simulação Python do Compilador e Aliasing
  - [x] `RG-04` — Tipos, Builder e Versionamento de Recursos
  - [x] `RG-05` — Compilador Topológico, Pass Culling e Lifetimes
  - [x] `RG-06` — Inferência Automática de Barreiras `Synchronization2`
  - [x] `RG-07` — Executor de Command Buffers e Hooks de Instrumentação
- [x] F2 — Filas e Migração dos Passes com Recursos Importados (`RG-08`..`RG-13`)
  - [x] `RG-08` — Queue Manager Thread-Safe e Sync de Submissão (`BLK-38`)
  - [x] `RG-09` — Ponte do Frame Graph na Engine (`render_graph_bridge.odin`)
  - [x] `RG-10` — Passes de Mundo, Edições E1, Culling P1/P2, Hi-Z e G-Buffer
  - [x] `RG-11` — Passes de Iluminação Unificada (`VS-31` / ReSTIR DI)
  - [x] `RG-12` — Passes de Path Tracing GI (`VS-24`), Composite e UI (`VS-25`)
  - [x] `RG-13` — Cutover do Loop Principal, Limpeza e Portão F2
- [x] F3 — Pool Transiente com Memory Aliasing VMA (`RG-14`..`RG-15`)
  - [x] `RG-14` — Transient Resource Pool Único Compartilhado (Frostbite/Granite) com VMA `CAN_ALIAS`
  - [x] `RG-15` — Migrar Alvos Transientes para o Pool, Eliminar Resizes Manuais e Portão F3
- [x] F4 — Async Compute Intra-Frame e Camada Extensível Vulkan 1.4 (`RG-16`..`RG-17`)
  - [x] `RG-16` — Suporte Multi-Fila (Async Compute + Timeline Semaphores) e Portão F4
  - [x] `RG-17` — Camada Extensível Opt-In Vulkan 1.4 (`Push Descriptors` + `BDA`)
- [x] F5 — Validação Integrada, Documentação e Comparação Tracy (`RG-18`)
  - [x] `RG-18` — Documentação, Captura Tracy Final, Comparação de Performance e Commit

## Fase 0 — Governança, ADR, Spec e Baseline

| ID | Etapa e alterações | Subagente / Depende de | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- | --- |
| **RG-01** | **ADR-RG1, Spec VS-32 e Arquivo de Tasks.** Criar `ADR-RG1-arquitetura-frame-graph.md`, `VS-32-arquitetura-render-graph.md` e `VS-32-arquitetura-render-graph-tasks.md`; sincronizar `decisoes/00-indice.md`, `tracking/status.md`, `tracking/dependencias.md` e `tracking/backlog.md`. | Principal (Neon High) / — | REQ-FG-01..12 | Links Obsidian íntegros; `git diff --check` limpo. |
| **RG-02** | **Baseline Tracy e Replay de Regressão.** Executar captura baseline com `run_tracy.bat` + replay cobrindo caminhada, pan 180°, edição E1, F3/F4/F10/F11, resize e `--full-teardown`; salvar `bin/debug/<version>/tracy/VS-32_baseline_pre.tracy` e registrar métricas de frame, VRAM e VUIDs. | Coder (Hydrogen Low) / RG-01 | REQ-FG-12; AC-05, AC-06, AC-09 | Captura íntegra; log com `0 VUIDs` e `untracked_frees = 0`. |

## Fase 1 — Núcleo Desacoplado do Frame Graph (`src/framegraph/`)

| ID | Etapa e alterações | Subagente / Depende de | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- | --- |
| **RG-03** | **Simulação Python do Compilador e Aliasing.** Criar `tools/sim/framegraph_sim.py` modelando o DAG completo (~26 passes): versionamento R/W, detecção de ciclo, DFS + Pass Culling (`gi_enabled=false`, `hiz=false`), inferência de barreiras (0 barreiras RAR redundantes) e empacotamento `[first_pass, last_pass]` para aliasing. | Coder (Hydrogen Low) / RG-01 | REQ-FG-02, REQ-FG-03, REQ-FG-04, REQ-FG-12; AC-02 | `python tools/sim/framegraph_sim.py` passa 100% dos cenários. |
| **RG-04** | **Tipos, Builder e Versionamento de Recursos.** Criar `src/framegraph/types.odin` e `src/framegraph/builder.odin`: handles `u32`, `Resource_Usage` completo, descritores, `Virtual_Resource`, `Render_Pass_Node`, `Frame_Graph`, `frame_graph_begin_frame` em `context.temp_allocator`, `import_*`, `create_*`, `add_pass`, `read`, `write`, `read_write` (`v+1` preservando `physical_id`). | Coder (Hydrogen Low) / RG-03 | REQ-FG-01, REQ-FG-02; AC-01 | `odin check src/framegraph` limpo; zero import de `engine`/GLFW. |
| **RG-05** | **Compilador Topológico, Pass Culling e Lifetimes.** Criar `src/framegraph/compiler.odin`: DFS pós-ordem reverso a partir de `backbuffer_target` + passes `has_side_effects`, detecção de ciclo, `execution_order`, marcação `culled` e cálculo de `[first_pass, last_pass]` por `physical_id`. | Coder (Hydrogen Low) / RG-04 | REQ-FG-03; AC-02 | `odin test src/framegraph` cobrindo ordenação, ciclo, culling e lifetimes. |
| **RG-06** | **Inferência Automática de Barreiras `Synchronization2`.** Criar `src/framegraph/barriers.odin`: tradução `usage_to_sync_state`, rastreamento por `physical_id`, emissão de `VkBufferMemoryBarrier2`/`VkImageMemoryBarrier2` por passe, elisão de RAR sem mudança de layout e `oldLayout = .UNDEFINED` na troca de dono aliased. | Coder (Hydrogen Low) / RG-05 | REQ-FG-04; AC-02 | `odin test src/framegraph` validando RAW, WAR, WAW, RAR (0 barreira) e transições de layout. |
| **RG-07** | **Executor de Command Buffers e Hooks de Instrumentação.** Criar `src/framegraph/executor.odin`: gravação na `execution_order`, 1 `vkCmdPipelineBarrier2` agrupada por passe, callbacks `on_pass_begin`/`on_pass_end` (Tracy CPU/GPU, labels, tags de timestamp `VS-05` preservando 1:1 `telemetry.csv` + HUD) e **Dynamic Rendering declarativo (`add_graphics_pass`)** gerenciando `vkCmdBeginRendering`/`vkCmdEndRendering`, `viewport`/`scissor` e inferência automática `LOAD`/`CLEAR`. | Coder (Hydrogen Low) / RG-06 | REQ-FG-02, REQ-FG-04, REQ-FG-11; AC-01, AC-02, AC-09 | `odin check src/framegraph` e `odin test src/framegraph` verdes. |

## Fase 2 — Infraestrutura de Filas e Migração dos Passes (Recursos Importados)

| ID | Etapa e alterações | Subagente / Depende de | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- | --- |
| **RG-08** | **Queue Manager Thread-Safe e Sync de Submissão.** Criar `src/engine/gpu_queues.odin`: mutex por fila e helpers `vkQueueSubmit2`; migrar submissões de `main.odin`, `voxel_worker.odin`, `voxel_lod.odin`, `voxel_rt.odin` e `voxel_entity_light.odin`; sincronizar `recreate_swapchain()` contra a worker (fechando `BLK-38`). | Coder (Hydrogen Low) / RG-01 | REQ-FG-05; AC-05 | Build limpo; smoke com minimize/restore e resize repetido com `0 VUIDs`. |
| **[x] RG-09** | **Ponte do Frame Graph na Engine (`render_graph_bridge.odin`).** Criar `src/engine/render_graph_bridge.odin`: `Voxel_Frame_Context`, ciclo de vida do `Frame_Graph`, importação de recursos persistentes, hooks Tracy/`VS-05` e plots `fg_passes_total`/`fg_passes_culled`/`fg_barriers_count`/`fg_compile_us`. | Coder (Hydrogen Low) / RG-07, RG-08 | REQ-FG-06, REQ-FG-11 | Build limpo com `run.bat` e `run_tracy.bat`. |
| **[x] RG-10** | **Passes de Mundo, Edições E1, Culling P1/P2, Hi-Z e G-Buffer.** Criar `src/engine/render_graph_passes_world.odin`: decompor `voxel_render.odin` em passes declarativos (`clear_rejected_buffers`, `apply_voxel_edits`, `legacy_light_relight`, builders/finalizes P1/P2, `depth_prepass_p1`/`p2`, `hiz_build_p1`/`p2`, `gbuffer_mrt`, `heavy_queue_readback`). | Coder (Hydrogen Low) / RG-09 | REQ-FG-02, REQ-FG-03, REQ-FG-06 | Compila; DAG valida com `hiz=true/false`, `visible_count=0`, `coarse_visible_count=0`. |
| **[x] RG-11** | **Passes de Iluminação Unificada (`VS-31` / ReSTIR DI).** Criar `src/engine/render_graph_passes_light.odin`: migrar `voxel_entity_light_record` para `entity_light_clear`, `light_collect_emitters`, `light_grid_count`/`allocate`/`scatter`, `light_direct_initial_temporal`, `light_direct_spatial`, `light_direct_atrous_0..2` e `entity_light_readback`. | Coder (Hydrogen Low) / RG-09 | REQ-FG-06; AC-03 | Compila; `direct_restir` on/off (`F3`) sem hazards em `SYNCHRONIZATION_VALIDATION`. |
| **[x] RG-12** | **Passes de Path Tracing GI (`VS-24`), Composite e UI (`VS-25`).** Criar `src/engine/render_graph_passes_rt.odin` e `render_graph_passes_ui.odin`: migrar `rt_trace`, `rt_accumulate` (`side_effects`), `rt_denoise_0..2`, `composite_swapchain` e `ui_overlay` via `add_graphics_pass` declarativo (com inferência automática `LOAD`/`CLEAR` sem depender manualmente de `visible_count > 0`) + sink `present`. | Coder (Hydrogen Low) / RG-09 | REQ-FG-02, REQ-FG-03, REQ-FG-06; AC-03, AC-04 | Compila; `F10` (GI off) aciona Pass Culling real nos passes RT. |
| **[x] RG-13** | **Cutover do Loop Principal, Limpeza e Portão F2.** Substituir gravação manual em `main.odin` por `render_graph_build_and_execute(...)`; remover gravação/barreiras manuais obsoletas em `voxel_render.odin`, `voxel_rt.odin` e `voxel_entity_light.odin`. **Portão rígido F2:** rodar replay completo + captura/checagem Tracy antes de avançar para F3. | Coder (Hydrogen Low) / RG-10, RG-11, RG-12 | REQ-FG-06, REQ-FG-11, REQ-FG-12; AC-03, AC-04, AC-05, AC-09 | Replay com `SYNCHRONIZATION_VALIDATION` = `0 VUIDs`, `--full-teardown` com `untracked_frees = 0`, paridade visual e `telemetry.csv`/HUD 1:1. |

## Fase 3 — Pool Transiente com Memory Aliasing (VMA) e Resize Automático

| ID | Etapa e alterações | Subagente / Depende de | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- | --- |
| **[x] RG-14** | **Transient Resource Pool Único Compartilhado (Frostbite/Granite) com VMA `CAN_ALIAS`.** Criar `src/framegraph/transient_pool.odin`: `Aliased_Memory_Block` (`vma.AllocateMemory` `.CAN_ALIAS`), pool único compartilhado entre frames (sem multiplicar por `frames_in_flight`), cache estável de `VkImage` (`VK_IMAGE_CREATE_ALIAS_BIT`)/`VkImageView`/`VkBuffer` re-empacotado apenas em resize/reinício (zero hitch em `F3`/`F4`/`F10`), único `vma.Bind*Memory` no offset `0` por objeto e callbacks para `tracing_vram_alloc`/`free` (`VS-28`). | Neon Low → Coder (Hydrogen Low) / RG-07 | REQ-FG-07; AC-02, AC-05 | `odin test src/framegraph` + `--full-teardown` com `untracked_frees = 0`. |
| **[x] RG-15** | **Migrar Alvos Transientes para o Pool, Eliminar Resizes Manuais e Portão F3.** Converter `depth_buffer`, `gbuffer0..2`, `radiance`, `filtered_output`, `direct_radiance`, `direct_filtered`, 6× `hiz_rejected_*` e buffers Light Grid (`light_instances`, `light_id_table`, `light_grid_headers`, `light_grid_indices`) para o pool único (Sets 1/2/3 únicos atualizados só no init/resize); simplificar `recreate_swapchain()` e atualizar `config_device_bytes_required()`. **Portão rígido F3:** checagem Tracy + `0 VUIDs`. | Coder (Hydrogen Low) / RG-13, RG-14 | REQ-FG-07, REQ-FG-08, REQ-FG-12; AC-05, AC-06 | `0 VUIDs` (DCC/HTILE via `oldLayout = .UNDEFINED`), `untracked_frees = 0`, economia real medida em `VRAM/vma_allocations` no Tracy e resize contínuo estável. |

## Fase 4 — Async Compute Intra-Frame e Camada Extensível Vulkan 1.4

| ID | Etapa e alterações | Subagente / Depende de | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- | --- |
| **[x] RG-16** | **Suporte Multi-Fila (Async Compute + Timeline Semaphores) e Portão F4.** Estender `compiler.odin`, `barriers.odin` e `executor.odin` para particionar `.Graphics` vs `.Async_Compute`, gravar 2 command buffers/frame e inserir Timeline Semaphores automáticos entre filas (com espera em `app.timelineSemaphore` do frame $N-1$ para blocos aliased compartilhados e fallback para fila única quando `!has_async_compute`). Mover `light_collect_emitters` + `light_grid_build` para `.Async_Compute` em paralelo a `depth_prepass` / `G-Buffer MRT`. **Portão rígido F4:** checagem Tracy + `0 VUIDs`. | Neon Low → Coder (Hydrogen Low) / RG-13 | REQ-FG-09, REQ-FG-12; AC-05, AC-07 | `0 VUIDs` em `SYNCHRONIZATION_VALIDATION` com fila dedicada e fallback; sobreposição GPU visível no Tracy; `untracked_frees = 0`. |
| **[x] RG-17** | **Camada Extensível Opt-In Vulkan 1.4 (`Push Descriptors` + `BDA`).** Habilitar `bufferDeviceAddress` e `pushDescriptor` em `DeviceFeatureChain` (`engine_vukan.odin`) + `.SHADER_DEVICE_ADDRESS` nos buffers do pool/engine; expor `frame_graph_get_buffer_address` e `frame_graph_push_descriptors` exclusivamente como opt-in para novos passes futuros, preservando intactos os 14 shaders Slang atuais. | Coder (Hydrogen Low) / RG-15 | REQ-FG-10; AC-08 | Build limpo; device check funcional; `0 VUIDs`; 14 shaders Slang inalterados. |

## Fase 5 — Validação Integrada, Documentação, Captura Tracy e Commit

| ID | Etapa e alterações | Subagente / Depende de | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- | --- |
| **[x] RG-18** | **Documentação, Captura Tracy Final, Comparação de Performance e Commit.** Atualizar `docs/arquitetura.md`, `docs/manual-tecnico.md`, `docs/obsidian/docs/20-sistemas/sistema-frame-graph.md`, `.agents/skills/vox-performance-analysis/references/vox-tracy-zones.md`, frontmatter `VS-32`, `status.md` e `backlog.md` (fechar `BLK-38`). Capturar `bin/debug/<version>/tracy/VS-32_arquitetura_render_graph.tracy`, despachar coder (Hydrogen Low) para comparar vs `VS-32_baseline_pre.tracy`, anexar relatório na spec e commitar com `VS-32 — ...`. | Coder (Hydrogen Low) / RG-15, RG-16, RG-17 | REQ-FG-11, REQ-FG-12; AC-09, AC-10 | `git diff --check` limpo; captura íntegra; relatório nos ACs; working tree limpo após commit. |

## Mapa de Ondas (Execução Paralela de Subagentes)

```text
Onda 1:  RG-01 (ADR + Spec + Tasks) ──► [Aprovação do mantenedor]
Onda 2:  RG-02 (Baseline Tracy)  ||  RG-03 (Simulação Python)  ||  RG-08 (Queue Manager)
Onda 3:  RG-04 (Tipos + Builder)
Onda 4:  RG-05 (Compilador DFS + Pass Culling)
Onda 5:  RG-06 (Barreiras Sync2)
Onda 6:  RG-07 (Executor)
Onda 7:  RG-09 (Bridge na Engine)  ||  RG-14 (Transient Pool VMA)
Onda 8:  RG-10 (Passes Mundo)  ||  RG-11 (Passes Luz)  ||  RG-12 (Passes RT + UI)
Onda 9:  RG-13 (Cutover main.odin + validação 0 VUIDs)
Onda 10: RG-15 (Aliasing nos alvos transientes)  ||  RG-16 (Async Compute multi-fila)
Onda 11: RG-17 (Camada extensível BDA + Push Descriptors opt-in)
Onda 12: RG-18 (Docs + Captura Tracy + Comparação + Commit)
```
