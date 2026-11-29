---
id: VS-30-TASKS
titulo: Tarefas — oclusão por Hi-Z em duas fases (Two-Phase Occlusion Culling)
tipo: tarefas
spec: VS-30
status: concluida
ultima_atualizacao: 2026-11-29
---

# VS-30 — Tarefas de implementação

Plano de execução da [[VS-30-oclusao-hiz|VS-30]] (aprovada junto com a [[ADR-HIZ1-oclusao-hiz-two-phase|ADR-HIZ1]] em 2026-11-29). Executar F0–F7 em ordem; **F1 (simulação Python) precede obrigatoriamente qualquer mudança em shaders Slang**. Regras do projeto (`AGENTS.md`): zero comentários no código (exceto máscaras de bit), ordem `imports → constantes → structs → públicas → privadas`, funções não usadas fora do arquivo com `@(private="file")`, nomes descritivos sem abreviações, orçamento de mesh shader 256v/192t inalterado. Desenvolvimento e debug por subagente coder K2.8 thinking low (escalar para K3.1 se travar).

## Progresso

- [x] F0 — Baseline e roteiro de oclusão (VS-30-IMPL-01)
- [x] F1 — Simulação Python (VS-30-IMPL-02)
- [x] F2 — Configuração, feature Vulkan e orçamento de VRAM (VS-30-IMPL-03..04)
- [x] F3 — Recursos Hi-Z, depth buffer e descriptors (VS-30-IMPL-05..06)
- [x] F4 — Shaders de construção da pirâmide Hi-Z e teste AABB (VS-30-IMPL-07..08)
- [x] F5 — Builders Two-Phase (Full, Coarse LOD e Heavy) (VS-30-IMPL-09..11)
- [x] F6 — Orquestração de frame, barreiras, invalidações e Tracy (VS-30-IMPL-12..13)
- [x] F7 — Validação integrada, documentação, captura Tracy e commit (VS-30-IMPL-14..16; inspeção visual A/B manual do AC-04 pendente com o mantenedor)

## Fase 0 — Baseline e roteiro de oclusão

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-30-IMPL-01 | **Baseline de performance e replay dirigido.** Criar/gravar um replay (`--replay`, VS-07) cobrindo: (a) câmera atrás de montanha/parede próxima olhando para terreno denso + horizonte coarse `r=24`; (b) pan rápido 180° (teste de desoclusão); (c) remoção de bloco sólido via E1 revelando terreno atrás; (d) vista aberta de topo (teste de overhead mínimo); (e) campo de plantas + borda de dither LOD. Capturar baseline `bin/debug/<version>/tracy/VS-30_baseline_pre.tracy` com `run_tracy.bat` + `tracy-capture`. Registrar caminho do replay no histórico da spec. | REQ-HIZ-10; AC-05/06 | Captura íntegra com `depth_prepass`, `draw_mesh`, `lod_draw_mesh` e `build_work_queue` presentes; replay reproduzível 2× sem divergência. |

## Fase 1 — Simulação Python (antes de qualquer Slang)

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-30-IMPL-02 | **`tools/sim/hiz_sim.py`.** Implementar modelo de referência exato em float32: (1) geração da pirâmide `MAX` (Standard-Z `LESS`, clear `1.0`) a partir de Z-buffer em resoluções pares e ímpares (`1920×1080`, `1280×720`, `1366×768`, `17×11`, `1×1`), mip 0 em `ceil(w/2) × ceil(h/2)` com redução 2×2 e extensão conservadora 3×3 quando dimensão fonte for ímpar; (2) projeção dos 8 cantos do AABB com guarda de near-plane (`clip.w <= 0` ou `clip.z <= 0`), clamp `[0,1]²`, seleção de mip e comparação `min_z > hiz_max_z`; (3) simulação completa Two-Phase (Fase 1 com `prev_vp` → rebuild Hi-Z → Fase 2 com `curr_vp` sobre rejeitados) para câmera estática, rotação brusca e remoção de oclusor (E1); (4) verificação exaustiva contra Z-buffer de referência garantindo **0 falsos negativos**. | REQ-HIZ-02/04/05/06/09; AC-01 | `python3 tools/sim/hiz_sim.py` verde com 0 falsos negativos em todas as resoluções e cenários; `render_sim.py` e demais sims existentes continuam verdes. |

## Fase 2 — Configuração, feature Vulkan e orçamento de VRAM

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-30-IMPL-03 | **Seção `[occlusion]` no INI e toggle debug.** `src/engine/config.odin`: adicionar `occlusion` às listas de seções válidas; campo `occlusion_hiz: bool` (default `true`); validação fatal de valores inválidos; log em `config_log_effective`. Documentar `[occlusion]` em `bin/vox.ini` e `bin/vox_profiling.ini`. Adicionar toggle em runtime (tecla de debug ou evento VS-07) para alternar Hi-Z on/off em testes A/B. | REQ-HIZ-08; AC-02 | Build limpo; bateria de INI (válido, ausente, `hiz=invalido`) com fatal específico e exit ≠ 0 antes da janela; default `true` sem arquivo. |
| VS-30-IMPL-04 | **Feature `samplerFilterMinmax` e orçamento VRAM.** `src/engine/engine_vukan.odin`: habilitar `samplerFilterMinmax` em `v12` (`PhysicalDeviceVulkan12Features`) quando suportada pelo dispositivo, registrando flag `app.supportsSamplerFilterMinmax` (fallback determinístico 4× `Load` quando ausente). `src/engine/config.odin`: incluir em `config_device_bytes_required()` o tamanho da pirâmide Hi-Z (`R32_SFLOAT` meia resolução + mips) e dos buffers de rejeitados (full, coarse, heavy × `frames_in_flight`). | REQ-HIZ-03/08; AC-02/03 | Log reporta suporte a `samplerFilterMinmax`; `validação de máquina OK` reflete exatamente o acréscimo de VRAM; zero VUIDs de feature não habilitada. |

## Fase 3 — Recursos Hi-Z, depth buffer e descriptors

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-30-IMPL-05 | **Depth buffer sampleável e módulo `src/engine/voxel_hiz.odin`.** `engine_vukan.odin`: adicionar `.SAMPLED` em `depth_buffer_create_info.usage`. Novo arquivo `src/engine/voxel_hiz.odin`: criar/destruir/recriar imagem `hiz_pyramid` (`R32_SFLOAT`, `ceil(w/2) × ceil(h/2)`, mips até `1×1`, `{.SAMPLED, .STORAGE}`), `ImageView` completo + array de `ImageView`s por mip, `hiz_sampler` (`NEAREST`, `CLAMP_TO_EDGE`, `VkSamplerReductionModeCreateInfo{.MAX}`), UBO dinâmico `hiz_globals_ubo` (128 B × `frames_in_flight`, com `#assert` de tamanho/offsets), buffers de rejeitados + estado/indirect por frame em voo (full, coarse, heavy), e pipelines compute do Hi-Z. Integrar `voxel_hiz_init`, `voxel_hiz_destroy` e `voxel_hiz_resize` em `recreate_swapchain()` (`engine.odin`) com `tracing_vram_alloc`/`tracing_vram_free` (VS-28). | REQ-HIZ-01/02/03/08; AC-02/03/07 | Build default/Tracy limpo; resize repetido e `--full-teardown` com zero VUIDs e `untracked_frees = 0` no log VRAM. |
| VS-30-IMPL-06 | **Layouts de descritores e bindings.** Estender o descriptor set usado nos passes de compute/render (ou criar Set 2 dedicado para Hi-Z, mantendo `PushConstants` em 92 B) com: `depth_buffer_sampled` (combined image sampler / texture2D), `hiz_pyramid_sampled` (sampler `MAX`), `hiz_mip_src`/`hiz_mip_dst` (para build da pirâmide), `hiz_globals` (UBO dinâmico) e os SSBOs de rejeitados (`hiz_rejected_full`, `hiz_rejected_coarse`, `hiz_rejected_heavy` + seus estados indirect). Atualizar `voxel_render_prepare` para bindar o set de Hi-Z antes dos builders. | REQ-HIZ-05/06/08; AC-03 | `CreateDescriptorSetLayout` / `UpdateDescriptorSets` sem erros de validation layers; `PushConstants` permanece 92 B. |

## Fase 4 — Shaders de construção da pirâmide Hi-Z e teste AABB

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-30-IMPL-07 | **Compute shaders `src/assets/shaders/hiz.slang`.** Implementar: (1) `hiz_build_mip0` (`numthreads(8, 8, 1)`): lê `depth_buffer` (full-res) e grava o `max` conservador no mip 0 (`ceil(w/2) × ceil(h/2)`), tratando bordas ímpares com pegada 3×3; (2) `hiz_downsample` (`numthreads(8, 8, 1)`): reduz mip `k-1` → mip `k` com `max` 2×2 (e 3×3 quando `src_size.x` ou `src_size.y` for ímpar). Adicionar compilação de `hiz.slang` em `run.bat` e `run_tracy.bat`. | REQ-HIZ-02; AC-01/03 | `slangc` + `spirv-val` limpos; paridade de dimensões e lógica conferida contra `tools/sim/hiz_sim.py`. |
| VS-30-IMPL-08 | **Helper `aabb_occluded_by_hiz` em `common.slang`.** Espelhar structs `HiZGlobals` e `HiZRejected*` em `common.slang` (mesmo layout de `voxel_hiz.odin`). Implementar `aabb_occluded_by_hiz(box_min, box_max, vp, hiz_size, mip_count, use_minmax_sampler)`: projeção dos 8 cantos, guarda `clip.w <= 0 || clip.z <= 0`, UV clamp `[0,1]²`, seleção de mip e teste `min_z > hiz_max_z` (caminho `SampleLevel` com sampler `MAX` + fallback 4× `Load`). | REQ-HIZ-03/04; AC-01/03 | `slangc` + `spirv-val` limpos; fórmulas idênticas às validadas em `hiz_sim.py`. |

## Fase 5 — Builders Two-Phase (Full, Coarse LOD e Heavy)

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-30-IMPL-09 | **Two-Phase na fila Full (`render.slang`).** (1) Otimizar `build_work_queue` guardando bitmask de bricks sobreviventes em `groupshared` (32 `uint`s) para evitar duplicar testes entre contagem e escrita. (2) Na Fase 1 (`build_work_queue_p1`): após frustum e `CHUNK_FLAG_EMPTY`, testar chunk 32³ contra Hi-Z N−1 (`prev_vp`); se ocluído, anexar chunk no buffer `hiz_rejected_full_chunks` (com fallback conservador para Fase 1 em caso de overflow); por brick 4×2×4, testar frustum + Hi-Z N−1 + oclusão B2, anexando bricks rejeitados por Hi-Z em `hiz_rejected_full_bricks`. (3) Na Fase 2 (`build_work_queue_p2_chunks` / `build_work_queue_p2_bricks`, despachados via `vkCmdDispatchIndirect`): re-testar rejeitados contra Hi-Z do frame N (`curr_vp`), anexando sobreviventes no fim da `work_queue` após `phase1_count` e atualizando `indirect_p2` e `indirect_total`. | REQ-HIZ-05/06/07; AC-03/04/05 | `spirv-val` limpo; orçamento 256v/192t inalterado; build/smoke sem VUIDs; contagem de bricks cai atrás de paredes sem buracos visuais. |
| VS-30-IMPL-10 | **Two-Phase na fila Coarse LOD (`lod.slang`).** Estender `build_coarse_work_queue` para Fase 1 + Fase 2 (rejeitados de chunk coarse 32³ e regiões 8³), anexando desocluídos da Fase 2 no final de `coarse_work_queue` com `indirect_p2` e `indirect_total`. Preservar descarte de chunks 100% soterrados e dither Bayer da VS-27. | REQ-HIZ-05/06/07; AC-03/04/05 | `spirv-val` limpo; anel distante `r=8..24` atrás de montanhas tem redução expressiva de regiões sem pop-in nem artefato no dither. |
| VS-30-IMPL-11 | **Two-Phase na fila Heavy (`heavy.slang`).** Estender `build_heavy_queue` para Fase 1 + Fase 2 (chunk, brick e bounding sphere `center`/`radius` do `TemplateMeshlet`), anexando desocluídos da Fase 2 no final de `heavy_queue_items` com `indirect_p2` e `indirect_total`. | REQ-HIZ-05/06/07; AC-03/04/05 | `spirv-val` limpo; objetos heavy (`vmesh`) atrás de paredes são culpados e reaparecem sem pop-in ao desocluir. |

## Fase 6 — Orquestração de frame, barreiras, invalidações e Tracy

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-30-IMPL-12 | **Orquestração Two-Phase em `voxel_render.odin`.** Reorganizar `voxel_render_prepare` e `voxel_render_record`: (1) calcular `hiz_valid` (falso no frame 0, após resize, após corte de câmera `dist² > RT_CAMERA_CUT_DISTANCE_SQUARED` ou com `occlusion.hiz == false`); atualizar `hiz_globals_ubo` com `prev_vp` e `curr_vp`; (2) Fase 1: zerar estados, rodar builders P1 + finalize P1, executar `depth_prepass` Fase 1 (`CLEAR` 1.0 → `STORE`); (3) barreira `depthBuffer` (`DEPTH_ATTACHMENT_OPTIMAL` → `SHADER_READ_ONLY_OPTIMAL`) e construir pirâmide Hi-Z P1 (`hiz_build_mip0` + mips `1..N`); (4) Fase 2: `vkCmdDispatchIndirect` dos builders P2 + finalize P2/Total; transição `depthBuffer` → `DEPTH_ATTACHMENT_OPTIMAL`; `depth_prepass` Fase 2 (`LOAD` → `STORE`) desenhando apenas `[phase1_count .. total_count)` via offset/indirect P2; (5) construir pirâmide Hi-Z P2 (para o frame N+1); (6) transição `depthBuffer` → `DEPTH_READ_ONLY_OPTIMAL` e executar **um único G-buffer pass (`shade_voxel`)** cobrindo `[0 .. total_count)`. Atualizar `prev_vp = curr_vp` e `hiz_valid = true` no fim do frame. | REQ-HIZ-01/05/06/07; AC-03/04 | Zero VUIDs de layout/sincronização (validation layers + Synchronization Validation se disponível); resize, teleporte e edições E1 funcionando sem pop-in. |
| VS-30-IMPL-13 | **Instrumentação Tracy (CPU + GPU + plots).** Adicionar zones GPU `hiz_build_p1`, `hiz_build_p2`, `build_work_queue_p2`, `lod_build_work_queue_p2`, `build_heavy_queue_p2`, `depth_prepass_p2` e zones CPU correspondentes em `voxel_hiz.odin` e `voxel_render.odin`. Adicionar plots Tracy (lendo contadores do ring já concluído, sem stall): `hiz_full_p1`, `hiz_full_p2`, `hiz_coarse_p1`, `hiz_coarse_p2`, `hiz_heavy_p1`, `hiz_heavy_p2`, `hiz_valid`. | REQ-HIZ-10; AC-05/06 | Build Tracy limpo; todas as zones e plots visíveis e bem-formados na captura; nenhum stall síncrono de readback. |

## Fase 7 — Validação integrada, documentação, captura Tracy e commit

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-30-IMPL-14 | **Matriz funcional, A/B visual e stress.** Rodar o replay da IMPL-01 com `occlusion.hiz = true` vs `false` em builds default e Tracy + `--full-teardown` + teste de resize durante execução. Capturar screenshots A/B nos mesmos timestamps (atrás de montanha, meio do pan rápido, frame exato da remoção E1, plantas e transição dither LOD) para conferência de equivalência visual (zero pop-in / zero falsos negativos). Testar também o caminho de fallback sem `samplerFilterMinmax`. | AC-03/04/05/07 | 0 VUIDs; 0 `untracked_frees`; screenshots A/B equivalentes sem pop-in; queda confirmada de itens nas filas indiretas atrás de oclusores. |
| VS-30-IMPL-15 | **Documentação Obsidian e arquitetura.** Atualizar `docs/arquitetura.md`, `docs/manual-tecnico.md`, `docs/obsidian/docs/20-sistemas/sistema-renderizacao.md`, `docs/obsidian/docs/30-referencia/ref-voxel-render.md`, `ref-shaders.md`, `ref-assets-config-events.md` (`[occlusion]`), `docs/obsidian/docs/10-alto-nivel/visao-geral.md` e `.agents/skills/vox-performance-analysis/references/vox-tracy-zones.md`. | REQ-HIZ-10 | Links Obsidian válidos; `git diff --check` limpo; docs refletem o comportamento integrado real. |
| VS-30-IMPL-16 | **Captura Tracy, comparação de performance e commit.** Capturar com o binário final `bin/debug/<version>/tracy/VS-30_baseline_hiz_off.tracy` (`hiz=false`) e `bin/debug/<version>/tracy/VS-30_oclusao_hiz.tracy` (`hiz=true`), mesmo replay da IMPL-01 via `run_tracy.bat` + `tracy-capture`. Extrair dados e despachar subagente coder (K2.8, thinking low) para comparar (frame médio/p95, `depth_prepass`, `draw_mesh`, `lod_draw_mesh`, `hiz_build_*`, itens nas filas, VRAM) contra `hiz=false` e contra `VS-30_baseline_pre.tracy`. Registrar relatório nas evidências da VS-30; atualizar frontmatter da spec, `status.md`, `dependencias.md`, `backlog.md` (fechar BLK-06) e `ADR-HIZ1`. Commit com mensagem contendo `VS-30 — Oclusão por Hi-Z em duas fases`. | AC-05/06/07 (fechamento AC-01..07) | Capturas íntegras; ganho líquido em cenas ocluídas e sem regressão > 3% em cena aberta; relatório registrado; tracking sincronizado; working tree limpo após commit. |
