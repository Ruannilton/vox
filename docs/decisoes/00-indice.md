# Índice de ADRs

As ADRs registram decisões arquiteturais estruturais do projeto. O estado atual consolidado da engine está documentado em [[00-especificacao-raiz|especificação raiz]].

## Registro

| ID | Decisão | Status | Specs afetadas |
| --- | --- | --- | --- |
| ADR-B1 | [[ADR-B1-ciclo-vida-slots|Ciclo de vida dos slots]] | `aceita` | VS-01 |
| ADR-B2 | [[ADR-B2-fronteiras-chunks|Fronteiras entre chunks]] | `aceita` | VS-02 |
| ADR-B3 | [[ADR-B3-pack-paleta|Pack completo e paleta]] | `aceita` | VS-01, VS-03 |
| ADR-B4 | [[ADR-B4-batching-compute|Batching de compute]] | `aceita` | VS-01 |
| ADR-B5 | [[ADR-B5-capacidade-streaming|Capacidade do streaming]] | `aceita` | VS-01 |
| ADR-B6 | [[ADR-B6-culling-alpha-test|Culling e alpha-test de plantas]] | `aceita` | VS-02 |
| ADR-B7 | [[ADR-B7-pbr|Escopo do shading PBR]] | `aceita` | VS-02 |
| ADR-B8 | [[ADR-B8-distancia-int64|Distância com inteiros de 64 bits]] | `aceita` | VS-01 |
| ADR-B9 | [[ADR-B9-cobertura-generate|Cobertura completa do generate]] | `aceita` | VS-01 |
| ADR-CAMINHO-B | [[ADR-CAMINHO-B-templates-malha|Templates de malha data-driven]] | `aceita` | VS-01, VS-02 |
| ADR-E1 | [[ADR-E1-edicao-bufferizada|Edição bufferizada por journal]] | `aceita` | VS-03, VS-04 |
| ADR-C2 | [[ADR-C2-mirror-cpu|Mirror CPU denso com export direto]] | `aceita` | VS-04 |
| ADR-B10 | [[ADR-B10-fila-trabalho-global|Fila de trabalho global no lugar do payload task→mesh]] | `aceita` | VS-02 |
| ADR-T1 | [[ADR-T1-telemetria-vulkan-vma|Telemetria GPU via API Vulkan + VMA]] | `aceita` | VS-05 |
| ADR-T2 | [[ADR-T2-modelos-por-tipo-de-tarefa|Modelo e thinking por tipo de tarefa]] | `aceita` | — |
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
| ADR-T5 | [[ADR-T5-texturas-stb-face|Texturas — stb_image, flip Y, nearest e topo por face]] | `pendente` | VS-02, VS-12, VS-21 |
| ADR-B12 | [[ADR-B12-biomas-data-driven|Biomas procedurais data-driven no kernel de geração]] | `aceita` | VS-22 |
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
| ADR-FL1 | [[ADR-FL1-sistema-fluidos-conservadores|Sistema de fluidos conservadores 3D e hidrografia procedural]] | `aceita` | conservative-fluids |
| ADR-GL1 | [[ADR-GL1-launcher-processo-separado|Launcher como processo separado da engine]] | `aceita` | game-launcher |
| ADR-WS1 | [[ADR-WS1-saves-por-diferenca|Mundos salvos por diferença, em regiões com manifesto]] | `aceita` | world-saves |
| ADR-AU1 | [[ADR-AU1-audio-cpal-dsp-proprio|Áudio com cpal, rtrb e DSP próprio]] | `aceita` | game-audio |
| ADR-GP1 | [[ADR-GP1-montagem-geometria-por-pipeline|Montagem de geometria selecionável, com mesh shader ou compute]] | `aceita` | compute-geometry-pipeline |
| ADR-W2 | [[ADR-W2-cenarios-finitos-na-worker|Cenários finitos pela mesma worker]] | `pendente` | bounded-scenarios |

## Resumo

- 46 decisões registradas: 43 aceitas e 3 pendentes.
- ADR-T5, ADR-PT1 e ADR-W2 aguardam ratificação do mantenedor; ADR-PT2 foi aceita em 2026-11-26, ADR-LOD1 em 2026-11-26, ADR-T6, ADR-HIZ1 e ADR-L2 em 2026-11-29, ADR-RG1 em 2026-12-01, ADR-A2 em 2026-12-02, ADR-MB1 em 2026-12-03, ADR-FL1 em 2026-12-25, ADR-GL1 em 2026-12-26, ADR-AU1 em 2026-12-31 e ADR-GP1 em 2027-01-02.
- Nenhuma decisão representa, por si só, implementação concluída ou validação verificada.

## Bloqueios

ADR-T5 bloqueia a aprovação da VS-21. ADR-PT1 bloqueia a aprovação da VS-24 até o mantenedor decidir sobre o path tracing software por DDA. ADR-HIZ1 foi aceita em 2026-11-29 e não bloqueia mais a VS-30. ADR-T6 foi aceita em 2026-11-29 e não bloqueia mais a VS-29. ADR-LOD1 foi aceita em 2026-11-26 e não bloqueia mais a VS-27. As demais escolhas foram incorporadas às suas specs. ADR-W2 bloqueia o início de `bounded-scenarios`.

Novas decisões estruturais devem usar [[modelo-decisao|o modelo de ADR]], receber um ID único e ser adicionadas a este índice.
