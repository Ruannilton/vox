# multiblock-events-ecs — Plano

## 1. Objetivo

Migrar todos os eventos de runtime de estruturas/multiblocos (`on_spawn`, `on_broken`, `on_replaced`, `on_tick`, `on_unload`) do runtime WASM legado (`"env"`, `wasm_runtime.rs` / `voxel_multiblock.rs`) para o runtime ECS WASM (`"engine"`, `wasm_ecs_runtime.rs` / `vox-mod-sdk`), mantendo exclusivamente a geração procedural determinística de geometria (`mod_on_generate`) na `voxel_worker`.

## 2. Escopo

- Extensão aditiva da ABI v1 (`crates/vox-mod-abi`, `crates/vox-mod-sdk`, `sdk/c/vox_ecs_sdk.h`): mensagens nativas `vox:structure_spawned`, `vox:structure_unloaded`, `vox:structure_voxel_broken`, `vox:structure_voxel_replaced` e import host `resolve_structure_id` (`voxel::resolve_structure`).
- Ponte `MultiblockRegistry` → `WorldLifecycleEvent` → `DynamicMessageBus` (`voxel_multiblock.rs`, `voxel_engine.rs`, `ecs.rs`, `wasm_ecs_runtime.rs`) preservando o rastreamento espacial `voxel_to_mb` na `voxel_worker` para estruturas com `event_mask != 0`, sem executar um segundo runtime WASM de eventos.
- Remoção de `mod_on_event`, `mod_on_unload`, `host_set_world_voxel`, `host_schedule_tick`, `event_queue` e loop de ticks legados de `wasm_runtime.rs`, `voxel_multiblock.rs` e `voxel_engine.rs` (preservando `mod_on_generate` intacto).
- Migração do comportamento do cacto (`mods/core/scripts/cacto.rs` → `mods/core/ecs/cacto.rs` + `cacto.wasm`), atualização de `mods/core/structures/cacto.json` e rebuild de `core.vmod` / `game.vpack`.
- Adaptação do simulador de estruturas no `tools/vox-mod-studio` (`wasm_simulator.rs`, `wasm_compiler.rs`, `ui/structures_tab.rs`, `ui/app_shell.rs`, seguindo `tools/vox-mod-studio/AGENTS.md`) para simular eventos e ticks de estruturas usando módulos ECS WASM (`"engine"`), mantendo `mod_on_generate` para geração procedural.
- Atualização da documentação (`docs/sdk/index.html`, `00-especificacao-raiz.md`, `backlog.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md`) e validação Tracy / `--full-teardown`.

### Não escopo

- Migração de `mod_on_generate` (geração de geometria procedural em streaming e LOD coarse permanece na `voxel_worker`).
- Alteração de formato binário `.vpack` V7 (mantém retrocompatibilidade preservando `StructureDefinition.event_mask`).
- Persistência em disco de instâncias de estruturas entre sessões (`BLK-22`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `crates/vox-mod-abi/src/lib.rs`, `crates/vox-mod-sdk/src/lib.rs`, `sdk/c/vox_ecs_sdk.h`, `sdk/rust/vox_mod_sdk.rs`, `sdk/c/vox_mod_sdk.h`.
  - `crates/vox-engine/src/voxel_multiblock.rs`, `crates/vox-engine/src/wasm_runtime.rs`, `crates/vox-engine/src/voxel_engine.rs`, `crates/vox-engine/src/voxel_worker.rs`, `crates/vox-engine/src/ecs.rs`, `crates/vox-engine/src/wasm_ecs_runtime.rs`.
  - `mods/core/ecs/cacto.rs`, `mods/core/ecs/cacto.wasm`, `mods/core/structures/cacto.json` (remoção de `mods/core/scripts/cacto.rs` e `cacto.wasm`).
  - `tools/vox-mod-studio/src/wasm_simulator.rs`, `tools/vox-mod-studio/src/wasm_compiler.rs`, `tools/vox-mod-studio/src/ui/app_shell.rs`, `tools/vox-mod-studio/src/ui/structures_tab.rs`.
  - `docs/sdk/index.html`, `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md`.
- **Estruturas, componentes e interfaces**:
  - `INVALID_STRUCTURE_ID: u32 = u32::MAX`.
  - Mensagens nativas (`DynamicMessageBus`):
    - `MESSAGE_STRUCTURE_SPAWNED = "vox:structure_spawned"` e `MESSAGE_STRUCTURE_UNLOADED = "vox:structure_unloaded"` → `StructureLifecycleMessage` (`#[repr(C)]`, 32 B, `align = 4`: `structure_id: u32, instance_index: u32, instance_generation: u32, rotation_yaw: u32, anchor_x: i32, anchor_y: i32, anchor_z: i32, reserved: u32`).
    - `MESSAGE_STRUCTURE_VOXEL_BROKEN = "vox:structure_voxel_broken"` e `MESSAGE_STRUCTURE_VOXEL_REPLACED = "vox:structure_voxel_replaced"` → `StructureVoxelEventMessage` (`#[repr(C)]`, 48 B, `align = 4`: `structure_id: u32, instance_index: u32, instance_generation: u32, rotation_yaw: u32, anchor_x: i32, anchor_y: i32, anchor_z: i32, voxel_x: i32, voxel_y: i32, voxel_z: i32, old_block_id: u32, new_block_id: u32`).
  - Wrappers SDK (`vox-mod-sdk`): `StructureSpawnedMessage`, `StructureUnloadedMessage`, `StructureVoxelBrokenMessage`, `StructureVoxelReplacedMessage` e `voxel::resolve_structure(name: &str) -> Option<u32>`.
  - Import host `"engine"`: `resolve_structure_id(name_ptr: u32, name_len: u32) -> u32`, apoiado pelo recurso `StructureNameLookup(Arc<HashMap<String, u32>>)` carregado em `EcsWorld::load_wasm_mods`.
  - `WorldLifecycleEvent` estendido com `StructureSpawned`, `StructureUnloaded`, `StructureVoxelBroken`, `StructureVoxelReplaced`.
  - `wasm_runtime.rs` simplificado: export único `mod_on_generate`, imports de geração apenas (`host_palette_block`, `host_block_id`, `host_param`, `host_emit_voxel`, `host_emit_voxels_batch`, `host_log`).
- **Invariantes e limites**:
  - Regra 12: `voxel_worker` continua dona exclusiva de `active_chunks`, `MultiblockRegistry` e geração `mod_on_generate`; mutações de runtime emitidas por mods ECS drenam exclusivamente via `PendingWorldCommands` → `voxel_engine.request_voxel_edit`.
  - Sem alteração de layout binário `.vpack` V7 (`StructureDefinition.event_mask` continua indicando quais estruturas devem ser rastreadas em `voxel_to_mb` e emitir eventos de lifecycle; `STRUCTURE_EVENT_ON_TICK` deixa de agendar timer na worker).
  - Isolamento e sandbox ECS preservados (`16 MiB`, `1_000_000` fuel/tick, quarentena por módulo).
  - Paridade Tracy (Regra 14): `untracked_frees = 0` em todos os pools (`RAM`, `VRAM`, `VRAM_Blocks`) sob `--full-teardown`.

## 4. Fases

- **Fase 1 — Contrato ABI, SDK e Mensagens de Estrutura (`MBE-01`..`MBE-02`)**: extensão aditiva de `vox-mod-abi`, `vox-mod-sdk`, `vox_ecs_sdk.h` e registro em `DynamicMessageBus` / `StructureNameLookup`. Gate: `cargo test -p vox-mod-abi -p vox-mod-sdk` e `cargo check -p vox-mod-sdk --target wasm32-unknown-unknown`.
- **Fase 2 — Ponte `MultiblockRegistry` → `EcsWorld` e Limpeza do Runtime Legado (`MBE-03`..`MBE-05`)**: emissão de `WorldLifecycleEvent::Structure*`, drenagem para `DynamicMessageBus`, e remoção de `mod_on_event`/`mod_on_unload`/`schedule_tick` da worker e de `wasm_runtime.rs`. Gate: `cargo test -p vox-engine`.
- **Fase 3 — Migração do `core:cacto` para ECS e Simulador do Vox Mod Studio (`MBE-06`..`MBE-08`)**: `mods/core/ecs/cacto.rs` → `cacto.wasm`, atualização de `cacto.json` e `game.vpack`, adaptação do simulador e templates do Vox Mod Studio (`tools/vox-mod-studio`). Gate: `cargo test -p vox-engine -p vox-mod-studio`.
- **Fase 4 — Documentação do SDK, Replay `--full-teardown` e Consolidação (`MBE-09`..`MBE-10`)**: atualização de `docs/sdk/index.html`, captura Tracy + replay `--full-teardown` (`0 VUIDs`, `untracked_frees = 0`) e atualização da documentação raiz/arquitetura/backlog.

## 5. Critérios de Aceite

1. `cargo test --workspace -- --test-threads=1` e `cargo test --workspace --features tracy -- --test-threads=1` verdes com 0 warnings novos.
2. Quebrar qualquer bloco de um cacto (gerado por estrutura ou colocado) remove apenas os blocos de cacto acima via `mods/core/ecs/cacto.wasm`, validado por teste automatizado E2E e no simulador do Vox Mod Studio.
3. Geração procedural de árvores (`mods/core/scripts/procedural_tree.wasm`) continua funcionando sem regressão via `mod_on_generate`.
4. Replay headless `--full-teardown` encerra com `EXIT_CODE=0`, `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`), `untracked_frees = 0` e captura Tracy sem regressão de frame time.
