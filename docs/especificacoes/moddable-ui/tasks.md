# moddable-ui — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/moddable-ui`
- **Atualizado em**: 2026-12-28 19:33
- **Próximo passo**: Abrir/revisar PR de `antigravity/moddable-ui` para `main` (opcional: captura Tracy comparativa com `.\vox perf -OutputName moddable_ui` e migração futura do menu/seletor Tab do `egui` para o `UiRuntime`).
- **Bloqueios e achados**: `ui_sim.py` (47/47), `spirv-val --target-env vulkan1.4 bin/ui.spv` (exit 0), `odin test tools/vpack` (11/11), `vox-vpack` (60/60), `vox-ui` (15/15), `ui_bridge::tests` (2/2), `.\vox build` (exit 0, 0 warnings novos), `--check-content` (exit 0), replay `e2e_replay_s6_full_teardown.jsonl --exit-after-replay --validation --full-teardown` (611 frames, `0 VUIDs`, `untracked_frees ram=0 vram=0 vram_blocks=0`). Hotbar de 10 slots adicionada em `mods/core/ui/screens/hud.json` com drag-and-drop do catálogo `Tab`, seleção por scroll/teclas `1..9, 0` (incluindo Numpad) e NO-OP com mão vazia; validada com `cargo test -p vox-engine -- ui_bridge gameplay::tests events::tests ui_hud::tests` (9/9).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo, `vox-ui` sem depender de `vox-engine` e paridade Tracy).
- Não tocar nas mudanças pré-existentes não commitadas (`docs/tracking/backlog.md`, `mods/core/ecs/core.wasm`, `crates/vox-engine/cache/wasm/*.cwasm`).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Shader e Backend GPU-Driven

- [x] **UIS-01 — Estender protocolo `UiElement` e simulador `tools/sim/ui_sim.py`**
  - **Depende de**: —
  - **Escopo**: `tools/sim/ui_sim.py`, `src/assets/shaders/ui.slang`, `crates/vox-ui/src/types.rs`.
  - **Validação**: `python tools/sim/ui_sim.py` e `spirv-val --target-env vulkan1.4 bin/ui.spv`.

- [x] **UIS-02 — Evoluir `UiBackend` com atlas RGBA8, atlas R8 e upload sem `device_wait_idle`**
  - **Depende de**: `UIS-01`
  - **Escopo**: `crates/vox-ui/src/backend.rs`, `crates/vox-ui/src/types.rs`.
  - **Validação**: `.\vox test vox_ui` com 0 warnings.

- [x] **UIS-03 — Adicionar dependências de workspace em `vox-ui`, `vox-engine` e `vox-app`**
  - **Depende de**: `UIS-02`
  - **Escopo**: `Cargo.toml`, `crates/vox-ui/Cargo.toml`, `crates/vox-engine/Cargo.toml`, `crates/vox-app/Cargo.toml`.
  - **Validação**: `cargo check --workspace` e `cargo check --workspace --features tracy`.

## Fase 2 — Schema Declarativo, Estilos, Patches e `.vmod`/`.vpack` v17

- [x] **UIS-04 — Implementar schema declarativo, estilos/tokens e motor de patches**
  - **Depende de**: `UIS-03`
  - **Escopo**: `crates/vox-ui/src/schema.rs`, `style.rs`, `patch.rs`.
  - **Validação**: testes unitários de merge de tokens/classes, todas as operações de patch, `slot:` e erros/avisos.

- [x] **UIS-05 — Estender `.vmod` (`23..27`) e `.vpack` v17 (`52..56`) em Odin e Rust**
  - **Depende de**: `UIS-04`
  - **Escopo**: `tools/vpack/`, `tools/vox_mod/main.odin`, `tools/vox_pack/`, `crates/vox-vpack/`.
  - **Validação**: `odin test tools/vpack` e `.\vox test vox_vpack`.

- [x] **UIS-06 — Carregar bundle de UI em `VoxelAssets` e validar em `--check-content`**
  - **Depende de**: `UIS-05`
  - **Escopo**: `crates/vox-engine/src/voxel_assets.rs`, `content_check.rs`.
  - **Validação**: `.\vox test content_check`, `.\vox build` e `.\bin\vox.exe --check-content`.

## Fase 3 — Motor Retido em `crates/vox-ui`

- [x] **UIS-07 — Implementar `UiDataStore` reativo e avaliador de expressões puras**
  - **Depende de**: `UIS-04`
  - **Escopo**: `crates/vox-ui/src/data_store.rs`, `expr.rs`.
  - **Validação**: testes unitários de precedência, curto-circuito, divisão por zero, formatação e `collect_paths`.

- [x] **UIS-08 — Implementar atlas dinâmico de texturas RGBA8 e texto `cosmic-text`**
  - **Depende de**: `UIS-07`
  - **Escopo**: `crates/vox-ui/src/atlas.rs`, `text.rs`.
  - **Validação**: testes unitários de shelf packer, PNG, medição UTF-8 e rasterização de glifos.

- [x] **UIS-09 — Implementar motor de layout (`taffy`), foco/input, transições e painter**
  - **Depende de**: `UIS-08`
  - **Escopo**: `crates/vox-ui/src/input.rs`, `painter.rs`, `runtime.rs`, `lib.rs`.
  - **Validação**: `cargo check --workspace` com 0 warnings.

- [x] **UIS-10 — Cobrir motor retido com testes unitários**
  - **Depende de**: `UIS-09`
  - **Escopo**: testes em `crates/vox-ui/`.
  - **Validação**: `.\vox test vox_ui` verde com 0 warnings.

## Fase 4 — Ponte de Dados da Engine, Reflexão ECS e Ações WASM

- [x] **UIS-11 — Adicionar mensagem nativa `vox:ui_action` na ABI, SDK e runtime WASM**
  - **Depende de**: `UIS-10`
  - **Escopo**: `crates/vox-mod-abi/src/lib.rs`, `crates/vox-mod-sdk/src/lib.rs`, `crates/vox-engine/src/wasm_ecs_runtime.rs`.
  - **Validação**: `.\vox test vox_mod_abi` e `.\vox test wasm_ecs`.

- [x] **UIS-12 — Registrar `ComponentReflectionCatalog` e leitura segura de campos ECS**
  - **Depende de**: `UIS-11`
  - **Escopo**: `crates/vox-engine/src/wasm_ecs_runtime.rs`, `ecs.rs`.
  - **Validação**: testes unitários de leitura nativa e dinâmica (`vox_reflect`) + emissão de `UiActionMessage`.

- [x] **UIS-13 — Criar ponte `crates/vox-engine/src/ui_bridge.rs`**
  - **Depende de**: `UIS-12`
  - **Escopo**: `crates/vox-engine/src/ui_bridge.rs`, `lib.rs`.
  - **Validação**: testes unitários de `sync_ui_data_store` e `dispatch_ui_actions`.

## Fase 5 — Telas do `core`, Integração no `VoxApp` e Validação Final

- [x] **UIS-14 — Criar tema e HUD declarativa em `mods/core/ui/`**
  - **Depende de**: `UIS-13`
  - **Escopo**: `mods/core/ui/styles/core_theme.json`, `mods/core/ui/screens/hud.json`.
  - **Validação**: `.\vox build` e `.\bin\vox.exe --check-content`.

- [x] **UIS-15 — Integrar `UiRuntime`, `ui_bridge` e `record_uploads` no `VoxApp`**
  - **Depende de**: `UIS-14`
  - **Escopo**: `crates/vox-app/src/voxapp/engine_state.rs`, `voxapp.rs`, `events.rs`, `crates/vox-engine/src/ui_hud.rs`.
  - **Validação**: `.\vox test` e `.\vox test --tracy` verdes com 0 warnings + teste de patches de segundo mod.

- [x] **UIS-16 — Executar validação final (Vulkan, Tracy, E2E e Documentação)**
  - **Depende de**: `UIS-15`
  - **Escopo**: `docs/especificacoes/00-especificacao-raiz.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md`, `tasks.md`.
  - **Validação**: `ui_sim.py`, `spirv-val`, `.\vox test`, `--check-content`, `--validation --full-teardown` (`0 VUIDs`, `untracked_frees = 0`), captura Tracy (`moddable_ui`).
