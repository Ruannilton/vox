# wasm-ecs-mods — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Contrato ABI, Componentes Nativos `#[repr(C)]` e `.vmod`/`.vpack` V7

- [x] **WEM-01 — Criar crate `crates/vox-mod-abi` (`#![no_std]`) com contrato binário**
  - **Depende de**: —
  - **Escopo**:
    - Adicionar `crates/vox-mod-abi` ao `Cargo.toml` do workspace (`edition = "2024"`).
    - Definir `ABI_VERSION = 1`, `ColumnAccess`, `StageId`, `FrameHeader` (32 B), `BatchHeader`, `CommandOpcode` (`Spawn`, `Despawn`, `Insert`, `Remove`, `EmitMessage`), descritores de reflexão (`ReflectComponentDesc`, `ReflectFieldDesc`, `ReflectFieldKind`) e structs `#[repr(C)]` dos componentes nativos (`Transform`, `Velocity`, `VoxelPosition`, `VoxelBlockId`, `LastSimulatedTick`, `FuelConsumer`, `DepleteToBlock`, `DynamicLightModulator`, `Burning`, `PlayerTag`).
  - **Validação**: `cargo test -p vox-mod-abi` (asserts de tamanho, alinhamento e offsets `#[repr(C)]`).

- [x] **WEM-02 — Alinhar componentes nativos em `ecs.rs` e `stateful_voxel.rs` ao contrato `vox-mod-abi`**
  - **Depende de**: `WEM-01`
  - **Escopo**:
    - `crates/vox-engine/src/ecs.rs` e `crates/vox-engine/src/stateful_voxel.rs`: garantir `#[repr(C)]` e compatibilidade binária exata com `vox-mod-abi` para os componentes expostos (`Transform`, `Velocity`, `VoxelPosition`, `VoxelBlockId`, `LastSimulatedTick`, `FuelConsumer`, `DepleteToBlock`, `DynamicLightModulator`, `Burning`, `PlayerTag`).
  - **Validação**: `cargo test -p vox-engine -- ecs::tests stateful_voxel::tests` (incluindo asserts de `Layout::new::<T>()` == `vox_mod_abi`).

- [x] **WEM-03 — Estender `.vmod` e `.vpack` V7 para módulos ECS WASM**
  - **Depende de**: `WEM-01`
  - **Escopo**:
    - `crates/vox-vpack/src/vmod.rs`, `types.rs`, `format.rs`: adicionar `VmodEntryKind::EcsWasmModule = 13`, `VPCK_VERSION = 7`, `VPACK_SECTION_COUNT = 35`, `VPACK_HEADER_BYTES = 912`, `VpackSectionId::EcsWasmModules = 34` (decodificação retrocompatível V2–V6).
    - `tools/vpack/types.odin`, `vmod_format.odin`, `vpack_format.odin`, `tools/vox_mod/main.odin`, `tools/vox_pack/resolver.odin`, `builder.odin`: empacotar `ecs/*.wasm` preservando ordem topológica de dependências dos mods.
    - `crates/vox-engine/src/voxel_assets.rs`: expor `ecs_wasm_modules: Vec<VpackEcsWasmModule>`.
  - **Validação**: `cargo test -p vox-vpack` (roundtrip V6/V7) e rebuild de `bin/vox-mod.exe`, `bin/vox-pack.exe` e `bin/game.vpack`.

---

## Fase 2 — Proc-Macro + Custom Section `vox_reflect`, SDK Rust Seguro e Header C

- [x] **WEM-04 — Criar crate `crates/vox-mod-macros` com `#[derive(Component)]` e `vox_reflect`**
  - **Depende de**: `WEM-01`
  - **Escopo**:
    - Adicionar `crates/vox-mod-macros` (`proc-macro = true`) ao workspace.
    - Implementar `#[derive(Component)]`: validar `#[repr(C)]` e campos `Pod` em tempo de compilação, emitir aviso para componentes > 128 B, gerar esquema de reflexão estático (nome, tipo primitivo, offset e tamanho) e gravar na WASM Custom Section `"vox_reflect"` (além de expor via `mod_reflect_ptr`/`mod_reflect_len`).
  - **Validação**: `cargo test -p vox-mod-macros` (incluindo `trybuild` ou testes de rejeição para `String`/`Vec`/ausência de `#[repr(C)]`).

- [x] **WEM-05 — Criar crate `crates/vox-mod-sdk` (zero `unsafe` para o modder)**
  - **Depende de**: `WEM-01`, `WEM-04`
  - **Escopo**:
    - Adicionar `crates/vox-mod-sdk` ao workspace.
    - Implementar `SCRATCH_BUF` (16B), `CMD_BUF` (8B) com `flush_commands` automático ao atingir capacidade, `EVENT_BUF`, registro idempotente de componentes/mensagens, `Query<Q, F>` até 16 colunas (`Entity`, `&C`, `&mut C`, `With<C>`, `Without<C>`) com verificação de aliasing, `Commands` (`spawn`, `despawn`, `insert`, `remove`, `EntityTarget::temp`), `Res<Time>`, `Res<WorldInfo>`, `MessageReader<M>`/`MessageWriter<M>`, wrappers da ponte voxel e macro `export_mod!`.
  - **Validação**: `cargo check -p vox-mod-sdk --target wasm32-unknown-unknown`.

- [x] **WEM-06 — Criar header C `sdk/c/vox_ecs_sdk.h`**
  - **Depende de**: `WEM-01`
  - **Escopo**:
    - Criar `sdk/c/vox_ecs_sdk.h` com declarações `import_module("engine")` e helpers inline sobre a mesma ABI C, mantendo `sdk/c/vox_mod_sdk.h` intacto.
  - **Validação**: compilar mod mínimo em C para `wasm32-unknown-unknown` via `clang` sem warnings.

---

## Fase 3 — Runtime Host `wasmtime` + `bevy_ecs 0.20` (SoA, `Commands` e Agendamento Multi-Taxa)

- [x] **WEM-07 — Criar `crates/vox-engine/src/wasm_ecs_runtime.rs` com `ComponentRegistry` e Sandbox**
  - **Depende de**: `WEM-02`, `WEM-03`
  - **Escopo**:
    - Implementar `WasmEcsManager`, `ComponentRegistry` unificado (nativos + dinâmicos via `ComponentDescriptor::new_with_layout` e `StorageType::Table`), validação de `mod_abi_version()` e `Layout` idêntico em colisões de nome.
    - Configurar `wasmtime::Engine` sem WASI, `consume_fuel(true)` (orçamento configurável por tick), `StoreLimits` (16 MiB) e estado `Quarantined` automático em qualquer trap ou *out-of-fuel*.
  - **Validação**: `cargo test -p vox-engine -- wasm_ecs_runtime::tests` (ABI inválida, layout divergente, trap e out-of-fuel).

- [x] **WEM-08 — Implementar execução SoA por lote, `Commands` diferidos e agendamento multi-taxa**
  - **Depende de**: `WEM-05`, `WEM-07`
  - **Escopo**:
    - Implementar empacotamento SoA por tabela/arquétipo com `Local<HostBatchScratch>` (zero alocações no hot path quando `cmd_len == 0`), suporte a ZSTs e filtros `With`/`Without` sem cópia no scratch, e write-back seletivo apenas em colunas `Write` (preservando `ChangeTicks`).
    - Implementar drenagem de `CMD_BUF` e `flush_commands` com `MAX_COMMANDS_PER_TICK`, validação `Entity::try_from_bits` + `world.entities().contains` e `AlignedRawBytes` para `insert_by_id`.
    - Mapear `StageId` para `FixedTickSet::{EveryTick, Fast, Medium, Slow, VerySlow}`, `on_tick_interval(period, phase)` e `post_fixed_schedule`.
  - **Validação**: `cargo test -p vox-engine -- wasm_ecs_runtime::tests` (SoA multi-coluna, aliasing, `Commands`, ZSTs, `AlignedRawBytes` e benchmark < 0,1 ms para 1.000 entidades).

- [x] **WEM-09 — Integrar ciclo de vida no `EngineState` / `EcsWorld` e teardown limpo**
  - **Depende de**: `WEM-08`
  - **Escopo**:
    - Carregar `assets.ecs_wasm_modules` no start-up em `EngineState` / `EcsWorld`, executando `mod_init()` e registrando sistemas antes do primeiro tick, com 1 `Mutex<WasmModInstance>` por mod para paralelismo entre mods distintos.
    - Garantir drop ordenado de `WasmEcsManager` antes de `vox_tracy::tracing_shutdown()` no `--full-teardown`.
  - **Validação**: `cargo test -p vox-engine` e `vox.exe --full-teardown` encerrando com `untracked_frees = 0`.

---

## Fase 4 — Recursos Globais, `Messages<M>`, Ponte Voxel (Regra 12) e Desidratação

- [x] **WEM-10 — Implementar `FrameHeader` e ponte de mensagens em lote (`EVENT_BUF` <-> `Messages<M>`)**
  - **Depende de**: `WEM-08`
  - **Escopo**:
    - Atualizar `FrameHeader` no início de cada tick (`dt`, `fixed_delta_seconds`, `elapsed_seconds`, `tick`, `world_seed`).
    - Ligar `EVENT_BUF` ao sistema `Messages<M>` do `bevy_ecs 0.20`, expondo `WorldLifecycleEvent` (`vox:block_placed`, `vox:block_broken`, `vox:chunk_loaded`, `vox:chunk_unloaded`) e mensagens POD customizadas entre mods.
  - **Validação**: `cargo test -p vox-engine -- wasm_ecs_runtime::tests` (leitura/escrita de mensagens em lote e eventos de bloco).

- [x] **WEM-11 — Implementar ponte voxel (Regra 12) e preservação em `DormantVoxelStore`**
  - **Depende de**: `WEM-09`, `WEM-10`
  - **Escopo**:
    - Expor `voxel_get_block`, `voxel_get_blocks_batch`, `voxel_get_surface_y` (via `MirrorManager`), `resolve_block_id` (`VoxelAssets`), `voxel_get_entity` (`VoxelEntityIndex`) e `voxel_queue_set_block` (drenado para `PendingWorldCommands` -> `voxel_engine.request_voxel_edit`).
    - Estender `DormantVoxelStore` em `crates/vox-engine/src/stateful_voxel.rs` para preservar componentes dinâmicos POD de mods durante `dehydrate_chunk` / `hydrate_chunk`.
  - **Validação**: `cargo test -p vox-engine -- stateful_voxel::tests wasm_ecs_runtime::tests`.

---

## Fase 5 — Reflexão JSON, Cache AOT `.cwasm`, Vox Mod Studio e Validação E2E

- [x] **WEM-12 — Implementar parser estático `vox_reflect` e componentes declarativos em JSON**
  - **Depende de**: `WEM-03`, `WEM-04`
  - **Escopo**:
    - Criar `crates/vox-vpack/src/wasm_reflect.rs` e parser equivalente em `tools/vox_pack` (Odin) para ler a Custom Section `vox_reflect` sem instanciar `wasmtime`.
    - Suportar `"components"` em blocos/prefabs JSON no `vox-pack`, validando e serializando para payload binário `#[repr(C)]`.
  - **Validação**: `cargo test -p vox-vpack` (parse da custom section e serialização JSON -> binário).

- [x] **WEM-13 — Implementar cache AOT `.cwasm` e instrumentação Tracy**
  - **Depende de**: `WEM-09`
  - **Escopo**:
    - Criar `crates/vox-engine/src/wasm_aot_cache.rs` compartilhável entre `wasm_ecs_runtime.rs` e `wasm_runtime.rs` em `bin/cache/wasm/` (chave com hash do `.wasm` + compatibilidade `wasmtime`, validação de integridade e fallback seguro para Cranelift).
    - Instrumentar zones Tracy (`wasm_ecs_init`, `wasm_ecs_aot_load`, `wasm_ecs_pack_soa`, `wasm_ecs_run_system`, `wasm_ecs_writeback`, `wasm_ecs_drain_cmds`).
  - **Validação**: `cargo test -p vox-engine --features tracy` e medição de carga AOT < 5 ms por módulo.

- [x] **WEM-14 — Integrar no `vox-mod-studio`, adicionar mods de referência e validar E2E**
  - **Depende de**: `WEM-06`, `WEM-11`, `WEM-12`, `WEM-13`
  - **Escopo**:
    - `tools/vox-mod-studio`: compilar projetos Cargo de mods ECS com `vox-mod-sdk`, inspecionar exports/reflexão e renderizar inspetor dinâmico de componentes (seguindo `tools/vox-mod-studio/AGENTS.md`).
    - Adicionar mod de referência em Rust (`vox-mod-sdk`) e mod mínimo em C (`vox_ecs_sdk.h`) nos testes.
    - Executar `cargo test --workspace`, `cargo test --workspace --features tracy`, replay `--full-teardown` (`0 VUIDs`, `untracked_frees = 0`), captura Tracy comparativa e atualizar `00-especificacao-raiz.md`, `backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: todos os testes verdes, `0 VUIDs`, `untracked_frees = 0`, relatório Tracy sem regressão e documentação atualizada.
