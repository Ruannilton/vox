---
id: VS-30
titulo: Oclusão por Hi-Z em duas fases (Two-Phase Occlusion Culling)
tipo: especificacao
status_spec: aprovada
status_implementacao: concluida
status_validacao: em-validacao
depende_de:
  - VS-06
  - VS-08
  - VS-15
  - VS-16
  - VS-24
  - VS-27
bloqueada_por: []
requisitos:
  - REQ-HIZ-01
  - REQ-HIZ-02
  - REQ-HIZ-03
  - REQ-HIZ-04
  - REQ-HIZ-05
  - REQ-HIZ-06
  - REQ-HIZ-07
  - REQ-HIZ-08
  - REQ-HIZ-09
  - REQ-HIZ-10
ultima_atualizacao: 2026-11-29
---

# VS-30 — Oclusão por Hi-Z em duas fases (Two-Phase Occlusion Culling)

## Objetivo

Eliminar o envio para os mesh shaders de chunks, bricks (4×2×4), regiões coarse LOD (8³) e meshlets heavy que estejam inteiramente ocultos atrás de geometria mais próxima no depth buffer — sem introduzir pop-in em giros rápidos de câmera nem em edições de voxels (E1), preservando a equivalência visual pixel a pixel e fechando o item **BLK-06** do backlog.

## Rastreabilidade

- GOAL: [Arquitetura — Etapa 4 e 6.2](../../arquitetura.md) (culling hierárquico nos builders e LOD coarse), [[VS-06-culling-frustum|VS-06]] (não-escopo → BLK-06) e [[backlog|Backlog BLK-06]].
- Decisão: [[ADR-HIZ1-oclusao-hiz-two-phase|ADR-HIZ1]] (Two-Phase Occlusion Culling com pirâmide `R32_SFLOAT` em meia resolução e redução `MAX` — **bloqueia a aprovação desta spec**).
- Referência no código: `build_work_queue` ([render.slang](../../../src/assets/shaders/render.slang)), `build_coarse_work_queue` ([lod.slang](../../../src/assets/shaders/lod.slang)), `build_heavy_queue` ([heavy.slang](../../../src/assets/shaders/heavy.slang)), `voxel_render_prepare`/`voxel_render_record` ([voxel_render.odin](../../../src/engine/voxel_render.odin)) e `create_depth_buffer` ([engine_vukan.odin](../../../src/engine/engine_vukan.odin)).

## Requisitos

### Pirâmide de profundidade (Hi-Z)

- **REQ-HIZ-01** — `app.depthBuffer` (`D32_SFLOAT`, Standard-Z `LESS`, clear `1.0`) recebe `VK_IMAGE_USAGE_SAMPLED_BIT` e transições explícitas de layout (`DEPTH_ATTACHMENT_OPTIMAL` → `SHADER_READ_ONLY_OPTIMAL` → `DEPTH_READ_ONLY_OPTIMAL`).
- **REQ-HIZ-02** — A pirâmide Hi-Z é uma imagem 2D `VK_FORMAT_R32_SFLOAT` (`usage = {.SAMPLED, .STORAGE}`) com mip 0 de dimensão `max(1, ceil(width/2)) × max(1, ceil(height/2))` e cadeia completa até `1×1`. A redução usa operador **`MAX`** (compatível com Standard-Z), com janela 2×2 em dimensões pares e extensão conservadora **3×3** sempre que a dimensão da camada fonte for ímpar, garantindo zero perda de borda em qualquer resolução de swapchain.
- **REQ-HIZ-03** — A amostragem de consulta usa um `VkSampler` com `VK_SAMPLER_REDUCTION_MODE_MAX` (`samplerFilterMinmax`, core Vulkan 1.2) quando suportado pelo dispositivo, com fallback determinístico por 4 leituras explícitas (`Load`) caso indisponível.

### Projeção conservadora e teste AABB

- **REQ-HIZ-04** — O helper `aabb_occluded_by_hiz` em `common.slang` projeta os 8 cantos do AABB pela matriz VP correspondente à pirâmide. Se qualquer canto tiver `clip.w <= 0` ou `clip.z <= 0` (câmera dentro ou cruzando o plano near), retorna `false` (visível). Caso contrário, calcula o retângulo de tela clampado a `[0, 1]²`, escolhe o nível de mip conservador (`ceil(log2(max(width_px, height_px)))` ajustado à pegada 2×2) e retorna ocluído somente se `aabb_min_z > hiz_max_z`.

### Pipeline Two-Phase e integração com as 3 filas

- **REQ-HIZ-05** — **Fase 1 (oclusores):** `build_work_queue`, `build_coarse_work_queue` e `build_heavy_queue` testam frustum atual (`VS-06`), oclusão estrutural (B2 / coarse soterrado) e Hi-Z do frame N−1 (`previous_view_projection`). Itens sobreviventes entram na fila principal `[0 .. phase1_count)`; candidatos que passaram no frustum mas falharam no Hi-Z são gravados em buffers compactos de rejeitados (por frame em voo). O `depth_prepass` Fase 1 desenha apenas `[0 .. phase1_count)`.
- **REQ-HIZ-06** — **Fase 2 (desoclusão) e G-buffer único:** Após construir a pirâmide Hi-Z a partir do depth da Fase 1, builders de Fase 2 despachados via `vkCmdDispatchIndirect` sobre os rejeitados re-testam cada candidato contra o Hi-Z **do frame atual N** (`view_projection_matrix`). Itens que se revelaram visíveis são anexados no final da mesma fila `[phase1_count .. total_count)` (com argumentos indiretos dedicados para o `depth_prepass` Fase 2 com `loadOp = .LOAD`). O **G-buffer pass (`shade_voxel`)** permanece com um único `vkCmdDrawMeshTasksIndirectEXT` por tipo cobrindo `[0 .. total_count)`. Se a Fase 2 produziu itens, a pirâmide Hi-Z é atualizada ao fim do `depth_prepass` Fase 2 para alimentar o frame N+1.
- **REQ-HIZ-07** — **Invalidação e casos-limite:** `hiz_valid` é zerado no primeiro frame, após resize (`recreate_swapchain`), após corte/teleporte de câmera (`dist² > RT_CAMERA_CUT_DISTANCE_SQUARED`) ou quando o recurso está desativado. Com `hiz_valid == 0`, a Fase 1 envia todos os itens sobreviventes de frustum direto para a fila e a Fase 2 não executa trabalho (`count = 0`). Plantas com alpha-test (`VS-14`), transição dither Bayer de LOD (`VS-27`) e edições E1 (`VS-03`) permanecem 100% corretas sem falsos negativos.

### Configuração, orçamento, simulação e observabilidade

- **REQ-HIZ-08** — Seção `[occlusion]` em `vox.ini` / `vox_profiling.ini` (emenda `VS-08`) com `hiz = true|false` (default `true`) e atalho de runtime (ou evento de debug) para alternar Hi-Z on/off em testes A/B. `PushConstants` permanece inalterado em 92 B; pirâmide e buffers de rejeitados entram em `config_device_bytes_required()` e no rastreamento de VRAM (`VS-28`).
- **REQ-HIZ-09** — **Simulação Python (`tools/sim/hiz_sim.py`):** antes de alterar qualquer shader Slang, validar a construção da pirâmide `MAX` em resoluções pares e ímpares (incluindo 1920×1080, 1280×720, 1366×768 e 17×11), projeção AABB com near-plane clipping, ciclo Two-Phase com rotação brusca de câmera e remoção de oclusor (E1), comprovando **0 falsos negativos** contra um Z-buffer de referência.
- **REQ-HIZ-10** — **Observabilidade (Tracy + telemetria):** zonas GPU (`hiz_build_p1`, `hiz_build_p2`, `build_work_queue_p2`, `lod_build_work_queue_p2`, `build_heavy_queue_p2`, `depth_prepass_p2`) e CPU correspondentes, além de plots Tracy para contagem de itens na Fase 1, Fase 2 e taxa de descarte por fila (full, coarse, heavy).

## Escopo

- Alteração de usage e barreiras do `app.depthBuffer`.
- Novo módulo de recursos Hi-Z (imagem `R32_SFLOAT` + mip views + sampler `MAX` + UBO `HiZGlobals` + buffers de rejeitados por frame em voo + resize/teardown/VRAM tracking).
- Shaders `hiz.slang` (build mip 0 + downsample), helper `aabb_occluded_by_hiz` em `common.slang` e suporte Two-Phase em `render.slang`, `lod.slang` e `heavy.slang`.
- Seção `[occlusion]` em `config.odin` e arquivos `.ini`.
- Simulação `tools/sim/hiz_sim.py`.
- Instrumentação Tracy CPU/GPU e validação A/B (`hiz=false` vs `hiz=true`).

## Não escopo

- Migração da câmera/projeção para Reverse-Z (permanece Standard-Z; se adotado no futuro, vira spec própria).
- Culling de oclusão dentro do mesh shader ou por voxel individual (granularidade é chunk, brick 4×2×4, região coarse 8³ e meshlet heavy).
- Software rasterizer CPU de oclusores ou portais.
- Oclusão para raios de sombra/GI (`rt_trace` continua consultando a ocupação mundial).

## Dependências

- [[VS-06-culling-frustum|VS-06]] (frustum culling nos builders).
- [[VS-08-config-ini-provisionamento|VS-08]] (configuração INI e orçamento de VRAM).
- [[VS-15-tracy-profiler|VS-15]] e [[VS-16-instrumentacao-detalhada|VS-16]] (zones CPU/GPU e plots).
- [[VS-24-path-tracing-gi|VS-24]] (depth pre-pass separado do G-buffer MRT e `previous_view_projection`).
- [[VS-27-lod-renderizacao-voxels|VS-27]] (fila coarse LOD e transição dither Bayer).
- [[ADR-HIZ1-oclusao-hiz-two-phase|ADR-HIZ1]] — **pendente; bloqueia a aprovação desta spec**.

## Interfaces e recursos

| Recurso | Formato / Layout | Proprietário | Observação |
| --- | --- | --- | --- |
| `hiz_pyramid` | `R32_SFLOAT`, `ceil(w/2) × ceil(h/2)`, mips até `1×1` | `voxel_hiz` (novo módulo `src/engine/voxel_hiz.odin`) | Recriado em `recreate_swapchain`; ~2,7 MiB em 1080p |
| `hiz_sampler` | `NEAREST`, `CLAMP_TO_EDGE`, `REDUCTION_MODE_MAX` | `voxel_hiz` | Fallback 4× `Load` se `!samplerFilterMinmax` |
| `hiz_globals_ubo` | UBO dinâmico (128 B/frame): `prev_vp`, `curr_vp`, `hiz_size`, `mip_count`, `flags` | `voxel_hiz` | Sem alterar `PushConstants` (92 B) |
| `hiz_rejected_*` | SSBOs por frame em voo (chunks/bricks full, chunks/regiões coarse, chunks/bricks heavy + contadores indirect) | `voxel_hiz` / `voxel_gpu` | Capacidade derivada de `visible_capacity` / `coarse_visible_capacity`; overflow degrada para "visível na Fase 1" |

- **Regra 5 do `AGENTS.md`:** orçamento 256v/192t dos mesh shaders permanece garantido por construção.
- **Comportamento sob overflow do buffer de rejeitados:** se o buffer de rejeitados atingir a capacidade na Fase 1, o item **não** é descartado — ele é enviado diretamente para a fila da Fase 1 (degradação conservadora, zero falsos negativos).

## Cenários

### Cenário de sucesso

- **Dado** mundo materializado (`vision = 20`, `lod.radius_coarse = 24`) com montanha ou parede sólida bloqueando parte do horizonte.
- **Quando** a câmera olha para o obstáculo, gira rapidamente ou atravessa o terreno.
- **Então** a contagem de itens nas filas indiretas cai expressivamente para a geometria atrás do oclusor, a imagem final no G-buffer/composite é **equivalente pixel a pixel** à execução com `occlusion.hiz = false` (zero pop-in), e o tempo de GPU de `draw_mesh`/`lod_draw_mesh` reduz.

### Falhas e concorrência

- **Resize / minimize / primeiro frame / teleporte:** `hiz_valid` vai a `0`; Fase 1 desenha tudo que passa no frustum; Fase 2 tem `dispatch = (0, 0, 0)` (nenhum trabalho desperdiçado); pirâmide é reconstruída para o frame seguinte.
- **Edição E1 removendo parede sólida:** no mesmo frame em que `apply_voxel_edits` abre o buraco, o `depth_prepass` Fase 1 já renderiza o buraco aberto; a Fase 2 re-testa os chunks/bricks atrás dele contra o depth atualizado e os desenha no mesmo frame.
- **Overflow do buffer de rejeitados:** item vai para a Fase 1 (conservador); contador de overflow sinalizado para diagnóstico.

## Critérios de aceitação

| ID | Critério verificável | Validação planejada | Evidência |
| --- | --- | --- | --- |
| VS-30-AC-01 | Pirâmide `MAX` 2×2/3×3 conservadora em resoluções pares e ímpares com 0 falsos negativos | `python tools/sim/hiz_sim.py` (matriz de resoluções, near-plane, rotação brusca, E1) | **Verificado**: `1884 passaram, 0 falharam` (`1920×1080`, `1280×720`, `1366×768`, `17×11`, `1×1`, 4×Load vs `samplerFilterMinmax`, 0 falsos negativos) |
| VS-30-AC-02 | `occlusion.hiz` no INI com validação fatal de inválidos e default `true`; VRAM contabilizada em `config_device_bytes_required()` | Bateria de testes INI + log `validação de máquina OK` + pool `"VRAM"` Tracy | **Verificado**: `hiz=talvez` e chave desconhecida fatais antes da janela; default `true`; `vma_allocations` = `1.038.689.632 B` (+65,56 MB vs pré-VS-30) |
| VS-30-AC-03 | Zero erros de validação Vulkan (`spirv-val` + validation layers + `--full-teardown`), inclusive durante resize | `slangc` + `spirv-val` + smoke com validation layers e resize/teardown | **Verificado**: todos os `.spv` válidos em `spirv-val`; smokes `vox.exe` e `vox_tracy.exe` com `--full-teardown` = 0 VUIDs / 0 erros |
| VS-30-AC-04 | Equivalência visual (zero pop-in e zero falsos negativos) entre `hiz=true` e `hiz=false` em câmera estática, pan rápido, plantas (VS-14), dither LOD (VS-27) e remoção de bloco E1 (VS-03) | Comparação A/B de screenshots no mesmo replay (`VS-07`) e inspeção visual | **Parcial (manual pendente)**: `hiz_sim.py` 0 falsos negativos em pan/E1; replay de 30s (`applied=24`) concluído sem erros; inspeção visual de screenshots A/B pendente com mantenedor (toggle `F4`) |
| VS-30-AC-05 | Redução mensurável de itens nas filas indiretas (`work_queue`, `coarse_work_queue`, `heavy_queue_state`) atrás de oclusores | Plots Tracy / readback de contagem Fase 1 + Fase 2 vs baseline `hiz=false` | **Verificado indiretamente via GPU**: `depth_prepass` caiu 24–39% e `draw_mesh` caiu 17–30% nas fases com oclusão (`look_around`, `walk_sprint`, `distant_teleport`), `depth_prepass_p2` rodou em 2.288/7.203 frames |
| VS-30-AC-06 | Ganho líquido de performance GPU em cenas com oclusão e sem regressão > 3% em cenas abertas (céu/topo) | Capturas Tracy `VS-30_baseline_hiz_off.tracy` vs `VS-30_oclusao_hiz.tracy` no mesmo replay via `run_tracy.bat` + comparação | **Verificado**: `VS-30_oclusao_hiz.tracy` vs `VS-30_baseline_hiz_off.tracy` (mesmo binário, `benchmark_replay.jsonl` 30s): frame médio `4.951 → 3.934 ms` (**-20.5%**), mediana `3.597 → 2.785 ms` (**-22.6%**), `p95` `9.454 → 7.900 ms` (**-16.4%**), `fps_med` `278.0 → 359.0` (**+29.1%**); overhead Hi-Z `hiz_build_p1=0.033 ms`, `hiz_build_p2=0.032 ms` |
| VS-30-AC-07 | Rastreamento completo de VRAM sem vazamentos (`untracked_frees = 0` em resize e `--full-teardown`) | Log de teardown + captura Tracy (VS-28) | **Verificado**: `tracing_memory_on_shutdown: untracked_frees ram=0 vram=0 vram_blocks=0` |

## Tarefas da especificação

- [x] Vincular todos os requisitos e rastreabilidade (BLK-06, VS-06, VS-24, VS-27).
- [x] Definir escopo, não escopo, recursos e invariantes.
- [x] Cobrir sucesso, falhas, invalidações e casos-limite (E1, dither LOD, plantas, near-plane).
- [x] Definir critérios de aceitação e validações reproduzíveis.
- [x] Gerar arquivo de tarefas de implementação (`VS-30-oclusao-hiz-tasks.md`).
- [x] Obter ratificação da [[ADR-HIZ1-oclusao-hiz-two-phase|ADR-HIZ1]] e aprovação desta spec pelo mantenedor.

## Tarefas de implementação

Detalhadas em [[VS-30-oclusao-hiz-tasks|VS-30 — Tarefas de implementação]] (bloqueadas até aprovação desta spec e aceite da ADR-HIZ1).

## Questões abertas

- Nenhuma além da ratificação da [[ADR-HIZ1-oclusao-hiz-two-phase|ADR-HIZ1]] (Two-Phase + mip 0 em meia resolução `ceil(w/2) × ceil(h/2)`).

## Histórico

- 2026-11-29 — Spec registrada em revisão (`em-revisao`), bloqueada pela ADR-HIZ1; arquivo de tasks `VS-30-oclusao-hiz-tasks.md` criado.
- 2026-11-29 — `ADR-HIZ1` aceita e `VS-30` aprovada pelo mantenedor; F0–F7 implementadas (`tools/sim/hiz_sim.py` 1884/1884, `src/engine/voxel_hiz.odin`, `hiz.slang`, Two-Phase em `render.slang`/`lod.slang`/`heavy.slang`, orquestração em `voxel_render.odin`, docs e capturas `VS-30_baseline_pre.tracy`, `VS-30_baseline_hiz_off.tracy` e `VS-30_oclusao_hiz.tracy` no replay `benchmark_replay.jsonl`); aguarda inspeção visual A/B manual (AC-04) do mantenedor.
