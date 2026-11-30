---
id: VS-31-TASKS
titulo: Tarefas — emissão unificada de luz por entidades e luzes de área (Aura)
tipo: tarefas
spec: VS-31
status: concluida
ultima_atualizacao: 2026-11-29
---

# VS-31 — Tarefas de implementação

Plano de execução da [[VS-31-emissores-entidades-luz|VS-31]] (derivada da [[ADR-L2-emissores-entidades-luz|ADR-L2]], Opção C aceita em 2026-11-29; implementação bloqueada até aprovação da spec pelo mantenedor). Executar F0–F7 em ordem; **F1 (simulação Python) precede obrigatoriamente qualquer alteração em shaders Slang**. Regras do projeto (`AGENTS.md`): zero comentários no código (exceto máscaras de bit), ordem `imports → constantes → structs → públicas → privadas`, funções não usadas fora do arquivo com `@(private="file")`, nomes descritivos sem abreviações, orçamento de mesh shader 256v/192t inalterado. Desenvolvimento e debug por subagente coder K2.8 thinking low (escalar para K3.1 se travar).

## Progresso

- [x] F0 — Baseline e roteiro dirigido de iluminação (VS-31-IMPL-01)
- [x] F1 — Simulações Python antes dos shaders (VS-31-IMPL-02..03)
- [x] F2 — Contratos, assets JSON, INI, VRAM e Descriptor Set 3 (VS-31-IMPL-04..06)
- [x] F3 — Visibilidade: transparência, auto-oclusão e range de sombra (VS-31-IMPL-07)
- [x] F4 — Descoberta GPU-driven por slot e World-Space Light Grid 3D (VS-31-IMPL-08..10)
- [x] F5 — Solver direto ReSTIR DI, filtro à-trous, Aura e fallback (VS-31-IMPL-11..12)
- [x] F6 — NEE na GI (`rt_trace`) e instrumentação Tracy completa (VS-31-IMPL-13..14)
- [x] F7 — Validação integrada, documentação, captura Tracy e commit (VS-31-IMPL-15..17)

## Fase 0 — Baseline e roteiro dirigido de iluminação

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-31-IMPL-01 | **Baseline de performance e replay dirigido.** Criar/gravar replay (`--replay`, VS-07) cobrindo: (a) cena noturna/caverna e superfície aberta; (b) colocação e remoção de tochas e blocos transparentes via E1; (c) tocha dinâmica do jogador (`F6`) em movimento + pan rápido 180°; (d) transição até o horizonte coarse (`r=24`). Capturar baseline `bin/debug/<version>/tracy/VS-31_baseline_pre.tracy` via `run_tracy.bat` + `tracy-capture`. Registrar caminho do replay no histórico da spec. | REQ-ELIGHT-12; AC-09 | Captura íntegra com `rt_trace`, `rt_accumulate`, `rt_denoise`, `composite` e `light_*` presentes; replay reproduzível sem divergência. |

## Fase 1 — Simulações Python (antes de qualquer Slang)

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-31-IMPL-02 | **`tools/sim/entity_light_sim.py`.** Modelar em Python antes de tocar nos shaders: (1) avaliação radiométrica de `Point`, `Spot`, `Directional` e `Aura` (caixa AABB/OBB e elipsoide com `edge_softness`, comprovando ausência de singularidade $1/d^2$ junto à superfície); (2) manutenção de `chunk_emitter_masks` em `pack_chunk` + `apply_voxel_edits` (E1) + coalescência de bricks `Aura` contíguos; (3) construção determinística da World-Space Light Grid 3D (count + prefix sum + scatter); (4) convergência de ReSTIR DI (RIS inicial + reuso temporal/espacial + reavaliação de luz móvel/flicker) contra referência Monte Carlo multi-sample; (5) testes de `TRANSPARENT`, `CAST_SHADOWS` e `ignore_emitter_voxel`. | REQ-ELIGHT-03/04/05/06/07/08/12; AC-01/05 | `python3 tools/sim/entity_light_sim.py` verde em todos os cenários; erro médio do ReSTIR DI convergente em relação ao Monte Carlo de referência e zero falsos bloqueios em transparência. |
| VS-31-IMPL-03 | **`tools/sim/assets_check.py`.** Estender o validador offline para suportar `"emission"`, `"cast_shadows"`, `"light"` (tipos `point`, `spot`, `directional`, `aura`, validação de intervalos de cor/intensidade/range/cone/extensão/flicker) e seção opcional `"emitters"`. | REQ-ELIGHT-01/12; AC-01/02 | `python3 tools/sim/assets_check.py` passa em `assets/blocks.json` atualizado e falha em casos inválidos (tipo desconhecido, range <= 0, cone inválido, extensão negativa). |

## Fase 2 — Contratos, assets JSON, INI, VRAM e Descriptor Set 3

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-31-IMPL-04 | **Contratos de memória Odin/Slang e Set 0 bindings 40–41.** Atualizar `src/assets/shaders/common.slang` e `src/engine/voxel_types.odin` / `types.odin`: reutilizar `BlockDefinition.padding_2` como `emitter_def_index` (80 B preservados), adicionar `BLOCK_DEFINITION_FLAG_CAST_SHADOWS` (bit 2), definir `LightEmitterDefinition` (80 B) e `LightInstance` (64 B) com `#assert` de `size_of` e `offset_of`, estender `LightGlobals` (removendo os arrays fixos `dynamic_light_*[2]` e adicionando parâmetros de Light Grid, `time_seconds`, contagens e flags de solver) e declarar bindings 40 (`light_emitter_definitions`) e 41 (`chunk_emitter_masks`) no Set 0 mantendo `PushConstants` em 92 B. | REQ-ELIGHT-01/02/11; AC-02 | Build Odin limpo com todos `#assert` passando; `spirv-val` limpo nos shaders dependentes de `common.slang`. |
| VS-31-IMPL-05 | **Parser `assets/blocks.json` e blocos emissivos.** Atualizar `src/engine/voxel_assets.odin` para ler `"emission"`, `"cast_shadows"`, `"light"` e seção opcional `"emitters"`, gerar `light_emitter_definitions` (entrada `0` reservada como não-emissora) com validação fatal antes de `CreateEngine`. Atualizar `assets/blocks.json` adicionando `"light"` (`Point` + flicker) em `"tocha"` (`id: 15`) e adicionando bloco `"cristal"` (`id: 16`) com `"light"` (`Aura`, `"transparent": true`). Upload do buffer Set 0 binding 40 em `voxel_gpu.odin`. | REQ-ELIGHT-01; AC-02 | Build e startup validam `assets/blocks.json` (JSON inválido falha antes da janela); fallback built-in continua funcionando com `assets/blocks.json` ausente. |
| VS-31-IMPL-06 | **Config `[lighting]`, coerência LOD, gating de `light_pool` e módulo `voxel_entity_light.odin` (Set 3).** `src/engine/config.odin` + `bin/vox.ini` + `bin/vox_profiling.ini`: adicionar chaves `[lighting]` (`direct_restir`, `legacy_block_light`, `max_light_instances`, dimensões da Light Grid), incluir `shadow_distance` em `desired_full_vision`, contabilizar Set 0 (40–41) e Set 3 (0–7) em `config_device_bytes_required()` e omitir `light_pool` quando `legacy_block_light=false`. `src/engine/engine_vukan.odin`: verificar `maxBoundDescriptorSets >= 4`. Novo módulo `src/engine/voxel_entity_light.odin`: criar/destruir/recriar Set 3 (`light_instances`, `dynamic_entity_lights`, `light_grid_headers`, `light_grid_indices`, `di_reservoirs_a/b`, `direct_radiance_image`, `direct_filtered_image`) integrado em `recreate_swapchain()` e com `tracing_vram_alloc`/`tracing_vram_free` (`VS-28`). | REQ-ELIGHT-09/10/11; AC-06/07/08 | `validação de máquina OK` reflete VRAM exata; resize repetido e `--full-teardown` com 0 VUIDs e `untracked_frees = 0`. |

## Fase 3 — Visibilidade: transparência, auto-oclusão e range de sombra

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-31-IMPL-07 | **Correções de `trace_occluded` e `trace_ray` (`lighting.slang`, `rt.slang`).** Antes de intersectar `vmesh`/`HEAVY`/`SPARSE_PRESENT` em `trace_occluded` e `trace_ray`, checar `(def.flags & BLOCK_DEFINITION_FLAG_TRANSPARENT) == 0u || (def.flags & BLOCK_DEFINITION_FLAG_CAST_SHADOWS) != 0u` (aplicando também à descida de `opaque_word` quando aplicável). Adicionar `int3 ignore_emitter_voxel` a `trace_occluded` (`all(w == ignore_voxel) \|\| all(w == ignore_emitter_voxel)`). Aplicar guarda dupla de `shadow_max_distance`: pular shadow rays quando `length(world_pos - camera_position) > shadow_max_distance` (com fade nos últimos 15%) e limitar `t_max = min(dist_to_light, shadow_max_distance)`. | REQ-ELIGHT-08/09; AC-06/08 | `slangc` + `spirv-val` limpos; testes dirigidos comprovam luz atravessando `poppy`/`cristal`, sem auto-oclusão na `tocha` e sem shadow rays no coarse. |

## Fase 4 — Descoberta GPU-driven por slot e World-Space Light Grid 3D

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-31-IMPL-08 | **Escrita de `chunk_emitter_masks` em `pack_chunk` (`voxel.slang`) e `apply_voxel_edits` (`edit.slang`).** No loop de bricks já existente em `pack_chunk`, marcar bit do brick e word sumário em `chunk_emitter_masks` quando qualquer voxel tiver `emitter_def_index != 0u`. No loop de `dirty_bricks` de `apply_voxel_edits`, recalcular o bit do brick e atualizar a word sumário no mesmo frame (respeitando `CHUNK_FLAG_EMPTY` e `VS-10`). Alocar/vincular binding 41 em `voxel_gpu.odin` e `voxel_worker.odin`. | REQ-ELIGHT-04; AC-03/08 | `spirv-val` limpo; zero pass extra; adição/remoção de `tocha`/`cristal` via E1 reflete na máscara no mesmo frame. |
| VS-31-IMPL-09 | **Shader `src/assets/shaders/entity_light.slang` — coleta e Light Grid 3D.** Criar `entity_light.slang` (e registrá-lo em `run.bat` e `run_tracy.bat`) com: `light_collect_emitters` (varre `chunk_grid` com early-out em `sumário == 0`, avalia flicker GPU via `time_seconds`, coalesce bricks densos de `Aura` contíguos, mescla `dynamic_entity_lights` e protege `max_light_instances` registrando overflow) + `light_grid_count` / `light_grid_scan` / `light_grid_scatter` para construir a World-Space Light Grid 3D (células `8×8×8 u`). | REQ-ELIGHT-05/06; AC-03/04/08 | `slangc` + `spirv-val` limpos; paridade numérica conferida contra `entity_light_sim.py`; contador de overflow seguro sob teto artificial pequeno. |
| VS-31-IMPL-10 | **API de entidades dinâmicas e migração da tocha `F6`.** Expor `voxel_light_submit_entity` em `src/engine/voxel_entity_light.odin` (preenchendo o ring `dynamic_entity_lights` por frame em voo) e migrar a tocha do jogador (`F6`, anteriormente em `LightGlobals`) para submissão via `LightInstance`. | REQ-ELIGHT-02; AC-04 | Tocha `F6` funciona via pipeline unificada de `LightInstance` sem código especial em `shade_surface`. |

## Fase 5 — Solver direto ReSTIR DI, filtro à-trous, Aura e fallback

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-31-IMPL-11 | **Avaliação dos 4 perfis (`Point`, `Spot`, `Directional`, `Aura`) e ReSTIR DI (`entity_light.slang`).** Implementar avaliação unificada em `lighting.slang` / `entity_light.slang`: `Point`, `Spot`, `Directional` e `Aura` (amostragem de superfície/volume em caixa AABB/OBB ou elipsoide com `edge_softness`). Implementar passes `light_direct_initial_temporal` (RIS da célula da Light Grid + reuso temporal com reavaliação da luz atual no frame), `light_direct_spatial` e `light_direct_atrous` (demodulado por albedo) gravando `direct_filtered_image`, além do caminho determinístico `direct_restir=false` (Top-$K$) e shading distante sem sombra além de `shadow_max_distance`. | REQ-ELIGHT-03/07; AC-04/05/08 | `spirv-val` limpo; 1 luz pontual isolada sem ruído; centenas de tochas mantendo $O(1)$ shadow rays/pixel; `cristal` (`Aura`) com penumbra suave e sem estouro no contato; zero ghosting em movimento. |
| VS-31-IMPL-12 | **Integração no `composite_image` (`rt.slang`) e orquestração em `voxel_render.odin`.** Atualizar `composite_image` para manter o Sol determinístico (com `shadow_max_distance`), somar `direct_filtered_image` (ou avaliação direta fallback) × albedo + `indirect × albedo` + `emission_color`, respeitando `legacy_block_light` somente quando habilitado. Orquestrar barreiras e dispatches de Set 3 em `voxel_render.odin` após `apply_voxel_edits` e G-buffer pass. | REQ-ELIGHT-07/09/10; AC-04/06/08 | Smoke com validation layers (e Synchronization Validation) limpo; zero VUIDs de barreira/layout; resize e corte de câmera estáveis. |

## Fase 6 — NEE na GI (`rt_trace`) e instrumentação Tracy completa

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-31-IMPL-13 | **NEE no `rt_trace` (`rt.slang`).** No hit secundário de `rt_trace`, consultar a World-Space Light Grid 3D no `hit_world_pos` e amostrar 1 luz local (NEE) somando sua contribuição direta no bounce (com `trace_occluded` respeitando `TRANSPARENT` e `ignore_emitter_voxel`), permitindo que blocos e entidades dinâmicas alimentem a GI difusa. | REQ-ELIGHT-10; AC-07/08 | `spirv-val` limpo; teste com `F11` (isolamento indireto) mostra bounce colorido de tochas, cristais e da tocha dinâmica `F6`. |
| VS-31-IMPL-14 | **Instrumentação Tracy CPU/GPU e plots.** Adicionar zones CPU/GPU (`light_collect_emitters`, `light_grid_build`, `light_direct_restir`, `light_direct_denoise`) e plots sem stall (`light_active_instances`, `light_dynamic_entities`, `light_instances_overflow`, `light_grid_nonempty_cells`) em `voxel_entity_light.odin` / `voxel_render.odin` / `tracing_gpu.odin`. | REQ-ELIGHT-12; AC-09 | Build `run_tracy.bat` limpo; todas as zones e plots presentes na captura sem readback síncrono. |

## Fase 7 — Validação integrada, documentação, captura Tracy e commit

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-31-IMPL-15 | **Bateria de testes funcionais, stress sandbox e teardown.** Executar o replay da IMPL-01 + cenário de stress com centenas de tochas e cristais, validar `direct_restir` on/off, `legacy_block_light=false`, transparência, `shadow_max_distance`, resize em runtime e `--full-teardown` com validation layers. | AC-02/03/04/05/06/07/08 | 0 VUIDs; 0 `untracked_frees` em RAM/VRAM/VRAM_Blocks; todos os casos visuais e contadores verificados. |
| VS-31-IMPL-16 | **Documentação Obsidian, arquitetura e manual técnico.** Atualizar `docs/arquitetura.md`, `docs/manual-tecnico.md`, `docs/obsidian/docs/20-sistemas/sistema-iluminacao.md` (ou equivalente em `20-sistemas/`), `docs/obsidian/docs/30-referencia/ref-shaders.md`, `ref-assets-config-events.md`, `docs/obsidian/tracking/backlog.md` (fechar parcela de emissão em `BLK-13`) e `.agents/skills/vox-performance-analysis/references/vox-tracy-zones.md`. | REQ-ELIGHT-12; AC-10 | Links Obsidian válidos; `git diff --check` limpo; docs refletem fielmente os contratos e bindings. |
| VS-31-IMPL-17 | **Captura Tracy final, comparação de performance e commit.** Capturar `bin/debug/<version>/tracy/VS-31_emissores_entidades_luz.tracy` com o mesmo replay da IMPL-01 via `run_tracy.bat` + `tracy-capture`. Despachar subagente coder (K2.8, thinking low) para comparar contra `VS-31_baseline_pre.tracy` e registrar relatório nas evidências da VS-31. Atualizar frontmatter da spec, `status.md` e `dependencias.md`. Commit contendo `VS-31 — Emissão unificada de luz por entidades e luzes de área (Aura)`. | AC-09/10 (fechamento AC-01..10) | Captura íntegra; relatório registrado nas evidências; tracking sincronizado; working tree limpo após commit. |
