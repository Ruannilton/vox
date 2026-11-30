---
id: VS-31
titulo: Emissão unificada de luz por entidades e luzes de área (Aura)
tipo: especificacao
status_spec: aprovada
status_implementacao: concluida
status_validacao: em-validacao
depende_de:
  - VS-03
  - VS-08
  - VS-12
  - VS-15
  - VS-16
  - VS-21
  - VS-23
  - VS-24
  - VS-26
  - VS-27
  - VS-28
bloqueada_por: []
requisitos:
  - REQ-ELIGHT-01
  - REQ-ELIGHT-02
  - REQ-ELIGHT-03
  - REQ-ELIGHT-04
  - REQ-ELIGHT-05
  - REQ-ELIGHT-06
  - REQ-ELIGHT-07
  - REQ-ELIGHT-08
  - REQ-ELIGHT-09
  - REQ-ELIGHT-10
  - REQ-ELIGHT-11
  - REQ-ELIGHT-12
ultima_atualizacao: 2026-11-29
---

# VS-31 — Emissão unificada de luz por entidades e luzes de área (Aura)

## Objetivo

Suportar emissão de luz escalável e fisicamente consistente por entidades arbitrárias (blocos hoje; mobs, NPCs e partículas no futuro) nos perfis **Point** (360°), **Spot** (cônica), **Directional** e **Aura** (luz suave e difusa emanando da extensão/volume do objeto), declarada de forma data-driven em `assets/blocks.json`, sem teto arbitrário pequeno de instâncias em cena, projetando sombras diretas/suaves dentro de `shadow_distance`, atravessando objetos transparentes e alimentando tanto a iluminação direta (ReSTIR DI guiado por World-Space Light Grid 3D) quanto a iluminação global de 1 bounce (`rt_trace` NEE).

## Rastreabilidade

- GOAL: [Arquitetura — Etapas 5 e 6.1](../../arquitetura.md), [[VS-23-iluminacao-gpu-raycast|VS-23]], [[VS-24-path-tracing-gi|VS-24]], [[VS-26-sparse-voxel-templates-rt|VS-26]], [[VS-27-lod-renderizacao-voxels|VS-27]] e [[backlog|Backlog BLK-13]] (emissão data-driven via JSON).
- Decisão: [[ADR-L2-emissores-entidades-luz|ADR-L2]] (Opção C — aceita em 2026-11-29).
- Referência no código: `common.slang`, `lighting.slang`, `rt.slang`, `voxel.slang`, `edit.slang`, `src/engine/voxel_light.odin`, `src/engine/voxel_rt.odin`, `src/engine/voxel_assets.odin`, `src/engine/config.odin`, `assets/blocks.json`.

## Requisitos

### Modelo de dados data-driven e instâncias unificadas

- **REQ-ELIGHT-01** — **Definição data-driven (`LightEmitterDefinition`, 80 B, Set 0 binding 40):** `BlockDefinition` preserva exatamente 80 B, reutilizando `padding_2 @ 40` como `emitter_def_index` (`0` = não emissor; `1..M` = índice em `light_emitter_definitions`) e mantendo `emission_color @ 48` exclusivamente para a auto-emissão visual da superfície. `assets/blocks.json` passa a aceitar `"emission": [r,g,b]`, `"cast_shadows": bool` opcional e `"light": { ... }` opcional por bloco (ou referência por nome a uma seção opcional `"emitters"` do documento), com validação fatal antes de `CreateEngine` em `src/engine/voxel_assets.odin` e espelho offline em `tools/sim/assets_check.py`. Atualiza o bloco `"tocha"` (`id: 15`) com emissor `Point` + flicker e adiciona bloco demonstrativo `"cristal"` (`id: 16`) com emissor `Aura`.
- **REQ-ELIGHT-02** — **Instância unificada de runtime (`LightInstance`, 64 B, Set 3):** struct única de 64 B (`position`, `range`, `color_intensity`, `packed_meta` com tipo/flags/`stable_id`, `param_vec`, `param_scalar`, `emitter_voxel`, `packed_extra`) consumida de forma idêntica por blocos expandidos na GPU, entidades dinâmicas submetidas via API CPU (`voxel_light_submit_entity`, incluindo a tocha do jogador em `F6`) e futuras partículas GPU via append atômico em compute.
- **REQ-ELIGHT-03** — **Perfis ópticos (`Point`, `Spot`, `Directional`, `Aura`):**
  - `Point` (`0`): emissão 360° a partir de `local_offset` (rotacionável pelo yaw do bloco/entidade), `source_radius`, atenuação inverso-quadrática suavizada e janela $C^1$ em `range`.
  - `Spot` (`1`): cone direcional definido por `direction`, `cos_inner`, `cos_outer` e falloff angular suave.
  - `Directional` (`2`): feixe direcional local delimitado por volume/alcance e `angular_radius`.
  - `Aura` (`3`): emissão difusa sobre a extensão do objeto (`half_extents` em caixa AABB/OBB ou elipsoide + `edge_softness`), sorteando pontos sobre a superfície/volume visível ao receptor sem singularidade $1/d^2$ e produzindo penumbra física suave proporcional à extensão da fonte.

### Descoberta GPU-driven e aceleração espacial

- **REQ-ELIGHT-04** — **Bitmask de bricks emissores por slot B1 (`chunk_emitter_masks`, Set 0 binding 41):** buffer de `33 uint32` por `storage_slot_index` (`132 B/slot`: 1.024 bits `brick_has_emitter` + 1 word sumário), atualizado sem pass adicional dentro de `pack_chunk` (`voxel.slang`) e dentro do loop de `dirty_bricks` de `apply_voxel_edits` (`edit.slang`), seguindo estritamente o ciclo de vida B1 e a reciclagem de chunks `EMPTY` (`VS-10`).
- **REQ-ELIGHT-05** — **Coleta por frame e coalescência sandbox (`light_collect_emitters`):** varre `chunk_grid` dentro da bolha ativa, descarta chunks ausentes, `EMPTY` ou com `sumário == 0` em 1 leitura, avalia flicker/pulso na GPU via `time_seconds`, coalesce bricks densos com múltiplos voxels contíguos do mesmo bloco `Aura` em 1 instância agregada por brick quando aplicável, mescla `dynamic_entity_lights` e aplica o teto de segurança configurável `max_light_instances` (default `16384`) sem escrita fora de bounds e registrando overflow em contador explícito.
- **REQ-ELIGHT-06** — **World-Space Light Grid 3D:** grade 3D de células `8×8×8 u` centrada na câmera cobrindo o alcance ativo, construída em compute por frame (`light_grid_count` + prefix sum + `light_grid_scatter`) sobre `light_instances[]` e compartilhada pelo solver direto, shading distante sem sombra e NEE da GI.

### Solver direto, visibilidade, GI e compatibilidade

- **REQ-ELIGHT-07** — **Solver direto escalável (ReSTIR DI + filtro à-trous + fallback determinístico):** o Sol permanece determinístico no composite fora do ReSTIR. Luzes locais são resolvidas em compute via ReSTIR DI guiado pela World-Space Light Grid (`16 B/px` ping-pong, RIS inicial da célula, reuso temporal validado reavaliando posição/intensidade/flicker do frame corrente, 1 passe espacial e 1–2 passes à-trous demodulados por albedo), mantendo $O(1)$ `trace_occluded`/pixel independente da densidade de luzes e degenerando para zero ruído em 1 luz pontual isolada. Modo determinístico `direct_restir = false` (Top-$K$ da célula sem temporal) disponível via INI/debug toggle.
- **REQ-ELIGHT-08** — **Transparência, cutout e prevenção de auto-oclusão:** `trace_occluded` (`lighting.slang`) e `trace_ray` (`rt.slang`) verificam `BLOCK_DEFINITION_FLAG_TRANSPARENT` antes de intersectar geometria `vmesh`/`HEAVY`/`SPARSE_PRESENT`, ignorando blocos transparentes salvo quando `BLOCK_DEFINITION_FLAG_CAST_SHADOWS` (bit 2) estiver ativo. `trace_occluded` recebe `ignore_emitter_voxel` além de `own_voxel`, eliminando auto-oclusão quando a fonte nasce dentro de um bloco com geometria (`torch.vmesh`, `cristal`).
- **REQ-ELIGHT-09** — **Range de sombra (`shadow_max_distance`) e coerência com LOD:** nenhum shadow ray é disparado para superfícies além de `shadow_max_distance` da câmera (com fade suave nos últimos 15% do alcance; anel coarse `VS-27` nunca dispara shadow rays), `t_max = min(dist_to_light, shadow_max_distance)` em toda chamada a `trace_occluded`, e `desired_full_vision` em `config.odin` inclui `shadow_distance` no `max(...)`.
- **REQ-ELIGHT-10** — **NEE em `rt_trace` (GI) e desativação padrão do `light_pool`:** `rt_trace` consulta a World-Space Light Grid no hit secundário para amostrar 1 luz local (NEE), fazendo blocos emissivos e entidades contribuírem à GI difusa. `[lighting] legacy_block_light` assume default `false`, omitindo a alocação de `light_pool` e os passes `light_seed`/`light_propagate` quando desativado.

### Configuração, contratos Vulkan, simulação e observabilidade

- **REQ-ELIGHT-11** — **Configuração INI, Descriptor Set 3 e orçamento de VRAM:** seção `[lighting]` em `config.odin`/`.ini` (`direct_restir`, `legacy_block_light`, `max_light_instances`, parâmetros de grid); validação de `maxBoundDescriptorSets >= 4`; contabilização exata dos buffers de Set 0 (bindings 40–41) e Set 3 (bindings 0–7) em `config_device_bytes_required()`; rastreamento `tracing_vram_alloc`/`tracing_vram_free` (`VS-28`); `PushConstants` preservado em 92 B.
- **REQ-ELIGHT-12** — **Simulação Python (`tools/sim/entity_light_sim.py`) e observabilidade Tracy:** simulação Python obrigatória antes de alterar shaders Slang + zones CPU/GPU (`light_collect_emitters`, `light_grid_build`, `light_direct_restir`, `light_direct_denoise`) e plots (`light_active_instances`, `light_dynamic_entities`, `light_instances_overflow`, `light_grid_nonempty_cells`).

## Escopo

- Contratos de dados `LightEmitterDefinition` (80 B) e `LightInstance` (64 B), extensão de `BlockDefinition` (80 B) e parser de `assets/blocks.json` (`"light"`, `"emission"`, `"cast_shadows"`).
- Módulo `src/engine/voxel_entity_light.odin` (Set 3, pipelines compute, resize/teardown, API `voxel_light_submit_entity`, migração da tocha `F6`).
- Atualização de `pack_chunk` (`voxel.slang`) e `apply_voxel_edits` (`edit.slang`) para `chunk_emitter_masks`.
- Novo shader `src/assets/shaders/entity_light.slang`, correções em `lighting.slang` e integração NEE/composite em `rt.slang`.
- Extensões em `config.odin`, `engine_vukan.odin`, `voxel_gpu.odin`, `voxel_light.odin`, `voxel_render.odin`, `voxel_rt.odin` e `assets/blocks.json` (`tocha` + `cristal`).
- Simulações `tools/sim/entity_light_sim.py` e `tools/sim/assets_check.py`.
- Instrumentação Tracy CPU/GPU/plots e validação comparativa contra baseline.

## Não escopo

- Translucidez colorida com refração ou ordenação OIT (`BLK-29`).
- Sombras volumétricas em névoa atmosférica / god-rays.
- Hardware ray query (`VK_KHR_ray_query`) ou BLAS de instâncias.
- Remoção física definitiva do código legado de `light_pool` antes do aceite final desta spec (permanece opcional atrás de `legacy_block_light = true`).
- Sistemas de IA/física completos de mobs, NPCs ou emissores de partículas GPU (a spec entrega o contrato e a API/buffer de submissão que eles consumirão).

## Dependências

- [[VS-03-edicao-e1|VS-03]] (atualização imediata de `chunk_emitter_masks` em `apply_voxel_edits`).
- [[VS-08-config-ini-provisionamento|VS-08]] (configuração `[lighting]` e validação de orçamento VRAM).
- [[VS-12-assets-json|VS-12]] e [[VS-21-texturas-nearest-flip-stb-faces|VS-21]] (`assets/blocks.json` e `BlockDefinition` 80 B).
- [[VS-15-tracy-profiler|VS-15]], [[VS-16-instrumentacao-detalhada|VS-16]] e [[VS-28-tracy-memory-ram-vram|VS-28]] (zones CPU/GPU, plots e rastreamento VRAM).
- [[VS-23-iluminacao-gpu-raycast|VS-23]] (`trace_occluded`, `chunk_grid`, `LightGlobals`, `light_pool` legado).
- [[VS-24-path-tracing-gi|VS-24]] (G-buffer MRT, Set 1, `rt_trace`, histórico/SVGF e composite).
- [[VS-26-sparse-voxel-templates-rt|VS-26]] (`sparse_intersect_voxel` em `trace_occluded` / `trace_ray`).
- [[VS-27-lod-renderizacao-voxels|VS-27]] (`desired_full_vision` coerente com `shadow_distance` e anel coarse sem shadow rays).
- [[ADR-L2-emissores-entidades-luz|ADR-L2]] — **aceita em 2026-11-29**.

## Interfaces e recursos

| Recurso | Set / Binding | Formato / Layout | Proprietário | Observação |
| --- | --- | --- | --- | --- |
| `light_emitter_definitions` | Set 0 / 40 | `StructuredBuffer<LightEmitterDefinition>` (80 B × até 256+N) | `voxel_gpu` / `voxel_assets` | Preenchido no init; `0` reservado (sem emissão) |
| `chunk_emitter_masks` | Set 0 / 41 | `RWStructuredBuffer<uint>` (33 words × `resident_slots`) | `voxel_gpu` | ~1,0–3,3 MiB; ciclo B1 e VS-10 |
| `light_instances` | Set 3 / 0 | `RWStructuredBuffer<LightInstance>` (64 B × `max_light_instances`) | `voxel_entity_light` | ~1 MiB para 16.384 instâncias |
| `dynamic_entity_lights` | Set 3 / 1 | `StructuredBuffer<LightInstance>` (ring `frames_in_flight`) | `voxel_entity_light` | Submissão CPU por frame (`F6`, futuros mobs/NPCs) |
| `light_grid_headers` | Set 3 / 2 | `RWStructuredBuffer<uint2>` (células 8³ na bolha) | `voxel_entity_light` | `offset`, `count` por célula |
| `light_grid_indices` | Set 3 / 3 | `RWStructuredBuffer<uint>` | `voxel_entity_light` | Índices compactados em `light_instances` |
| `di_reservoirs_a` / `b` | Set 3 / 4..5 | `RWStructuredBuffer<uint4>` (16 B/px ping-pong) | `voxel_entity_light` | Recriados no resize (`recreate_swapchain`) |
| `direct_radiance_image` / `filtered` | Set 3 / 6..7 | `RWTexture2D<float4>` (`RGBA16F`) | `voxel_entity_light` | Recriados no resize; ~32 MiB em 1080p |

- **Invariante de PushConstants:** permanece em **92 B** (sem alterações).
- **Orçamento de memória:** `config_device_bytes_required()` contabiliza integralmente Set 0 (40–41) e Set 3 (0–7) e omite `light_pool` quando `legacy_block_light = false`.

## Cenários

### Cenário de sucesso

- **Dado** terreno carregado com blocos `tocha` (`Point` com flicker), blocos `cristal` (`Aura` suave), obstáculos opacos, blocos transparentes (`poppy`, `dandelion`, futuros vidros) e a tocha dinâmica do jogador (`F6`).
- **Quando** a câmera se move, gira, coloca/remove centenas de tochas ou cristais via E1 (`VS-03`) e alterna entre cena próxima e horizonte coarse (`VS-27`).
- **Então** todas as fontes dentro da bolha iluminam com sombras diretas/suaves corretas no range `shadow_max_distance`, atravessam objetos transparentes, não sofrem auto-oclusão, contribuem à GI difusa via NEE (`rt_trace`), e o tempo de GPU permanece estável com $O(1)$ shadow rays por pixel.

### Falhas e concorrência

- **Overflow de `max_light_instances`:** ao exceder o teto em cenário sandbox extremo, o coletor descarta o excedente de forma segura (sem escrita fora de bounds) e sinaliza `light_instances_overflow` no plot Tracy.
- **Edição E1 removendo/adicionando emissor:** `apply_voxel_edits` atualiza `chunk_emitter_masks` no mesmo frame antes da coleta; o ReSTIR DI revalida visibilidade e existência por frame sem exigir invalidação cega global nem deixar luzes fantasmas.
- **Resize / corte de câmera / alternância `direct_restir`:** reservatórios e targets `RGBA16F` são recriados com `untracked_frees = 0`; cortes/resize invalidam histórico temporal sem VUIDs nem leitura fora dos limites.
- **Chunk `EMPTY` ou descarregamento B1:** slots devolvidos não participam da coleta; `chunk_grid` inválido impede leitura de máscaras obsoletas.

## Critérios de aceitação

| ID | Critério verificável | Validação planejada | Evidência |
| --- | --- | --- | --- |
| VS-31-AC-01 | Perfis `Point`, `Spot`, `Directional` e `Aura` (caixa/elipsoide sem singularidade), descoberta por bitmask+coalescência, Light Grid 3D e convergência ReSTIR DI vs referência Monte Carlo corretos em simulação | `python tools/sim/entity_light_sim.py` + `tools/sim/assets_check.py` | **Verificado**: `entity_light_sim.py` (`exit 0`), `assets_check.py assets/blocks.json` (`exit 0`), `opacity_sim.py` (`exit 0`), `trace_sim.py` (`exit 0`), `hiz_sim.py` (`1884/1884`) |
| VS-31-AC-02 | Schema `"light"`, `"emission"`, `"cast_shadows"` em `assets/blocks.json` (`tocha` id 15, `cristal` id 16) com validação fatal em campos inválidos e paridade `BlockDefinition` 80 B / `LightEmitterDefinition` 80 B / `LightInstance` 64 B | `#assert` em compilação Odin + bateria de testes de JSON inválido | **Verificado**: `#assert` de tamanho/offset passando em `odin test ./src/engine` (4/4) e `odin build`; casos negativos em `entity_light_sim.py` + INI `[lighting] max_light_instances=9999999` falhou pré-janela (`exit 1`) |
| VS-31-AC-03 | Coleta GPU-driven via `chunk_emitter_masks` sem pass extra em `pack_chunk`/`apply_voxel_edits` e atualização imediata no mesmo frame após adição/remoção E1 | Replay com colocação/remoção de tochas e cristais via E1 + inspeção visual/contadores | **Parcialmente verificado**: replay dirigido `bin/debug/0.1.53/events/vs31_lighting_validation.jsonl` aplicou `AddBlock`/`RemoveBlock` de `tocha` (`15`), `cristal` (`16`), `poppy` (`9`) e `pedra` (`3`) com `applied=12 noop=0 rejected=0`; inspeção visual interativa pendente |
| VS-31-AC-04 | Suporte a dezenas/centenas de luzes simultâneas + entidade dinâmica (`F6` / submissão CPU) com custo $O(1)$ shadow rays/pixel e sem ghosting em movimento | Stress sandbox com centenas de fontes + captura Tracy comparativa | **Verificado (telemetria/benchmark)**: `light_dynamic_entities=1`, `light_active_instances=1`, `light_instances_overflow=0`, `light_grid_nonempty_cells=64..125`; stress visual sandbox com centenas de fontes em sessão interativa pendente |
| VS-31-AC-05 | Luz `Aura` gera emissão volumétrica suave com penumbra física proporcional à extensão e sem estouro junto à superfície | Inspeção visual A/B (`cristal` próximo a paredes/chão) + `entity_light_sim.py` | **Parcialmente verificado**: penumbra suave e finitude junto ao contato provados em `entity_light_sim.py` + replay sem warnings; **inspeção visual A/B pelo mantenedor pendente** |
| VS-31-AC-06 | Luzes atravessam objetos `TRANSPARENT` sem `CAST_SHADOWS`, respeitam `CAST_SHADOWS` quando ativo, não sofrem auto-oclusão no bloco emissor e respeitam `shadow_max_distance` (sem raios no coarse) | Cenário dirigido (tocha + flor/cristal + parede + distância > `shadow_max_distance`) + `config.odin` | **Verificado em simulação/replay**: `block_occludes_light` e `shadow_distance_fade` ativos em `common.slang`/`lighting.slang`, `shadow_distance` incluído em `desired_full_vision`, replay `vs31_lighting_validation.jsonl` verde; inspeção visual de cena aberta/coarse pendente |
| VS-31-AC-07 | NEE em `rt_trace` propaga bounce indireto de tochas/cristais/entidades; `[lighting] legacy_block_light=false` omite `light_pool` e `light_relight` | Teste A/B `F10`/`F11` (isolamento indireto) + log de VRAM sem `light_pool` | **Verificado**: `[lighting] legacy_block_light=false` eliminou `light_relight` e `light.jobs_build` (-100%), reduzindo `VRAM/device_local_used` de `1.165.955.136 B` para `909.733.888 B` (`-244,35 MiB / -21,98%`); `F10`/`F11`/`F5` exercitados no replay |
| VS-31-AC-08 | Zero erros de validação Vulkan (`spirv-val` + validation layers + resize + `--full-teardown`) e `untracked_frees = 0` (`VS-28`) | `slangc` + `spirv-val` + smoke com validation layers e `--full-teardown` | **Verificado**: `slangc` + `spirv-val` 10/10 `.spv` (`exit 0`); replay `--full-teardown` com `VK_LAYER_KHRONOS_validation` + Synchronization Validation com **0 VUIDs**, **0 warnings** e `untracked_frees ram=0 vram=0 vram_blocks=0` |
| VS-31-AC-09 | Instrumentação Tracy completa (CPU/GPU zones + plots) e captura final `bin/debug/<version>/tracy/VS-31_emissores_entidades_luz.tracy` dentro do orçamento de frame | `run_tracy.bat` + `tracy-capture` + relatório comparativo vs `VS-31_baseline_pre.tracy` | **Verificado**: `VS-31_emissores_entidades_luz.tracy` vs `VS-31_baseline_pre.tracy` (`fps_med 199.5 → 178.2`, `mean_ms 5.817 → 6.273 ms` (+7.84%), `max_ms 35.139 → 33.773 ms` (-3.89%), `composite 0.508 → 0.288 ms` (-43.24%), `VRAM -244.35 MiB`; ver tabela abaixo) |
| VS-31-AC-10 | Documentação Obsidian, `docs/arquitetura.md` e `docs/manual-tecnico.md` atualizados e consistentes | Revisão cruzada + `git diff --check` | **Verificado**: docs, tracking e `vox-tracy-zones.md` atualizados + `git diff --check` limpo + auditoria Regra 0 |

### Evidências de Performance (Tracy Profiler `0.1.53`)

Comparação reproduzível via `benchmark_replay.jsonl` (`30,0 s`) entre `bin/debug/0.1.53/tracy/VS-31_baseline_pre.tracy` (`VS-31_baseline_pre_exports/`) e `bin/debug/0.1.53/tracy/VS-31_emissores_entidades_luz.tracy` (`VS-31_emissores_entidades_luz_exports/`):

| Métrica | Baseline (pré-VS-31) | Pós-VS-31 | Delta |
| --- | ---: | ---: | ---: |
| `fps_med` | 199,5 | 178,2 | -10,68% |
| `frame mean_ms` / `median_ms` | 5,817 / 5,013 ms | 6,273 / 5,612 ms | +7,84% / +11,95% |
| `frame p95_ms` / `max_ms` | 12,578 / 35,139 ms | 12,912 / 33,773 ms | +2,66% / -3,89% |
| GPU `light_collect_emitters` (mean) | — | 0,029 ms | novo |
| GPU `light_grid_build` (mean) | — | 0,051 ms | novo |
| GPU `light_direct_restir` (mean) | — | 0,626 ms | novo |
| GPU `light_direct_denoise` (mean) | — | 0,527 ms | novo |
| GPU `light_relight` (legado, mean) | 0,677 ms (n=2673) | 0 ms (`legacy_block_light=false`) | -100,00% |
| GPU `composite` (mean) | 0,508 ms | 0,288 ms | -43,24% |
| GPU `rt_trace` / `rt_denoise` (mean) | 0,921 / 0,397 ms | 0,890 / 0,351 ms | -3,41% / -11,61% |
| `VRAM/device_local_used` | 1 165 955 136 B | 909 733 888 B | -244,35 MiB (-21,98%) |
| `VRAM/vma_allocations` | 1 046 346 144 B | 791 187 488 B | -243,34 MiB (-24,39%) |
| `light_instances_overflow` (max) | — | 0 | sem overflow |

## Tarefas da especificação

- [x] Vincular requisitos (`REQ-ELIGHT-01`..`12`) e rastreabilidade com `ADR-L2` e `BLK-13`.
- [x] Definir escopo, não escopo, contratos de dados (Set 0 e Set 3) e invariantes.
- [x] Cobrir cenários de sucesso, falhas (overflow, E1, resize, corte de câmera) e critérios de aceitação.
- [x] Gerar arquivo de tarefas de implementação (`VS-31-emissores-entidades-luz-tasks.md`).
- [x] Submeter à revisão e obter aprovação do mantenedor.

## Tarefas de implementação

Detalhadas em [[VS-31-emissores-entidades-luz-tasks|VS-31 — Tarefas de implementação]].

## Questões abertas

- Nenhuma crítica — aguarda revisão e aprovação da spec pelo mantenedor (incluindo autorização para iniciar implementação com as validações manuais de `VS-23`/`VS-24`/`VS-27` pendentes).

## Histórico

- 2026-11-29 — Spec criada em `em-revisao` após aceite da Opção C da [[ADR-L2-emissores-entidades-luz|ADR-L2]]; arquivo de tarefas `VS-31-emissores-entidades-luz-tasks.md` criado.
- 2026-11-29 — Spec aprovada pelo mantenedor; iniciada implementação das fases F0–F7.
- 2026-11-29 — Implementação F0–F7 concluída (`status_implementacao: concluida`, `status_validacao: em-validacao`): simulações/testes verdes, 10/10 `.spv` válidos no `spirv-val`, replay dirigido `bin/debug/0.1.53/events/vs31_lighting_validation.jsonl` com `--full-teardown` zerado (`0 VUIDs`, `0 warnings`, `untracked_frees=0`) e comparação Tracy (`VS-31_emissores_entidades_luz.tracy` vs `VS-31_baseline_pre.tracy`, `-244,35 MiB VRAM`); inspeção visual interativa (`AC-05`/`AC-04` stress sandbox) pendente com o mantenedor.
