# surface-cache-gi — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Contratos, Configuração e Persistência

- [x] **SCGI-01 — Adicionar `GiMode::SurfaceCacheGi`, `SurfaceCacheFilterMode` e configuração `[lighting]`**
  - **Depende de**: —
  - **Escopo**: `crates/vox-engine/src/config.rs` — adicionar variante `GiMode::SurfaceCacheGi` (`"surface_cache"`), enum `SurfaceCacheFilterMode` (`Bilinear | Nearest`), campo `surface_cache_ray_budget: u32` (default `200_000`, faixa `32_768..=524_288`) e helpers `gi_wavefront_restir_active()` / `gi_surface_cache_active()`; expandir `topology_signature()` com bit 5 para `gi_surface_cache_active` e atualizar `needs_light_grid()`, `provisioned_device_bytes`, parsing retrocompatível e `Config::save_render_features` preservando comentários em `vox.ini`.
  - **Validação**: `cargo test -p vox-engine config::tests` (incluindo round-trip de `gi_mode = surface_cache`, `surface_cache_ray_budget` e `surface_cache_filter`).

- [x] **SCGI-02 — Definir structs ABI e flags do Surface Cache em Rust e Slang**
  - **Depende de**: `SCGI-01`
  - **Escopo**: `crates/vox-engine/src/voxel_types.rs`, `crates/vox-engine/src/voxel_light.rs`, `src/assets/shaders/lib/constants.slang`, `src/assets/shaders/lib/gpu_types.slang` e `src/assets/shaders/lib/bindings.slang` — adicionar `RENDER_FLAG_GI_SURFACE_CACHE` (`bit 11`) e `RENDER_FLAG_SC_FILTER_NEAREST` (`bit 12`) em `LightGlobals.counts.z`; definir `SurfaceCacheHashEntry` (16 B), `SurfaceCacheTileHeader` (24 B), `SurfaceCacheLuxel` (8 B), `SurfaceCacheDirtySphere` (32 B) e `SurfaceCacheGlobals` com ponteiros BDA sem alterar os 51 bindings do Set 0; adicionar testes unitários de tamanho/alinhamento ABI.
  - **Validação**: `cargo test -p vox-engine voxel_types::tests` e `cargo test -p vox-engine voxel_light::tests`

---

## Fase 2 — Simulação Python e Infraestrutura GPU

- [x] **SCGI-03 — Criar simulador Python `tools/sim/surface_cache_sim.py`**
  - **Depende de**: `SCGI-02`
  - **Escopo**: `tools/sim/surface_cache_sim.py` — validar packing/unpacking de chave 64-bit `(world_voxel, face_id)` com coordenadas negativas, hash table 8-way set-associative com eviction LRU `O(1)` sem *tombstones*, migração `4×4 ↔ 1×1`, alocação *on-demand* `1×1` para hits *off-screen*, convergência e conservação de energia do *cache feedback* (`albedo <= 0.85`), filtro bilinear/3×3 coplanar (sem *seams* em planos e sem *leaking* em quinas de 90°) e invalidação por `dirty_spheres`.
  - **Validação**: `python tools/sim/surface_cache_sim.py`

- [x] **SCGI-04 — Preservar fator de *flicker* em `LightInstance.packed_extra` para NEE médio**
  - **Depende de**: `SCGI-02`
  - **Escopo**: `src/assets/shaders/entity_light.slang` e `src/assets/shaders/lib/entity_light_eval.slang` — gravar `animation_factor` quantizado (`unorm16`, escala `0..4.0`) em `packed_extra & 0xFFFFu` para emissores `POINT`/`AURA` com `LIGHT_FLAG_FLICKER`, expondo helper `entity_light_mean_radiance_scale(instance)` para o NEE da GI amostrar a intensidade média sem alterar o comportamento do ReSTIR DI.
  - **Validação**: `python tools/sim/entity_light_sim.py` e compilação Slang de `entity_light.slang` + `spirv-val --target-env vulkan1.4 bin/entity_light.spv`.

- [x] **SCGI-05 — Implementar `VoxelSurfaceCache` com alocação *lazy* e coletor de `dirty_spheres`**
  - **Depende de**: `SCGI-02`
  - **Escopo**: `crates/vox-engine/src/voxel_surface_cache.rs`, `crates/vox-engine/src/lib.rs` e `crates/vox-engine/src/voxel_rt.rs` — criar `VoxelSurfaceCache` gerenciando shaders, pipelines compute, pools persistentes *lazy* (`hash_table`, `tile_headers`, `luxel_pool_4x4`, `filtered_4x4`, `luxel_pool_1x1`, `filtered_1x1`, `freelist_4x4`, `freelist_1x1`, `globals_ubo`), registro de `SurfaceCacheDirtySphere` (edições E1, tocha móvel, reset global) e `ensure_buffers` mútuo com `VoxelRt::ensure_gi_buffers` mantendo paridade Tracy VRAM (`untracked_frees = 0`).
  - **Validação**: `cargo test --workspace --features tracy`

---

## Fase 3 — Shaders Slang do Surface Cache e Integração no Composite

- [x] **SCGI-06 — Criar biblioteca compartilhada `lib/surface_cache_common.slang`**
  - **Depende de**: `SCGI-03`
  - **Escopo**: `src/assets/shaders/lib/surface_cache_common.slang` — implementar packing/unpacking de chave 64-bit `(world_voxel, face_id)` (incluindo coordenadas negativas), lookup na hash 8-way set-associative, mapeamento `(world_position, face_id) → (u, v)` local da face, amostragem `bilinear` e `nearest` com consulta a vizinhos coplanares (clamp em quinas de 90°), e fallback de amostragem para Mobs (`block_id == 4095`) e blocos não-cúbicos/`vmesh`.
  - **Validação**: importação limpa em `surface_cache.slang` e `render.slang` via `slangc`.

- [x] **SCGI-07 — Implementar marcação visível e agendamento de prioridades em `surface_cache.slang`**
  - **Depende de**: `SCGI-06`
  - **Escopo**: `src/assets/shaders/surface_cache.slang` — implementar `sc_mark_visible` (subamostragem `2×2` Bayer jittered, skip de céu/mobs/fora de `rt_within_radius`, deduplicação por wave, inserção/eviction LRU 8-way e transição `4×4 ↔ 1×1`) e `sc_build_schedule` (aplicação de `dirty_spheres`, cálculo de prioridade por `M`/variância/idade/distância, compactação de `sc_active_tiles` e argumentos de dispatch indireto).
  - **Validação**: compilação `slangc` + `spirv-val --target-env vulkan1.4 bin/surface_cache.spv`.

- [x] **SCGI-08 — Implementar Wavefront PT de luxels, integração temporal e denoise coplanar**
  - **Depende de**: `SCGI-04`, `SCGI-07`
  - **Escopo**: `src/assets/shaders/surface_cache.slang` — implementar `sc_wf_raygen` (respeitando `surface_cache_ray_budget`, *jitter* intra-luxel e origem segura para `non_cubic`/`vmesh`), `sc_wf_finalize_ray`, `sc_wf_intersect` (reutilizando `trace_ray`), `sc_wf_finalize_hit`, `sc_wf_hit_shade` (sol calibrado `1.4`, NEE médio sem *flicker*, *cache feedback* clampado `albedo <= 0.85` e alocação *on-demand* `1×1` para hits *off-screen* com teto por frame), `sc_wf_finalize_shadow`, `sc_wf_shadow_traverse` (condicional a `gi_bounce_shadows`), `sc_luxel_integrate` (EMA + variância + *hysteresis* a partir de `sc_ray_radiance`) e `sc_denoise_coplanar` (`3×3` coplanar para tiles `4×4`).
  - **Validação**: compilação `slangc` + `spirv-val --target-env vulkan1.4 bin/surface_cache.spv`.

- [x] **SCGI-09 — Integrar leitura do Surface Cache em `composite_image` e `shade_translucent`**
  - **Depende de**: `SCGI-08`
  - **Escopo**: `src/assets/shaders/render.slang` e `src/assets/shaders/lighting.slang` — quando `RENDER_FLAG_GI_SURFACE_CACHE` estiver ativo, ler GI direto do Surface Cache (`bilinear` coplanar ou `nearest` conforme `RENDER_FLAG_SC_FILTER_NEAREST`), modular por `rt_weight` e `voxel_ao()`, aplicar fallback de Mobs (`is_dynamic_entity_guide`), suportar `F12` debug views (incluindo visualização de tiles/LOD) e consultar o cache no forward pass `shade_translucent` para dar GI a água/vidro.
  - **Validação**: compilar shaders Slang e rodar `spirv-val --target-env vulkan1.4` em `render.spv`, `surface_cache.spv` e `entity_light.spv`.

---

## Fase 4 — Frame Graph, Runtime UI, Validação e Benchmark Tracy

- [x] **SCGI-10 — Integrar estágio Surface Cache no `vox-framegraph` e telemetria GPU**
  - **Depende de**: `SCGI-05`, `SCGI-09`
  - **Escopo**: `crates/vox-engine/src/render_graph_bridge.rs` e `crates/vox-engine/src/telemetry.rs` — adicionar `record_surface_cache_gi_stage` (buffers transientes dimensionados por `surface_cache_ray_budget`, barreiras `sync2` entre `sc_mark_visible` → `sc_build_schedule` → `sc_wf_*` → `sc_luxel_integrate` → `sc_denoise_coplanar` → `composite`/`draw_translucent`), alimentar `dirty_spheres` a partir de edições E1 e tocha dinâmica, e adicionar tags Tracy GPU granulares (`TELEMETRY_TAG_SC_*`).
  - **Validação**: `cargo build --bin vox --features tracy`

- [x] **SCGI-11 — Reconciliar VRAM *lazy* em runtime e atualizar atalho `F10`**
  - **Depende de**: `SCGI-10`
  - **Escopo**: `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/engine_state.rs` e `crates/vox-app/src/voxapp/events.rs` — conectar `VoxelSurfaceCache` no ciclo de vida da app, reconciliar alocação *lazy* mútua em `active_feature_signature` (`device_wait_idle()` → `transient_pool.destroy_vulkan` → `ensure_buffers` em `VoxelRt` e `VoxelSurfaceCache`), repassar posições de edições E1 para `dirty_spheres` sem resetar o cache global e atualizar `F10` para ciclar `Off → SurfaceCacheGi → WavefrontPtRestirGi → Off`.
  - **Validação**: `cargo build --bin vox --features tracy` e `cargo test --workspace`

- [x] **SCGI-12 — Expor controles de Surface Cache no painel `Configuracoes` (`egui`)**
  - **Depende de**: `SCGI-01`, `SCGI-11`
  - **Escopo**: `crates/vox-engine/src/ui_hud.rs` — adicionar opção `"Surface Cache (World)"` no ComboBox `"Path Tracing / GI"`, exibir controles contextuais quando `GiMode::SurfaceCacheGi` estiver ativo (`Filtro GI: Bilinear / Nearest` e slider/seletor de `Orçamento de Raios`), mantendo `vox-ui` desacoplado de `vox-engine` e persistência via `"Salvar no vox.ini"`.
  - **Validação**: `cargo test -p vox-engine ui_hud::tests` e `cargo build --bin vox --features tracy`.

- [x] **SCGI-13 — Executar validação integrada, E2E e `--full-teardown`**
  - **Depende de**: `SCGI-12`
  - **Escopo**: executar `cargo test --workspace`, `cargo test --workspace --features tracy`, `python tools/sim/surface_cache_sim.py`, `python tools/sim/lighting_toggles_sim.py`, `python tests/e2e_vs34/run_e2e.py` e sessões headless/runtime exercitando trocas `Off ↔ SurfaceCacheGi ↔ WavefrontPtRestirGi`, `gi_bounce_shadows`, `bilinear ↔ nearest`, edições E1, resize de swapchain e `--full-teardown`.
  - **Validação**: `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`), `untracked_frees = 0` e todas as suítes verdes.

- [ ] **SCGI-14 — Executar benchmark Tracy comparativo (720p/1080p) e atualizar documentação**
  - **Depende de**: `SCGI-13`
  - **Escopo**: executar capturas Tracy via `vox-performance-analysis` comparando `WavefrontPtRestirGi` vs `SurfaceCacheGi` em 720p e 1080p, validar VRAM persistente `<= 32 MiB` e redução de `FrameTotal`/independência de resolução, e atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: traces salvos em `bin/debug/<version>/tracy/`, comparativo registrado e documentação consolidada.
