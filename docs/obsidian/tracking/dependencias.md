# Hierarquia de dependências

As dependências abaixo governam a ordem de aprovação e implementação. Rascunhos posteriores podem ser escritos antecipadamente, mas nenhuma fatia deve começar a ser implementada antes de suas predecessoras estarem concluídas e verificadas.

## Grafo

```mermaid
graph TD
    VS00[VS-00 — Fundação Vulkan]
    VS01[VS-01 — Streaming, generate e pack]
    VS02[VS-02 — Task/mesh e templates]
    VS03[VS-03 — Edição E1]
    VS04[VS-04 — Mirror C2]
    VS05[VS-05 — Telemetria e profiling GPU]
    VS06[VS-06 — Culling de frustum]
    VS07[VS-07 — Eventos de input e replay]
    VS08[VS-08 — Configuração INI e provisionamento]
    VS09[VS-09 — Visible index 16 bits]
    VS10[VS-10 — Chunks vazios virtuais]
    VS11[VS-11 — UVs nos templates]
    VS12[VS-12 — Assets JSON]
    VS13[VS-13 — Heightmap geração/mirror]
    VS14[VS-14 — Plantas alpha-test/spawn]
    VS15[VS-15 — Tracy profiler]
    VS16[VS-16 — Instrumentação detalhada]
    VS17[VS-17 — Streaming incremental]
    VS18[VS-18 — Mundo na worker]
    VS19[VS-19 — Física solver/mirror]
    VS20[VS-20 — Gameplay seleção/construção/pulo]
    VS21[VS-21 — Texturas nearest/flip/stb/faces]
    VS22[VS-22 — Biomas procedurais data-driven]
    VS23[VS-23 — Iluminação híbrida por ray casting]
    VS24[VS-24 — Path tracing e GI por ray casting software]
    VS25[VS-25 — UI GPU-driven e HUD de estatísticas]
    VS26[VS-26 — Templates sparse voxel 32³ para ray casting]
    VS27[VS-27 — LOD para renderização de voxels]
    VS28[VS-28 — Mapeamento RAM e VRAM no Tracy]
    VS29[VS-29 — Mipmaps e filtragem de minificação]
    VS30[VS-30 — Oclusão por Hi-Z em duas fases]
    VS31[VS-31 — Emissão unificada de luz por entidades e Aura]
    VS32[VS-32 — Arquitetura de Render Graph]
    VS33[VS-33 — Sistema de mods .vmod e .vpack]
    VS34[VS-34 — Sistema geral de multiblocos e estruturas]

    VS00 --> VS01
    VS01 --> VS02
    VS02 --> VS03
    VS03 --> VS04
    VS04 --> VS05
    VS02 --> VS06
    VS06 --> VS07
    VS07 --> VS08
    VS08 --> VS09
    VS09 --> VS10
    VS10 --> VS11
    VS11 --> VS12
    VS12 --> VS13
    VS13 --> VS14
    VS14 --> VS15
    VS15 --> VS16
    VS16 --> VS17
    VS17 --> VS18
    VS18 --> VS19
    VS19 --> VS20
    VS12 --> VS21
    VS01 --> VS22
    VS12 --> VS22
    VS13 --> VS22
    VS14 --> VS22
    VS02 --> VS23
    VS03 --> VS23
    VS04 --> VS23
    VS23 --> VS24
    VS00 --> VS25
    VS05 --> VS25
    VS07 --> VS25
    VS16 --> VS25
    VS20 --> VS25
    VS23 --> VS26
    VS24 --> VS26
    VS02 --> VS27
    VS03 --> VS27
    VS08 --> VS27
    VS15 --> VS27
    VS16 --> VS27
    VS18 --> VS27
    VS23 --> VS27
    VS24 --> VS27
    VS15 --> VS28
    VS16 --> VS28
    VS08 --> VS29
    VS14 --> VS29
    VS21 --> VS29
    VS06 --> VS30
    VS08 --> VS30
    VS15 --> VS30
    VS16 --> VS30
    VS24 --> VS30
    VS27 --> VS30
    VS03 --> VS31
    VS08 --> VS31
    VS12 --> VS31
    VS15 --> VS31
    VS16 --> VS31
    VS21 --> VS31
    VS23 --> VS31
    VS24 --> VS31
    VS26 --> VS31
    VS27 --> VS31
    VS28 --> VS31
    VS00 --> VS32
    VS05 --> VS32
    VS08 --> VS32
    VS15 --> VS32
    VS16 --> VS32
    VS24 --> VS32
    VS25 --> VS32
    VS27 --> VS32
    VS28 --> VS32
    VS30 --> VS32
    VS31 --> VS32
    VS12 --> VS33
    VS21 --> VS33
    VS22 --> VS33
    VS29 --> VS33
    VS31 --> VS33
    VS32 --> VS33
    VS01 --> VS34
    VS03 --> VS34
    VS04 --> VS34
    VS18 --> VS34
    VS20 --> VS34
    VS22 --> VS34
    VS27 --> VS34
    VS31 --> VS34
    VS32 --> VS34
    VS33 --> VS34
```

## Registro normativo

| Item | Depende de | Bloqueada por | Libera |
| --- | --- | --- | --- |
| [[VS-00-fundacao-vulkan|VS-00]] | — | — | VS-01, VS-25 |
| [[VS-01-streaming-generate-pack|VS-01]] | VS-00 | — | VS-02 |
| [[VS-02-task-mesh-templates|VS-02]] | VS-01 | — | VS-03 |
| [[VS-03-edicao-e1|VS-03]] | VS-02 | — | VS-04 |
| [[VS-04-mirror-c2|VS-04]] | VS-03 | — | Consumidores futuros do mirror |
| [[VS-05-telemetria-profiling|VS-05]] | VS-04 | — | VS-25 |
| [[VS-06-culling-frustum|VS-06]] | VS-02 | — | — |
| [[VS-07-eventos-input-replay|VS-07]] | VS-03 | — | VS-25 |
| [[VS-08-config-ini-provisionamento|VS-08]] | VS-05 | — | — |
| [[VS-09-visible-index-16-bits|VS-09]] | VS-08 | — | — |
| [[VS-10-chunks-vazios-virtuais|VS-10]] | VS-04 | — | — |
| [[VS-11-uvs-templates|VS-11]] | VS-02 | — | — |
| [[VS-12-assets-json|VS-12]] | VS-11 | — | VS-21 |
| [[VS-13-heightmap-geracao-mirror|VS-13]] | VS-04 | — | — |
| [[VS-14-plantas-alpha-test-spawn|VS-14]] | VS-12 | — | — |
| [[VS-15-tracy-profiler|VS-15]] | VS-05 | — | — |
| [[VS-16-instrumentacao-detalhada|VS-16]] | VS-15 | — | VS-25 |
| [[VS-17-streaming-incremental|VS-17]] | VS-01 | — | — |
| [[VS-18-mundo-na-worker|VS-18]] | VS-17 | — | VS-19 |
| [[VS-19-fisica-solver-mirror|VS-19]] | VS-04, VS-13, VS-14, VS-18 | — | VS-20 |
| [[VS-20-gameplay-selecao-construcao-pulo|VS-20]] | VS-03, VS-07, VS-19 | — | VS-25 |
| [[VS-21-texturas-nearest-flip-stb-faces|VS-21]] | VS-11, VS-12 | — | — |
| [[VS-22-biomas-procedurais|VS-22]] | VS-01, VS-12, VS-13, VS-14 | — | — |
| [[VS-23-iluminacao-gpu-raycast|VS-23]] | VS-02, VS-03, VS-04 (concluídas e verificadas) | — | VS-24, VS-26 |
| [[VS-24-path-tracing-gi|VS-24]] | VS-23 (concluída e verificada) | ADR-PT1 (pendente de aceite) | VS-26 |
| [[VS-25-ui-sistema-hud|VS-25]] | VS-00, VS-05, VS-07, VS-16, VS-20 (concluídas e verificadas) | ADR-UI1 (aceita em 2026-11-25) | — |
| [[VS-26-sparse-voxel-templates-rt|VS-26]] | VS-23, VS-24 (concluídas e verificadas) | ADR-PT2 (aceita em 2026-11-26) | — |
| [[VS-27-lod-renderizacao-voxels|VS-27]] | VS-02, VS-03, VS-08, VS-15, VS-16, VS-18, VS-23, VS-24 (concluídas e verificadas) | ADR-LOD1 (aceita em 2026-11-26) | — |
| [[VS-28-tracy-memory-ram-vram|VS-28]] | VS-15, VS-16 (implementadas; AC-02 manual da UI Tracy pendente) | — | — |
| [[VS-29-mipmaps-texturas-blocos|VS-29]] | VS-08, VS-14, VS-21 (concluídas e verificadas) | ADR-T6 (aceita em 2026-11-29) | — |
| [[VS-30-oclusao-hiz|VS-30]] | VS-06, VS-08, VS-15, VS-16, VS-24, VS-27 | ADR-HIZ1 (aceita em 2026-11-29) | — |
| [[VS-31-emissores-entidades-luz|VS-31]] | VS-03, VS-08, VS-12, VS-15, VS-16, VS-21, VS-23, VS-24, VS-26, VS-27, VS-28 | ADR-L2 (aceita em 2026-11-29; implementação F0–F7 concluída, validação visual pendente) | — |
| [[VS-32-arquitetura-render-graph|VS-32]] | VS-00, VS-05, VS-08, VS-15, VS-16, VS-24, VS-25, VS-27, VS-28, VS-30, VS-31 | ADR-RG1 (aceita em 2026-12-01; `RG-01`..`RG-18` concluídas e verificadas) | — |
| [[VS-33-sistema-mods-vmod-vpack|VS-33]] | VS-12, VS-21, VS-22, VS-29, VS-31, VS-32 | ADR-A2 (aceita em 2026-12-02) | VS-34 |
| [[VS-34-sistema-multiblocos-estruturas|VS-34]] | VS-01, VS-03, VS-04, VS-18, VS-20, VS-22, VS-27, VS-31, VS-32, VS-33 | ADR-MB1 (aceita em 2026-12-03) | — |

## Decisões incorporadas

- ADR-B5: VS-01 usa visão `8`, geração `8`, descarga `16` e 4.096 slots.
- ADR-B6: a correção visual de plantas é trabalho posterior e não integra o aceite de VS-02.
- ADR-B7: VS-02 usa Lambert + emissão; PBR é melhoria futura.
- ADR-B10: VS-02 renderiza sem estágio task — builder compute na fila gráfica anexa itens numa fila de trabalho global e o draw é mesh-only indireto (o payload task→mesh não era entregue pelo driver do ambiente).
- ADR-B11: VS-06 deriva os 6 planos do frustum na GPU no builder (Gribb-Hartmann) a partir da `view_projection_matrix` já presente nos push constants — nenhum contrato novo de memória; culling conservador em dois níveis (early-out de chunk + por brick).
- ADR-I1: VS-07 usa bus central de eventos (callbacks produzem, loop drena por frame) com gravação JSONL e replay best-effort em tempo de parede relativo ao início da aplicação — sem polling de teclas; determinismo bit-exato fica em backlog.
- ADR-C1: VS-08 carrega os parâmetros de streaming/compute de um INI e provisiona os recursos em runtime — capacidades derivadas das esferas (visíveis/slots/páginas), validação de coerência + limites de formato (12 bits do visible_index) e de máquina (memory budget da VS-05); push constant estendido para 92 B.
- ADR-B12: VS-09 amplia o visible_index do item da fila para 16 bits (cap de formato vision ≤ 9 → ≤ 25), resolvendo o backlog da ADR-C1; contrato do item da VS-02 emendado nos três pontos de encode/decode (Slang pack, decode do mesh, sim).
- ADR-V1: VS-10 introduz chunks vazios virtuais — chunk só-ar concluído vira estado EMPTY sem slot (feedback das flags do pack por binding 18, liberação imediata na conclusão B1), nunca publicado/despachado; edição materializa via geração + pending do E1; vizinhos o veem como ar (NEIGHBOR_SLOT_INVALID, B2) sem mudança de shader de render.
- ADR-U1: VS-11 migra o albedo de triplanar para UVs por vértice dos templates (binding 19 template_uvs, MeshVertex +TEXCOORD0, sentinela (-1,-1) → fallback triplanar); orçamento mesh shader inalterado; REQ-SHADE-03 da VS-02 emendada.
- ADR-A1: VS-12 carrega blocos/malhas/texturas de um JSON único no startup — malhas reaproveitáveis por nome, PNG única por bloco em camadas de um Texture2DArray (mesma dimensão exigida), saída formatada nos contratos atuais do pipeline (zero mudança de shader); ausente → fallback built-ins + paleta.
- ADR-G1: VS-13 calcula o heightmap 32×32 uma única vez por chunk (groupshared, threads y-local 0) com estados de ruído 1×/thread-de-coluna (8× menos avaliações — medido; saída bit a bit idêntica) e o exporta ao mirror (binding 20 + campo na ChunkPage, journal do E1 mantém; chão O(1)).
- ADR-P1: VS-14 fecha o backlog B6 com alpha-test cutout (discard condicional à flag `transparente`, pipeline inalterada, CULL_MODE_NONE permanece) e introduz o bloco planta (id 4, malha em X via assets) com spawn por hash determinístico da coluna (x,z), 10% de probabilidade. Emenda 2026-11-07 (pós-validação): a planta é não-sólida — `NON_SOLID` bit 1 de `BlockDefinition.flags` (JSON `"solid": false`); o heightmap exporta o topo sólido (`altura`) e o bitmask `solid` do mirror exclui plantas.
- ADR-T3: VS-15 integra Tracy v0.14.1 via odin-tracy como opt-in por define (import condicional contorna o link incondicional das bindings; tracy.lib vendored com script de reprodução); zones de CPU, FrameMark, thread names e plots; telemetria VS-05 inalterada.
- ADR-T4: VS-16 adiciona zonas GPU (dois contextos TracyVk — fila gráfica e compute — com query pools dedicadas, calibração e coleta nos pontos de espera existentes; VS-05 intacta) e CPU aprofundada (call stacks, lock tracking em dois mutexes, sub-zones); degradação por omissão ao invés de overflow de ring.
- ADR-W1: VS-18 migra o ownership do mundo para a worker thread — active_chunks, streaming, completions/B1, promote/publish no ring com reuse guardado por timeline gráfica, materialização E1 e mirror service; main fica com input/render/present (~4-5 ms/frame); handoff de frame por atomic+condição com dependências para trás (sem deadlock).
- ADR-F1 (aceita, implementada pela VS-19): física CPU na main sobre o mirror, `PhysicsDefinition` separada, AABB/sweep em passo fixo e DDA tri-state; heightmap derivado do bitmask na materialização (ring/binding 20 mantido como reserva futura por emenda do mantenedor) e emendas VS-13/VS-00.
- ADR-G2 de gameplay (aceita): VS-20 usa DDA central por frame, realce no fragment por UBO binding 21 (16 B), cliques via E1 e impulso SPACE de 1,5 bloco somente grounded; spec aprovada de nascença por dispensa do mantenedor.
- ADR-T5 (pendente): VS-21 propõe stb_image RGBA8 com flip explícito, sampler NEAREST sem mipmaps e `albedo_texture_top` no antigo padding do BlockDefinition de 48 B; schema textura string/top-side e emendas VS-02/VS-12.
- ADR-B12 (aceita, 2026-11-12): VS-22 substitui o terreno hardcoded do generate por biomas procedurais data-driven (`assets/biomes.json` — classificação climática contínua nos eixos temperatura/umidade, ecótono com blending limitado a 0,5, domain warping e early-out de ALU; blocos de superfície/subsolo/fundo configuráveis por bioma; bindings 22–24; determinismo bit a bit para streaming/mirror). Config padrão: 5 biomas sem vegetação.
- ADR-L1 (aceita, 2026-11-14): VS-23 implementa as Fases 0–3 da iluminação híbrida — opacidade e `chunk_grid`, shadow rays e AO no fragment, block light RGB com relight local e até duas dinâmicas. Skylight propagada e toda a Fase 4 ficam para trabalho futuro.
- ADR-PT1 (pendente, 2026-11-25): VS-24 propõe path tracing software em compute com DDA hierárquico closest-hit sobre os dados da VS-23, G-buffer, temporal e denoise. Hardware RT com BLAS de AABBs, fallback distante e ReSTIR ficam como evoluções futuras; a ADR bloqueia a aprovação da spec.
- ADR-UI1 (pendente, 2026-11-25): VS-25 propõe pacote `ui` desacoplado com microui, elementos de 64 B em SSBO por frame em voo, mesh shader e draw único em passe próprio. Entrada de texto, bindless, `perprimitive` e fusão com o passe do voxel ficam fora do MVP; a ADR bloqueia a aprovação da spec.
- ADR-PT2 (aceita, 2026-11-26): VS-26 mantém o primário por meshlets e migra sombras/GI de templates `SPARSE_PRESENT` para DDA local sparse 32³, com `.vmesh` v3, bitmask/paleta/índices e bindings 8–11 do set 1. AO/block light, DDA mundial, E1 e bit de brick candidato permanecem inalterados; templates sem sparse usam fallback de triângulos.
- ADR-LOD1 (aceita em 2026-11-26): VS-27 implementa mesh coarse visual 4× com grade 8³ por chunk, greedy particionado em regiões 2³, full até 8 e horizonte 24. Filas/slots próprios seguem B1 com timeline própria; E1 regenera a view por slot novo+swap; VS-23/VS-24 continuam no streaming full. Implementação F1–F3 concluída em 2026-11-27; validação (ACs, captura, commit) pendente do mantenedor.
- ADR-T6 (aceita, 2026-11-29): VS-29 implementa cadeia de mipmaps gerada na CPU (box filter REPEAT + cor ponderada por alfa e preservação de cobertura para plantas), sampler configurável em `[textures]` (padrão trilinear + anisotropia 8, mag NEAREST preservado), `SampleGrad` no fragment antes do dither/discard e `SampleLevel` no último nível em `rt.slang`; implementação F0–F6 concluída, aguardando validação visual A/B (AC-06) e commit do mantenedor.
- ADR-HIZ1 (aceita, 2026-11-29): VS-30 propõe Two-Phase Occlusion Culling com pirâmide Hi-Z `R32_SFLOAT` em meia resolução (`ceil(w/2) × ceil(h/2)`, redução `MAX` 2×2/3×3 para Standard-Z) e `VK_SAMPLER_REDUCTION_MODE_MAX` sobre as 3 filas (full, coarse LOD e heavy), anexando desocluídos da Fase 2 no final da mesma fila para manter um único G-buffer pass.
- ADR-L2 (aceita, 2026-11-29): VS-31 adota arquitetura híbrida GPU-driven (Opção C) com `LightEmitterDefinition` (80 B, data-driven via `assets/blocks.json`), `LightInstance` (64 B) unificada para blocos/mobs/NPCs/partículas nos perfis `Point`/`Spot`/`Directional`/`Aura`, `chunk_emitter_masks` acoplado ao slot B1, World-Space Light Grid 3D, ReSTIR DI + filtro à-trous (com fallback determinístico), NEE em `rt_trace`, correções de transparência/auto-oclusão/`shadow_max_distance` e desativação padrão do `light_pool` atrás de `legacy_block_light=false`.
- ADR-RG1 (aceita, 2026-12-01): VS-32 adota Frame Graph declarativo em pacote desacoplado (`src/framegraph/`) com Dynamic Rendering declarativo no Executor (`add_graphics_pass`), migração *Strangler Fig*, versionamento R/W (`physical_id` + `version`), DFS pós-ordem reverso + *Pass Culling*, inferência `Synchronization2` sem barreiras RAR redundantes, `Transient_Resource_Pool` único compartilhado entre frames (Frostbite/Granite) com VMA `CAN_ALIAS` e cache estável sem hitch, `Queue_Manager` thread-safe (`BLK-38`), `light_collect_emitters` + `light_grid_build` em `.Async_Compute` e camada BDA + `VK_KHR_push_descriptor` opt-in para novos passes futuros.
- ADR-A2 (aceita, 2026-12-02): VS-33 introduz pipeline AOT em dois estágios (`vox-mod` → `.vmod` e `vox-pack` → `.vpack`) com pacote compartilhado `src/vpack/`, namespaces `mod_id:recurso`, overrides explícitos (`patch`/`replace`), atribuição dinâmica de IDs (`1..65535`), migração de `assets/` para `mods/core/` e buffers GPU dimensionados pelo `.vpack`.
- ADR-MB1 (aceita, 2026-12-03): VS-34 adota desacoplamento físico×lógico (`MultiblockRegistry` / `MultiblockHeader`), Stamp Buffer unificado Full (`stamp_chunk_voxels`) + Coarse `8³` (`lod_stamp_cells`) sob disciplina de ring, `worldgen_cpu.odin` paritário ao Slang, `VPCK_VERSION :: 2` (`VPACK_SECTION_COUNT :: 27`), `VmodEntryKind.STRUCTURE_JSON = 8`, Pub/Sub seletivo em `gameplay_update`, ativação *any-chunk*, cache `pending_chunk_mutations` e unload `TODO(BLK-22)`.

## Dependências transversais a registrar nas specs

Estas relações não alteram a cadeia principal, mas precisam virar contratos explícitos:

- VS-00 deve fornecer as capabilities e a sincronização exigidas por todas as demais.
- VS-01 produz os formatos packed consumidos por VS-02, VS-03 e VS-04.
- VS-02 fornece o ponto de renderização no qual VS-03 aplica a barreira COMPUTE → COMPUTE(builder) | MESH (a fila de trabalho da ADR-B10 eliminou o estágio task).
- VS-03 fornece o journal e o feedback usados por VS-04.
- `common.slang` e os layouts Odin↔Slang são contratos compartilhados; mudanças neles exigem revisão de todas as specs afetadas.

## Regras

1. Referenciar dependências por ID no frontmatter e neste registro.
2. Não criar ciclos; uma dependência circular indica fronteira de módulo ou fatia mal definida.
3. `depende_de` representa dependência de implementação.
4. `bloqueada_por` representa decisão ou questão que impede a aprovação da spec.
5. Ao alterar o grafo, atualizar também as specs afetadas e o [[status|painel de status]].
6. Novas dependências transversais devem indicar o contrato necessário, não apenas o nome do módulo.
