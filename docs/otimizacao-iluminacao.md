Analyzed voxel_types.rs:L1-450
Analyzed voxel_types.rs:L451-850
Analyzed voxel.slang:L1-284
Ran list Python simulators and spec templates
Analyzed modelo-plan.md:L1-31
Analyzed modelo-tasks.md:L1-31
Ran check edit.slang mask updates

Aqui está o plano refinado, estruturado no padrão de especificação do projeto (`docs/especificacoes/ultra-lighting-optimization/`), com contratos ABI exatos, tratamento de *edge cases* (aliasing do Frame Graph, histórico temporal, bordas de tile) e tarefas sequenciadas por ROI.

---

# `ultra-lighting-optimization` — Plano Refinado

## 1. Objetivo e Meta Mensurável

Reduzir o tempo de GPU da iluminação no perfil **Ultra** (sem rebaixar fidelidade visual nem quebrar os demais presets `Unlit`..`HighGi`), atacando os gargalos medidos no trace real `0.1.148` (RTX 3050 Laptop, `1280×720`):

- **Baseline atual (`0.1.148`, Ultra)**:
  - **Iluminação**: `3,04 ms` mediana (`4,97 ms` média; ~`2,86 ms` no perfil da captura).
  - **Composição**: `0,84 ms` mediana (`1,10 ms` média; ~`0,71 ms` no perfil da captura).
- **Meta**:
  - **Iluminação**: `≤ 1,45 ms` mediana (`−50%` a `−60%`) e queda expressiva de P95 em `GiRestirSpatial` e `WfIntersect`.
  - **Composição**: `≤ 0,60 ms` mediana (`−25%` a `−30%`).
  - **VRAM persistente**: `+0 B` (todos os novos buffers de tiles/filas são transientes e *aliased* no `vox-framegraph`).
  - **Zero regressão visual**: mesma qualidade do perfil Ultra (sem `gi_quality = reduced`, sem baixar `render_scale`, sem desligar `gi_bounce_shadows`).

---

## 2. Escopo

- **Fase 1 — Contratos ABI, G-Buffer Read-Only (`Texture2D`) e Biblioteca de Denoise Rápido**:
  - Converter `guide_normal_block`, `prev_guide_normal_block` e `albedo_roughness` de `RWTexture2D` (`STORAGE_IMAGE` / `GENERAL`) para `Texture2D` (`SAMPLED_IMAGE` / `SHADER_READ_ONLY_OPTIMAL`) nos passes de iluminação e composição (nenhum compute escreve neles).
  - Adicionar parâmetros de reconstrução linear em *view-space* (`inv_proj_z`, `inv_proj_xy`, `view_matrix_3x3`) e ponteiros BDA de classificação de tiles em `RtGlobals`.
  - Criar `src/assets/shaders/lib/denoise_common.slang` (reconstrução *view-space* sem `float4x4`, `fast_pow32`, `fast_exp2`, leitura de bitmask de tiles).
- **Fase 2 — ReSTIR DI Orientado a Tiles + Redução de Shadow Rays**:
  - Inversão do early-out temporal em `try_temporal_reservoir_reuse` (ler `prev_reservoir.x` antes de `prev_depth` e reconstrução 3D).
  - Classificação de tiles `8×8` em `light_direct_initial_temporal` + dilatação de halo (`±2` tiles para `DirectSpatial`, `±1` tile adicional para `DirectAtrous`) com `vkCmdDispatchIndirect`.
  - Eliminação do shadow ray redundante em `light_direct_spatial` usando bit livre (`bit 31`) de `packed_sample` (`RESERVOIR_SAMPLE_FLAG_VIS_VALIDATED`).
  - `DirectAtrous` otimizado com `groupshared` (LDS), profundidade linear *view-space* e guarda de borda por bitmask de tile (zero *clear* em imagens transientes *aliased*).
  - `DispatchIndirect` em `light_grid_count` e `light_grid_scatter`.
- **Fase 3 — Wavefront GI + ReSTIR GI + Denoise Half-Res**:
  - Desacoplar o `trace_occluded` síncrono de `gi_restir_spatial` para uma fila wavefront compactada (`gi_spatial_vis_traverse`), reutilizando `wf_shadow_queue` e usando `gi_reservoirs_temp` (já existente!) como fonte de fallback `center_res`.
  - Pré-resolver o `GiReservoir` final em `radiance_image` (`B10G11R11`, 4 B/px) ao fim de `gi_restir_spatial` / `gi_spatial_vis_traverse`, eliminando 5× leitura de `GiReservoir` (120 B/px SSBO → 20 B/px textura 2D) em `rt_denoise_0`.
  - Classificação de tiles `8×8` de GI em `wf_raygen` (pular céu e pixels além de `path_tracing_radius` em `gi_restir_temporal`, `gi_restir_spatial` e `rt_denoise`).
  - Reestruturar `rt_denoise_0/1/2`: 2 passes leves em **half-res** (LDS + *view-space* + `fast_pow32`) + **1 único passe full-res** de reconstrução checkerboard / bilateral upsample (`2.0×` pixels em vez de `3.0×`).
  - Amostragem *low-discrepancy* (R2 spatio-temporal) no Ultra e *binning* direcional leve (8 bins) em `wf_raygen` para coerência de cache em `wf_intersect`.
- **Fase 4 — Aceleração do DDA e Redução de Custo no `Composite`**:
  - Corrigir `trace_occluded_emitter` e `trace_ray` para respeitar `HEAVY_BRICK_WORD_BASE` (`ray_candidate_bits`) mesmo quando `opaque_word != 0` (evita `read_block_identifier_fast` em grama/flores/folhas).
  - Trocar `local / BRICK_SIZE` e `local % BRICK_SIZE` assinados por shifts/masks `uint3` e adicionar micro-DDA em registrador dentro do brick `4×2×4`.
  - Pular leituras redundantes de `sky_exposure` (9× → 1×) e `voxel_ao` (8× → condicional) no `Composite` quando `rt_weight >= 1.0 && shadow_fade >= 1.0`.
- **Fase 5 — Validação Integrada, Benchmark Comparativo Tracy e Documentação**.

### Não escopo (fica para uma 2ª onda, se necessário)
- Híbrido `Wavefront PT + SurfaceCache` para 2º bounce no Ultra (depende de encerrar `BLK-92` e `SCGI-14`).
- `AsyncCompute` entre `light_grid_*` e `draw_mesh_p1/p2` (exige habilitar `FrameGraph::begin_frame(true)` e auditar sincronização cross-queue com `SYNCHRONIZATION_VALIDATION`).
- Reestruturação de `ChunkHeader` ou `edit.slang` (não é necessária neste plano).

---

## 3. Decisões Arquiteturais e *Edge Cases* Resolvidos

1. **Por que NÃO fundir `RtDenoise` e `DirectAtrous` em passes full-res combinados?**
   - Em cenas externas/mistas (com só a tocha ou poucos emissores), o `DirectAtrous` com classificação de tiles roda em apenas **5–20% da tela**, enquanto o GI roda em **50–70%**.
   - Mantê-los separados — porém compartilhando `lib/denoise_common.slang` — permite:
     - Rodar DI À-trous **somente** nos tiles com luz direta (`DispatchIndirect`);
     - Rodar o filtro espacial de GI em **half-res** (2 passes half-res + 1 upsample full-res = `-33%` de pixels), o que não seria possível num passe fundido full-res com DI;
     - Preservar total independência dos toggles (`DirectLightMode` vs `GiMode`).

2. **Segurança contra leituras indefinidas em imagens transientes (`CAN_ALIAS`)**:
   - `direct_radiance`, `direct_filtered`, `rt_radiance` e `rt_filtered_output` são imagens transientes do `vox-framegraph` com aliasing VMA. Pular tiles sem limpar pode expor lixo de outro buffer se um tap vizinho ou o `Composite` ler um pixel fora da área escrita.
   - **Regra rígida**:
     - Todo tap em `atrous_filter_direct` consulta `tile_bit(tap_pixel >> 3, di_tile_mask_spatial)`; se `0`, retorna `float3(0)` sem ler a imagem.
     - `shade_surface` no `Composite` consulta `tile_bit(pixel >> 3, di_tile_mask_atrous)` antes de ler `direct_filtered_image[pixel]`.
     - O mesmo contrato vale para `gi_tile_mask` em `rt_denoise_*` e `composite_image` (se bit `0`, GI = `0` sem ler `filtered_output_image`).
     - `di_tile_mask_raw` e `gi_tile_mask_raw` são zerados por `cmd_fill_buffer` no início do estágio (1,8 KiB em 720p; ~4 KiB em 1080p — custo desprezível).

3. **Transição de tile iluminado → escuro no histórico temporal de ReSTIR DI**:
   - Como `di_reservoirs_a` e `di_reservoirs_b` alternam em ping-pong entre frames, qualquer pixel que saia do alcance de uma luz precisa gravar `uint4(0)` no reservatório atual para não ressurgir 2 frames depois.
   - Em `light_direct_initial_temporal`, quando `cell_count == 0`, fazemos reprojeção barata (apenas UV de `prev_pixel`) e lemos **apenas `prev_reservoir.x`** (`stable_id`): se `0u`, escrevemos `uint4(0)` no reservatório atual e saímos imediatamente — sem `prev_depth`, sem `prev_guide`, sem `reconstruct_world_position` anterior e sem `compute_voxel_ray_origin`.

4. **Reconstrução de plano em *view-space* (matematicamente idêntica ao *world-space*)**:
   - Em vez de `reconstruct_world_position` (`float4x4` + 3 divisões por tap = 30 matmuls/pixel nos 6 passes), a CPU preenche em `RtGlobals`:
     - `view_reconstruct_params`: `[inv_proj_00, inv_proj_11, inv_proj_32, inv_proj_33]` (compatível com Reverse-Z finito ou infinito);
     - `view_rotation_row0/1/2` (`float4[3]`): rotação `3×3` da `view_matrix`.
   - Para cada pixel: `z_view = 1.0 / (depth * p.z + p.w)` e `view_pos = float3((uv * 2.0 - 1.0) * p.xy * z_view, -z_view)`.
   - Como rotação é isometria, `abs(dot(normal_view, tap_view_pos - center_view_pos))` é **idêntico** ao `plane_distance` em *world-space*, com ~10× menos ALU.

5. **Fallback sem buffer extra no `gi_spatial_vis_traverse`**:
   - Durante `gi_restir_spatial`, `gi_reservoirs_temp[half_index]` ainda contém `center_res` intacto.
   - `gi_restir_spatial` escreve o vencedor (possivelmente de vizinho) em `curr_gi_reservoirs[half_index]` e sua radiância resolvida em `radiance_image[half_pixel]`.
   - Só quando `switched_from_neighbor == true`, enfileira o raio de visibilidade em `wf_shadow_queue` (já livre após `wf_shadow_traverse`!).
   - `gi_spatial_vis_traverse` traça apenas esses raios compactados; se `trace_occluded(...) == true`, lê `center_res = gi_reservoirs_temp[half_index]`, restaura `curr_gi_reservoirs[half_index] = center_res` e sobrescreve `radiance_image[half_pixel]` com a radiância resolvida de `center_res`.

6. **Invariante já garantido para `HEAVY_BRICK_WORD_BASE`**:
   - Conferido em [voxel.slang](file:///d:/Dev/projects/vox/src/assets/shaders/voxel.slang#L91-L97) e [edit.slang](file:///d:/Dev/projects/vox/src/assets/shaders/edit.slang#L303-L317): tanto `pack_chunk` quanto `apply_voxel_edits` já marcam o bit em `HEAVY_BRICK_WORD_BASE` para `BLOCK_DEFINITION_FLAG_SUBVOXEL`, `TEMPLATE_FLAG_HEAVY` e `TEMPLATE_FLAG_VMESH && !FULL_CUBE`. Logo, quando esse bit é `0`, o brick garantidamente não possui candidatos não-opacos de interseção de raio — eliminando `read_block_identifier_fast` (até 8 leituras) sobre grama, flores e folhas em bricks que contêm terreno.

---

## 4. Contratos e Arquitetura

### Arquivos afetados
- **Rust**:
  - `crates/vox-engine/src/voxel_types.rs` — campos de `RtGlobals`, constantes `WF_COUNTERS_BYTES` (`96`), `WF_SPATIAL_VIS_DISPATCH_OFFSET` (`64`), `LIGHT_GRID_DISPATCH_OFFSET`, structs/tamanhos de tile buffers, testes ABI.
  - `crates/vox-engine/src/voxel_gpu_pipelines.rs` — Set 1 bindings `1`, `2`, `13` como `SAMPLED_IMAGE` (em vez de `STORAGE_IMAGE`) e criação das novas pipelines compute (`light_direct_build_tiles`, `light_grid_finalize`, `wf_finalize_spatial_vis`, `gi_spatial_vis_traverse`, `rt_denoise_half_0`, `rt_denoise_half_1`, `rt_denoise_upsample`).
  - `crates/vox-engine/src/voxel_rt.rs` — `update_globals` (parâmetros `view_reconstruct_params`, `view_rotation`, endereços BDA de tiles/visibilidade) e pipelines wavefront/denoise.
  - `crates/vox-engine/src/voxel_entity_light.rs` — novas pipelines `light_grid_finalize` e `light_direct_build_tiles`.
  - `crates/vox-engine/src/render_graph_bridge.rs` — buffers transientes de tiles (`di_tile_masks`, `di_tile_lists`, `gi_tile_masks`, `gi_tile_lists`), imagem transiente `rt_half_scratch` (`half_screen_extent`, `B10G11R11`), transições `SHADER_READ_ONLY_OPTIMAL` para G-buffer, dispatches indiretos e novas tags Tracy GPU.
  - `crates/vox-app/src/voxapp.rs` — rótulos Tracy GPU para as novas tags (`DirectBuildTiles`, `GiSpatialVis`).
- **Shaders Slang**:
  - `src/assets/shaders/lib/bindings.slang` — `Texture2D<uint>` para `guide_normal_block_image` / `prev_guide_normal_block_image`, `Texture2D<float4>` para `albedo_roughness_image`, e acessores BDA para buffers de tiles.
  - `src/assets/shaders/lib/gpu_types.slang` e `lib/constants.slang` — espelho exato de `RtGlobals`, `RESERVOIR_SAMPLE_FLAG_VIS_VALIDATED = 1u << 31u`, constantes de tile `LIGHT_TILE_SIZE = 8u`, `WF_RAY_DIR_BINS = 8u`.
  - `src/assets/shaders/lib/denoise_common.slang` *(novo)* — reconstrução *view-space*, `fast_pow32`, `fast_exp2`, helpers de bitmask de tiles.
  - `src/assets/shaders/entity_light.slang` e `lib/restir_reservoir.slang` — early-out temporal, classificação de tiles, `light_direct_build_tiles`, `light_grid_finalize`, shadow ray condicional em `light_direct_spatial`, `atrous_filter_direct` com LDS + *view-space* + dispatch por tile.
  - `src/assets/shaders/wavefront_pt.slang` — tile mask GI em `wf_raygen`, R2 low-discrepancy no Ultra, binning direcional (8 bins), `gi_restir_spatial` sem DDA + emissão em `wf_shadow_queue` + pré-resolução em `radiance_image`, `wf_finalize_spatial_vis` e `gi_spatial_vis_traverse`.
  - `src/assets/shaders/rt.slang` — `rt_denoise_half_0` (half-res LDS), `rt_denoise_half_1` (half-res), `rt_denoise_upsample` (full-res checkerboard bilateral), micro-DDA + `uint3` shifts + `ray_candidate_bits` em `trace_ray`.
  - `src/assets/shaders/lib/ray_intersection.slang` — `ray_candidate_bits` + micro-DDA + `uint3` shifts em `trace_occluded_emitter`.
  - `src/assets/shaders/lighting.slang` e `src/assets/shaders/render.slang` — guarda de tile mask no `Composite` + fast-path de `sky_exposure`/`voxel_ao` quando `rt_weight >= 1.0 && shadow_fade >= 1.0`.
- **Simuladores Python (`tools/sim/`)**:
  - Estender `tools/sim/entity_light_sim.py`, `tools/sim/wavefront_pt_sim.py` e `tools/sim/trace_sim.py` antes da integração dos shaders.

### Zero novos bindings no Descriptor Set
- Set 0 permanece com `52` bindings e Set 1 com `16` push descriptors.
- Todos os novos buffers (`di_tile_state_address`, `gi_tile_state_address`) são acessados via **Buffer Device Address (BDA)** dentro de `RtGlobals`.

---

## 5. Fases e Checklist de Tasks (`ULO-01`..`ULO-14`)

### Fase 1 — Infraestrutura, G-Buffer `Texture2D` e `denoise_common.slang`
- [ ] **`ULO-01` — Estender ABI (`RtGlobals`) e migrar G-buffer de leitura para `Texture2D`**
  - **Depende de**: —
  - **Escopo**: `voxel_types.rs`, `voxel_gpu_pipelines.rs`, `render_graph_bridge.rs`, `lib/bindings.slang`, `lib/gpu_types.slang`, `lib/constants.slang` e todos os shaders que leem `guide_normal_block_image` / `prev_guide_normal_block_image` / `albedo_roughness_image` (trocar `[pixel]` por `.Load(int3(pixel, 0))` e layout `SHADER_READ_ONLY_OPTIMAL`). Adicionar `view_reconstruct_params`, `view_rotation_rows[3]` e endereços BDA de tiles em `RtGlobals`.
  - **Validação**: `vox test voxel_types::tests`, `spirv-val --target-env vulkan1.4` em todos os `.spv` afetados e `vox run --validation --replay ... --exit-after-replay --full-teardown` (`0 VUIDs`).
- [ ] **`ULO-02` — Criar `lib/denoise_common.slang` e validar equivalência matemática em Python**
  - **Depende de**: `ULO-01`
  - **Escopo**: implementar reconstrução *view-space* (1 FMA + 1 `rcp` + 3 FMAs), `fast_pow32`, `fast_exp2` e helpers de tile bitmask; adicionar testes numéricos em `tools/sim/gbuffer_guides_sim.py` comparando `plane_distance` *view-space* vs *world-space* (`erro < 1e-4`).
  - **Validação**: `python tools/sim/gbuffer_guides_sim.py` e compilação limpa via `slangc`.

### Fase 2 — ReSTIR DI Orientado a Tiles e Sem Shadow Ray Redundante *(maior ROI)*
- [ ] **`ULO-03` — Simular classificação de tiles DI, dilatação de halo e bit `VIS_VALIDATED` em Python**
  - **Depende de**: `ULO-02`
  - **Escopo**: estender `tools/sim/entity_light_sim.py` validando: (a) transição aceso→apagado sem *ghosting* no ping-pong de reservatórios, (b) halo `±2` tiles para `DirectSpatial` e `±1` para `DirectAtrous` sem artefatos de borda nem leitura de tile inativo, (c) invariância de visibilidade com `RESERVOIR_SAMPLE_FLAG_VIS_VALIDATED`.
  - **Validação**: `python tools/sim/entity_light_sim.py`.
- [ ] **`ULO-04` — Implementar early-out temporal, classificação de tiles DI e `light_grid_finalize`**
  - **Depende de**: `ULO-03`
  - **Escopo**: `entity_light.slang`, `lib/restir_reservoir.slang`, `voxel_entity_light.rs` — inverter `prev_reservoir.x` em `try_temporal_reservoir_reuse`; gravar `di_tile_mask_raw` em `light_direct_initial_temporal`; adicionar `light_direct_build_tiles` (dilatação + listas compactas + indirect args) e `light_grid_finalize` (indirect args de `count`/`scatter`); usar `RESERVOIR_SAMPLE_FLAG_VIS_VALIDATED` para pular o shadow ray duplicado em `light_direct_spatial`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/entity_light.spv`.
- [ ] **`ULO-05` — Reescrever `atrous_filter_direct` com LDS + *view-space* + `DispatchIndirect` e integrar no Frame Graph**
  - **Depende de**: `ULO-04`
  - **Escopo**: `entity_light.slang`, `lighting.slang`, `render_graph_bridge.rs`, `voxapp.rs` — `atrous_filter_direct` consome `di_atrous_tile_list` com tile-guard e cache `groupshared` (`step=1` e `2`); `shade_surface` checa `di_tile_mask_atrous`; buffers transientes `di_tile_state` no Frame Graph + zona Tracy `DirectBuildTiles`.
  - **Validação**: `vox test`, `vox run --validation --full-teardown` (`0 VUIDs`, `untracked_frees = 0`) e teste visual em sala fechada (tocha ligada/desligada/andando) + cena aberta.

### Fase 3 — Wavefront GI, `GiRestirSpatial` Desacoplado e Denoise Half-Res
- [ ] **`ULO-06` — Simular fila de visibilidade espacial, pré-resolução e denoise half-res em Python**
  - **Depende de**: `ULO-02`
  - **Escopo**: estender `tools/sim/wavefront_pt_sim.py` cobrindo: (a) fallback via `gi_reservoirs_temp` em `gi_spatial_vis_traverse`, (b) pré-resolução idêntica em `radiance_image`, (c) dilatação da `gi_tile_mask`, (d) 2 passes half-res + 1 bilateral upsample full-res sem *checkerboard pattern* residual.
  - **Validação**: `python tools/sim/wavefront_pt_sim.py`.
- [ ] **`ULO-07` — Desacoplar visibilidade do `gi_restir_spatial` e pré-resolver `radiance_image`**
  - **Depende de**: `ULO-06`
  - **Escopo**: `wavefront_pt.slang`, `voxel_rt.rs`, `render_graph_bridge.rs`, `voxapp.rs` — remover `trace_occluded` de `gi_restir_spatial`, enfileirar raios em `wf_shadow_queue` quando `switched_from_neighbor == true`, adicionar `wf_finalize_spatial_vis` e `gi_spatial_vis_traverse` (com fallback em `gi_reservoirs_temp`), gravar radiância resolvida em `radiance_image[half_pixel]`, adicionar zona Tracy `GiSpatialVis`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/wavefront_pt.spv` e `--validation --full-teardown`.
- [ ] **`ULO-08` — Tile skip de GI, amostragem R2 no Ultra e *binning* direcional em `wf_raygen`**
  - **Depende de**: `ULO-07`
  - **Escopo**: `wavefront_pt.slang`, `render_graph_bridge.rs` — `wf_raygen` grava `gi_tile_mask`, usa `rt_low_discrepancy_sample` (R2) também no Ultra, e agrupa raios por direção (8 bins octogonais via `wf_counters` + prefixo em `wf_finalize_ray_queue`) para coerência em `wf_intersect`; `gi_restir_temporal` e `gi_restir_spatial` fazem early-out em tiles fora do `path_tracing_radius`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/wavefront_pt.spv` e conferência de ausência de ruído estruturado em sala fechada e exterior.
- [ ] **`ULO-09` — Migrar `RtDenoise` para 2 passes half-res + 1 upsample full-res com LDS e *view-space***
  - **Depende de**: `ULO-07`, `ULO-08`
  - **Escopo**: `rt.slang`, `voxel_rt.rs`, `render.slang`, `render_graph_bridge.rs` — substituir `rt_denoise_0/1/2` por `rt_denoise_half_0` (lê `radiance_image` 4 B/px + LDS), `rt_denoise_half_1` (lê `rt_half_scratch`), e `rt_denoise_upsample` (full-res bilateral + reconstrução checkerboard com tile skip via `gi_tile_mask`); `composite_image` checa `gi_tile_mask`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin/rt.spv bin/render.spv`, teste visual de quinas/sombras de contato/bordas de distância GI.

### Fase 4 — Aceleração do DDA e Fast-Path no `Composite`
- [ ] **`ULO-10` — Validar micro-DDA em brick `4×2×4` e guarda `ray_candidate_bits` em Python**
  - **Depende de**: —
  - **Escopo**: estender `tools/sim/trace_sim.py` garantindo paridade bit-a-bit de hits/normais/t entre DDA antigo e micro-DDA em registrador + `ray_candidate_bits` (incluindo bricks mistos de terra + grama + subvoxel + vmesh + bordas negativas de chunk).
  - **Validação**: `python tools/sim/trace_sim.py` e `python tools/sim/subvoxel_sim.py`.
- [ ] **`ULO-11` — Otimizar `trace_ray` e `trace_occluded_emitter` (`ray_candidate_bits`, micro-DDA, `uint3`)**
  - **Depende de**: `ULO-10`
  - **Escopo**: `src/assets/shaders/rt.slang`, `src/assets/shaders/lib/ray_intersection.slang`, `src/assets/shaders/lib/voxel_grid.slang` — aplicar `ray_candidate_bits` antes do ramo não-opaco em `trace_occluded_emitter` e antes do lookup de `mesh_templates` em `trace_ray`; substituir divisões/módulos assinados por shifts `uint3`; percorrer bits dentro do brick `4×2×4` em registrador antes de voltar ao macro-DDA.
  - **Validação**: `spirv-val --target-env vulkan1.4` em `rt.spv`, `wavefront_pt.spv`, `entity_light.spv`, `render.spv`, `surface_cache.spv`.
- [ ] **`ULO-12` — Fast-path de `sky_exposure` e `voxel_ao` no `Composite` sob GI 100%**
  - **Depende de**: `ULO-01`
  - **Escopo**: `src/assets/shaders/lighting.slang`, `src/assets/shaders/render.slang` — quando `shadow_fade >= 1.0 && ambient_weight <= 0.0` (Ultra dentro de `path_tracing_radius`), usar leitura pontual única de `sky_exposure_level` em vez da trilinear de 8 cantos e pular `voxel_ao` quando `ambient_diffuse == 0` (mantendo comportamento intacto em `Low`/`Medium`/`High`/`HighGi`, em `debug_view != 0`, e na zona de fade distante).
  - **Validação**: `python tools/sim/lighting_toggles_sim.py`, `python tools/sim/sky_exposure_sim.py` e comparação visual A/B (interior fechado + exterior aberto).

### Fase 5 — Gates Finais, Benchmark Tracy e Documentação
- [ ] **`ULO-13` — Validação integrada (todos os presets, validação Vulkan, E2E e `--full-teardown`)**
  - **Depende de**: `ULO-05`, `ULO-09`, `ULO-11`, `ULO-12`
  - **Escopo**: rodar `vox test --tracy`, `python tests/e2e_vs34/run_e2e.py`, sessões `--validation --full-teardown` exercitando troca de presets (`Unlit → Low → Medium → High → HighGi → Ultra`), tocha ON/OFF, edições de blocos e resize de janela.
  - **Validação**: `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`), `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`, 100% dos testes verdes.
- [ ] **`ULO-14` — Captura Tracy comparativa (720p e 1080p Ultra) e atualização de docs**
  - **Depende de**: `ULO-13`
  - **Escopo**: rodar `vox perf -OutputName ultra_lighting_opt` (720p e 1080p), extrair CSVs com `extract_tracy_data.py`, comparar cada zona GPU contra `0.1.148` (conferindo meta `≤ 1,45 ms` de iluminação em 720p), e atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: trace salvo em `bin/debug/<version>/tracy/` + tabela antes/depois registrada em `tasks.md`.

---

## 6. Riscos e Precauções Operacionais

1. **Workspace atual (`antigravity/dynamic-subvoxels`)**: o diretório `D:\Dev\projects\vox` está atualmente nessa branch com 19 arquivos não commitados (incluindo marcadores de conflito em [render_graph_bridge.rs](file:///d:/Dev/projects/vox/crates/vox-engine/src/render_graph_bridge.rs#L96-L103), [constants.slang](file:///d:/Dev/projects/vox/src/assets/shaders/lib/constants.slang#L92-L97) e [gpu_types.slang](file:///d:/Dev/projects/vox/src/assets/shaders/lib/gpu_types.slang#L365-L369)). Esta feature deve ser iniciada em uma branch/worktree limpa a partir de `main` (`git worktree add ..\vox-ultra-lighting -b antigravity/ultra-lighting-optimization main`) para não misturar nem tocar no trabalho em aberto.
2. **Interação com `closed-space-lighting`**: a branch do Claude (`origin/claude/project-thread-ag597d`) mexe em `sky_exposure.slang` e `lighting.slang`. A task `ULO-12` é cirúrgica (2–3 linhas de guarda em `shade_surface`), fácil de mesclar sem conflito estrutural.
3. **Medir após cada fase (`Fase 2`, `Fase 3`, `Fase 4`)**: validar ganho real por fase com `vox perf` evita otimização cega (ex.: confirmar se o *binning* direcional de 8 bins em `ULO-08` paga o próprio custo de atomic/prefixo na RTX 3050; se não pagar, manter apenas o R2 + tile skip).

---

Se aprovar este plano, diga se prefere que eu:
1. **Crie a especificação** (`docs/especificacoes/ultra-lighting-optimization/plan.md` e `tasks.md`) em uma worktree limpa a partir de `main`, ou
2. **Já crie a especificação e comece a implementação** pela Fase 1 + Fase 2 (maior ganho imediato).