# surface-cache-gi — Plano

## 1. Objetivo

Adicionar uma nova configuração de iluminação global baseada em **World-Space Surface Cache de Luxels** (`GiMode::SurfaceCacheGi` / `gi_mode = surface_cache`), coexistindo em runtime com `WavefrontPtRestirGi` e `Off` para desacoplar custo de GPU e VRAM da resolução da tela (720p/1080p/1440p/4K), habilitar multi-bounce difuso real via *cache feedback*, eliminar ruído de *disocclusion* e substituir o reset global em edições por invalidação localizada.

## 2. Escopo

- **Nova opção de iluminação (`GiMode::SurfaceCacheGi`)**: extensão de `GiMode` em `config.rs` (`Off | WavefrontPtRestirGi | SurfaceCacheGi`), novas chaves retrocompatíveis em `[lighting]` do `vox.ini` (`gi_mode = surface_cache`, `surface_cache_ray_budget`, `surface_cache_filter = bilinear | nearest`), persistência atômica em `Config::save_render_features`, suporte no painel `Configuracoes` (`ui_hud.rs`), ciclo no atalho `F10` (`Off → SurfaceCacheGi → WavefrontPtRestirGi → Off`) e contabilização de VRAM em `provisioned_device_bytes`.
- **Alocação *lazy* mútua e reconciliação por `topology_signature`**: expansão de `topology_signature()` para distinguir `WavefrontPtRestirGi` e `SurfaceCacheGi`, garantindo que apenas os buffers persistentes do modo GI ativo fiquem alocados em VRAM (`gi_reservoirs_a/b` vs pools do `VoxelSurfaceCache`) com `device_wait_idle()` + paridade Tracy (`untracked_frees = 0`).
- **Tabela Hash Set-Associative 8-way no espaço do mundo**: 32.768 buckets × 8 vias (262.144 entradas, ~4 MiB), chave de 64 bits `(world_voxel, face_id)` com suporte a coordenadas negativas de mundo, eviction LRU determinístico `O(1)` intra-bucket (sem *tombstones*) e marcação subamostrada (`2×2` Bayer jittered) com deduplicação por wave para evitar contenção de atômicos L2.
- **Pool de Luxels em 2 níveis de LOD (`4×4` perto, `1×1` médio/longe + *off-screen*)**: sub-pool `4×4` (`65.536` tiles, `dist <= 40 u`) e sub-pool `1×1` (`196.608` tiles, `dist > 40 u` e alocações *on-demand* fora do frustum), totalizando ~25 MiB fixos de VRAM independente da resolução da tela, com migração suave de histórico entre `4×4 ↔ 1×1`.
- **Wavefront PT orientado a orçamento fixo de luxels (`surface_cache.slang`)**: reutilização do DDA hierárquico (`rt.slang`), filas Wavefront dimensionadas pelo `surface_cache_ray_budget` (default `200.000` raios/frame), buffer intermediário linear `sc_ray_radiance` (`RGB9E5`) desacoplado da integração temporal/variância (`sc_luxel_integrate`), suporte a `gi_bounce_shadows` e alocação *on-demand* `1×1` em `sc_wf_hit_shade` para aquecer multi-bounce em faces fora do frustum.
- **Multi-bounce calibrado, NEE sem *flicker* e invalidação localizada**: *cache feedback* em `sc_wf_hit_shade` com conservação de energia (`albedo <= 0.85`, fator `(1 - metallic)` e escala solar alinhada a `lighting.slang`), preservação do `animation_factor` em `LightInstance.packed_extra` para luzes `POINT`/`AURA` (NEE com intensidade média sem afetar ReSTIR DI) e lista unificada de até 32 `SurfaceCacheDirtySphere`s por frame (edições E1 + tocha dinâmica na mão do jogador + reset global em salto brusco de sol/teleporte).
- **Denoise `3×3` e leitura bilinear coplanares sem *seams***: filtro espacial leve em `sc_denoise_coplanar` e amostragem `bilinear`/`nearest` no `composite_image` cruzando bordas exclusivamente para tiles vizinhos coplanares `(world_voxel + tangent_step, face_id)` presentes na hash table (com *clamp* em quinas de 90°).
- **Cobertura completa das geometrias da Vox**: fallback dedicado para **Mobs** (`GUIDE_BLOCK_ID_DYNAMIC_ENTITY = 4095`), tratamento de origem segura para blocos não-cúbicos/`vmesh` $32^3$, respeito estrito a `rt_within_radius` (mantendo fade `rt_weight` para Coarse LOD) e suporte opcional de leitura do cache no forward pass de translúcidos (`shade_translucent`) + debug views (`F12`).
- **Simulador Python, instrumentação Tracy e validação A/B**: `tools/sim/surface_cache_sim.py`, zonas GPU granulares no `telemetry.rs`/`render_graph_bridge.rs` e benchmark comparativo `WavefrontPtRestirGi` vs `SurfaceCacheGi` em 720p e 1080p.

### Não escopo

- Remoção do modo `GiMode::WavefrontPtRestirGi` (ambos coexistem para comparação A/B e compatibilidade).
- Reflexos especulares por raio por pixel / SSR usando o Surface Cache (extensão futura no backlog).
- LOD `8×8` ou `16×16` multi-tamanho com alocador dinâmico por slab/buddy (a v1 fixa 2 níveis `4×4` e `1×1`).
- Alteração nos presets `Unlit`, `Low`, `Medium`, `High` e `Ultra` já existentes (retrocompatibilidade preservada; `SurfaceCacheGi` é selecionável via `gi_mode`, UI e `F10`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - App: `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/{engine_state.rs,events.rs}`.
  - Engine: `crates/vox-engine/src/{config.rs,voxel_types.rs,voxel_light.rs,voxel_rt.rs,voxel_surface_cache.rs,voxel_gpu.rs,render_graph_bridge.rs,telemetry.rs,ui_hud.rs}`.
  - Shaders: `src/assets/shaders/{surface_cache.slang,render.slang,lighting.slang,entity_light.slang}` e `src/assets/shaders/lib/{constants.slang,gpu_types.slang,surface_cache_common.slang,bindings.slang}`.
  - Simulador: `tools/sim/surface_cache_sim.py`.
- **Estruturas, componentes e interfaces**:
  - `config.rs`:
    - `GiMode`: `Off`, `WavefrontPtRestirGi` (`"wavefront_pt"`), `SurfaceCacheGi` (`"surface_cache"`).
    - `SurfaceCacheFilterMode`: `Bilinear` (`"bilinear"`), `Nearest` (`"nearest"`).
    - `RenderFeatureSettings`: `gi_mode: GiMode`, `gi_bounce_shadows: bool`, `surface_cache_filter: SurfaceCacheFilterMode`; helpers `gi_wavefront_restir_active()`, `gi_surface_cache_active()`, `gi_active()`, `needs_light_grid()`.
    - `Config`: `surface_cache_ray_budget: u32` (default `200_000`, faixa `32_768..=524_288`).
    - `topology_signature()`: `bit 3 = gi_wavefront_restir_active`, `bit 4 = gi_bounce_shadows_active`, `bit 5 = gi_surface_cache_active`.
  - Flags em `LightGlobals.counts.z` (sem alterar tamanho/alinhamento):
    - `bit 11` = `RENDER_FLAG_GI_SURFACE_CACHE`
    - `bit 12` = `RENDER_FLAG_SC_FILTER_NEAREST`
  - `LightInstance.packed_extra` (`entity_light.slang` / `entity_light_eval.slang`):
    - Quando `(packed_meta & LIGHT_FLAG_FLICKER) != 0` e `light_type` é `POINT` ou `AURA`, `bits 0..16` armazenam `unorm16` de `animation_factor / 4.0` para o NEE da GI recuperar a intensidade média sem alterar o ReSTIR DI.
  - Estruturas GPU `#[repr(C)]` com testes ABI em `voxel_types.rs` ↔ `lib/gpu_types.slang` (acessadas via BDA a partir de `SurfaceCacheGlobals` / `RtGlobals`, preservando `DESCRIPTOR_SET_BINDING_COUNT = 51` no Set 0):
    - Chave 64-bit (`key_lo`, `key_hi`): `X` 20 bits (viés `1 << 19`), `Y` 16 bits (viés `1 << 15`), `Z` 20 bits (viés `1 << 19`), `face_id` 3 bits (`0..5`), `valid_tag` 1 bit (`1`), `flags` 4 bits (`non_cubic`, `offscreen`, reservado).
    - `SurfaceCacheHashEntry` (16 B): `key_lo: u32`, `key_hi: u32`, `tile_index: u32`, `last_used_frame: u32` (`32.768 × 8 = 262.144` entradas = `4 MiB`).
    - `SurfaceCacheTileHeader` (24 B): `voxel: [i32; 3]`, `meta: u32` (`bits 0..2 = face_id | bit 3 = lod_1x1 | bit 4 = non_cubic | bit 5 = offscreen | bits 6..13 = dirty_boost | bits 14..31 = block_id`), `last_used_frame: u32`, `pool_slot_and_priority: u32` (`262.144 × 24 B = 6 MiB`).
    - `SurfaceCacheLuxel` (8 B): `radiance_rgb9e5: u32`, `stats_meta: u32` (`bits 0..16 = f16 luma_variance | bits 16..24 = M | bits 24..32 = age_and_flags`).
      - Pool `4×4`: `65.536 × 16 × 8 B = 8 MiB` + `filtered_4x4` (`65.536 × 16 × 4 B = 4 MiB`).
      - Pool `1×1`: `196.608 × 1 × 8 B = 1,5 MiB` + `filtered_1x1` (`0,75 MiB`).
    - `SurfaceCacheDirtySphere` (32 B, até 32 por frame): `center_and_radius: [f32; 4]`, `max_m_and_flags: [u32; 4]`.
    - `sc_ray_target` (`u32`, 1 BDA transiente por raio): `bits 0..17 = tile_index` (`0..262143`), `bits 18..21 = luxel_idx` (`0..15`), `bits 22..31 = flags` (`template_color`, `emitter_ray`, `offscreen`).
    - `sc_ray_radiance` (`u32` `RGB9E5` por raio): acumula `immediate_radiance` em `sc_wf_hit_shade` e soma `contrib` em `sc_wf_shadow_traverse` antes de `sc_luxel_integrate`.
  - Passes do Frame Graph quando `gi_surface_cache_active()` (substituindo `wf_*` screen-space, `gi_restir_*` e `rt_denoise_0/1/2`):
    1. `sc_mark_visible` (compute 1/2×1/2 res, Bayer `2×2`)
    2. `sc_build_schedule` (compute sobre buckets/tiles + `dirty_spheres` + compactação de prioridades)
    3. `sc_wf_raygen` → `sc_wf_finalize_ray` → `sc_wf_intersect` → `sc_wf_finalize_hit` → `sc_wf_hit_shade`
    4. `sc_wf_finalize_shadow` → `sc_wf_shadow_traverse` (condicional a `gi_bounce_shadows_active`)
    5. `sc_luxel_integrate` (EMA + variância + *hysteresis* uma única vez por amostra)
    6. `sc_denoise_coplanar` (filtro `3×3` coplanar nos tiles `4×4` ativos)
- **Invariantes e limites**:
  - Respeitar Regra 0 (zero comentários exceto máscara de bit), Regra 5 (`device_wait_idle()` antes de destruir/realocar pools), Regra 8 (layouts de grid), Regra 13 (`vox-ui` desacoplado) e Regra 14 (`untracked_frees = 0` em `RAM`, `VRAM`, `VRAM_Blocks`).
  - Orçamento VRAM persistente do Surface Cache `<= 32 MiB` fixos (independente da resolução da tela) e `TELEMETRY_GFX_QUERY_COUNT` suficiente para todos os timestamps GPU (ampliar se necessário acima de `128`).
  - Conservação de energia garantida no *cache feedback* (`hit_albedo <= 0.85`, `(1 - metallic)`, clamp de radiância `<= 16.0`) e limite de alocações *off-screen* por frame (`<= 4.096`).
  - `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) em todas as trocas `Off ↔ SurfaceCacheGi ↔ WavefrontPtRestirGi`, resize de swapchain e edições E1.

## 4. Fases

- **Fase 1 — Contratos, Configuração e Persistência (`SCGI-01`..`SCGI-02`)**: extensão de `GiMode::SurfaceCacheGi`, `SurfaceCacheFilterMode`, `surface_cache_ray_budget`, parsing/salvamento retrocompatível em `vox.ini`, `topology_signature()`, flags em `constants.slang`/`voxel_light.rs` e structs ABI `#[repr(C)]` com testes unitários. Gate: `cargo test --workspace` verde.
- **Fase 2 — Simulação Python e Infraestrutura GPU (`SCGI-03`..`SCGI-05`)**: simulador `tools/sim/surface_cache_sim.py` (hash 8-way com coordenadas negativas, eviction LRU, *cache feedback*, *seams* coplanares e `dirty_spheres`), preservação de intensidade média sem *flicker* em `entity_light.slang`, e módulo `VoxelSurfaceCache` com alocação *lazy* + `dirty_spheres` por frame. Gate: simulador Python verde e `cargo test --workspace --features tracy`.
- **Fase 3 — Shaders Slang do Surface Cache e Integração no Composite (`SCGI-06`..`SCGI-09`)**: `lib/surface_cache_common.slang`, kernels `surface_cache.slang` (`sc_mark_visible`, `sc_build_schedule`, `sc_wf_*`, `sc_luxel_integrate`, `sc_denoise_coplanar`), integração no `composite_image` (estáticos + bilinear/nearest coplanar + fallback Mobs + `vmesh` + `F12` debug views) e leitura opcional em `shade_translucent`. Gate: compilação Slang + `spirv-val --target-env vulkan1.4` verdes em todos os `.spv`.
- **Fase 4 — Frame Graph, Runtime UI, Validação e Benchmark Tracy (`SCGI-10`..`SCGI-14`)**: estágio modular em `render_graph_bridge.rs` + zonas Tracy GPU em `telemetry.rs`, reconciliação *lazy* em `voxapp.rs` + atalho `F10`, controles no painel `Configuracoes` em `ui_hud.rs`, bateria completa (`cargo test`, E2E, `--full-teardown` com `0 VUIDs` e `untracked_frees = 0`), captura Tracy comparativa 720p/1080p (`WavefrontPtRestirGi` vs `SurfaceCacheGi`) e atualização da documentação. Gate: critérios de aceite satisfeitos.

## 5. Critérios de Aceite

1. Testes unitários (`cargo test --workspace` e `cargo test --workspace --features tracy`) verdes com 0 warnings.
2. Simulador Python (`tools/sim/surface_cache_sim.py`), validadores existentes (`lighting_toggles_sim.py`, `wavefront_pt_sim.py`), suíte E2E (`tests/e2e_vs34/run_e2e.py`) e `spirv-val --target-env vulkan1.4` passando sem regressão.
3. Alternância runtime `Off ↔ SurfaceCacheGi ↔ WavefrontPtRestirGi`, toggle `gi_bounce_shadows`, alternância `bilinear ↔ nearest`, edições E1, resize de swapchain e `--full-teardown` executando com `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0`.
4. Capturas Tracy comparativas em 720p e 1080p demonstrando VRAM persistente de GI `<= 32 MiB`, custo de GI estável ao mudar resolução e redução mensurável de `FrameTotal` frente a `WavefrontPtRestirGi` sem *seams* coplanares nem *light leaking* em quinas de 90°.
