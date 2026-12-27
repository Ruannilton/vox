---
id: DOCS-ILUMINACAO-PT
titulo: Iluminação e Path Tracing (Wavefront PT + ReSTIR)
tipo: docs
ultima_atualizacao: 2026-12-13
---

# Iluminação e Path Tracing (Wavefront PT + ReSTIR)

Na arquitetura atual do Vox Engine, a iluminação combina **iluminação direta** (sol + luzes locais via World-Space Light Grid + ReSTIR DI) com **iluminação global indireta (GI) por Wavefront Path Tracing + ReSTIR GI** em 1/2 resolução, operando sobre o **G-Buffer Mínimo de Guias** com aliasing transiente VMA no `vox-framegraph`.

## Fluxo do Frame

```mermaid
flowchart LR
    GB["G-Buffer Mínimo<br/>(depth[2] + R32U[2] + RGBA8)"]
    DI["Light Grid 3D +<br/>ReSTIR DI + À-Trous"]
    RG["wf_raygen<br/>(1/2 res checkerboard)"]
    IS["wf_intersect<br/>(DDA hierárquico)"]
    HS["wf_hit_shade<br/>(albedo + emissão + MIS)"]
    SH["wf_shadow_traverse<br/>(visibilidade booleana)"]
    RT["gi_restir_temporal<br/>(Jacobian + M<=12)"]
    RS["gi_restir_spatial<br/>(3 vizinhos + visibilidade)"]
    DN["rt_denoise_0/1/2<br/>(5-tap em cruz)"]
    CP["composite_image<br/>(direto + indireto * albedo)"]

    GB --> DI --> CP
    GB --> RG --> IS --> HS --> SH --> RT --> RS --> DN --> CP
```

---

## 1. Passagem Primária — G-Buffer Mínimo de Guias

Implementado em `src/assets/shaders/render.slang` (`shade_voxel`) e `src/assets/shaders/lib/gbuffer_guides.slang`, com `RenderTargets` único global (sem duplicação por `frames_in_flight`) em `crates/vox-engine/src/render_graph_bridge.rs`:

- **`depth_buffer[2]` (`D32_SFLOAT`, ping-pong)**: profundidade do frame atual e do frame anterior (`prev_depth_image`). A posição no mundo (`world_position`) é reconstruída em compute/fragment via `reconstruct_world_position` usando `inv_view_projection_matrix` / `prev_inv_view_projection_matrix` em `RtGlobals`.
- **`guide_normal_block[2]` (`R32_UINT`, ping-pong)**: empacota normal octaédrica em 20 bits (`bits 0..10 = oct_x`, `bits 10..20 = oct_y`, faces cardinais exatas) + `block_id` em 12 bits (`bits 20..32`; `0` representa céu).
- **`albedo_roughness` (`R8G8B8A8_UNORM`)**: cor base da superfície.

---

## 2. Iluminação Direta — World-Space Light Grid + ReSTIR DI

Implementado em `src/assets/shaders/entity_light.slang`, `src/assets/shaders/lib/restir_reservoir.slang` e `crates/vox-engine/src/voxel_entity_light.rs`:

- **Coleta e Grade 3D**: blocos emissores (`chunk_emitter_masks`) e luzes dinâmicas (ex.: tocha em `F6`) são convertidos em `LightInstance` (64 B) e inseridos em uma grade 3D `64×32×64` centrada na câmera (`light_collect_emitters` → `light_grid_count` → `light_grid_allocate` → `light_grid_scatter`).
- **ReSTIR DI**: `light_direct_initial_temporal` sorteia candidatos na célula e combina com o reservatório anterior (`di_reservoirs_a/b`, **16 B/px** via BDA); `light_direct_spatial` faz reuso com 3 vizinhos espaciais e testa oclusão via `trace_occluded_emitter` se essa luz ainda não foi testada no pixel no quadro; os passes espacial e à-trous pulam os blocos de tela 8×8 sem luz por perto; `light_direct_atrous_1/2/3` aplica 3 passes à-trous 5-tap em cruz gravando `direct_filtered` (`B10G11R11_UFLOAT_PACK32`).

---

## 3. Iluminação Indireta (GI) — Wavefront Path Tracing

Implementado em `src/assets/shaders/wavefront_pt.slang` e `src/assets/shaders/rt.slang`, orquestrado em `crates/vox-engine/src/voxel_rt.rs` e `crates/vox-engine/src/render_graph_bridge.rs`.

O path tracing roda em **checkerboard 1/2 resolução** (metade dos pixels por frame, alternando paridade) dentro de `lighting.path_tracing_radius`, dividido em 4 kernels compactados com `WavePrefixCountBits` + `vkCmdDispatchIndirect`:

1. **`wf_raygen`** (`ceil(half_width/8) × ceil(height/8)`):
   - Lê `depth` e `guide_normal_block`, descarta céu (`block_id == 0`) e pixels fora do raio de PT (`rt_within_radius`).
   - Gera **1 raio difuso** por pixel ativo (amostragem cosseno no hemisfério da normal) e compacta `WfRayItem` (24 B) em `wf_ray_queue`.
   - `wf_finalize_ray_queue` grava os argumentos de `vkCmdDispatchIndirect` (`ceil(count / 64)`) em `wf_counters`.
2. **`wf_intersect`** (`vkCmdDispatchIndirect`):
   - Executa DDA hierárquico puro (`trace_ray` em `rt.slang`: chunk `32³` → célula `8³` → brick `4×2×4` → voxel / sparse vmesh / heavy).
   - **Miss**: avalia o gradiente de céu (`sky_horizon` → `sky_zenith`) e grava direto em `rt_radiance` (meia largura) + amostra inicial em `curr_gi_reservoirs`.
   - **Hit**: grava posição/normal do hit secundário em `curr_gi_reservoirs` e compacta `WfHitItem` (24 B) em `wf_hit_queue`.
3. **`wf_hit_shade`** (`vkCmdDispatchIndirect`):
   - Amostra o albedo do bloco atingido no mip reduzido (`RtGlobals.albedo_mip_level`, ou cor do template sparse) e grava a **emissão** do bloco em `rt_radiance`.
   - Avalia o **Sol** e **1 luz local (NEE)** da célula correspondente na World-Space Light Grid. Quando ambos exigem sombra, seleciona 1 deles estocasticamente proporcional à luminância (MIS sem viés), garantindo no máximo 1 `WfShadowRayItem` (28 B) por pixel em `wf_shadow_queue`.
4. **`wf_shadow_traverse`** (`vkCmdDispatchIndirect`):
   - Executa traversal booleano enxuto (`trace_occluded` / `trace_occluded_emitter`). Se desocluído, soma a radiância do bounce em `rt_radiance`.

---

## 4. ReSTIR GI (1/2 res) e Denoise

- **`gi_restir_temporal`** (`wavefront_pt.slang`, 1/2 res): combina a amostra nova do frame com o reservatório reprojetado de `prev_gi_reservoirs` (`GiReservoir` 24 B), validando `prev_depth` (tolerância relativa 5%), normal (`dot > 0.9`) e `block_id`, com **Jacobian geométrico** limitado a `2.0`, confiança `M <= 12` e idade máxima `24`. Grava em `gi_reservoirs_temp`.
- **`gi_restir_spatial`** (`wavefront_pt.slang`, 1/2 res): combina com até 3 vizinhos espaciais de mesma superfície/profundidade/normal. Se um vizinho vencer o sorteio RIS (e não for céu), enfileira 1 raio de visibilidade para evitar vazamento de luz através de paredes finas. Grava em `curr_gi_reservoirs`.
- **`gi_spatial_visibility`** (`wavefront_pt.slang`, indireto): traça os raios enfileirados com `trace_occluded` e, quando bloqueados, restaura o reservatório temporal do pixel. Não roda em `reduced`.
- **`rt_denoise_0/1/2`** (`rt.slang`): `rt_denoise_0` (passo 2, a partir de `curr_gi_reservoirs`) e `rt_denoise_1` (passo 4 → `rt_denoise_scratch`) filtram só os pixels traçados do checkerboard, guardados em meia largura. `rt_denoise_2` reconstrói a resolução cheia em `filtered_output_image`: pixels traçados usam centro + 4 vizinhos passo 2; os demais usam os 4 vizinhos imediatos. Todos são guiados por `depth`, normal e `block_id`.

---

## 5. Composite Final

Em `src/assets/shaders/render.slang` (`composite_image`), um triângulo fullscreen na swapchain:
1. Reconstrói `world_position` a partir de `depth_image` e `inv_view_projection_matrix`.
2. Calcula o sombreamento direto (`shade_surface`: sol com sombra DDA + ambiente + `voxel_ao` + `direct_filtered` + emissão).
3. Soma `indirect_radiance × albedo` vindo de `filtered_output_image`, com fade suave na borda de `lighting.path_tracing_radius`.

---

## 6. Contratos Compactos e Orçamento de VRAM (1080p)

| Recurso / Struct | Tamanho / Formato | Observação |
| :--- | :--- | :--- |
| `depth_buffer[2]` | `D32_SFLOAT` (`15,82 MiB`) | Ping-pong frame N / N−1 |
| `guide_normal_block[2]` | `R32_UINT` (`15,82 MiB`) | Octaédrica 20b + `block_id` 12b |
| `albedo_roughness` | `R8G8B8A8_UNORM` (`7,91 MiB`) | 1× global |
| `di_reservoirs_a/b` | `16 B/px` full-res (`63,28 MiB`) | BDA em `RtGlobals` |
| `gi_reservoirs_a/b` | `24 B/px` 1/2 res (`47,46 MiB`) | `GiReservoir` (`hit_xyz`, `normal_flags`, `RGB9E5`, `weight_unorm16|M|age`) |
| Intermediários HDR transientes | `B10G11R11` (`23,73 MiB` aliased) | `direct_filtered`, `direct_radiance`/`rt_filtered_output`, `rt_radiance`/`rt_denoise_scratch` |
| Filas Wavefront transientes | `51,42 MiB` aliased | `wf_ray_queue` (24 B) aliased c/ `wf_shadow_queue` (28 B); `wf_hit_queue` (24 B) aliased c/ `gi_reservoirs_temp` (24 B); `wf_counters` (64 B) |
| `RtGlobals` | `384 B` (alinhado a `512 B`) | Set 1 binding 7; carrega `inv_vp`, `prev_inv_vp` e ponteiros BDA |
| **Total de buffers de tela (1080p)** | **`~228,13 MiB`** | Redução de `~532 MiB` → `~228,13 MiB` (`<= 240 MiB`) |

---

## 7. Controles, Invalidações e Telemetria

- **Controles**: `F10` liga/desliga a GI; `F12` cicla o modo de debug do composite; `lighting.path_tracing_radius` no `.ini` ajusta o raio máximo de GI em chunks (`0` desativa).
- **Invalidação temporal**: o histórico do ReSTIR GI é invalidado automaticamente em edições de bloco (E1), corte de câmera (`dist² > RT_CAMERA_CUT_DISTANCE_SQUARED`) e resize da janela.
- **Zonas GPU Tracy**: `WfRayGen`, `WfIntersect`, `WfHitShade`, `WfShadowTraverse`, `GiRestirTemporal`, `GiRestirSpatial`, `GiSpatialVisibility`, `RtDenoise` e `Composite`.
