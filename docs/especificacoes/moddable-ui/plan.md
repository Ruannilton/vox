# moddable-ui — Plano

## 1. Objetivo

Substituir gradualmente o `egui` por um motor de interface retido, declarativo e moddable em `crates/vox-ui` (`taffy` + `cosmic-text` + mesh shader `ui.spv`), com formato enxuto próprio em `.vmod`/`.vpack` v17, sistema de âncoras e patches entre mods, leitura de dados do jogo via `UiDataStore` + reflexão automática `vox_reflect` de componentes ECS e envio de ações para a engine e WASM (`vox:ui_action`).

## 2. Escopo

- **Fase 1 (`UIS-01`..`UIS-03`)**: estender o protocolo `UiElement` (64 B), o shader `src/assets/shaders/ui.slang`, o simulador `tools/sim/ui_sim.py`, o `UiBackend` (atlas RGBA8 `ui_atlas`, atlas R8 `text_atlas` e upload por staging ring sem `device_wait_idle`) e as dependências de workspace (`taffy 0.15.1`, `cosmic-text 0.19.0`, `png 0.18.1`).
- **Fase 2 (`UIS-04`..`UIS-06`)**: schema declarativo, sistema de estilos/tokens, motor de patches entre mods, extensão de `.vmod` (`VmodEntryKind 23..27`) e `.vpack` v17 (`sections 52..56`) em Odin e Rust, carregamento em `VoxelAssets` e validação em `--check-content`.
- **Fase 3 (`UIS-07`..`UIS-10`)**: `UiDataStore` reativo, expressões puras (`expr.rs`), atlas dinâmico de texturas RGBA8 (`atlas.rs`) e texto `cosmic-text` (`text.rs`), motor de layout (`taffy`), foco/input (`input.rs`), transições e painter (`painter.rs`, `runtime.rs`) coexistindo com `egui` em `UiSystem`.
- **Fase 4 (`UIS-11`..`UIS-13`)**: mensagem nativa `vox:ui_action` em `vox-mod-abi`/`vox-mod-sdk`/`wasm_ecs_runtime`, catálogo de reflexão `ComponentReflectionCatalog` com leitura segura de campos ECS e ponte `crates/vox-engine/src/ui_bridge.rs`.
- **Fase 5 (`UIS-14`..`UIS-16`)**: tema e HUD declarativa em `mods/core/ui/` (`core:hud`, tema `core_theme`, mira, bloco selecionado, estatísticas e alvo sob a mira), integração no `VoxApp`, teste de patches de segundo mod e validação final (simulador, `spirv-val`, testes, `--validation --full-teardown`, captura Tracy e documentação).

### Não escopo

- Desenho procedural (`canvas` 2D para minimapas/gráficos) — evolução futura.
- Migração do menu de configurações gráficas e do seletor Tab (mantidos em `egui` até migração dedicada que removerá `egui`).
- Editor visual de UI no `Vox Mod Studio`.
- Hot-reload de assets/UI em runtime (`BLK-17`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `src/assets/shaders/ui.slang`, `tools/sim/ui_sim.py`
  - `crates/vox-ui/` (`types.rs`, `backend.rs`, `lib.rs`, `schema.rs`, `style.rs`, `patch.rs`, `data_store.rs`, `expr.rs`, `atlas.rs`, `text.rs`, `input.rs`, `painter.rs`, `runtime.rs`)
  - `crates/vox-vpack/` (`vmod.rs`, `types.rs`, `format.rs`, `lib.rs`)
  - `tools/vpack/` (`vmod_format.odin`, `vpack_format.odin`, `types.odin`), `tools/vox_mod/main.odin`, `tools/vox_pack/` (`resolver.odin`, `builder.odin`, `main.odin`)
  - `crates/vox-mod-abi/src/lib.rs`, `crates/vox-mod-sdk/src/lib.rs`
  - `crates/vox-engine/` (`voxel_assets.rs`, `content_check.rs`, `wasm_ecs_runtime.rs`, `ecs.rs`, `ui_bridge.rs`, `lib.rs`)
  - `crates/vox-app/src/voxapp/` (`engine_state.rs`, `events.rs`), `crates/vox-app/src/voxapp.rs`
  - `mods/core/ui/` (`styles/core_theme.json`, `screens/hud.json`)
- **`UiElement` (64 B, `#[repr(C)]`)**:
  - `FLAG_TEXTURED = 1 << 0`, `FLAG_TRIANGLE = 1 << 1`, `FLAG_ICON_ARRAY = 1 << 2`
  - `FLAG_UI_ATLAS = 1 << 3`, `FLAG_TEXT_ATLAS = 1 << 4`, `FLAG_BORDER = 1 << 5`
  - `FLAG_GRADIENT_V = 1 << 6`, `FLAG_GRADIENT_H = 1 << 7`, `FLAG_SOFT_SHADOW = 1 << 8`
  - Bindings em `ui.slang`: `0 = SSBO dynamic`, `1 = egui atlas`, `2 = icon_array`, `3 = ui_atlas`, `4 = text_atlas`.
- **`.vmod` / `.vpack` v17**:
  - `VmodEntryKind`: `UiScreenJson = 23`, `UiStyleJson = 24`, `UiPatchJson = 25`, `UiTexturePng = 26`, `UiFont = 27`.
  - `VPCK_VERSION = 17`, `VPACK_SECTION_COUNT = 57`, `VPACK_HEADER_BYTES = 1340` (`sections 52..56`: `UI_SCREENS`, `UI_STYLES`, `UI_PATCHES`, `UI_TEXTURES`, `UI_FONTS`).
- **`vox:ui_action`**:
  - `UiActionMessage { action_hash: u64, screen_hash: u64, target_entity: u64, int_param: i64, float_param: f32, flags: u32 }` (40 B, align 8).
- **Invariantes e limites**:
  - `crates/vox-ui` nunca depende de `vox-engine` (Regra 13).
  - Toda alocação/liberação VRAM no `UiBackend` mantém paridade `on_vram_alloc`/`on_vram_free` (`untracked_frees = 0`, Regra 14).
  - Uploads de atlas por staging ring (`frames_in_flight`) sem `device_wait_idle` em runtime.
  - Handlers `winit` em `events.rs` continuam produtores puros (Regra 15).
  - Retrocompatibilidade total de leitura `.vpack` v2..v16.

## 4. Fases

- **Fase 1 — Shader e Backend GPU-Driven (`UIS-01`..`UIS-03`)**: novos flags de `UiElement`, atlas RGBA8/R8, staging ring e dependências.
- **Fase 2 — Schema, Estilos, Patches e `.vpack` v17 (`UIS-04`..`UIS-06`)**: formato declarativo, composição entre mods e pipeline Odin/Rust.
- **Fase 3 — Motor Retido em `crates/vox-ui` (`UIS-07`..`UIS-10`)**: `UiDataStore`, expressões, atlas dinâmico, `cosmic-text`, `taffy`, input e painter.
- **Fase 4 — Ponte Engine, Reflexão ECS e WASM (`UIS-11`..`UIS-13`)**: `vox:ui_action`, `ComponentReflectionCatalog` e `ui_bridge.rs`.
- **Fase 5 — Core HUD, `VoxApp` e Validação (`UIS-14`..`UIS-16`)**: `mods/core/ui/`, integração no loop, teste de patches e gates finais.

## 5. Critérios de Aceite

1. `python tools/sim/ui_sim.py` com 100% de sucesso e `spirv-val --target-env vulkan1.4 bin/ui.spv` com exit 0.
2. `.\vox test` e `.\vox test --tracy` verdes com 0 warnings novos.
3. `.\bin\vox.exe --check-content` com exit 0.
4. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` (`--full-teardown`).
5. Captura Tracy sem regressão de frame time, com zonas `ui_data_sync`, `ui_runtime_update`, `ui_runtime_layout`, `ui_runtime_paint`.
