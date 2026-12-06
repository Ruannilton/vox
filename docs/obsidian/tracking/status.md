# Painel de status

Última revisão geral: 2026-12-06.

Este é o registro central. Ao alterar uma spec ou ADR, atualize esta tabela e o frontmatter correspondente no mesmo trabalho.

## Resumo atual

| Indicador | Quantidade |
| --- | ---: |
| Specs registradas | 35 |
| Specs aprovadas | 34 |
| Specs em elaboração ou revisão | 1 |
| Implementações em andamento | 1 |
| Implementações concluídas | 33 |
| Validações verificadas | 23 |
| Validações em andamento | 10 |

Trinta e cinco especificações registradas (`VS-00`..`VS-34`), sendo 34 aprovadas (`VS-00`..`VS-23`, `VS-25`..`VS-34`) e uma em revisão (`VS-24`); 32 implementadas, duas em andamento (`VS-23`, `VS-34`), uma não iniciada (`VS-26`), 22 integralmente verificadas, 10 em validação (`VS-15`, `VS-16`, `VS-22`, `VS-24`, `VS-25`, `VS-27`..`VS-31`) e 3 não iniciadas (`VS-23`, `VS-26`, `VS-34`). Em 2026-12-03 foi aceita a `ADR-MB1` (Opção C: desacoplamento físico×lógico com `MultiblockRegistry`, `worldgen_cpu.odin`, Stamp Buffer unificado Full + Coarse `8³`, barramento Pub/Sub seletivo em `gameplay_update`, ativação *any-chunk*, cache `pending_chunk_mutations` e unload `TODO(BLK-22)`) e registrada a [[VS-34-sistema-multiblocos-estruturas|VS-34]] (`VS-34-tasks` geradas para M1–M6 e Track E2E; `BLK-45` e `BLK-46` adicionados ao backlog). Em 2026-12-02 foi aceita a `ADR-A2` e concluída/verificada a `VS-33` (`vox-mod` + `vox-pack` + `mods/core/` + `.vpack` dinâmico, `0 VUIDs`, `untracked_frees = 0`, `BLK-16` fechado e `BLK-43`/`BLK-44` registrados). Em 2026-12-01–02 foi aceita a `ADR-RG1` e concluída/verificada a `VS-32` (`src/framegraph/`, `Transient_Resource_Pool` VMA `CAN_ALIAS`, `.Async_Compute`, camada opt-in Vulkan 1.4 e `BLK-38` fechado). A `ADR-L2` foi aceita em 2026-11-29 (Opção C) e a `VS-31` (`VS-31-emissores-entidades-luz` + `VS-31-tasks`) teve as fases F0–F7 implementadas (`entity_light_sim.py` + `assets_check.py`, `tocha` id 15 + `cristal` id 16, `chunk_emitter_masks`, World-Space Light Grid 3D, Set 3 ReSTIR DI + à-trous, NEE em `rt_trace`, 10/10 `.spv` válidos no `spirv-val`, replay `--full-teardown` com `0 VUIDs`/`0 warnings`/`untracked_frees=0` e captura `VS-31_emissores_entidades_luz.tracy` vs `VS-31_baseline_pre.tracy` com `-244,35 MiB` VRAM); inspeção visual interativa (`AC-05`/`AC-04`) pendente do mantenedor. VS-22 (biomas procedurais data-driven, ADR-B12 Opção A) implementada em 2026-11-12 — config padrão de 5 biomas sem vegetação; sims verdes (biomes 1.271 / render 2.982 / pack 1.077) e `spirv-val` limpo; **validação manual com o mantenedor pendente** (screenshots de ecótono, telemetria de geração, regeneração bit a bit). VS-23 (iluminação híbrida por ray casting, ADR-L1) aprovada em 2026-11-14; Fases 0–3 implementadas em 2026-11-14 (sims opacity/trace/AO/light verdes, build default/Tracy limpo, smoke de validação Vulkan sem VUIDs) — ACs manuais de validação visual e captura Tracy pendentes com o mantenedor. VS-24 (path tracing/GI software por DDA hierárquico) registrada em revisão em 2026-11-25; Fases T0.3–T5.1 implementadas em código no mesmo dia (G-buffer MRT, composite, rt_trace/rt_accumulate/rt_denoise, invalidações, Tracy) — **sem build, captura ou validação executados**; dependente da VS-23 e com o aceite da ADR-PT1 e as etapas T5.2/T5.3 (validação integrada, performance, commit) pendentes do mantenedor. VS-25 (UI GPU-driven e HUD de estatísticas, ADR-UI1) aprovada em 2026-11-25 e implementada no mesmo dia — sim `ui_sim.py` 33/33, `ui.slang` com `spirv-val` limpo, pacote `src/ui/` + adapter `src/engine/ui_hud.odin`, HUD com as seis estatísticas, F1/captura de input, zones Tracy CPU/GPU e captura `bin/debug/0.1.40/tracy/VS-25_ui_sistema_hud.tracy`; builds default/Tracy e smoke com validation limpos; validação manual (ACs 04/06/07, casos dirigidos, teardown) e comparação de performance T5.2 pendentes do mantenedor. VS-26 (representação sparse voxel 32³ de templates para ray casting, ADR-PT2) foi criada e aprovada pelo mantenedor em 2026-11-26, com TASKS F0–F4; implementação e validação não iniciadas e implementação condicionada à conclusão verificada de VS-23/VS-24. VS-27 (LOD do raster primário por mesh coarse 4×, ADR-LOD1) foi aprovada pelo mantenedor em 2026-11-26 com F0 dispensada; F1–F3 e a parte documental da F4 implementadas em 2026-11-27 (grade 8³ com agregação 4³ via worldgen compartilhado, timeline coarse própria, fila/greedy 2³ com orçamento por construção, dither Bayer 250 ms com histerese sticky, regen E1 por slot novo+swap; builds/Slang limpos e smokes de 30 s com o anel 8–24 rasterizando, zero VUID novo) — medições AC-01..09, captura Tracy, validação visual do dither/E1 e commit pendentes do mantenedor. VS-28 (mapeamento completo de memória RAM e VRAM no Tracy Profiler, BLK-34) aprovada e implementada em 2026-11-29 com 3 pools com tabelas-sombra (heap Odin padrão, `"VRAM"`, `"VRAM_Blocks"`), 10 plots `RAM/*` e `VRAM/*`, parada ordenada das threads worker no `fast-exit` (`voxel_engine_stop_workers`), builds/testes nos 3 perfis verdes e capturas `bin/debug/0.1.45/tracy/VS-28_tracy_memory_ram_vram.tracy` + `VS-28_full_teardown.tracy` com `untracked_frees ram=0 vram=0 vram_blocks=0` e zero VUIDs; **AC-04 manual na GUI Tracy e commit pendentes do mantenedor**. VS-29 (mipmaps e filtragem de minificação nas texturas de blocos, BLK-14, ADR-T6 aceita) aprovada e implementada em 2026-11-29 (F0–F6: `mipmap_sim.py` 66/66, `render_sim.py` 3000/3000, `[textures]` no INI, `texture_mips.odin`, upload/sampler/paridade multi-nível, `SampleGrad` + `SampleLevel` com `spirv-val` limpo, capturas `VS-29_baseline_mipmaps_off.tracy` vs `VS-29_mipmaps_texturas_blocos.tracy` com `frame mean -0,05%` e `p95 -0,68%`, zero VUIDs); **AC-06 visual A/B manual e commit pendentes do mantenedor**. Ver a lista consolidada de itens futuros em [[backlog|Backlog]].

## Tracking das especificações

| ID | Especificação | Spec | Implementação | Validação | Depende de | Bloqueio |
| --- | --- | --- | --- | --- | --- | --- |
| VS-00 | [[VS-00-fundacao-vulkan|Fundação Vulkan]] | `aprovada` | `concluida` | `verificada` | — | — |
| VS-01 | [[VS-01-streaming-generate-pack|Streaming, generate e pack]] | `aprovada` | `concluida` | `verificada` | VS-00 | — |
| VS-02 | [[VS-02-task-mesh-templates|Task/mesh e templates]] | `aprovada` | `concluida` | `verificada` | VS-01 | — |
| VS-03 | [[VS-03-edicao-e1|Edição E1]] | `aprovada` | `concluida` | `verificada` | VS-02 | — |
| VS-04 | [[VS-04-mirror-c2|Mirror C2]] | `aprovada` | `concluida` | `verificada` | VS-03 | — |
| VS-05 | [[VS-05-telemetria-profiling|Telemetria e profiling GPU]] | `aprovada` | `concluida` | `verificada` | VS-04 | — |
| VS-06 | [[VS-06-culling-frustum|Culling de frustum]] | `aprovada` | `concluida` | `verificada` | VS-02 | — |
| VS-07 | [[VS-07-eventos-input-replay|Eventos de input, comandos e replay]] | `aprovada` | `concluida` | `verificada` | VS-03 | — |
| VS-08 | [[VS-08-config-ini-provisionamento|Configuração via INI e provisionamento runtime]] | `aprovada` | `concluida` | `verificada` | VS-05 | — |
| VS-09 | [[VS-09-visible-index-16-bits|Visible index de 16 bits na fila de trabalho]] | `aprovada` | `concluida` | `verificada` | VS-08 | — |
| VS-10 | [[VS-10-chunks-vazios-virtuais|Chunks vazios virtuais]] | `aprovada` | `concluida` | `verificada` | VS-04 | — |
| VS-11 | [[VS-11-uvs-templates|UVs nos templates de malha]] | `aprovada` | `concluida` | `verificada` | VS-02 | — |
| VS-12 | [[VS-12-assets-json|Assets data-driven via JSON]] | `aprovada` | `concluida` | `verificada` | VS-11 | — |
| VS-13 | [[VS-13-heightmap-geracao-mirror|Heightmap na geração e no mirror]] | `aprovada` | `concluida` | `verificada` | VS-04 | — |
| VS-14 | [[VS-14-plantas-alpha-test-spawn|Plantas — alpha-test e spawn determinístico]] | `aprovada` | `concluida` | `verificada` | VS-12 | — |
| VS-15 | [[VS-15-tracy-profiler|Tracy profiler (CPU zones)]] | `aprovada` | `concluida` | `em-validacao` | VS-05 | AC-02 manual da UI Tracy (passo a passo no manual técnico §11) |
| VS-16 | [[VS-16-instrumentacao-detalhada|Instrumentação detalhada (CPU + GPU)]] | `aprovada` | `concluida` | `em-validacao` | VS-15 | AC-02 manual da UI Tracy (manual técnico §11) |
| VS-17 | [[VS-17-streaming-incremental|Streaming incremental]] | `aprovada` | `concluida` | `verificada` | VS-01 | — |
| VS-18 | [[VS-18-mundo-na-worker|Mundo na worker (world ownership)]] | `aprovada` | `concluida` | `verificada` | VS-17 | — |
| VS-19 | [[VS-19-fisica-solver-mirror|Física de gameplay — solver CPU sobre o mirror]] | `aprovada` | `concluida` | `verificada` | VS-04, VS-13, VS-14, VS-18 | — |
| VS-20 | [[VS-20-gameplay-selecao-construcao-pulo|Gameplay — seleção, construção e pulo]] | `aprovada` | `concluida` | `verificada` | VS-03, VS-07, VS-19 | — |
| VS-21 | [[VS-21-texturas-nearest-flip-stb-faces|Texturas — nearest, flip Y, stb_image e multi-face]] | `aprovada` | `concluida` | `verificada` | VS-11, VS-12 | — |
| VS-22 | [[VS-22-biomas-procedurais|Biomas procedurais data-driven na geração]] | `aprovada` | `concluida` | `em-validacao` | VS-01, VS-12, VS-13, VS-14 | validação manual do mantenedor |
| VS-23 | [[VS-23-iluminacao-gpu-raycast|Iluminação híbrida por ray casting na GPU]] | `aprovada` | `em-andamento` | `nao-iniciada` | VS-02, VS-03, VS-04 | — |
| VS-24 | [[VS-24-path-tracing-gi|Path tracing e iluminação global por ray casting software]] | `em-revisao` | `concluida` | `em-validacao` | VS-23 | ADR-PT1 pendente de aceite; T0.3–T5.1 em código, validação manual (T5.2/T5.3) pendente |
| VS-25 | [[VS-25-ui-sistema-hud|Sistema de UI GPU-driven e HUD de estatísticas]] | `aprovada` | `concluida` | `em-validacao` | VS-00, VS-05, VS-07, VS-16, VS-20 | ACs 04/06/07, casos dirigidos AC-08, teardown e comparação de performance (T5.2) pendentes do mantenedor |
| VS-26 | [[VS-26-sparse-voxel-templates-rt|Representação sparse voxel 32³ de templates para ray casting]] | `aprovada` | `nao-iniciada` | `nao-iniciada` | VS-23, VS-24 | Implementação aguarda predecessoras concluídas e verificadas |
| VS-27 | [[VS-27-lod-renderizacao-voxels|LOD para renderização de voxels por mesh coarse]] | `aprovada` | `concluida` | `em-validacao` | VS-02, VS-03, VS-08, VS-15, VS-16, VS-18, VS-23, VS-24 | F1–F3 + docs da F4 implementadas (F0 dispensada); medições/captura T4.1–T4.2 e commit pendentes do mantenedor |
| VS-28 | [[VS-28-tracy-memory-ram-vram|Mapeamento completo de memória RAM e VRAM no Tracy Profiler]] | `aprovada` | `concluida` | `em-validacao` | VS-15, VS-16 | AC-01..03 verificados (`VS-28_tracy_memory_ram_vram.tracy` e `VS-28_full_teardown.tracy`); AC-04 manual na GUI Tracy e commit pendentes do mantenedor |
| VS-29 | [[VS-29-mipmaps-texturas-blocos|Mipmaps e filtragem de minificação nas texturas de blocos]] | `aprovada` | `concluida` | `em-validacao` | VS-08, VS-14, VS-21 | AC-01..05, AC-07..09 verificados (`VS-29_mipmaps_texturas_blocos.tracy` vs `VS-29_baseline_mipmaps_off.tracy`); AC-06 visual A/B manual e commit pendentes do mantenedor |
| VS-30 | [[VS-30-oclusao-hiz|Oclusão por Hi-Z em duas fases (Two-Phase Occlusion Culling)]] | `aprovada` | `concluida` | `em-validacao` | VS-06, VS-08, VS-15, VS-16, VS-24, VS-27 | AC-01..03, AC-05..07 verificados (`VS-30_oclusao_hiz.tracy` vs `VS-30_baseline_hiz_off.tracy`: frame médio -20,5%, `depth_prepass` -24..39%, 0 VUIDs, `untracked_frees=0`); inspeção visual A/B manual (AC-04) pendente do mantenedor |
| VS-31 | [[VS-31-emissores-entidades-luz|Emissão unificada de luz por entidades e Aura]] | `aprovada` | `concluida` | `em-validacao` | VS-03, VS-08, VS-12, VS-15, VS-16, VS-21, VS-23, VS-24, VS-26, VS-27, VS-28 | — (`ADR-L2` aceita; F0–F7 concluídas com 0 VUIDs/`untracked_frees=0`, `-244,35 MiB` VRAM em `VS-31_emissores_entidades_luz.tracy`; inspeção visual A/B `AC-05`/`AC-04` pendente com o mantenedor) |
| VS-32 | [[VS-32-arquitetura-render-graph|Arquitetura de Render Graph (Frame Graph) declarativo]] | `aprovada` | `concluida` | `verificada` | VS-00, VS-05, VS-08, VS-15, VS-16, VS-24, VS-25, VS-27, VS-28, VS-30, VS-31 | — (`RG-01`..`RG-18` concluídas, `0 VUIDs`, `untracked_frees=0`, `BLK-38` fechado) |
| VS-33 | [[VS-33-sistema-mods-vmod-vpack|Sistema de mods com namespaces, pacotes .vmod e compilação AOT .vpack]] | `aprovada` | `concluida` | `verificada` | VS-12, VS-21, VS-22, VS-29, VS-31, VS-32 | — (`ADR-A2` aceita; `vox-mod` + `vox-pack` + `mods/core` + runtime `.vpack` dinâmico, 0 VUIDs, `untracked_frees=0`, `BLK-16` fechado, `BLK-43`/`BLK-44` registrados) |
| VS-34 | [[VS-34-sistema-multiblocos-estruturas|Sistema geral de multiblocos e estruturas]] | `aprovada` | `concluida` | `verificada` | VS-01, VS-03, VS-04, VS-18, VS-20, VS-22, VS-27, VS-31, VS-32, VS-33 | — (`ADR-MB1` aceita; M1..M6 concluídas, `multiblock_sim.py` 6/6, `odin test` 8/8+9/9, `spirv-val` OK, 0 VUIDs, `VS-34_sistema_multiblocos_estruturas.tracy` vs `VS-33` com frame médio `-29,1%` e `p95 -36,2%`) |

## Decisões

O índice completo e suas justificativas estão em [[00-indice|Índice de ADRs]]. `aceita` descreve a decisão arquitetural, não a implementação.

| ID | Decisão | Status | Specs afetadas |
| --- | --- | --- | --- |
| ADR-B1 | [[ADR-B1-ciclo-vida-slots|Ciclo de vida dos slots]] | `aceita` | VS-01 |
| ADR-B2 | [[ADR-B2-fronteiras-chunks|Fronteiras entre chunks]] | `aceita` | VS-02 |
| ADR-B3 | [[ADR-B3-pack-paleta|Pack completo e paleta]] | `aceita` | VS-01, VS-03 |
| ADR-B4 | [[ADR-B4-batching-compute|Batching de compute]] | `aceita` | VS-01 |
| ADR-B5 | [[ADR-B5-capacidade-streaming|Capacidade do streaming]] | `aceita` | VS-01 |
| ADR-B6 | [[ADR-B6-culling-alpha-test|Culling e alpha-test]] | `aceita` | VS-02 |
| ADR-B7 | [[ADR-B7-pbr|Escopo do shading PBR]] | `aceita` | VS-02 |
| ADR-B8 | [[ADR-B8-distancia-int64|Distância com inteiros de 64 bits]] | `aceita` | VS-01 |
| ADR-B9 | [[ADR-B9-cobertura-generate|Cobertura completa do generate]] | `aceita` | VS-01 |
| ADR-CAMINHO-B | [[ADR-CAMINHO-B-templates-malha|Templates de malha data-driven]] | `aceita` | VS-01, VS-02 |
| ADR-E1 | [[ADR-E1-edicao-bufferizada|Edição bufferizada por journal]] | `aceita` | VS-03, VS-04 |
| ADR-C2 | [[ADR-C2-mirror-cpu|Mirror CPU denso com export direto]] | `aceita` | VS-04 |
| ADR-B10 | [[ADR-B10-fila-trabalho-global|Fila de trabalho global no lugar do payload]] | `aceita` | VS-02 |
| ADR-T1 | [[ADR-T1-telemetria-vulkan-vma|Telemetria GPU via API Vulkan + VMA]] | `aceita` | VS-05 |
| ADR-B11 | [[ADR-B11-culling-frustum|Culling de frustum por brick no builder]] | `aceita` | VS-06 |
| ADR-I1 | [[ADR-I1-bus-eventos-input-replay|Bus de eventos de input com gravação e replay]] | `aceita` | VS-07 |
| ADR-C1 | [[ADR-C1-config-ini-provisionamento|Configuração runtime via INI com provisionamento derivado]] | `aceita` | VS-08 |
| ADR-B12 | [[ADR-B12-visible-index-16-bits|visible_index de 16 bits no item da fila de trabalho]] | `aceita` | VS-09 |
| ADR-V1 | [[ADR-V1-chunks-vazios-virtuais|Chunks vazios virtuais sem slot]] | `aceita` | VS-10 |
| ADR-U1 | [[ADR-U1-uvs-templates-malha|UVs nos templates de malha]] | `aceita` | VS-11 |
| ADR-A1 | [[ADR-A1-assets-json|Assets data-driven via JSON]] | `aceita` | VS-12 |
| ADR-G1 | [[ADR-G1-heightmap-geracao-mirror|Heightmap na geração e no mirror]] | `aceita` | VS-13 |
| ADR-P1 | [[ADR-P1-plantas-alpha-test-spawn|Plantas — alpha-test e spawn determinístico]] | `aceita` | VS-14 |
| ADR-T3 | [[ADR-T3-tracy-profiler|Tracy profiler via odin-tracy, opt-in por define]] | `aceita` | VS-15 |
| ADR-T4 | [[ADR-T4-instrumentacao-detalhada|Instrumentação detalhada — GPU zones e CPU aprofundada]] | `aceita` | VS-16 |
| ADR-W1 | [[ADR-W1-ownership-mundo-worker|Ownership do mundo na worker thread]] | `aceita` | VS-18 |
| ADR-F1 | [[ADR-F1-fisica-solver-mirror|Física de gameplay — solver CPU sobre o mirror]] | `aceita` | VS-00, VS-13, VS-19 |
| ADR-G2 | [[ADR-G2-gameplay-selecao-construcao-pulo|Gameplay — seleção, construção e pulo]] | `aceita` | VS-00, VS-20 |
| ADR-T5 | [[ADR-T5-texturas-stb-face|Texturas — stb_image, flip Y, nearest e topo por face]] | `aceita` | VS-02, VS-12, VS-21 |
| ADR-L1 | [[ADR-L1-iluminacao-gpu-raycast|Iluminação híbrida por ray casting na GPU]] | `aceita` | VS-23 |
| ADR-PT1 | [[ADR-PT1-path-tracing-dda-compute|Path tracing software em compute com DDA hierárquico]] | `pendente` | VS-24 |
| ADR-UI1 | [[ADR-UI1-ui-gpu-driven-mesh|UI GPU-driven com microui e mesh shader em pacote desacoplado]] | `aceita` | VS-25 |
| ADR-PT2 | [[ADR-PT2-sparse-voxel-templates-rt|Templates sparse voxel 32³ para raios de sombra e GI]] | `aceita` | VS-23, VS-24, VS-26 |
| ADR-LOD1 | [[ADR-LOD1-mesh-coarse-raster|LOD do raster primário por mesh coarse 4× por chunk]] | `aceita` | VS-27 |
| ADR-T6 | [[ADR-T6-mipmaps-texturas-blocos|Mipmaps e filtragem de minificação nas texturas de blocos]] | `aceita` | VS-21, VS-29 |
| ADR-HIZ1 | [[ADR-HIZ1-oclusao-hiz-two-phase|Oclusão por Hi-Z em duas fases (Two-Phase Occlusion Culling)]] | `aceita` | VS-30 |
| ADR-L2 | [[ADR-L2-emissores-entidades-luz|Emissão unificada de luz por entidades e luzes de área (Aura)]] | `aceita` | VS-23, VS-24, VS-26, VS-27, VS-31 |
| ADR-RG1 | [[ADR-RG1-arquitetura-frame-graph|Arquitetura de Frame Graph (Render Graph) declarativo sobre Vulkan 1.4]] | `aceita` | VS-00, VS-05, VS-16, VS-24, VS-25, VS-27, VS-28, VS-30, VS-31, VS-32 |
| ADR-A2 | [[ADR-A2-sistema-mods-vmod-vpack|Arquitetura de mods com namespaces, pacotes .vmod e compilação AOT .vpack]] | `aceita` | VS-12, VS-21, VS-22, VS-29, VS-31, VS-33 |
| ADR-MB1 | [[ADR-MB1-sistema-multiblocos-estruturas|Arquitetura geral de multiblocos e estruturas via Stamp Buffer e framework Pub/Sub em CPU]] | `aceita` | VS-18, VS-22, VS-27, VS-31, VS-33, VS-34 |

## Vocabulário de status

### Especificação

- `rascunho`: estrutura registrada, sem elaboração ativa.
- `em-elaboracao`: conteúdo e critérios sendo definidos.
- `em-revisao`: conteúdo completo aguardando revisão.
- `aprovada`: pronta para gerar tarefas de implementação; sem questões críticas abertas.
- `obsoleta`: substituída ou retirada do planejamento, com motivo no histórico.

### Implementação

- `nao-iniciada`: nenhuma implementação iniciada.
- `em-andamento`: existe trabalho de implementação ativo.
- `concluida`: escopo implementado e critérios de aceitação executados.

### Validação

- `nao-iniciada`: nenhuma evidência produzida.
- `em-validacao`: verificação em execução ou evidências incompletas.
- `verificada`: critérios comprovados por testes/simulações reproduzíveis.
- `falhou`: há evidência de critério não atendido; registrar a falha na spec.

Uma fatia somente está integralmente concluída quando possui `status_spec: aprovada`, `status_implementacao: concluida` e `status_validacao: verificada`.

## Regras de atualização

1. Não marcar spec como aprovada apenas porque o arquivo existe.
2. Não iniciar implementação com spec não aprovada ou dependência de implementação pendente.
3. Uma ADR pendente listada em `bloqueada_por` impede a aprovação da spec, não a escrita do rascunho.
4. Registrar data e resultado no histórico da spec a cada transição.
5. Vincular evidências de validação nos critérios de aceitação antes de marcar `verificada`.
6. Recalcular o resumo sempre que uma linha do tracking mudar.
