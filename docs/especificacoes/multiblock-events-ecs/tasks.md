# multiblock-events-ecs — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Contrato ABI, SDK e Mensagens de Estrutura

- [x] **MBE-01 — Estender `vox-mod-abi`, `vox-mod-sdk` e `vox_ecs_sdk.h` com mensagens de estrutura e `resolve_structure_id`**
  - **Depende de**: —
  - **Escopo**:
    - `crates/vox-mod-abi/src/lib.rs`: adicionar `INVALID_STRUCTURE_ID`, `MESSAGE_STRUCTURE_SPAWNED`, `MESSAGE_STRUCTURE_UNLOADED`, `MESSAGE_STRUCTURE_VOXEL_BROKEN`, `MESSAGE_STRUCTURE_VOXEL_REPLACED`, `StructureLifecycleMessage` (32 B) e `StructureVoxelEventMessage` (48 B) com asserts de tamanho e alinhamento `#[repr(C)]`.
    - `crates/vox-mod-sdk/src/lib.rs`: adicionar `StructureSpawnedMessage`, `StructureUnloadedMessage`, `StructureVoxelBrokenMessage`, `StructureVoxelReplacedMessage` (`impl ModMessage`), import `"engine"::"resolve_structure_id"` e `voxel::resolve_structure(name: &str) -> Option<u32>`.
    - `sdk/c/vox_ecs_sdk.h`: adicionar structs `VoxStructureLifecycleMessage`, `VoxStructureVoxelEventMessage`, constante `VOX_INVALID_STRUCTURE_ID` e import `vox_resolve_structure_id`.
  - **Validação**: `cargo test -p vox-mod-abi -p vox-mod-sdk` e `cargo check -p vox-mod-sdk --target wasm32-unknown-unknown`.

- [x] **MBE-02 — Registrar mensagens de estrutura em `DynamicMessageBus` e `StructureNameLookup` no host ECS**
  - **Depende de**: `MBE-01`
  - **Escopo**:
    - `crates/vox-engine/src/wasm_ecs_runtime.rs`: registrar as 4 mensagens `vox:structure_*` em `DynamicMessageBus::default()`, adicionar `StructureNameLookup(pub Arc<HashMap<String, u32>>)` em `WasmEcsHostState` e expor `resolve_structure_id` no `Linker`.
    - `crates/vox-engine/src/ecs.rs`: popular `StructureNameLookup` a partir de `assets.structure_names` em `EcsWorld::load_wasm_mods` e removê-lo em `shutdown_wasm_mods`.
  - **Validação**: `cargo test -p vox-engine -- wasm_ecs_runtime::tests`.

---

## Fase 2 — Ponte `MultiblockRegistry` → `EcsWorld` e Limpeza do Runtime Legado

- [x] **MBE-03 — Emitir `WorldLifecycleEvent::Structure*` a partir do `MultiblockRegistry`**
  - **Depende de**: `MBE-02`
  - **Escopo**:
    - `crates/vox-engine/src/voxel_engine.rs`: estender `WorldLifecycleEvent` com `StructureSpawned`, `StructureUnloaded`, `StructureVoxelBroken` e `StructureVoxelReplaced`.
    - `crates/vox-engine/src/voxel_multiblock.rs` e `voxel_worker.rs`: quando uma instância com `event_mask != 0` é spawnada, descarregada ou sofre edição externa em `voxel_to_mb`, emitir os respectivos `WorldLifecycleEvent::Structure*` para `shared.lifecycle_events`.
  - **Validação**: `cargo test -p vox-engine -- voxel_multiblock::tests`.

- [x] **MBE-04 — Drenar `WorldLifecycleEvent::Structure*` para `DynamicMessageBus` em `EcsWorld::step_and_update`**
  - **Depende de**: `MBE-03`
  - **Escopo**:
    - `crates/vox-engine/src/ecs.rs`: no loop de drenagem de `lifecycle_events`, empacotar `StructureLifecycleMessage` e `StructureVoxelEventMessage` e publicar no `DynamicMessageBus`.
  - **Validação**: `cargo test -p vox-engine -- ecs::tests wasm_ecs_runtime::tests`.

- [x] **MBE-05 — Remover execução de `mod_on_event`, `mod_on_unload` e `schedule_tick` do runtime legado `"env"`**
  - **Depende de**: `MBE-04`
  - **Escopo**:
    - `crates/vox-engine/src/wasm_runtime.rs`, `sdk/rust/vox_mod_sdk.rs`, `sdk/c/vox_mod_sdk.h`: manter apenas `mod_on_generate` e imports de geração (`host_palette_block`, `host_block_id`, `host_param`, `host_emit_voxel`, `host_emit_voxels_batch`, `host_log`).
    - `crates/vox-engine/src/voxel_multiblock.rs` e `voxel_engine.rs`: remover `event_queue`, `tick_heap`, `schedule_tick` e despacho de `invoke_event`/`invoke_unload` na worker, preservando `voxel_to_mb` e `mod_on_generate`.
  - **Validação**: `cargo test -p vox-engine`.

---

## Fase 3 — Migração do `core:cacto` para ECS e Simulador do Vox Mod Studio

- [x] **MBE-06 — Migrar comportamento do cacto para `mods/core/ecs/cacto.rs` e recompilar `core.vmod` / `game.vpack`**
  - **Depende de**: `MBE-04`
  - **Escopo**:
    - Criar `mods/core/ecs/cacto.rs` escutando `StructureVoxelBrokenMessage` (ou `BlockBrokenMessage`) para quebrar blocos de cacto acima com `voxel::get_block` e `commands.queue_set_block`.
    - Compilar para `mods/core/ecs/cacto.wasm`, atualizar `mods/core/structures/cacto.json`, remover `mods/core/scripts/cacto.rs` e `cacto.wasm`, e regerar `bin/mods/core.vmod` + `bin/game.vpack`.
  - **Validação**: `cargo test -p vox-engine -- core_cacto_ecs` + `.\bin\vox-mod.exe --inspect .\bin\mods\core.vmod`.

- [x] **MBE-07 — Adaptar `wasm_simulator.rs` e `wasm_compiler.rs` no Vox Mod Studio para eventos via ECS**
  - **Depende de**: `MBE-05`, `MBE-06`
  - **Escopo**:
    - `tools/vox-mod-studio/src/wasm_simulator.rs`: manter `run_generate` (`"env"`) para geração procedural e executar simulação de eventos/ticks de estrutura via mini-runtime ECS (`"engine"`).
    - `tools/vox-mod-studio/src/wasm_compiler.rs`: atualizar `starter_template` de estrutura para focar apenas em `mod_on_generate` e orientar eventos para `ecs/*.rs`.
  - **Validação**: `cargo test -p vox-mod-studio -- wasm_simulator::tests wasm_compiler::tests`.

- [x] **MBE-08 — Atualizar UI da aba Estruturas no Vox Mod Studio (`structures_tab.rs`, `app_shell.rs`)**
  - **Depende de**: `MBE-07`
  - **Escopo**:
    - `tools/vox-mod-studio/src/ui/app_shell.rs` e `structures_tab.rs` (seguindo `tools/vox-mod-studio/AGENTS.md`): conectar botões de simulação (`on_spawn`, `on_broken`, `on_tick`, Gameplay) ao novo simulador ECS e permitir associar/abrir o módulo ECS correspondente.
  - **Validação**: `cargo test -p vox-mod-studio` e `cargo build -p vox-mod-studio`.

---

## Fase 4 — Documentação do SDK, Replay `--full-teardown` e Consolidação

- [x] **MBE-09 — Atualizar `docs/sdk/index.html` refletindo o modelo unificado (Geração vs Gameplay ECS)**
  - **Depende de**: `MBE-08`
  - **Escopo**:
    - `docs/sdk/index.html`: atualizar a seção `#estruturas` para cobrir apenas `mod_on_generate`, documentar `Structure*Message` e `voxel::resolve_structure` na seção `#ecs`, e atualizar o exemplo do cacto para `ecs/cacto.rs`.
  - **Validação**: `cargo test -p vox-mod-studio -- docs_launcher::tests`.

- [ ] **MBE-10 — Validar suíte completa, replay `--full-teardown`, captura Tracy e atualizar docs do projeto**
  - **Depende de**: `MBE-09`
  - **Escopo**:
    - Rodar `cargo test --workspace -- --test-threads=1` e `cargo test --workspace --features tracy -- --test-threads=1`.
    - Rodar replay headless `--exit-after-replay --full-teardown` (`0 VUIDs`, `untracked_frees ram=0 vram=0 vram_blocks=0`) e captura Tracy comparando frame time.
    - Atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: `EXIT_CODE=0`, `0 VUIDs`, `untracked_frees = 0` e suítes verdes.
