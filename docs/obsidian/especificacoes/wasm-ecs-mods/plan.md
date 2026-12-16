# wasm-ecs-mods — Plano

## 1. Objetivo

Permitir que arquivos `.vmod` empacotados em `.vpack` injetem componentes POD (`#[repr(C)]`) e sistemas dinâmicos no runtime `bevy_ecs 0.20` via WebAssembly (`wasmtime 51.0`) usando um SDK Rust seguro (`vox-mod-sdk` + `vox-mod-macros`) e ABI C (`sdk/c/vox_ecs_sdk.h`), com processamento em lotes SoA, comandos diferidos, agendamento multi-taxa 60 TPS (`FixedTickSet`), ponte voxel compatível com a Regra 12, reflexão estática via custom section `vox_reflect` e cache AOT `.cwasm`.

## 2. Escopo

- **Crates de ABI e SDK**: `crates/vox-mod-abi` (`#![no_std]`), `crates/vox-mod-sdk` (zero `unsafe` para o modder), `crates/vox-mod-macros` (`#[derive(Component)]` com validação `#[repr(C)]` + `Pod` + reflexão estática) e header C `sdk/c/vox_ecs_sdk.h`.
- **Pipeline `.vmod`/`.vpack` V7**: separação explícita de módulos ECS (`VmodEntryKind::EcsWasmModule = 13`, `ecs/*.wasm` ou campo `"ecs_modules"` no `mod.json`) em relação aos scripts de estrutura existentes (`WasmModule = 9` / `WasmModules = 27`), seção `.vpack` V7 `EcsWasmModules = 34` (retrocompatível V2–V6) preservando ordem topológica de dependências em `tools/vox_pack` (Odin) e leitura estática da WASM Custom Section `vox_reflect` (sem linkar `wasmtime` no empacotador Odin).
- **Componentes nativos compartilhados (`#[repr(C)]`)**: alinhamento ABI entre `vox-mod-abi` e os componentes reais da engine (`Transform`, `Velocity`, `VoxelPosition`, `VoxelBlockId`, `LastSimulatedTick`, `FuelConsumer`, `DepleteToBlock`, `DynamicLightModulator`, `Burning`, `PlayerTag`) — interoperando diretamente com `stateful-voxels-ecs`.
- **Runtime Host `wasm_ecs_runtime.rs`**: `ComponentRegistry` unificado (`StorageType::Table`, `ComponentDescriptor::new_with_layout`), empacotamento SoA (`SCRATCH_BUF` 16B) com colunas `Read`/`Write`/`With`/`Without` (ZSTs e filtros com 0 bytes no scratch), `Commands` diferidos (`CMD_BUF` 8B + `flush_commands` + `AlignedRawBytes` + validação `Entity::try_from_bits`), quarentena automática (`Quarantined`) em trap/out-of-fuel, limites de memória (`StoreLimits` 16 MiB) e teto de comandos por tick.
- **Agendamento multi-taxa 60 TPS e Mensagens (`bevy_ecs 0.20`)**: injeção de sistemas nos schedules reais (`FixedTickSet::{EveryTick, Fast, Medium, Slow, VerySlow}`, `on_tick_interval(period, phase)` e `post_fixed_schedule`), `FrameHeader` (`Res<Time>`, `Res<WorldInfo>`) e ponte em lote (`EVENT_BUF`) ligada a `Messages<M>` do `bevy_ecs 0.20` (expondo `WorldLifecycleEvent` como `vox:block_placed`, `vox:block_broken`, `vox:chunk_loaded`, `vox:chunk_unloaded` + mensagens customizadas POD).
- **Ponte Voxel (Regra 12) e Desidratação**: consultas read-only ao `MirrorManager` (`voxel_get_block`, `voxel_get_blocks_batch`, `voxel_get_surface_y`), resolução de IDs (`resolve_block_id`, `voxel_get_entity` via `VoxelEntityIndex`), mutações enfileiradas para `PendingWorldCommands` -> `request_voxel_edit`, e preservação de componentes dinâmicos de mods em `DormantVoxelStore` no unload/reload de chunks.
- **Cache AOT `.cwasm`, Reflexão em JSON/Mod Studio e Observabilidade**: cache AOT em `bin/cache/wasm/` (compartilhável com `wasm_runtime.rs`), suporte a `"components"` em blocos/prefabs JSON, compilação/inspeção de módulos ECS no `tools/vox-mod-studio` (seguindo `tools/vox-mod-studio/AGENTS.md`) e zones Tracy + paridade `--full-teardown` (`untracked_frees = 0`).

### Não escopo

- Hot-reload de lógica WASM com migração de estado em memória durante sessão ativa (`BLK-17`).
- Acesso de módulos WASM a ponteiros Vulkan, buffers GPU ou shaders (extensões GPU permanecem no pipeline Slang `worldgen-slang-mods`).
- Tipos com alocação dinâmica na heap (`String`, `Vec`, `HashMap`) dentro de componentes ECS registrados por mods.
- Persistência em disco entre sessões (`BLK-22`) — `DormantVoxelStore` mantém dados em memória na sessão e já preserva bytes brutos prontos para serialização futura.
- Substituição ou quebra do runtime existente de scripts de estrutura (`crates/vox-engine/src/wasm_runtime.rs`, `sdk/c/vox_mod_sdk.h`, `sdk/rust/vox_mod_sdk.rs`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - Novas crates workspace (edition 2024): `crates/vox-mod-abi/`, `crates/vox-mod-sdk/`, `crates/vox-mod-macros/`.
  - SDK C: `sdk/c/vox_ecs_sdk.h` (coexistindo com `sdk/c/vox_mod_sdk.h`).
  - `.vmod` / `.vpack` V7: `crates/vox-vpack/src/vmod.rs`, `crates/vox-vpack/src/types.rs`, `crates/vox-vpack/src/format.rs`, `crates/vox-vpack/src/wasm_reflect.rs` (novo), `tools/vpack/types.odin`, `tools/vpack/vmod_format.odin`, `tools/vpack/vpack_format.odin`, `tools/vox_mod/main.odin`, `tools/vox_pack/resolver.odin`, `tools/vox_pack/builder.odin`.
  - Engine ECS & WASM: `crates/vox-engine/src/wasm_ecs_runtime.rs` (novo), `crates/vox-engine/src/wasm_aot_cache.rs` (novo), `crates/vox-engine/src/wasm_runtime.rs` (compartilha `Engine`/cache AOT), `crates/vox-engine/src/ecs.rs`, `crates/vox-engine/src/stateful_voxel.rs`, `crates/vox-engine/src/voxel_assets.rs`, `crates/vox-engine/src/lib.rs`, `crates/vox-app/src/voxapp/engine_state.rs`, `crates/vox-app/src/voxapp.rs`.
  - Mod Studio: `tools/vox-mod-studio/src/model.rs`, `tools/vox-mod-studio/src/io.rs`, `tools/vox-mod-studio/src/wasm_compiler.rs`, `tools/vox-mod-studio/src/ui/scripts_tab.rs`, `tools/vox-mod-studio/src/ui/blocks_tab.rs`.
- **Estruturas, componentes e interfaces**:
  - `ABI_VERSION: u32 = 1`; import module `"engine"` (distinto de `"env"` dos scripts de estrutura).
  - Exports obrigatórios do módulo ECS: `memory`, `mod_abi_version() -> u32`, `mod_scratch_ptr/cap() -> u32`, `mod_cmd_ptr/cap() -> u32`, `mod_event_ptr/cap() -> u32`, `mod_frame_ptr() -> u32`, `mod_init()`, `mod_run_system(system_id: u32, batch_ptr: u32) -> u32`; opcionais: `mod_reflect_ptr/len() -> u32` + WASM Custom Section `"vox_reflect"`.
  - Imports `"engine"`:
    - Start-up: `register_component(name_ptr, name_len, size, align) -> u32`, `register_system(system_id, stage_id, tick_period, tick_phase, wants_entity, cols_ptr, cols_len, msg_reads_ptr, msg_reads_len)`, `register_message(name_ptr, name_len, size, align) -> u32`, `resolve_block_id(name_ptr, name_len) -> u32`.
    - Runtime: `flush_commands(cmd_len: u32) -> u32`, `voxel_get_block(x, y, z) -> u32`, `voxel_get_blocks_batch(coords_ptr, out_ids_ptr, count) -> u32`, `voxel_get_surface_y(x, z, y_from) -> i32`, `voxel_get_entity(x, y, z) -> u64`, `voxel_queue_set_block(x, y, z, block_id) -> u32`, `log_message(level, msg_ptr, msg_len)`.
  - `ColumnAccess`: `component_handle: u32`, `mode: u32` (`0 = Read`, `1 = Write`, `2 = With`, `3 = Without`).
  - `StageId`: `0 = FixedEveryTick`, `1 = FixedFast`, `2 = FixedMedium`, `3 = FixedSlow`, `4 = FixedVerySlow`, `5 = FixedCustomInterval`, `6 = PostFixed`.
  - `FrameHeader` (`#[repr(C)]`, 32 bytes): `dt: f32`, `fixed_delta_seconds: f32`, `elapsed_seconds: f64`, `tick: u64`, `world_seed: u64`.
  - `BatchHeader` (`#[repr(C)]`): `entity_count: u32`, `column_count: u32`, `entities_offset: u32`, `event_bytes_len: u32`, seguido de descritores de offset por coluna alinhados a 16 bytes.
  - Componentes nativos expostos (`#[repr(C)]` compartilhados via `vox-mod-abi`): `vox:transform`, `vox:velocity`, `vox:voxel_position`, `vox:voxel_block_id`, `vox:last_simulated_tick`, `vox:fuel_consumer`, `vox:deplete_to_block`, `vox:dynamic_light_modulator`, `vox:burning`, `vox:player_tag`.
  - `.vmod` / `.vpack` V7: `VmodEntryKind::EcsWasmModule = 13`; `VPCK_VERSION = 7`, `VPACK_SECTION_COUNT = 35`, `VPACK_HEADER_BYTES = 912`, `VpackSectionId::EcsWasmModules = 34` (armazenando `(mod_id, module_name, wasm_bytes)` em ordem topológica de dependências) e payload binário validado contra `vox_reflect` para componentes declarativos em blocos/prefabs.
- **Invariantes e limites**:
  - Regra 12 (ownership exclusivo do mundo na `voxel_worker`): `voxel_queue_set_block` acumula em buffer do host e drena via `PendingWorldCommands` -> `voxel_engine.request_voxel_edit`; leituras usam `MirrorHandle` read-only com lock curto (preferindo `voxel_get_blocks_batch`).
  - Zero WASI; `consume_fuel(true)` com orçamento configurável (padrão `1_000_000` fuel/tick por sistema); `StoreLimits` 16 MiB; `MAX_COMMANDS_PER_TICK = 4_096`; `MAX_VOXEL_MUTATIONS_PER_TICK = 1_024`; `MAX_BATCH_VOXEL_READS = 1_024`; quarentena (`Quarantined`) em qualquer trap/out-of-fuel sem corromper o `World`.
  - Zero alocações no hot path quando `cmd_len == 0` (buffers `Local<HostBatchScratch>` reutilizados por sistema).
  - Atualização seletiva apenas de colunas `Write` (preserva `ChangeTicks` do `bevy_ecs`).
  - Validação estrita de `Entity::try_from_bits` + `world.entities().contains` e `AlignedRawBytes` para `insert_by_id` (zero UB).
  - Paralelismo entre mods independentes (1 `Mutex<WasmModInstance>` por mod; sistemas de mods distintos executam em paralelo no `Schedule`).
  - Cache AOT `.cwasm` em `bin/cache/wasm/` com chave incluindo hash do `.wasm` + `wasmtime` compatibility hash + validação de integridade antes de `Module::deserialize` (fallback seguro para compilação Cranelift).
  - Paridade Tracy (Regra 14): zones `wasm_ecs_init`, `wasm_ecs_aot_load`, `wasm_ecs_pack_soa`, `wasm_ecs_run_system`, `wasm_ecs_writeback`, `wasm_ecs_drain_cmds`, e drop ordenado de `WasmEcsManager` antes de `vox_tracy::tracing_shutdown()` no `--full-teardown` (`untracked_frees = 0`).

## 4. Fases

- **Fase 1 — Contrato ABI, Componentes Nativos `#[repr(C)]` e `.vmod`/`.vpack` V7 (`WEM-01`..`WEM-03`)**: crate `vox-mod-abi`, alinhamento dos componentes nativos em `ecs.rs`/`stateful_voxel.rs` e extensão retrocompatível `.vmod`/`.vpack` V7. Gate: `cargo test -p vox-mod-abi -p vox-vpack` verdes.
- **Fase 2 — Proc-Macro + Custom Section `vox_reflect`, SDK Rust Seguro e Header C (`WEM-04`..`WEM-06`)**: `vox-mod-macros`, `vox-mod-sdk` e `sdk/c/vox_ecs_sdk.h`. Gate: compilação `wasm32-unknown-unknown` de mod de referência Rust e C sem `unsafe` no código do modder.
- **Fase 3 — Runtime Host `wasmtime` + `bevy_ecs 0.20` (`WEM-07`..`WEM-09`)**: `ComponentRegistry`, sandbox/quarentena, execução SoA por lote, `Commands` diferidos, agendamento em `FixedTickSet`/`post_fixed_schedule` e ciclo de vida no `EngineState`/`EcsWorld`. Gate: `cargo test -p vox-engine -- wasm_ecs_runtime::tests` verdes.
- **Fase 4 — Recursos Globais, `Messages<M>`, Ponte Voxel (Regra 12) e Desidratação (`WEM-10`..`WEM-11`)**: `FrameHeader`, `EVENT_BUF` <-> `Messages<M>`, ponte `MirrorHandle`/`PendingWorldCommands`/`VoxelEntityIndex` e preservação em `DormantVoxelStore`. Gate: testes de eventos, ponte voxel e unload/reload de chunks verdes.
- **Fase 5 — Reflexão JSON, Cache AOT `.cwasm`, Vox Mod Studio e Validação E2E (`WEM-12`..`WEM-14`)**: parser `vox_reflect` (Rust + Odin), cache `.cwasm`, integração no `vox-mod-studio`, replay `--full-teardown` (`0 VUIDs`, `untracked_frees = 0`), captura Tracy e atualização da documentação raiz.

## 5. Critérios de Aceite

1. `cargo test --workspace` e `cargo test --workspace --features tracy` verdes com 0 warnings (incluindo mod de referência Rust via `vox-mod-sdk`, mod mínimo em C via `vox_ecs_sdk.h`, testes de trap/out-of-fuel/quarentena, aliasing, `AlignedRawBytes`, desidratação e roundtrip `.vpack` V6/V7).
2. Benchmark/teste de desempenho validando overhead de empacotamento + travessia < 0,1 ms para 1.000 entidades (componentes ≤ 32 B) e carga AOT `.cwasm` < 5 ms por módulo.
3. Replay headless `--full-teardown` encerrando com `EXIT_CODE=0`, `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` em todos os pools (`RAM`, `VRAM`, `VRAM_Blocks`).
4. Captura Tracy em `bin/debug/<version>/tracy/` sem regressão de frame time frente à versão anterior e com zones `wasm_ecs_*` visíveis.
