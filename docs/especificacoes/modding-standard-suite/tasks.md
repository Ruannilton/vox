# modding-standard-suite — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Base Transversal

- [x] **MSS-01 — Estender `vox-mod-abi` com causas de edição, vizinhança, guards e tags de mob/estrutura**
  - **Depende de**: —
  - **Escopo**: `crates/vox-mod-abi/src/lib.rs` (`EDIT_CAUSE_*`, `EVENT_MATCH_MOB_TAG_AT_U32`, `EVENT_MATCH_STRUCTURE_TAG_AT_U32`, `BlockChangedMessage` com `cause`/`flags`/`reserved`, `NeighborChangedMessage`, `BeforeBlockPlaceEvent`, `BeforeBlockBreakEvent`, `EditGuardVerdict` e asserts de layout).
  - **Validação**: `cargo test -p vox-mod-abi`

- [x] **MSS-02 — Estender formato `.vpack` para v10 (Odin + Rust)**
  - **Depende de**: `MSS-01`
  - **Escopo**: `crates/vox-vpack/src/{types.rs,format.rs}`, `tools/vpack/{types.odin,vpack_format.odin}` e `tools/vox_pack/{resolver.odin,builder.odin,prefabs.odin}` (`MOB_TAGS`, `STRUCTURE_TAGS`, `BLOCK_RULES` sem ativar `HAS_ECS_ENTITY`, `WORLD_TICKERS` e decode retrocompatível v2..v9).
  - **Validação**: `cargo test -p vox-vpack` e `odin test tools/vpack`

- [x] **MSS-03 — Implementar índice espacial e lookup de `mob_tags` / `structure_tags`**
  - **Depende de**: `MSS-02`
  - **Escopo**: `crates/vox-engine/src/spatial_index.rs` (`SpatialEntityGrid`, `ChunkEntityIndex`), `crates/vox-engine/src/voxel_assets.rs` e `crates/vox-engine/src/wasm_ecs_runtime.rs` (expansão das novas tags no `EventRouter`).
  - **Validação**: `cargo test -p vox-engine -- spatial_index wasm_ecs_runtime`

- [x] **MSS-04 — Propagar `EditCause` e emitir `NeighborChangedMessage` reativo**
  - **Depende de**: `MSS-01`, `MSS-03`
  - **Escopo**: `crates/vox-engine/src/{voxel_edit.rs,voxel_engine.rs,ecs.rs,wasm_ecs_runtime.rs}` com teto `MAX_NEIGHBOR_CASCADE_DEPTH = 4` por tick.
  - **Validação**: `cargo test -p vox-engine -- voxel_edit wasm_ecs_runtime`

- [x] **MSS-05 — Expor primitivas `spatial`, `voxel` expandido e `sim` no `vox-mod-sdk`**
  - **Depende de**: `MSS-03`
  - **Escopo**: `crates/vox-mod-sdk/src/lib.rs` (e submódulo `sim.rs`), `crates/vox-engine/src/wasm_ecs_runtime.rs` (host imports de `spatial`, `find_nearest_with_tag`, `count_with_tag_in_box`, `check_clearance`, `raycast`, `bfs_connected`, `block_has_tag` e helpers puros `rng_hash`, `next_f32`, `catch_up_steps`, `catch_up_binomial`, `mtth_to_probability`, `smoothstep`, `flicker_wave`).
  - **Validação**: `cargo test -p vox-mod-sdk` e `cargo test -p vox-engine -- wasm_ecs_runtime`

---

## Fase 2 — Condições, Regras de Colocação/Suporte e Pré-Eventos

- [x] **MSS-06 — Implementar avaliador `WorldCondition` e host import `world_eval_condition`**
  - **Depende de**: `MSS-02`, `MSS-05`
  - **Escopo**: `crates/vox-engine/src/world_conditions.rs`, `crates/vox-engine/src/wasm_ecs_runtime.rs` e `crates/vox-mod-sdk/src/lib.rs`.
  - **Validação**: `cargo test -p vox-engine -- world_conditions`

- [x] **MSS-07 — Integrar `placement_rules` no `GameplayManager` e `support_rules` em `NeighborChanged`**
  - **Depende de**: `MSS-04`, `MSS-06`
  - **Escopo**: `crates/vox-engine/src/{gameplay.rs,block_behaviors.rs,ecs.rs}` (bloqueio síncrono pré-colocação, feedback visual no cursor e colapso reativo `on_lost`).
  - **Validação**: `cargo test -p vox-engine -- gameplay block_behaviors`

- [x] **MSS-08 — Implementar guards WASM síncronos `BeforeBlockPlace` / `BeforeBlockBreak`**
  - **Depende de**: `MSS-06`, `MSS-07`
  - **Escopo**: `crates/vox-mod-sdk/src/lib.rs`, `crates/vox-engine/src/{wasm_ecs_runtime.rs,gameplay.rs}` (`register_edit_guard`, `mod_eval_guard`, `MAX_GUARD_FUEL_PER_CALL = 50_000`) e `tools/sim/placement_rules_sim.py`.
  - **Validação**: `cargo test -p vox-engine -- wasm_ecs_runtime` e `python tools/sim/placement_rules_sim.py`

---

## Fase 3 — Sistema Genérico `ChunkTicker`

- [x] **MSS-09 — Adicionar `ChunkTickerDesc` e mensagens `Random*TickMessage`**
  - **Depende de**: `MSS-01`
  - **Escopo**: `crates/vox-mod-abi/src/lib.rs` e `crates/vox-mod-sdk/src/lib.rs` (`ChunkTickerDesc`, `RandomVoxelTickMessage`, `RandomSurfaceTickMessage`, `RandomMobTickMessage`, `RandomStructureTickMessage`, `RandomChunkTickMessage` e asserts de layout).
  - **Validação**: `cargo test -p vox-mod-abi` e `cargo test -p vox-mod-sdk`

- [x] **MSS-10 — Implementar `ChunkTickerRegistry`, máscaras densas de interesse O(1) e MTTH**
  - **Depende de**: `MSS-02`, `MSS-09`
  - **Escopo**: `crates/vox-engine/src/chunk_ticker.rs` (tabelas `block_interest_mask`, `mob_interest_mask`, `structure_interest_mask`, conversão `mean_interval_seconds` → probabilidade e modos `PerChunk` / `PerEntity`).
  - **Validação**: `cargo test -p vox-engine -- chunk_ticker`

- [x] **MSS-11 — Implementar agendador amortizado dos 5 domínios com catch-up por chunk**
  - **Depende de**: `MSS-03`, `MSS-10`
  - **Escopo**: `crates/vox-engine/src/chunk_ticker.rs` e `crates/vox-engine/src/ecs.rs` (`Voxel3D`, `Surface` via `MirrorChunkPage.heights`, `Mob`, `Structure`, `Chunk`, skip de chunks vazios, PRNG determinístico, `MAX_TICKER_CHUNKS_PER_TICK = 32`, `MAX_RANDOM_TICK_EVENTS_PER_TICK = 256` e políticas `RealtimeOnly` / `Analytical` / `Burst`).
  - **Validação**: `cargo test -p vox-engine -- chunk_ticker`

- [x] **MSS-12 — Expor `app.register_chunk_ticker` e módulo `vox_mod_sdk::sampler`**
  - **Depende de**: `MSS-11`
  - **Escopo**: `crates/vox-mod-sdk/src/{lib.rs,sampler.rs}`, `crates/vox-engine/src/wasm_ecs_runtime.rs` e `tools/sim/chunk_ticker_sim.py`.
  - **Validação**: `cargo test -p vox-mod-sdk` e `python tools/sim/chunk_ticker_sim.py`

---

## Fase 4 — Mobs Modulares

- [x] **MSS-13 — Adicionar componentes modulares de mob em ABI, `mob.rs` e `ComponentRegistry`**
  - **Depende de**: `MSS-01`
  - **Escopo**: `crates/vox-mod-abi/src/lib.rs`, `crates/vox-engine/src/{mob.rs,wasm_ecs_runtime.rs}` (`MobPerception`, `MobDiet`, `MobFear`, `MobGroundLocomotion`, `MobAerialLocomotion`, `MobBrainOverride`, `locomotion_mode` em `MobLocomotion` e bridge retrocompatível de `MobHerbivoreAi`/`MobMovementConfig`).
  - **Validação**: `cargo test -p vox-mod-abi` e `cargo test -p vox-engine -- mob`

- [x] **MSS-14 — Implementar `mob_perception_system`**
  - **Depende de**: `MSS-03`, `MSS-13`
  - **Escopo**: `crates/vox-engine/src/mob_perception.rs` e `crates/vox-engine/src/ecs.rs` (detecção escalonada de jogador, mobs por tag e blocos por tag com linha de visão opcional).
  - **Validação**: `cargo test -p vox-engine -- mob_perception`

- [x] **MSS-15 — Refatorar `mob_ai.rs` e `mob_nav.rs` para capacidades modulares e Context Steering**
  - **Depende de**: `MSS-14`
  - **Escopo**: `crates/vox-engine/src/{mob_ai.rs,mob_nav.rs}`, `crates/vox-mod-sdk/src/lib.rs` (`MobDiet`, `MobFear`, `MobGroundLocomotion` com `avoid_block_tags` e clearance por `half_extents`, `MobBrainOverride`, Context Steering 2D/3D e módulo `nav` no SDK).
  - **Validação**: `cargo test -p vox-engine -- mob_ai mob_nav`

- [x] **MSS-16 — Implementar `MobAerialLocomotion` nativo e simulador de steering**
  - **Depende de**: `MSS-13`, `MSS-15`
  - **Escopo**: `crates/vox-engine/src/{mob_aerial.rs,mob.rs,ecs.rs}` (modo `Aerial` sem hack de gravidade, PID de altitude AGL, whiskers 3D, A* 3D esparso e perching) e `tools/sim/mob_steering_sim.py`.
  - **Validação**: `cargo test -p vox-engine -- mob_aerial` e `python tools/sim/mob_steering_sim.py`

---

## Fase 5 — Blocos Prontos

- [x] **MSS-17 — Implementar serviço nativo de explosão ray-marched multi-tick**
  - **Depende de**: `MSS-03`, `MSS-04`, `MSS-05`
  - **Escopo**: `crates/vox-engine/src/voxel_explosion.rs`, `crates/vox-engine/src/{ecs.rs,wasm_ecs_runtime.rs}`, `crates/vox-mod-sdk/src/lib.rs` (`blast_resistance`, `ExplosiveFuse`, reação em cadeia, knockback/dano radial, `MAX_EXPLOSION_EDITS_PER_TICK = 512`, `world_detonate`) e `tools/sim/explosion_sim.py`.
  - **Validação**: `cargo test -p vox-engine -- voxel_explosion` e `python tools/sim/explosion_sim.py`

- [x] **MSS-18 — Implementar sistemas nativos `FuelBurner` e `LightAnimator`**
  - **Depende de**: `MSS-01`
  - **Escopo**: `crates/vox-engine/src/block_behaviors.rs`, `crates/vox-engine/src/{stateful_voxel.rs,ecs.rs}` (catch-up via `LastSimulatedTick` e perfis `Steady`, `Flicker`, `Pulse`, `Strobe`, `DayNight` em `DynamicVoxelLight`).
  - **Validação**: `cargo test -p vox-engine -- block_behaviors stateful_voxel`

---

## Fase 6 — Flora, Árvores e Tickers Padrão

- [x] **MSS-19 — Implementar `world_spawn_structure` e fila BFS com orçamento**
  - **Depende de**: `MSS-04`, `MSS-05`
  - **Escopo**: `crates/vox-engine/src/{voxel_multiblock.rs,wasm_ecs_runtime.rs}`, `crates/vox-mod-sdk/src/lib.rs` (clearance check, `replaceable_tag`, respeito a `CHUNK_FLAG_PALETTE_OVERFLOW` e `MAX_BFS_EXPANSIONS_PER_TICK = 512`).
  - **Validação**: `cargo test -p vox-engine -- voxel_multiblock`

- [x] **MSS-20 — Implementar tickers padrão nativos de flora, árvores, superfície, mob e chunk**
  - **Depende de**: `MSS-11`, `MSS-19`
  - **Escopo**: `crates/vox-engine/src/{flora_tickers.rs,chunk_ticker.rs,ecs.rs}` (`stage_transform`, `column_growth`, `block_spread` com cap de densidade local, `leaf_decay`, `phase_change`, `surface_accumulation`, `surface_flora_regen`, `sapling_growth`, `structure_seed_dispersal`, `structure_ambient_spawn`, `mob_ambient_trigger`, `mob_environment_tick` e `chunk_mob_spawner`).
  - **Validação**: `cargo test -p vox-engine -- flora_tickers chunk_ticker`

---

## Fase 7 — Studio, Migração e Validação

- [x] **MSS-21 — Atualizar modelo, codegen e simulador do Vox Mod Studio**
  - **Depende de**: `MSS-12`, `MSS-16`, `MSS-17`, `MSS-18`
  - **Escopo**: `tools/vox-mod-studio/src/{ecs_model.rs,ecs_codegen.rs,wasm_simulator.rs,model.rs}` (novos componentes nativos, eventos `Random*TickMessage`/`NeighborChangedMessage`, guards e tipos `MobTagRef`/`StructureTagRef`).
  - **Validação**: `cargo test -p vox-mod-studio --target-dir target/studio_check`

- [x] **MSS-22 — Adicionar UI declarativa de regras e tickers no Vox Mod Studio**
  - **Depende de**: `MSS-21`
  - **Escopo**: `tools/vox-mod-studio/src/ui/*` (edição visual de `placement_rules`, `support_rules`, `blast_resistance`, `explosive` e `random_tickers` com preview de MTTH, seguindo `tools/vox-mod-studio/AGENTS.md`).
  - **Validação**: `cargo test -p vox-mod-studio --target-dir target/studio_check`

- [x] **MSS-23 — Migrar `mods/core` para a suíte padrão e recompilar pacotes**
  - **Depende de**: `MSS-20`, `MSS-22`
  - **Escopo**: `mods/core/{blocks/*,mobs/*,ecs/core.rs}` (morcego → `MobAerialLocomotion`, tocha → `FuelBurner`+`LightAnimator`, TNT → `explosive`, cacto → `support_rules`+`column_growth`, `oak_sapling` → `placement_rules`+`sapling_growth`, cobre → `stage_transform`) e recompilação de `core.wasm`/`core.vmod`/`game.vpack`.
  - **Validação**: `cargo test -p vox-engine -- vpack` e execução de `run.bat` / validação dos fluxos no `game.vpack`

- [x] **MSS-24 — Executar gates finais e atualizar documentação**
  - **Depende de**: `MSS-23`
  - **Escopo**: `cargo test --workspace`, `cargo test --workspace --features tracy`, simuladores Python, `python tests/e2e_vs34/run_e2e.py`, captura Tracy headless (`0 VUIDs`, `untracked_frees = 0`, `--full-teardown`) e atualização de `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: Todos os gates verdes, `0 VUIDs` e `untracked_frees = 0`.
