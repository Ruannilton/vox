# lighting-feature-toggles — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Contratos, Configuração e Persistência

- [ ] **LFT-01 — Definir `RenderFeatureSettings`, enums, presets e parsing retrocompatível**
  - **Depende de**: —
  - **Escopo**: `crates/vox-engine/src/config.rs` — adicionar `LightingMode`, `ShadowMode`, `AoMode`, `DirectLightMode`, `GiMode`, `RenderQualityPreset` e `RenderFeatureSettings` (com `gi_bounce_shadows: bool`, `needs_light_grid()`, `topology_signature()` e `composite_variant()`); parsear `[lighting]` (`mode`, `shadows`, `ao`, `direct_mode`, `gi_mode`, `gi_bounce_shadows`) mantendo `direct_restir`, `path_tracing_radius` e `legacy_block_light` retrocompatíveis; ajustar `provisioned_device_bytes` para refletir as features ativas.
  - **Validação**: `cargo test -p vox-engine config::tests`

- [ ] **LFT-02 — Implementar persistência atômica em `vox.ini` preservando comentários**
  - **Depende de**: `LFT-01`
  - **Escopo**: `crates/vox-engine/src/config.rs` e `crates/vox-app/src/voxapp/vox_app_config.rs` — implementar `Config::save_render_features(&self, path: &Path)` preservando comentários e demais chaves, com escrita atômica (arquivo temporário + rename), e armazenar o caminho efetivo do `vox.ini` em `VoxAppConfig`.
  - **Validação**: `cargo test -p vox-engine config::tests` (incluindo teste de round-trip preservando comentários e chaves existentes).

---

## Fase 2 — Simulação Python e Shaders Slang

- [ ] **LFT-03 — Criar simulador Python `lighting_toggles_sim.py`**
  - **Depende de**: `LFT-01`
  - **Escopo**: `tools/sim/lighting_toggles_sim.py` — simular todas as combinações de flags (`Unlit`, `SunOnly`/`Off`/`Full`, `VoxelCorner`/`Off`, `GridDirect` com teto `GRID_DIRECT_MAX_LIGHTS_PER_CELL = 16`, `RestirDi`, `WavefrontPtRestirGi` com e sem `gi_bounce_shadows`, e proteção contra BDA nulo do Light Grid).
  - **Validação**: `python tools/sim/lighting_toggles_sim.py`

- [ ] **LFT-04 — Atualizar flags e shaders de iluminação, entidades e Wavefront PT**
  - **Depende de**: `LFT-03`
  - **Escopo**: `src/assets/shaders/lib/constants.slang`, `crates/vox-engine/src/voxel_light.rs`, `src/assets/shaders/lighting.slang`, `src/assets/shaders/entity_light.slang`, `src/assets/shaders/wavefront_pt.slang` — adicionar `RENDER_FLAG_LIT`, `RENDER_FLAG_SUN_SHADOWS`, `RENDER_FLAG_ENTITY_SHADOWS`, `RENDER_FLAG_VOXEL_AO`, `RENDER_FLAG_DIRECT_GRID` e `RENDER_FLAG_GI_BOUNCE_SHADOWS` em `LightGlobals.counts.z` (bits 5..10); early-out `Unlit` e guards de sombra/AO + `evaluate_direct_grid_lights` em `lighting.slang`; guard `RENDER_FLAG_ENTITY_SHADOWS` em `entity_light.slang`; guard `ENTITY_LIGHT_GLOBAL_FLAG_ENABLED` no NEE e bypass de `WfShadowRayItem` quando `!RENDER_FLAG_GI_BOUNCE_SHADOWS` em `wavefront_pt.slang`.
  - **Validação**: `cargo test -p vox-engine voxel_light::tests` e compilação Slang sem erros.

- [ ] **LFT-05 — Especializar `composite_pipeline` com Vulkan Specialization Constants**
  - **Depende de**: `LFT-04`
  - **Escopo**: `src/assets/shaders/render.slang` e `crates/vox-engine/src/voxel_gpu_pipelines.rs` (e `voxel_gpu.rs`) — adicionar `COMPOSITE_SPEC_VARIANT` (`constant_id = 1`: `0 = Unlit`, `1 = SimpleLit`, `2 = FullLit`) em `composite_image` com guards seguros para `debug_view` / `debug_light_mode`; substituir `composite_pipeline` por `composite_pipelines: [vk::Pipeline; 3]`.
  - **Validação**: compilar shaders Slang e rodar `spirv-val --target-env vulkan1.4` nos `.spv` modificados (`render.spv`, `entity_light.spv`, `wavefront_pt.spv`, `rt.spv`).

---

## Fase 3 — Frame Graph Modular, VRAM Lazy e Reconciliação Runtime

- [ ] **LFT-06 — Tornar alocação de VRAM *lazy* em `VoxelRt` e `VoxelEntityLight`**
  - **Depende de**: `LFT-01`
  - **Escopo**: `crates/vox-engine/src/voxel_rt.rs` e `crates/vox-engine/src/voxel_entity_light.rs` — converter `gi_reservoirs_a/b` e `di_reservoirs_a/b` para `Option<GpuBuffer>`, alocar `frame_buffers` do Light Grid sob demanda, remover `VoxelRt::gi_enabled` solto, adicionar `ensure_gi_buffers` / `ensure_buffers`, e tornar `recreate_history` / `recreate_screen_buffers` *lazy*-aware mantendo paridade Tracy VRAM (`untracked_frees = 0`).
  - **Validação**: `cargo test --workspace --features tracy`

- [ ] **LFT-07 — Refatorar `render_graph_bridge.rs` e ampliar `TELEMETRY_GFX_QUERY_COUNT`**
  - **Depende de**: `LFT-05`, `LFT-06`
  - **Escopo**: `crates/vox-engine/src/render_graph_bridge.rs` e `crates/vox-engine/src/telemetry.rs` — extrair estágios modulares (`record_light_grid_stage`, `record_direct_restir_stage`, `record_wavefront_gi_stage`); omitir os 6 passes do Light Grid (incluindo `light_readback`) quando `!needs_light_grid`; omitir `wf_finalize_shadow`, `wf_shadow_traverse` e `wf_shadow_queue` quando `!gi_bounce_shadows_active`; declarar `graph.read(composite, entity_light_*, ResourceUsage::FragmentRead)` quando `direct_grid_active`; manter `draw_mesh_p1/p2` + `composite` sempre ativos; corrigir `input.voxel_rt.history_valid = gi_active`; selecionar `composite_pipelines[variant]`; elevar `TELEMETRY_GFX_QUERY_COUNT` para `128`.
  - **Validação**: `cargo build --bin vox --features tracy`

- [ ] **LFT-08 — Implementar reconciliação de topologia e sincronizar atalhos de teclado**
  - **Depende de**: `LFT-07`
  - **Escopo**: `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/engine_state.rs` e `crates/vox-app/src/voxapp/events.rs` — rastrear `active_feature_signature` e, ao mudar, executar `device_wait_idle()` → `transient_pool.destroy_vulkan` → `ensure_buffers` / `ensure_gi_buffers` → invalidação de históricos; sincronizar atalhos `toggle_gi` / `toggle_restir_di` com `config.render_features`.
  - **Validação**: `cargo build --bin vox --features tracy` e `cargo test --workspace`

---

## Fase 4 — UI Gráfica Runtime, Validação e Documentação

- [ ] **LFT-09 — Adicionar painel "Graficos" no `egui` com presets, toggles e persistência**
  - **Depende de**: `LFT-02`, `LFT-08`
  - **Escopo**: `crates/vox-engine/src/ui_hud.rs` e `crates/vox-app/src/voxapp.rs` — adicionar seção/janela "Graficos" com presets (`Unlit`, `Low`, `Medium`, `High`, `Ultra`), toggles individuais (incluindo `gi_bounce_shadows` e `GridDirect`) e botão "Salvar no vox.ini" com feedback de status, aplicando alterações antes de `begin_command_buffer` e mantendo `vox-ui` desacoplado de `vox-engine`.
  - **Validação**: `cargo build --bin vox --features tracy` e verificação manual/headless dos toggles.

- [ ] **LFT-10 — Executar validação integrada, E2E e `--full-teardown`**
  - **Depende de**: `LFT-09`
  - **Escopo**: rodar `cargo test --workspace`, `cargo test --workspace --features tracy`, `python tools/sim/lighting_toggles_sim.py`, `python tests/e2e_vs34/run_e2e.py`, e alternância de todos os presets/toggles em runtime com `SYNCHRONIZATION_VALIDATION` e `--full-teardown`.
  - **Validação**: `0 VUIDs`, `untracked_frees = 0` e suítes verdes.

- [ ] **LFT-11 — Comparar performance no Tracy e atualizar documentação**
  - **Depende de**: `LFT-10`
  - **Escopo**: rodar captura Tracy comparativa entre presets (`Unlit`, `Low`, `Medium`, `High`, `Ultra` com/sem `gi_bounce_shadows`) via `vox-performance-analysis` e atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: capturas salvas em `bin/debug/<version>/tracy/` com redução mensurável nos modos mais simples e documentação consolidada.
