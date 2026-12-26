# modding-standard-suite — Plano

## 1. Objetivo

Fornecer uma suíte nativa, modular e extensível de comportamentos, primitivas espaciais, regras declarativas de colocação/suporte, pré-eventos canceláveis e um sistema genérico de amostragem estocástica por chunk (`ChunkTicker`) para mobs, blocos, vegetais e árvores — permitindo autoria declarativa zero-código via JSON/Vox Mod Studio e extensão segura via WASM (`vox-mod-sdk`).

## 2. Escopo

- **Tags universais e `.vpack` v10**: `mob_tags`, `structure_tags`, tabela de regras stateless por bloco (`blast_resistance`, `placement_rules`, `support_rules`, `random_tickers`, `explosive`) e `world_tickers` sem ativar `BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY`, preservando leitura retrocompatível de `.vpack` v2..v9.
- **Índice espacial e causas de edição**: `ChunkEntityIndex` / `SpatialEntityGrid`, `EditCause` empacotado no slot `reserved` de `BlockChangedMessage` (retrocompatível, 24 B), e evento reativo `NeighborChangedMessage` roteado via `EventRouter`.
- **Motor de condições e pré-eventos**: predicados componíveis `WorldCondition` (`All`, `Any`, `Not`), validação declarativa síncrona de `placement_rules` no `GameplayManager` (com feedback de cursor) e reativa de `support_rules` em `NeighborChanged`, mais guards WASM síncronos `BeforeBlockPlace` / `BeforeBlockBreak` com veredito `Allow | Deny | Replace | PlaceAndBreak`.
- **Sistema genérico `ChunkTicker` (5 domínios)**: agendador determinístico e amortizado por orçamento para `Voxel3D`, `Surface` (`MirrorChunkPage.heights` O(1)), `Mob`, `Structure` e `Chunk`; normalização por MTTH (`mean_interval_seconds`), modos `PerChunk` / `PerEntity`, política de catch-up por chunk (`RealtimeOnly`, `Analytical`, `Burst`), registro de tickers customizados por mods e módulo `vox_mod_sdk::sampler`.
- **Mobs modulares**: decomposição de `MobHerbivoreAi` em `MobPerception`, `MobDiet` (blocos e tags de mob), `MobFear` (jogador, tags de mob e tags de bloco com Context Steering), `MobGroundLocomotion` (com `avoid_block_tags` e clearance por `half_extents`), `MobAerialLocomotion` nativo (sem compensação manual de gravidade, PID de altitude AGL, desvio 3D por whiskers e pouso/perching) e `MobBrainOverride` para composição com sistemas WASM.
- **Blocos prontos**: serviço nativo de explosão ray-marched com atenuação por `blast_resistance`, reação em cadeia com `ExplosiveFuse`, knockback/dano radial e wavefront multi-tick; componentes nativos `FuelBurner` e `LightAnimator`.
- **Vegetais e árvores**: tickers padrão `stage_transform` (plantas e oxidação/envelhecimento de blocos), `column_growth`, `block_spread` (com teto obrigatório de densidade local), `leaf_decay` (BFS limitada), `sapling_growth` (clearance check + `world_spawn_structure`), `structure_seed_dispersal` (anel + espaçamento mínimo), `surface_accumulation`, `mob_ambient_trigger` e `chunk_mob_spawner`.
- **Funções prontas no `vox-mod-sdk`**: módulos `spatial`, `voxel` (expandido), `nav`, `world`, `ticker`, `sampler` e `sim` (PRNG determinístico, catch-up binomial, conversão MTTH).
- **Vox Mod Studio, migração de `mods/core` e simuladores**: suporte no Studio (`ecs_model.rs`, `ecs_codegen.rs`, `wasm_simulator.rs`, UI), migração de `morcego`, `tocha`, `tnt`, `cacto`, `oak_sapling` e `copper_block` em `mods/core` para a suíte padrão, e simuladores Python de validação.

### Não escopo

- Persistência em disco de chunks/entidades/timers entre sessões (coberto por `BLK-22`).
- Corpos voxel rígidos com queda livre e rotação 3D para estruturas desconectadas (coberto por `BLK-45`).
- IA avançada de combate/grupos coordenados (flocking/formações) e locomoção aquática completa (extensões futuras sobre `MobPerception`, `MobBrainOverride` e `locomotion_mode`).
- Sistema de inventário/loot tables completo (drops continuam via mensagens/eventos até a especificação de itens).

## 3. Contratos e Arquitetura

### 3.1 Módulos e arquivos afetados

- **ABI & SDK**: `crates/vox-mod-abi/src/lib.rs`, `crates/vox-mod-sdk/src/lib.rs` (com submódulos `sim.rs` e `sampler.rs` se modularizado).
- **Formato `.vpack` (Rust + Odin)**: `crates/vox-vpack/src/{types.rs,format.rs}`, `tools/vpack/{types.odin,vpack_format.odin}`, `tools/vox_pack/{resolver.odin,builder.odin,prefabs.odin}`.
- **Engine (`crates/vox-engine/src/`)**:
  - Existentes: `voxel_assets.rs`, `voxel_types.rs`, `voxel_edit.rs`, `voxel_engine.rs`, `voxel_multiblock.rs`, `gameplay.rs`, `ecs.rs`, `stateful_voxel.rs`, `wasm_ecs_runtime.rs`, `mob.rs`, `mob_ai.rs`, `mob_nav.rs`.
  - Novos módulos: `spatial_index.rs`, `world_conditions.rs`, `chunk_ticker.rs`, `voxel_explosion.rs`, `block_behaviors.rs`, `flora_tickers.rs`, `mob_perception.rs`, `mob_aerial.rs`.
- **Ferramentas e conteúdo**: `tools/vox-mod-studio/src/{ecs_model.rs,ecs_codegen.rs,wasm_simulator.rs,model.rs,ui/*}`, `mods/core/{blocks/*,mobs/*,ecs/core.rs}`, `tools/sim/{chunk_ticker_sim.py,explosion_sim.py,mob_steering_sim.py,placement_rules_sim.py}`.

### 3.2 Contrato ABI (`crates/vox-mod-abi/src/lib.rs`)

Mantém `ABI_VERSION = 1` (retrocompatível).

- **Causas de edição (`u8`)**:
  - `EDIT_CAUSE_UNKNOWN = 0`
  - `EDIT_CAUSE_PLAYER = 1`
  - `EDIT_CAUSE_MOB = 2`
  - `EDIT_CAUSE_EXPLOSION = 3`
  - `EDIT_CAUSE_GROWTH = 4`
  - `EDIT_CAUSE_SPREAD = 5`
  - `EDIT_CAUSE_SUPPORT_COLLAPSE = 6`
  - `EDIT_CAUSE_STRUCTURE = 7`
  - `EDIT_CAUSE_SCRIPT = 8`
  - `EDIT_CAUSE_TICKER = 9`
- **Novos `match_kind` no `EventRouter`**:
  - `EVENT_MATCH_MOB_TAG_AT_U32 = 5`
  - `EVENT_MATCH_STRUCTURE_TAG_AT_U32 = 6`
  - Ambos expandidos no load para `U32FieldRouteIndex` denso O(1).

#### Mensagens (`#[repr(C)]`, `Pod`, `Zeroable`, com asserts estáticos)

| Mensagem / Struct | Tamanho / Align | Campos |
| --- | --- | --- |
| `BlockChangedMessage` | 24 B / align 4 | `x: i32`, `y: i32`, `z: i32`, `old_block_id: u32`, `new_block_id: u32`, `cause: u8`, `flags: u8`, `reserved: u16` (reaproveita o antigo `reserved: u32`) |
| `NeighborChangedMessage` (`"vox:neighbor_changed"`) | 32 B / align 4 | `x: i32`, `y: i32`, `z: i32`, `block_id: u32` (`HasBlockTarget`), `source_dx: i8`, `source_dy: i8`, `source_dz: i8`, `cause: u8`, `source_old_block_id: u32`, `source_new_block_id: u32`, `reserved: u32` |
| `BeforeBlockPlaceEvent` | 32 B / align 8 | `x: i32`, `y: i32`, `z: i32`, `existing_block_id: u32`, `placed_block_id: u32`, `face_dx: i8`, `face_dy: i8`, `face_dz: i8`, `cause: u8`, `actor_entity_bits: u64` |
| `BeforeBlockBreakEvent` | 32 B / align 8 | `x: i32`, `y: i32`, `z: i32`, `target_block_id: u32`, `cause: u8`, `flags: u8`, `reserved: u16`, `padding: u32`, `actor_entity_bits: u64` |
| `EditGuardVerdict` | 8 B / align 4 | `action: u32` (`GUARD_ALLOW = 0`, `GUARD_DENY = 1`, `GUARD_REPLACE = 2`, `GUARD_PLACE_AND_BREAK = 3`), `replacement_block_id: u32` |
| `ChunkTickerDesc` | 48 B / align 8 | `ticker_id_hash: u64`, `filter_hash: u64`, `domain: u8` (`0=Voxel3D, 1=Surface, 2=Mob, 3=Structure, 4=Chunk`), `distribution: u8` (`0=Uniform, 1=DistanceFalloff, 2=RoundRobin`), `scaling_mode: u8` (`0=PerChunk, 1=PerEntity`), `catchup_policy: u8` (`0=RealtimeOnly, 1=Analytical, 2=Burst`), `radius_chunks: u16`, `samples_per_chunk: u16`, `period_ticks: u32`, `mean_interval_seconds: f32`, `raw_probability: f32`, `max_events_per_tick: u32`, `filter_kind: u16`, `reserved: u16`, `padding: u32` |
| `RandomVoxelTickMessage` (`"vox:random_voxel_tick"`) | 40 B / align 8 | `ticker_id_hash: u64`, `rng_seed: u64`, `x: i32`, `y: i32`, `z: i32`, `block_id: u32` (`HasBlockTarget`), `elapsed_ticks: u32`, `flags: u32` (bit 0 = `is_surface`, bit 1 = `is_catchup`) |
| `RandomSurfaceTickMessage` (`"vox:random_surface_tick"`) | 40 B / align 8 | Mesmo layout de `RandomVoxelTickMessage` (`flags` bit 0 = `is_surface`) |
| `RandomMobTickMessage` (`"vox:random_mob_tick"`) | 48 B / align 8 | `ticker_id_hash: u64`, `rng_seed: u64`, `entity_bits: u64` (`HasEntityTarget`), `chunk_x: i32`, `chunk_y: i32`, `chunk_z: i32`, `species_id: u32` (`HasMobSpeciesTarget`), `mobs_in_chunk: u32`, `elapsed_ticks: u32` |
| `RandomStructureTickMessage` (`"vox:random_structure_tick"`) | 56 B / align 8 | `ticker_id_hash: u64`, `rng_seed: u64`, `structure_id: u32` (`HasStructureTarget`), `instance_index: u32`, `instance_generation: u32`, `rotation_yaw: u32`, `anchor_x: i32`, `anchor_y: i32`, `anchor_z: i32`, `elapsed_ticks: u32`, `entity_bits: u64` |
| `RandomChunkTickMessage` (`"vox:random_chunk_tick"`) | 40 B / align 8 | `ticker_id_hash: u64`, `rng_seed: u64`, `chunk_x: i32`, `chunk_y: i32`, `chunk_z: i32`, `distance_chunks_sq: u32`, `elapsed_ticks: u32`, `flags: u32` |

#### Componentes nativos (`#[repr(C)]`, `Pod`, `Zeroable`, registrados em `ComponentRegistry::with_native_components`)

| Componente | Nome ABI | Tamanho / Align | Campos |
| --- | --- | --- | --- |
| `AbiMobPerception` | `"vox:mob_perception"` | 48 B / align 8 | `vision_radius: f32`, `hearing_radius: f32`, `block_scan_radius: i32`, `require_los: u32`, `nearest_threat_entity: u64`, `nearest_threat_pos: [f32; 3]`, `nearest_threat_dist: f32`, `threat_kind: u8` (`0=None, 1=Player, 2=Mob, 3=Block`), `has_threat: u8`, `reserved: u16`, `last_scan_tick_delta: u32` |
| `AbiMobDiet` | `"vox:mob_diet"` | 72 B / align 8 | `edible_block_tag_hashes: [u64; 4]`, `edible_mob_tag_hashes: [u64; 2]`, `search_radius: i32`, `hunger_decay_per_second: f32`, `eat_duration_seconds: f32`, `satiety_gain: f32`, `replacement_block_id: u32`, `diet_flags: u32` (bit 0 = `replace_with_air_if_zero`, bit 1 = `requires_standable`) |
| `AbiMobFear` | `"vox:mob_fear"` | 72 B / align 8 | `fear_mob_tag_hashes: [u64; 4]`, `fear_block_tag_hashes: [u64; 2]`, `trigger_distance: f32`, `safe_distance: f32`, `panic_cooldown_seconds: f32`, `flee_priority_boost: f32`, `fear_flags: u32` (bit 0 = `fears_player`, bit 1 = `requires_los`, bit 2 = `avoid_cliffs`), `reserved: u32` |
| `AbiMobGroundLocomotion` | `"vox:mob_ground_locomotion"` | 48 B / align 8 | `avoid_block_tag_hashes: [u64; 2]`, `walk_speed: f32`, `flee_speed: f32`, `half_extents: [f32; 3]`, `max_step_up: u8`, `max_safe_drop: u8`, `can_swim: u8`, `reserved: u8`, `turn_rate_rad_s: f32`, `padding: u32` |
| `AbiMobAerialLocomotion` | `"vox:mob_aerial_locomotion"` | 64 B / align 8 | `perch_block_tag_hashes: [u64; 2]`, `cruise_speed: f32`, `sprint_speed: f32`, `climb_speed: f32`, `turn_rate_rad_s: f32`, `min_agl: f32`, `max_agl: f32`, `flap_frequency_hz: f32`, `flap_amplitude: f32`, `half_extents: [f32; 3]`, `aerial_flags: u32` (bit 0 = `hover_capable`, bit 1 = `can_perch`, bit 2 = `avoid_water`) |
| `AbiMobLocomotion` | `"vox:mob_locomotion"` | 52 B / align 4 | Layout inalterado; o byte `reserved` passa a ser `locomotion_mode: u8` (`0 = Ground`, `1 = Aerial`) |
| `AbiMobBrainOverride` | `"vox:mob_brain_override"` | 32 B / align 8 | `desired_action: u8`, `priority: u8`, `active: u8`, `reserved: u8`, `ttl_seconds: f32`, `target_pos: [f32; 3]`, `has_target_pos: u32`, `target_entity_bits: u64` |
| `AbiFuelBurner` | `"vox:fuel_burner"` | 24 B / align 4 | `remaining: f32`, `capacity: f32`, `burn_rate_per_tick: f32`, `low_fuel_threshold: f32`, `min_light_scale: f32`, `depleted_block_id: u32` |
| `AbiLightAnimator` | `"vox:light_animator"` | 24 B / align 4 | `profile: u8` (`0=Steady, 1=Flicker, 2=Pulse, 3=Strobe, 4=DayNight`), `flags: u8`, `reserved: u16`, `min_scale: f32`, `max_scale: f32`, `frequency_hz: f32`, `phase_offset: f32`, `range_coupling: f32` |
| `AbiExplosiveFuse` | `"vox:explosive_fuse"` | 32 B / align 4 | `remaining_ticks: u32`, `power: f32`, `radius: f32`, `knockback_impulse: f32`, `entity_damage: f32`, `chain_delay_ticks: u32`, `fire_chance: f32`, `flags: u32` (bit 0 = `armed`, bit 1 = `chain_reacts`, bit 2 = `destroys_blocks`) |

Retrocompatibilidade: `MobHerbivoreAi` e `MobMovementConfig` permanecem registrados e são convertidos automaticamente no spawn para o conjunto modular quando ausentes os novos componentes.

### 3.3 Host Imports e Funções Prontas no `vox-mod-sdk`

- **`spatial`**: `query_entities_in_sphere`, `find_nearest_entity`, `apply_radial_impulse`.
- **`voxel`**: `find_nearest_with_tag`, `count_with_tag_in_box`, `check_clearance`, `raycast`, `bfs_connected`, `block_has_tag`.
- **`nav`**: `request_ground_path`, `request_aerial_path`, `compute_context_flee`, `reserve_voxel`, `release_reservations`.
- **`world`**: `spawn_structure`, `detonate`, `eval_condition`.
- **`ticker` / `guards`**: `app.register_chunk_ticker(desc)`, `app.on_before_block_place()`, `app.on_before_block_break()`, `app.on_event::<Random*TickMessage>()`, `app.on_event::<NeighborChangedMessage>()`.
- **`sampler`**: `pick_surface_in_chunk`, `pick_entity_in_chunk`, `pick_voxel_with_tag`.
- **`sim`** (puro Rust, zero FFI): `rng_hash`, `next_f32`, `catch_up_steps`, `catch_up_binomial`, `mtth_to_probability`, `smoothstep`, `flicker_wave`.
- **Export WASM opcional para guards síncronos**: `mod_eval_guard(guard_id: u32, event_ptr: u32, event_len: u32) -> u64` (empacota `EditGuardVerdict`: low 32 bits = `action`, high 32 bits = `replacement_block_id`).

### 3.4 Formato `.vpack` v10 e Schemas JSON de Mod

Novas seções em `.vpack` v10 (`VPACK_VERSION = 10`, `VPACK_SECTION_COUNT = 44`, header `1096` B, mantendo decode v2..v9):

- `40 = MOB_TAGS` (`VpackStringPair`: `tag_name`, `species_name`).
- `41 = STRUCTURE_TAGS` (`VpackStringPair`: `tag_name`, `structure_name`).
- `42 = BLOCK_RULES` (tabela por `block_id` contendo `blast_resistance: f32`, `placement_condition_id`, `support_condition_id`, `support_lost_action`, `explosive_preset`, `random_ticker_bindings` — **nunca** marca `HAS_ECS_ENTITY`).
- `43 = WORLD_TICKERS` (tickers declarativos de mobs, estruturas e chunks + pool de `WorldCondition` compilado).

Exemplos de schemas JSON:

```json
{
  "name": "oak_sapling",
  "blast_resistance": 0.0,
  "placement_rules": {
    "all": [
      { "block_at_offset": [0, -1, 0], "tag": "soil" },
      { "light_level": { "min": 8 } }
    ]
  },
  "support_rules": {
    "on_lost": "break",
    "condition": { "block_at_offset": [0, -1, 0], "tag": "soil" }
  },
  "random_tickers": [
    {
      "ticker": "vox:sapling_growth",
      "mean_interval_seconds": 120.0,
      "structure": "core:bushy_oak",
      "replaceable_tag": "replaceable_by_tree"
    }
  ]
}
```

```json
{
  "name": "tnt",
  "blast_resistance": 0.0,
  "explosive": {
    "power": 4.0,
    "radius": 4.0,
    "fuse_ticks": 80,
    "chain_delay_ticks": 15,
    "knockback_impulse": 12.0,
    "entity_damage": 20.0,
    "fire_chance": 0.0
  }
}
```

```json
{
  "name": "herbivore_pilot",
  "tags": ["herbivore", "prey"],
  "components": {
    "vox:mob_perception": { "vision_radius": 12.0, "hearing_radius": 6.0, "block_scan_radius": 6, "require_los": 0 },
    "vox:mob_diet": { "edible_block_tag_hashes": ["edible_grass"], "search_radius": 12, "satiety_gain": 0.55 },
    "vox:mob_fear": { "fear_mob_tag_hashes": ["predator"], "fear_block_tag_hashes": ["hazard"], "trigger_distance": 6.5, "safe_distance": 11.0, "fear_flags": 5 },
    "vox:mob_ground_locomotion": { "avoid_block_tag_hashes": ["hazard"], "walk_speed": 2.8, "flee_speed": 5.2, "max_step_up": 1, "max_safe_drop": 3 }
  }
}
```

```json
{
  "name": "bushy_oak",
  "tags": ["tree", "oak"],
  "random_tickers": [
    {
      "ticker": "vox:structure_seed_dispersal",
      "mean_interval_seconds": 300.0,
      "sapling_block": "core:oak_sapling",
      "min_radius": 4,
      "max_radius": 9,
      "min_spacing_tag": "tree"
    }
  ]
}
```

```json
{
  "id": "meu_mod:lightning_strike",
  "domain": "surface",
  "distribution": "uniform",
  "scaling_mode": "per_chunk",
  "catchup_policy": "realtime_only",
  "radius_chunks": 8,
  "samples_per_chunk": 1,
  "period_ticks": 30,
  "mean_interval_seconds": 90.0
}
```

### 3.5 Catálogo de Tickers Padrão da Engine

- **`Voxel3D`**: `vox:stage_transform`, `vox:column_growth`, `vox:block_spread`, `vox:leaf_decay`, `vox:phase_change`.
- **`Surface`**: `vox:surface_accumulation`, `vox:surface_flora_regen`.
- **`Mob`**: `vox:mob_ambient_trigger`, `vox:mob_environment_tick`.
- **`Structure`**: `vox:structure_seed_dispersal`, `vox:structure_ambient_spawn`.
- **`Chunk`**: `vox:chunk_mob_spawner`, `vox:chunk_rare_event`.

### 3.6 Invariantes e Limites

- **Zero explosão de ECS**: `placement_rules`, `support_rules`, `blast_resistance`, `explosive` (sem pavio ativo) e `random_tickers` de bloco **nunca** setam `BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY`.
- **Ownership da worker thread (Regra 12)** e **somente-leitura em overflow (Regra 7)**: toda mutação de voxel passa pela fila de edições `PendingWorldCommands` → `VoxelEngine`; explosões e `world_spawn_structure` respeitam `CHUNK_FLAG_PALETTE_OVERFLOW` e chunks não materializados.
- **Orçamentos por tick**:
  - `MAX_TICKER_CHUNKS_PER_TICK = 32` (round-robin amortizado no raio de simulação).
  - `MAX_RANDOM_TICK_EVENTS_PER_TICK = 256` (global; cada ticker customizado capado pelo global).
  - `MAX_BFS_EXPANSIONS_PER_TICK = 512` (fila compartilhada entre `LeafDecay` e `voxel_bfs_connected`).
  - `MAX_EXPLOSION_EDITS_PER_TICK = 512` (wavefront multi-tick; respeitando `MAX_VOXEL_MUTATIONS_PER_TICK = 1024`).
  - `MAX_NEIGHBOR_CASCADE_DEPTH = 4` por tick (cascatas extras adiadas para o próximo tick, prevenindo loops infinitos).
  - `MAX_GUARD_FUEL_PER_CALL = 50_000` (guards síncronos `BeforeBlockPlace`/`BeforeBlockBreak` rodam apenas para `Player`, `Mob`, `Script`, nunca em explosões/worldgen).
- **Filtro precoce O(1) antes do bus**: tabelas densas `block_interest_mask: Vec<u64>`, `mob_interest_mask: Vec<u64>`, `structure_interest_mask: Vec<u64>` descartam amostras sem listener antes de alocar/escrever no `DynamicMessageBus`; amostras que caem em ar são descartadas pelo mesmo filtro, e chunks só com blocos não sólidos também são sorteados.
- **Determinismo**: PRNG de todos os tickers deriva de `(world_seed, tick, chunk_coord, ticker_id_hash, sample_index)`.
- **Observabilidade Tracy**: zonas `chunk_ticker_step`, `spatial_index_update`, `world_condition_eval`, `neighbor_support_check`, `mob_perception`, `mob_fear_flee`, `mob_aerial_locomotion`, `explosion_wavefront`, `flora_ticker_apply`; manter `0 VUIDs` e `untracked_frees = 0`.

## 4. Fases

- **Fase 1 — Base Transversal (`MSS-01`..`MSS-05`)**: `.vpack` v10 (tags universais + regras stateless), ABI v1 estendida (`EditCause`, `NeighborChangedMessage`, `EVENT_MATCH_MOB_TAG_AT_U32`, `EVENT_MATCH_STRUCTURE_TAG_AT_U32`), índice espacial `SpatialEntityGrid`/`ChunkEntityIndex`, propagação de `NeighborChanged` com cap de cascata e primitivas `voxel`/`spatial`/`sim` no SDK.
- **Fase 2 — Condições, Regras de Colocação/Suporte e Pré-Eventos (`MSS-06`..`MSS-08`)**: avaliador `WorldCondition`, `placement_rules` síncrono no `GameplayManager` (com feedback de cursor), `support_rules` reativo em `NeighborChanged` e guards WASM síncronos `BeforeBlockPlace`/`BeforeBlockBreak`.
- **Fase 3 — Sistema Genérico `ChunkTicker` (`MSS-09`..`MSS-12`)**: mensagens `Random*TickMessage`, `ChunkTickerRegistry`, agendador amortizado 5 domínios com filtro precoce O(1), normalização MTTH, catch-up por chunk e módulo `vox_mod_sdk::sampler`.
- **Fase 4 — Mobs Modulares (`MSS-13`..`MSS-16`)**: `MobPerception`, `MobDiet`, `MobFear` (mobs + blocos + Context Steering), `MobGroundLocomotion` (`avoid_block_tags` + footprint real), `MobAerialLocomotion` nativo (AGL + whiskers + perching) e `MobBrainOverride` + `nav` no SDK.
- **Fase 5 — Blocos Prontos (`MSS-17`..`MSS-18`)**: serviço nativo de explosão ray-marched multi-tick com `blast_resistance`, `ExplosiveFuse` e knockback; `FuelBurner` e `LightAnimator`.
- **Fase 6 — Flora, Árvores e Tickers Padrão (`MSS-19`..`MSS-20`)**: `world_spawn_structure` no SDK/engine, fila BFS com orçamento e tickers padrão (`stage_transform`, `column_growth`, `block_spread`, `leaf_decay`, `phase_change`, `surface_accumulation`, `sapling_growth`, `structure_seed_dispersal`, `mob_ambient_trigger`, `chunk_mob_spawner`).
- **Fase 7 — Studio, Migração `mods/core` e Validação (`MSS-21`..`MSS-24`)**: integração no `Vox Mod Studio`, migração de `mods/core` (morcego, tocha, tnt, cacto, mudas, cobre), simuladores Python e gates finais (testes, Tracy, documentação).

## 5. Critérios de Aceite

1. `cargo test --workspace` e `cargo test --workspace --features tracy` verdes com 0 warnings, incluindo asserts de layout ABI e retrocompatibilidade `.vpack` v2..v10.
2. Simuladores Python (`chunk_ticker_sim.py`, `explosion_sim.py`, `mob_steering_sim.py`, `placement_rules_sim.py`) e suíte existente (`python tests/e2e_vs34/run_e2e.py`) passando sem regressões.
3. Fluxos ponta-a-ponta validados em `mods/core`: planta bloqueada/quebrada sobre pedra, cobre oxidando via random tick sem entidade ECS, muda crescendo para estrutura com clearance check, TNT com blast resistance e reação em cadeia, morcego voando com `MobAerialLocomotion` nativo e herbívoro fugindo de blocos/mobs sem travar em parede ou cair de penhasco.
4. Captura Tracy headless com `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`), `untracked_frees = 0` (`--full-teardown`) e sem regressão de frame time nem spikes nas zonas `chunk_ticker_step` / `mob_perception` / `explosion_wavefront`.
