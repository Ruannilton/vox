# stateful-voxels-ecs — Plano

## 1. Objetivo

Introduzir voxels stateful esparsos no `bevy_ecs 0.20` com loop fixo de 60 TPS e agendamento multi-taxa por `SystemSet`s e `run_if`, usando a tocha com combustível como primeiro caso real: modulação contínua da luz dinâmica conforme o combustível restante, troca automática para `core:tocha_apagada` ao zerar e cache leve com catch-up analítico no unload/reload de chunks na mesma sessão, configurável via `.vmod`/`.vpack` V6 e `vox-mod-studio`.

## 2. Escopo

- Schema de comportamento de blocos (`fuel`) no `.vmod`, extensão backward-compatible `.vpack` V6 (seção `BlockBehaviors = 33`), `tools/vox_pack`, `crates/vox-vpack`, bloco `core:tocha_apagada` e editor no `tools/vox-mod-studio`.
- Relógio fixo `SimulationClock` (60 TPS), `FixedTickSet` (`EveryTick = 1`, `Fast = 3`, `Medium = 10`, `Slow = 30`, `VerySlow = 60`) e helper genérico `on_tick_interval(period, phase)` no `fixed_schedule` de `EcsWorld`.
- Voxels stateful como entidades esparsas (`VoxelPosition`, `VoxelChunk`, `VoxelBlockId`, `LastSimulatedTick`, `FuelConsumer`, `DepleteToBlock`, `DynamicLightModulator`, `Burning`), índice `VoxelEntityIndex` mantido por Observers (`On<Add, VoxelPosition>`, `On<Remove, VoxelPosition>`) e `DormantVoxelStore` com catch-up analítico `(current_tick - last_tick) * burn_rate_per_tick`.
- Fila de eventos de ciclo de vida da worker thread (`VoxelEdited`, `ChunkLoaded`, `ChunkUnloaded`) → `EcsWorld` preservando a Regra 12.
- Iluminação híbrida: `BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER = 1 << 3` pula emissão estática em `entity_light.slang` (`light_collect_chunks`), enquanto `EcsWorld` submete `LightInstance`s modulados por `remaining / capacity` via `VoxelEntityLight::submit_entity` (até `MAX_DYNAMIC_ENTITY_LIGHTS`) e troca para `depleted_block_id` ao zerar.

### Não escopo

- Persistência em disco entre sessões (save/load de mundo — `LastSimulatedTick` e `DormantVoxelStore` já deixam o formato pronto para integração futura).
- Mecânica de reacender tocha apagada ou inventário de itens.
- Time-slicing por bucket de entidades (`TickBucket`) — reservado para escala acima de milhares de instâncias simultâneas.
- Outros comportamentos stateful além de combustível (ex.: crescimento de plantas, decaimento, fornalha) — a arquitetura composicional permite plugá-los sem refatoração.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `.vpack` / `.vmod`: `crates/vox-vpack/src/types.rs`, `crates/vox-vpack/src/format.rs`, `tools/vpack/vpack_format.odin`, `tools/vox_pack/builder.odin`, `tools/vox_pack/resolver.odin`.
  - Conteúdo `core`: `mods/core/blocks/tocha.json`, `mods/core/blocks/tocha_apagada.json` (novo), `mods/core/mod.json`.
  - Editor de mods: `tools/vox-mod-studio/src/model.rs`, `tools/vox-mod-studio/src/io.rs`, `tools/vox-mod-studio/src/ui/blocks_tab.rs`.
  - Engine ECS & Worker: `crates/vox-engine/src/tick_schedule.rs` (novo), `crates/vox-engine/src/stateful_voxel.rs` (novo), `crates/vox-engine/src/ecs.rs`, `crates/vox-engine/src/lib.rs`, `crates/vox-engine/src/voxel_assets.rs`, `crates/vox-engine/src/voxel_types.rs`, `crates/vox-engine/src/voxel_edit.rs`, `crates/vox-engine/src/voxel_engine.rs`, `crates/vox-engine/src/voxel_worker.rs`, `crates/vox-engine/src/voxel_light.rs`, `crates/vox-engine/src/render_graph_bridge.rs`.
  - Shaders & Simulador: `src/assets/shaders/lib/constants.slang`, `src/assets/shaders/entity_light.slang`, `tools/sim/entity_light_sim.py`.

- **Estruturas, componentes e interfaces**:
  - Flag de bloco (Rust, Odin e Slang): `BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER: u32 = 1 << 3`.
  - `.vpack` V6 (`VPCK_VERSION = 6`, `VPACK_SECTION_COUNT = 34`, `VPACK_HEADER_BYTES = 896`, seção `BlockBehaviors = 33`, decodificação backward-compatible com V2–V5):
    - `#[repr(C)] pub struct BlockBehaviorDefinition` (32 bytes, `Pod`/`Zeroable`, 1:1 com `block_count`):
      - `flags: u32` (`bit 0 = BLOCK_BEHAVIOR_FLAG_FUEL_CONSUMER`, `bit 1 = BLOCK_BEHAVIOR_FLAG_MODULATE_LIGHT`)
      - `fuel_capacity: f32`
      - `fuel_burn_rate_per_tick: f32`
      - `depleted_block_id: u32` (`u32::MAX` mantém o mesmo bloco; `0` = ar)
      - `tick_period: u32` (`0` = usa padrão do sistema)
      - `min_light_scale: f32`
      - `low_fuel_threshold: f32`
      - `reserved: u32`
  - Schema JSON opcional `"fuel"` em `mods/<mod>/blocks/<bloco>.json`:
    - `{ "capacity": f32, "burn_rate_per_tick": f32, "depleted_block": "mod:bloco", "modulate_light": bool, "low_fuel_threshold": f32, "min_light_scale": f32, "tick_period": u32 }`.
  - Agendamento 60 TPS (`tick_schedule.rs`):
    - `#[derive(Resource)] pub struct SimulationClock { pub tick: u64, pub fixed_delta_seconds: f32 }`.
    - `#[derive(SystemSet)] pub enum FixedTickSet { EveryTick, Fast, Medium, Slow, VerySlow }` (períodos 1, 3, 10, 30, 60; fases escalonadas `0, 1, 2, 0, 15`).
    - `pub fn on_tick_interval(period: u64, phase: u64) -> impl FnMut(Res<SimulationClock>) -> bool`.
  - Componentes ECS (`stateful_voxel.rs`):
    - `VoxelPosition(pub [i32; 3])`, `VoxelChunk(pub ChunkCoordinate)`, `VoxelBlockId(pub u32)`, `LastSimulatedTick(pub u64)`.
    - `FuelConsumer { pub remaining: f32, pub capacity: f32, pub burn_rate_per_tick: f32 }`, `DepleteToBlock(pub u32)`.
    - `DynamicLightModulator { pub emitter_def_index: u32, pub low_fuel_threshold: f32, pub min_light_scale: f32 }`, `Burning` (marker).
  - Resources ECS (`stateful_voxel.rs`):
    - `VoxelEntityIndex` (`by_voxel: HashMap<[i32; 3], Entity>`, `by_chunk: HashMap<ChunkCoordinate, Vec<Entity>>`), sincronizado por Observers `On<Add, VoxelPosition>` e `On<Remove, VoxelPosition>`.
    - `DormantVoxelStore` (`chunks: HashMap<ChunkCoordinate, Vec<DormantVoxelRecord>>`) com desidratação no unload e hidratação com catch-up analítico no reload.
  - Fronteira worker → ECS:
    - `WorldLifecycleEvent` (`VoxelEdited { world_voxel, old_block_id, new_block_id }`, `ChunkLoaded { coordinate }`, `ChunkUnloaded { coordinate }`) em fila compartilhada `Mutex<VecDeque<WorldLifecycleEvent>>` drenada uma vez por frame no início de `EcsWorld::step_and_update`.

- **Invariantes e limites**:
  - Ownership exclusivo do mundo na `voxel_worker` (Regra 12); `EcsWorld` só muta voxels via `PendingWorldCommands` → `request_voxel_edit`.
  - `MAX_DYNAMIC_ENTITY_LIGHTS = 1024`: reservar slot para a lanterna do jogador quando ativa e priorizar voxels emissores por distância quadrada até a câmera.
  - `stable_id` determinístico por `world_voxel` (disjunto de `1` da lanterna do jogador e sem colisão com emissores estáticos) para estabilidade temporal do ReSTIR DI.
  - Independência de taxa: consumo sempre calculado por `(clock.tick - last_simulated_tick.0) as f32 * burn_rate_per_tick`.
  - Zero double-lighting: blocos com `BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER` são ignorados por `light_collect_chunks`.
  - Paridade Tracy: instrumentar zonas CPU (`ecs_fixed_tick`, `ecs_stateful_sync`, `ecs_fuel_tick`, `ecs_dynamic_lights`) e manter `untracked_frees = 0`.

## 4. Fases

- **Fase 1 — Schema `.vmod`/`.vpack` V6, `core:tocha_apagada` e `vox-mod-studio` (`SVX-01`..`SVX-03`)**: formato binário V6 backward-compatible, bloco `tocha_apagada`, dados de combustível em `tocha.json` e suporte completo no `vox-mod-studio`. Gate: `cargo test -p vox-vpack` e `cargo test -p vox-mod-studio` verdes + `bin/game.vpack` gerado.
- **Fase 2 — Relógio 60 TPS e Agendamento Multi-Taxa (`SVX-04`)**: `SimulationClock`, `FixedTickSet` e `on_tick_interval` integrados ao `fixed_schedule`. Gate: testes unitários de cadência, fase e catch-up.
- **Fase 3 — Voxels Stateful Esparsos, Fronteira Worker e Catch-up (`SVX-05`..`SVX-07`)**: componentes/Observers, fila `WorldLifecycleEvent`, `DormantVoxelStore` e `fuel_consumption_system` em `FixedTickSet::Slow`. Gate: testes unitários de ciclo de vida, consumo, troca de bloco e unload/reload.
- **Fase 4 — Iluminação Híbrida Modulada por Combustível (`SVX-08`..`SVX-09`)**: skip estático em `entity_light.slang` + extração/submissão dinâmica modulada em `EcsWorld` → `VoxelEntityLight`. Gate: `spirv-val --target-env vulkan1.4`, `entity_light_sim.py` e testes Rust verdes.
- **Fase 5 — Validação Integrada, Captura Tracy e Documentação (`SVX-10`)**: `cargo test --workspace` (com e sem `--features tracy`), replay `--full-teardown` (`0 VUIDs`, `untracked_frees = 0`), captura Tracy comparativa e atualização da documentação raiz.

## 5. Critérios de Aceite

1. `cargo test --workspace` e `cargo test --workspace --features tracy` verdes com 0 warnings.
2. `entity_light.spv` compilado com `-O3` (0 warnings) e validado com `spirv-val --target-env vulkan1.4`; `entity_light_sim.py` aprovado.
3. Replay headless `--full-teardown` encerrando com `EXIT_CODE=0`, `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` em todos os pools.
4. Captura Tracy em `bin/debug/<version>/tracy/` sem regressão de frame time frente à versão anterior.
