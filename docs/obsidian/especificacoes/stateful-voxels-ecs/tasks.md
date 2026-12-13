# stateful-voxels-ecs — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Schema `.vmod`/`.vpack` V6, `core:tocha_apagada` e `vox-mod-studio`

- [x] **SVX-01 — Estender `.vpack` para V6 com `BlockBehaviorDefinition` e flag de emissor dinâmico**
  - **Depende de**: —
  - **Escopo**:
    - `crates/vox-vpack/src/types.rs` e `crates/vox-vpack/src/format.rs`: adicionar `BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER = 1 << 3`, `BLOCK_BEHAVIOR_FLAG_FUEL_CONSUMER`, `BLOCK_BEHAVIOR_FLAG_MODULATE_LIGHT`, `BlockBehaviorDefinition` (32 bytes, `Pod`/`Zeroable`), `VpackSectionId::BlockBehaviors = 33`, `VPCK_VERSION = 6`, `VPACK_SECTION_COUNT = 34`, `VPACK_HEADER_BYTES = 896`, mantendo decodificação backward-compatible de V2–V5.
    - `tools/vpack/vpack_format.odin`, `tools/vox_pack/builder.odin`, `tools/vox_pack/resolver.odin`: parsear objeto opcional `"fuel"` no JSON de bloco, resolver `depleted_block` para `block_id`, marcar `BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER` quando `modulate_light == true` e bloco tiver `light`, e serializar a seção `BLOCK_BEHAVIORS` em V6.
    - `crates/vox-engine/src/voxel_assets.rs` e `crates/vox-engine/src/voxel_types.rs`: expor `block_behaviors: Vec<BlockBehaviorDefinition>` e re-exportar constantes de comportamento e flag.
  - **Validação**: `cargo test -p vox-vpack` (incluindo teste de ABI e roundtrip V5/V6).

- [x] **SVX-02 — Adicionar `core:tocha_apagada` e configurar combustível em `core:tocha`**
  - **Depende de**: `SVX-01`
  - **Escopo**:
    - Criar `mods/core/blocks/tocha_apagada.json` (malha `meshes/torch.vmesh`, sem `emission`, sem `light`, sem `fuel`) e registrar `"tocha_apagada"` em `mods/core/mod.json`.
    - Configurar `"fuel"` em `mods/core/blocks/tocha.json` (`capacity`, `burn_rate_per_tick`, `depleted_block: "core:tocha_apagada"`, `modulate_light: true`, `low_fuel_threshold: 0.25`, `min_light_scale: 0.2`, `tick_period: 30`).
    - Recompilar `bin/vox-mod.exe`, `bin/vox-pack.exe`, `bin/mods/core.vmod` e `bin/game.vpack`.
  - **Validação**: `cargo test -p vox-vpack -- format::tests::decode_real_game_vpack` e `cargo test -p vox-engine -- voxel_assets::tests::test_load_real_game_vpack`.

- [x] **SVX-03 — Suporte a combustível de blocos no `vox-mod-studio`**
  - **Depende de**: `SVX-02`
  - **Escopo**:
    - `tools/vox-mod-studio/src/model.rs` e `tools/vox-mod-studio/src/io.rs`: adicionar `BlockFuelSpec` opcional em `BlockAsset`, serialização/desserialização JSON `"fuel"` e validação de `depleted_block` existente no mod.
    - `tools/vox-mod-studio/src/ui/blocks_tab.rs`: adicionar seção editável de combustível (toggle, sliders numéricos com input manual para `capacity`, `burn_rate_per_tick`, `low_fuel_threshold`, `min_light_scale`, `tick_period`, toggle `modulate_light` e dropdown pesquisável para `depleted_block`).
  - **Validação**: `cargo test -p vox-mod-studio` (incluindo roundtrip de `core:tocha` com `"fuel"`).

---

## Fase 2 — Relógio 60 TPS e Agendamento Multi-Taxa no `bevy_ecs`

- [x] **SVX-04 — Implementar `SimulationClock`, `FixedTickSet` e `on_tick_interval`**
  - **Depende de**: —
  - **Escopo**:
    - Criar `crates/vox-engine/src/tick_schedule.rs` com `SimulationClock`, `FixedTickSet` (`EveryTick = 1`, `Fast = 3`, `Medium = 10`, `Slow = 30`, `VerySlow = 60`), `on_tick_interval(period: u64, phase: u64)` e `configure_fixed_tick_sets(&mut Schedule)` com fases escalonadas (`0, 1, 2, 0, 15`).
    - Integrar em `crates/vox-engine/src/lib.rs` e `crates/vox-engine/src/ecs.rs`: registrar `SimulationClock`, configurar sets no `fixed_schedule`, incrementar `clock.tick` em cada passo fixo de `1/60s` e instrumentar zona Tracy `ecs_fixed_tick`.
  - **Validação**: `cargo test -p vox-engine -- tick_schedule::tests` (verifica disparo exato por período, escalonamento de fase e nenhum tick pulado em catch-up multi-passo).

---

## Fase 3 — Entidades Stateful Esparsas, Fronteira Worker e Catch-up

- [x] **SVX-05 — Implementar componentes esparsos, `VoxelEntityIndex` com Observers e `DormantVoxelStore`**
  - **Depende de**: `SVX-01`, `SVX-04`
  - **Escopo**:
    - Criar `crates/vox-engine/src/stateful_voxel.rs` com componentes `VoxelPosition`, `VoxelChunk`, `VoxelBlockId`, `LastSimulatedTick`, `FuelConsumer`, `DepleteToBlock`, `DynamicLightModulator`, `Burning`.
    - Implementar `VoxelEntityIndex` sincronizado automaticamente via Observers `On<Add, VoxelPosition>` e `On<Remove, VoxelPosition>`.
    - Implementar `DormantVoxelStore` (`dehydrate_chunk`, `hydrate_chunk` com catch-up analítico `(current_tick - last_tick) * burn_rate_per_tick`, enfileirando `depleted_block` imediatamente se esgotado enquanto descarregado).
  - **Validação**: `cargo test -p vox-engine -- stateful_voxel::tests` (spawn/despawn mantém índice consistente; unload + avanço de ticks + reload aplica catch-up exato).

- [x] **SVX-06 — Expor fila de eventos `WorldLifecycleEvent` da worker thread para `EcsWorld`**
  - **Depende de**: `SVX-05`
  - **Escopo**:
    - `crates/vox-engine/src/voxel_engine.rs`, `crates/vox-engine/src/voxel_edit.rs`, `crates/vox-engine/src/voxel_worker.rs`: adicionar fila `Mutex<VecDeque<WorldLifecycleEvent>>` em `VoxelEngineShared`, emitindo `VoxelEdited { world_voxel, old_block_id, new_block_id }` em edições aplicadas e `ChunkLoaded` / `ChunkUnloaded` no streaming da worker thread sem bloqueio.
    - `crates/vox-engine/src/ecs.rs`: drenar `WorldLifecycleEvent` no início de `step_and_update` (zona Tracy `ecs_stateful_sync`) para spawnar, atualizar, despawnar, desidratar ou hidratar entidades stateful conforme `assets.block_behaviors`.
  - **Validação**: `cargo test -p vox-engine -- stateful_voxel::tests` e `cargo test -p vox-engine -- ecs::tests`.

- [x] **SVX-07 — Implementar `fuel_consumption_system` em `FixedTickSet::Slow`**
  - **Depende de**: `SVX-06`
  - **Escopo**:
    - `crates/vox-engine/src/stateful_voxel.rs` e `crates/vox-engine/src/ecs.rs`: registrar `fuel_consumption_system` em `FixedTickSet::Slow` (a cada 30 ticks, zona Tracy `ecs_fuel_tick`).
    - Calcular `elapsed = clock.tick.saturating_sub(last_tick.0)`, deduzir `burn_rate_per_tick * (elapsed as f32)`, atualizar `LastSimulatedTick(clock.tick)` e, quando `remaining <= 0.0`, enfileirar `PendingWorldCommands.block_edit_requests` com `DepleteToBlock` e remover `Burning`.
  - **Validação**: `cargo test -p vox-engine -- stateful_voxel::tests` (consumo a cada 30 ticks, independência de período, troca para `depleted_block` ao zerar e limpeza ao quebrar manualmente).

---

## Fase 4 — Iluminação Híbrida Modulada por Combustível

- [x] **SVX-08 — Ignorar emissores dinâmicos em `entity_light.slang` e validar simulador**
  - **Depende de**: `SVX-01`
  - **Escopo**:
    - `src/assets/shaders/lib/constants.slang`: adicionar `BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER = 8u`.
    - `src/assets/shaders/entity_light.slang`: em `light_collect_chunks`, pular blocos com `(block_def.flags & BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER) != 0u`.
    - `tools/sim/entity_light_sim.py`: adicionar cenário de validação de skip estático + emissor dinâmico modulado por combustível.
    - Recompilar `bin/entity_light.spv` com `-O3` e validar com `spirv-val --target-env vulkan1.4`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin\entity_light.spv` e `python tools\sim\entity_light_sim.py`.

- [x] **SVX-09 — Submeter luzes dinâmicas moduladas por combustível do `EcsWorld` para `VoxelEntityLight`**
  - **Depende de**: `SVX-07`, `SVX-08`
  - **Escopo**:
    - `crates/vox-engine/src/stateful_voxel.rs` e `crates/vox-engine/src/ecs.rs`: implementar `collect_active_voxel_lights(camera_position, assets, current_time_seconds, max_lights)` (zona Tracy `ecs_dynamic_lights`), priorizando por distância quadrada até a câmera, modulando intensidade/alcance/flicker via `remaining / capacity` (`low_fuel_threshold`, `min_light_scale`) e gerando `stable_id` determinístico por `world_voxel`.
    - `crates/vox-engine/src/voxel_light.rs` e `crates/vox-engine/src/render_graph_bridge.rs`: submeter os `LightInstance`s coletados via `VoxelEntityLight::submit_entity` respeitando `MAX_DYNAMIC_ENTITY_LIGHTS`.
  - **Validação**: `cargo test -p vox-engine -- stateful_voxel::tests` (verifica curva de atenuação, `stable_id` determinístico e limite `MAX_DYNAMIC_ENTITY_LIGHTS`).

---

## Fase 5 — Validação Integrada, Captura Tracy e Documentação

- [x] **SVX-10 — Validação E2E, captura Tracy e atualização de documentação**
  - **Depende de**: `SVX-03`, `SVX-09`
  - **Escopo**:
    - Rodar `cargo test --workspace` e `cargo test --workspace --features tracy`.
    - Executar replay headless com `--full-teardown` validando `EXIT_CODE=0`, `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0`.
    - Executar captura Tracy via `run_perf_capture.ps1` em `bin/debug/<version>/tracy/` e comparar performance com a versão anterior.
    - Atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: todos os testes verdes, `0 VUIDs`, `untracked_frees = 0`, relatório comparativo Tracy sem regressão e documentação atualizada.
