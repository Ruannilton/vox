# lighting-feature-toggles — Plano

## 1. Objetivo

Tornar os subsistemas puramente visuais de iluminação, sombras (diretas e de bounce da GI), ambient occlusion e path tracing customizáveis como feature toggles em runtime via `vox-framegraph`, incluindo um modo leve de luzes locais (`GridDirect`), presets de hardware, alocação *lazy* de VRAM e persistência em `vox.ini`.

## 2. Escopo

- Struct unificada `RenderFeatureSettings` com enums extensíveis (`LightingMode::Unlit | Lit`, `ShadowMode::Off | SunOnly | Full`, `AoMode::Off | VoxelCorner`, `DirectLightMode::Off | GridDirect | RestirDi`, `GiMode::Off | WavefrontPtRestirGi` e `gi_bounce_shadows: bool`) e presets rápidos (`Unlit`, `Low`, `Medium`, `High`, `Ultra`).
- Parsing retrocompatível da seção `[lighting]` em `vox.ini` (preservando `direct_restir`, `path_tracing_radius` e `legacy_block_light` como aliases/defaults) e persistência preservando comentários via `Config::save_render_features`.
- Novo caminho leve `GridDirect` para luzes locais: avalia diretamente as luzes da célula do World-Space Light Grid 3D no `composite_image`, sem reservoirs temporais nem filtro à-trous, com teto `GRID_DIRECT_MAX_LIGHTS_PER_CELL = 16` e sombras de entidade opcionais (`ShadowMode::Full`).
- Toggle independente `gi_bounce_shadows`: quando `false`, `wf_hit_shade` acumula sol e NEE diretamente em `immediate_radiance` sem emitir `WfShadowRayItem`, e o Frame Graph omite `wf_finalize_shadow`, `wf_shadow_traverse` e a alocação transiente de `wf_shadow_queue`.
- Customização dinâmica no `vox-framegraph` com reconciliação segura por `topology_signature` (`device_wait_idle()` → `transient_pool.destroy_vulkan(...)` → `ensure_buffers(...)`), omissão dos 6 passes do Light Grid 3D (incluindo `light_readback`) quando `!needs_light_grid`, barreiras `sync2` explícitas para `GridDirect` no `composite`, manutenção de `draw_mesh_p1/p2` + `composite` em todos os modos e correção de `voxel_rt.history_valid = gi_active`.
- Alocação *lazy* de VRAM em `VoxelRt` (`gi_reservoirs_a/b: Option<GpuBuffer>`) e `VoxelEntityLight` (`di_reservoirs_a/b: Option<GpuBuffer>` e `frame_buffers` sob demanda), respeitando `recreate_screen_buffers` / `recreate_history` em resize de swapchain, orçamento em `provisioned_device_bytes` e paridade Tracy (`untracked_frees = 0`).
- Flags unificadas em `LightGlobals.counts.z` (bits 5..10), proteção de BDA nulo em `wf_hit_shade`, 3 variantes especializadas de `composite_pipeline` via Vulkan Specialization Constants (`constant_id = 1`: `0 = Unlit`, `1 = SimpleLit`, `2 = FullLit`), guards seguros para `debug_view` / `debug_light_mode` e `TELEMETRY_GFX_QUERY_COUNT = 128`.
- Painel "Graficos" no `egui` (`crates/vox-engine/src/ui_hud.rs`, mantendo `vox-ui` desacoplado) com presets, toggles individuais e botão "Salvar no vox.ini", sincronizado com os atalhos de teclado em `events.rs`.

### Não escopo

- Pipeline de geometria para GPUs pré-Mesh Shader / pré-Vulkan 1.4 (`context.rs` continua exigindo Vulkan 1.4 + `VK_EXT_mesh_shader` + `VK_EXT_shader_object` + `VK_KHR_compute_shader_derivatives` + `buffer_device_address`).
- Novos algoritmos de sombra ou AO baseados em mapas/screen-space (ex.: Shadow Maps, GTAO/SSAO — ficam facilitados pelos enums extensíveis).
- PBR Cook-Torrance real (`BLK-02`) e Visibility Buffer na passagem primária (`BLK-49`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - App: `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/{engine_state.rs,events.rs,vox_app_config.rs}`.
  - Engine: `crates/vox-engine/src/{config.rs,voxel_types.rs,voxel_light.rs,voxel_rt.rs,voxel_entity_light.rs,voxel_gpu.rs,voxel_gpu_pipelines.rs,render_graph_bridge.rs,telemetry.rs,ui_hud.rs}`.
  - Shaders: `src/assets/shaders/{lighting.slang,render.slang,entity_light.slang,wavefront_pt.slang}` e `src/assets/shaders/lib/constants.slang`.
  - Simulador: `tools/sim/lighting_toggles_sim.py`.
- **Estruturas, componentes e interfaces**:
  - `RenderFeatureSettings` em `config.rs`:
    - `lighting_mode: LightingMode` (`Unlit`, `Lit`)
    - `shadow_mode: ShadowMode` (`Off`, `SunOnly`, `Full`)
    - `ao_mode: AoMode` (`Off`, `VoxelCorner`)
    - `direct_light_mode: DirectLightMode` (`Off`, `GridDirect`, `RestirDi`)
    - `gi_mode: GiMode` (`Off`, `WavefrontPtRestirGi`)
    - `gi_bounce_shadows: bool`
  - Chaves `[lighting]` em `vox.ini`: `mode`, `shadows`, `ao`, `direct_mode`, `gi_mode`, `gi_bounce_shadows`, mantendo `direct_restir`, `path_tracing_radius` e `legacy_block_light` retrocompatíveis.
  - Máscara de bits em `LightGlobals.counts.z` (`u32`, sem alterar layout Rust↔Slang):
    - `bit 0` = `ENTITY_LIGHT_GLOBAL_FLAG_ENABLED` (reutilizado para proteger BDA do Light Grid em `wf_hit_shade`)
    - `bit 1` = `ENTITY_LIGHT_GLOBAL_FLAG_DIRECT_RESTIR`
    - `bit 2` = `ENTITY_LIGHT_GLOBAL_FLAG_LEGACY_BLOCK_LIGHT`
    - `bit 3` = `ENTITY_LIGHT_GLOBAL_FLAG_DI_HISTORY_VALID`
    - `bit 4` = `ENTITY_LIGHT_GLOBAL_FLAG_DI_PING_PONG`
    - `bit 5` = `RENDER_FLAG_LIT`
    - `bit 6` = `RENDER_FLAG_SUN_SHADOWS`
    - `bit 7` = `RENDER_FLAG_ENTITY_SHADOWS`
    - `bit 8` = `RENDER_FLAG_VOXEL_AO`
    - `bit 9` = `RENDER_FLAG_DIRECT_GRID`
    - `bit 10` = `RENDER_FLAG_GI_BOUNCE_SHADOWS`
  - `composite_pipelines: [vk::Pipeline; 3]` com specialization constant `COMPOSITE_SPEC_VARIANT` (`constant_id = 1`): `0 = Unlit`, `1 = SimpleLit`, `2 = FullLit`.
  - `needs_light_grid = (lighting_mode == Lit) && (direct_light_mode != Off || gi_mode == WavefrontPtRestirGi)`.
- **Invariantes e limites**:
  - Respeitar Regra 0 (sem comentários no código exceto máscara de bit), Regra 5 (nunca liberar recurso em voo; `device_wait_idle()` antes de `transient_pool.destroy_vulkan` e realocação/liberação *lazy*), Regra 13 (`vox-ui` desacoplado de `vox-engine`) e Regra 14 (`untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`).
  - `draw_mesh_p1/p2` e `composite` permanecem sempre ativos para preservar as invariantes de layout cross-frame de `depth_buffer[2]` (`SHADER_READ_ONLY_OPTIMAL`) e `guide_normal_block[2]` (`GENERAL`).
  - Quando `direct_grid_active`, `composite` declara `graph.read(..., ResourceUsage::FragmentRead)` nos buffers do Light Grid (`entity_light_state`, `entity_light_instances`, `entity_light_grid_headers`, `entity_light_grid_indices`) para barreiras `sync2` corretas.
  - `GRID_DIRECT_MAX_LIGHTS_PER_CELL = 16` e `TELEMETRY_GFX_QUERY_COUNT = 128`.
  - `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) em todas as trocas de preset/toggle em runtime.

## 4. Fases

- **Fase 1 — Contratos, Configuração e Persistência (`LFT-01`..`LFT-02`)**: tipos `RenderFeatureSettings`, enums, presets, assinatura de topologia, parsing retrocompatível, cálculo de `provisioned_device_bytes` e persistência atômica preservando comentários em `vox.ini`. Gate: `cargo test --workspace` verde com testes de parsing e round-trip.
- **Fase 2 — Simulação Python e Shaders Slang (`LFT-03`..`LFT-05`)**: simulador `lighting_toggles_sim.py`, flags em `constants.slang`/`voxel_light.rs`, guards em `lighting.slang`/`entity_light.slang`/`wavefront_pt.slang`, `evaluate_direct_grid_lights` e specialization constants no `composite_pipeline`. Gate: simulador Python e `spirv-val --target-env vulkan1.4` verdes.
- **Fase 3 — Frame Graph Modular, VRAM Lazy e Reconciliação Runtime (`LFT-06`..`LFT-08`)**: alocação *lazy* em `VoxelRt`/`VoxelEntityLight`, refatoração modular de `render_graph_bridge.rs` com omissão condicional de Light Grid e `wf_shadow_*`, correção de `voxel_rt.history_valid`, `TELEMETRY_GFX_QUERY_COUNT = 128`, reconciliação segura por `topology_signature` e sincronização com atalhos de teclado. Gate: build limpo e alternância sem VUIDs.
- **Fase 4 — UI Gráfica Runtime, Validação e Documentação (`LFT-09`..`LFT-11`)**: painel "Graficos" em `ui_hud.rs`, bateria completa de testes/E2E/`--full-teardown` com `0 VUIDs` e `untracked_frees = 0`, captura Tracy comparativa entre presets e atualização da documentação raiz. Gate: critérios de aceite satisfeitos.

## 5. Critérios de Aceite

1. Testes unitários (`cargo test --workspace` e `cargo test --workspace --features tracy`) verdes com 0 warnings.
2. Simulador Python (`tools/sim/lighting_toggles_sim.py`), suíte E2E (`tests/e2e_vs34/run_e2e.py`) e `spirv-val --target-env vulkan1.4` passando sem regressão.
3. Alternância de todos os presets e toggles em runtime (incluindo `gi_bounce_shadows`, `GridDirect` e `Unlit`) e resize de swapchain com `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` (`--full-teardown`).
4. Capturas Tracy comparativas entre presets (`Unlit`, `Low`, `Medium`, `High`, `Ultra` com/sem `gi_bounce_shadows`) comprovando redução de custo GPU/VRAM nos modos mais simples sem regressão no modo completo.
