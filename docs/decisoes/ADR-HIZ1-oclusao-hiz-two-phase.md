---
id: ADR-HIZ1
titulo: Oclusão por Hi-Z em duas fases (Two-Phase Occlusion Culling)
tipo: decisao
status: aceita
specs_afetadas:
  - VS-30
ultima_atualizacao: 2026-11-29
---

# ADR-HIZ1 — Oclusão por Hi-Z em duas fases (Two-Phase Occlusion Culling)

## Contexto

O motor já realiza culling de frustum em dois níveis (chunk 32³ e brick 4×2×4 / região coarse 8³) nos compute builders antes dos draws indiretos (`VS-06`, `VS-27`) e já possui um `depth_prepass` separado antes do G-buffer MRT (`VS-24`). Porém, geometria totalmente oculta atrás de montanhas, paredes ou terreno próximo ainda é enfileirada, expandida nos mesh shaders e descartada somente no teste de profundidade do rasterizador. Em horizontes longos (`lod.radius_coarse = 24`, `streaming.vision = 20`) e cenas com terreno acidentado, isso desperdiça trabalho de mesh shader e largura de banda de fila (backlog **BLK-06**).

Precisamos decidir:
1. A arquitetura temporal do teste Hi-Z (1 passe com latência de 1 frame vs. 2 passes / Two-Phase sem pop-in).
2. O formato, a resolução e a política de redução da pirâmide de profundidade sobre o depth buffer atual (`D32_SFLOAT`, Standard-Z `LESS`, clear `1.0`).
3. Como integrar a Fase 2 com o G-buffer pass existente sem duplicar shading.

## Requisitos relacionados

- `REQ-HIZ-01`..`REQ-HIZ-10` da [[VS-30-oclusao-hiz|VS-30]].
- Composição com `VS-06` (frustum culling conservador), `VS-24` (depth pre-pass + G-buffer MRT), `VS-27` (LOD coarse 4× com dither Bayer), `VS-14` (plantas alpha-test) e `VS-03` (edições E1 no mesmo frame).

## Opções

### Opção A — Hi-Z de 1 passe (reprojeção do frame N−1)

- **Descrição:** Constrói a pirâmide Hi-Z uma vez por frame após o `depth_prepass`. No frame seguinte, os builders reprojetam os AABBs usando `previous_view_projection` e descartam o que estava atrás de oclusores no frame N−1.
- **Vantagens:** Menor complexidade; sem buffers de candidatos rejeitados; apenas 1 dispatch por builder, 1 `depth_prepass` e 1 build de pirâmide por frame.
- **Desvantagens:** Introduz **pop-in de 1 frame** quando a câmera gira rapidamente ou quando uma edição E1 destrói um bloco oclusor (o que estava atrás só aparece no frame seguinte), violando a invariante de equivalência visual pixel a pixel estabelecida na `VS-06`. Exige invalidar toda a pirâmide em qualquer edição E1.

### Opção B — Two-Phase Occlusion Culling (2 passes com append na fila) *(recomendada)*

- **Descrição:**
  1. **Fase 1 (Oclusores):** Os builders (`build_work_queue`, `build_coarse_work_queue`, `build_heavy_queue`) testam frustum atual + oclusão estrutural + Hi-Z do frame N−1 (com `previous_view_projection`). Sobreviventes entram na fila principal `[0 .. phase1_count)`; candidatos que passaram no frustum mas falharam no Hi-Z são gravados em buffers compactos de rejeitados.
  2. **`depth_prepass` Fase 1:** Renderiza apenas `[0 .. phase1_count)` com `loadOp = .CLEAR` (`1.0`).
  3. **Build Hi-Z (frame N):** Gera a pirâmide `R32_SFLOAT` (`MAX`) a partir do depth da Fase 1.
  4. **Fase 2 (Desoclusão):** Builders de Fase 2 (despachados via `vkCmdDispatchIndirect` sobre os rejeitados) re-testam os candidatos contra o Hi-Z **do frame atual N** com `view_projection_matrix` atual. Itens que se revelaram visíveis são **anexados** no final da mesma fila `[phase1_count .. total_count)` (com indirect separado para o `depth_prepass` Fase 2).
  5. **`depth_prepass` Fase 2:** Renderiza apenas `[phase1_count .. total_count)` com `loadOp = .LOAD`.
  6. **Build Hi-Z final (condicional):** Se houve itens na Fase 2, atualiza a pirâmide para o frame N+1.
  7. **G-buffer pass único:** Desenha `[0 .. total_count)` em um único `vkCmdDrawMeshTasksIndirectEXT` por tipo, sem nenhuma alteração em `shade_voxel`, `rt_trace` ou composite.
- **Resolução e redução da pirâmide:** Mip 0 em meia resolução `ceil(width/2) × ceil(height/2)` (`R32_SFLOAT`), com redução conservadora `MAX` (Standard-Z `LESS`): janela 2×2 em dimensões pares e extensão **3×3** sempre que a dimensão da camada fonte for ímpar, garantindo conservadorismo exato em qualquer resolução (ex.: 1920×1080 → 960×540 → … → 1×1) com ~2,7 MiB em 1080p. Sampler com `VK_SAMPLER_REDUCTION_MODE_MAX` (`samplerFilterMinmax`, Vulkan 1.2 core) e fallback explícito de 4 `Load`s caso indisponível.
- **Vantagens:** **Zero pop-in** mesmo em giros rápidos de câmera ou edições E1 destrutivas; preserva equivalência visual pixel a pixel (zero falsos negativos); G-buffer e GI permanecem com 1 único passe; custo de Fase 2 é proporcional apenas aos itens desocluídos (0 quando câmera parada).
- **Desvantagens:** Maior complexidade de orquestração (buffers de rejeitados, barreiras adicionais de depth/Hi-Z e até 2 builds da pirâmide por frame quando há desoclusão).

## Decisão

Aceita pelo mantenedor em 2026-11-29: **Opção B** (Two-Phase Occlusion Culling com append na fila, pirâmide `R32_SFLOAT` iniciando em meia resolução com redução `MAX` 2×2/3×3 e `VK_SAMPLER_REDUCTION_MODE_MAX`).

## Consequências

- `app.depthBuffer` ganha `VK_IMAGE_USAGE_SAMPLED_BIT` e transições explícitas (`DEPTH_ATTACHMENT_OPTIMAL` ↔ `SHADER_READ_ONLY_OPTIMAL` / `DEPTH_READ_ONLY_OPTIMAL`).
- `voxel_render_prepare` passa a bindar também o descriptor set que carrega os recursos de Hi-Z (ou Set 1 estendido), preservando `PushConstants` em 92 B.
- A pirâmide Hi-Z e os buffers de rejeitados entram em `config_device_bytes_required()`, `recreate_swapchain()` e `tracing_vram_alloc`/`free` (VS-28).
- A regra 5 do `AGENTS.md` (orçamento 256v/192t dos mesh shaders) permanece inalterada, pois todo o culling ocorre antes da fila de trabalho.
- Se no futuro o motor migrar de Standard-Z para Reverse-Z, a redução da pirâmide e o comparador do teste Hi-Z deverão inverter (`MAX`/`>` → `MIN`/`<`).

## Histórico

- 2026-11-29 — Decisão registrada como pendente (recomendação: Opção B — Two-Phase Occlusion Culling).
