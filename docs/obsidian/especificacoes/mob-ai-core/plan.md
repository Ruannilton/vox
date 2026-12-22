# mob-ai-core — Plano

## 1. Objetivo

Implementar a Etapa 1 (comportamental) do suporte a mobs na Vox Engine: locomoção cinemática multi-entidade sobre `rapier3d`, navegação voxel A\* 3D *time-sliced* com guarda de borda sobre o contrato tri-state do `MirrorManager`, Utility AI nativa com histerese e reserva de alvos com TTL, hibernação em sessão por chunk e proxy visual por cubos coloridos integrado ao Thin G-Buffer (`GUIDE_BLOCK_ID_DYNAMIC_ENTITY = 4095u`), validado por um herbívoro piloto (`Idle`, `Wander`, `Graze` editando `core:grama` → `core:terra` e `Flee` do jogador).

## 2. Escopo

- **Proxy visual e contrato definitivo do Thin G-Buffer**: reservar `GUIDE_BLOCK_ID_DYNAMIC_ENTITY = 4095u` (`0xFFFu`) em `lib/gbuffer_guides.slang`, proteger consumidores contra OOB/AO/highlight (`render.slang`, `lighting.slang`, `lib/ray_intersection.slang`), rejeitar histórico temporal para pixels dinâmicos (`entity_light.slang`, `wavefront_pt.slang`) e adicionar o passe `draw_mob_proxies` no `vox-framegraph` (após `draw_mesh_p2`/`hiz_build_p2`, antes de `entity_light`/`wf_raygen`) renderizando cubos coloridos dimensionados pela AABB com indicador frontal de `yaw`, interpolados por `PreviousTransform → Transform` via `render_alpha` e cor opcional por ação ativa.
- **Física e locomoção multi-mob (`rapier3d 0.36`)**: parametrizar `PhysicsWorld::move_character_cuboid` com `CharacterControllerConfig` (`max_step_up`, `min_step_width`, `snap_to_ground`) e implementar `mob_locomotion_system` a 60 Hz (`FixedTickSet::EveryTick`) com congelamento via campo escalar `frozen` quando a AABB intersectar chunks não prontos no `VoxelColliderCache` (sem solicitar streaming de chunks fora da bolha do jogador).
- **Concorrência do Mirror e navegação voxel**: migrar `MirrorManager` de `parking_lot::Mutex` para `parking_lot::RwLock`, implementar extrator em lote `LocalNavWindow` sob leitura única com contrato tri-state estrito (página ausente ou `PendingReadback` = intransponível), solver **A\* 3D *time-sliced*** com orçamento global de expansões por tick (`max_step_up` e `max_safe_drop`) e **guarda de borda** no steering a 20 Hz (`FixedTickSet::Fast`).
- **Utility AI nativa, reservas e ciclo de vida**: componentes ECS fatiados e estáveis sem tags transitórias (`MobSpeciesId`, `MobLocomotion`, `MobVitals`, `MobBrainState`, `MobNavigation`, `MobAnimationIntent`), catálogo de espécies em Rust (herbívoro piloto resolvendo `core:grama` e `core:terra` via `BlockNameLookup`), Utility AI com histerese e *staggering* por `ai_phase` (`FixedTickSet::Medium`/`Slow`), `VoxelReservationTable` com TTL em ticks, edição `core:grama` → `core:terra` via `PendingWorldCommands`, spawner inicial/debug determinístico na bolha materializada e `DormantEntityStore` acoplado a `WorldLifecycleEvent::ChunkUnloaded`/`ChunkLoaded`.
- **Simulador Python e observabilidade**: criar `tools/sim/mob_ai_sim.py` (validando A\* tri-state, `max_safe_drop`, guarda de borda, histerese e reservas TTL) e instrumentar zonas Tracy CPU (`mob_locomotion`, `mob_steering`, `mob_astar_step`, `mob_utility_ai`, `mob_proxy_extract`) e GPU (`MobProxyDraw`).

### Não escopo

- Malhas articuladas `.vmesh`/rig/esqueleto, tags de bloco e `mobs/*.json` no `.vmod`/`.vpack` (`BLK-50` — Etapa 2).
- Sistema de animação híbrido (clipes TRS, stop-motion 3D, 2-bone IK), controlador completo IA→Animação e exposição na `vox-mod-abi`/WASM (`BLK-51` — Etapa 3).
- Sombras RT ou proxies de mobs em `wf_shadow_traverse` / `wf_intersect` (`BLK-50`/`BLK-51`).
- Persistência em disco entre sessões (`BLK-22`).
- Combate, dano letal, loot ou ecossistema predador-presa.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - Engine (novos): `crates/vox-engine/src/mob.rs`, `crates/vox-engine/src/mob_nav.rs`, `crates/vox-engine/src/mob_ai.rs`.
  - Engine (alterados): `crates/vox-engine/src/lib.rs`, `crates/vox-engine/src/voxel_mirror.rs`, `crates/vox-engine/src/voxel_engine.rs`, `crates/vox-engine/src/voxel_worker.rs`, `crates/vox-engine/src/physics.rs`, `crates/vox-engine/src/physics_world.rs`, `crates/vox-engine/src/ecs.rs`, `crates/vox-engine/src/wasm_ecs_runtime.rs`, `crates/vox-engine/src/voxel_types.rs`, `crates/vox-engine/src/voxel_gpu.rs`, `crates/vox-engine/src/voxel_gpu_pipelines.rs`, `crates/vox-engine/src/render_graph_bridge.rs`.
  - App: `crates/vox-app/src/voxapp.rs`.
  - Shaders: `src/assets/shaders/lib/constants.slang`, `src/assets/shaders/lib/gbuffer_guides.slang`, `src/assets/shaders/lib/ray_intersection.slang`, `src/assets/shaders/lighting.slang`, `src/assets/shaders/render.slang`, `src/assets/shaders/entity_light.slang`, `src/assets/shaders/wavefront_pt.slang`, `src/assets/shaders/mob_proxy.slang` (novo).
  - Simulador: `tools/sim/mob_ai_sim.py` (novo).

- **Estruturas, componentes e interfaces**:
  - **Sentinela de G-Buffer (`lib/gbuffer_guides.slang`)**: `GUIDE_BLOCK_ID_DYNAMIC_ENTITY = 4095u` (`0xFFFu`) e `bool is_dynamic_entity_guide(uint block_id)`.
  - **Instância de Proxy GPU (`voxel_types.rs` / `mob_proxy.slang`)**:
    - `#[repr(C)] pub struct MobProxyInstance` (64 bytes, `Pod`/`Zeroable`, enviado via ring host-visible por `frames_in_flight` + BDA em `MobProxyGlobals`):
      - `center_world: [f32; 3]`, `yaw_radians: f32`
      - `half_extents: [f32; 3]`, `body_color_rgba: u32`
      - `heading_color_rgba: u32`, `flags: u32`, `reserved: [u32; 6]`
  - **Física cinemática (`physics_world.rs`)**:
    - `pub struct CharacterControllerConfig { pub max_step_up: f32, pub min_step_width: f32, pub snap_to_ground: f32 }` com `CharacterControllerConfig::player_default()` mantendo `1.05 / 0.25 / 0.5`.
    - `PhysicsWorld::move_character_cuboid_with_config(...)` (preservando `move_character_cuboid` delegando para `player_default()`).
  - **Catálogo de espécies (`mob.rs`)**:
    - `pub struct MobSpeciesSpec` em `#[derive(Resource)] pub struct MobSpeciesCatalog`: `id`, `name`, `half_extents: Vec3`, `walk_speed: f32`, `flee_speed: f32`, `max_step_up: u8`, `max_safe_drop: u8`, `perception_radius: i32`, `flee_trigger_distance: f32`, `flee_safe_distance: f32`, `edible_block_ids: Vec<u16>`, `grazed_replacement_block_id: u32`, `base_color_rgba: u32`, `hysteresis_bonus: f32`, `hunger_decay_per_second: f32`, `graze_duration_seconds: f32`, `graze_satiety_gain: f32`.
  - **Componentes ECS fatiados (`mob.rs`, sem tags transitórias)**:
    - `#[repr(C)] pub struct MobSpeciesId(pub u16)`
    - `pub struct MobLocomotion { pub desired_velocity_xz: [f32; 2], pub velocity: Vec3, pub yaw_radians: f32, pub grounded: bool, pub frozen: bool, pub jump_requested: bool, pub max_step_up: f32, pub min_step_width: f32, pub snap_to_ground: f32, pub half_extents: Vec3 }`
    - `#[repr(C)] pub struct MobVitals { pub health: f32, pub hunger: f32, pub fear: f32, pub energy: f32, pub ai_phase: u16, pub reserved: u16 }` (vitais normalizados em `[0.0, 1.0]`).
    - `#[repr(C)] pub struct MobBrainState { pub active_action: u8, pub sub_stage: u8, pub reserved: u16, pub action_timer: f32, pub hysteresis_bonus: f32, pub target_voxel: [i32; 3], pub has_target_voxel: u32, pub target_entity_bits: u64 }` (`active_action`: `0=Idle, 1=Wander, 2=Graze, 3=Flee`; `sub_stage`: `0=Seeking, 1=Moving, 2=Executing`).
    - `pub struct MobNavigation { pub waypoints: Vec<[i32; 3]>, pub current_waypoint: usize, pub path_status: PathStatus, pub pending_goal: Option<[i32; 3]>, pub replan_cooldown_ticks: u32, pub edge_blocked_ticks: u32 }` (exclusivo nativo).
    - `#[repr(C)] pub struct MobAnimationIntent { pub action_id: u8, pub sub_stage: u8, pub grounded: u8, pub frozen: u8, pub speed_ratio: f32, pub look_target: [f32; 3], pub has_look_target: u32 }` (contrato de entrada pronto para a Etapa 3).
  - **Resources ECS (`mob.rs`, `mob_nav.rs`)**:
    - `MobSpeciesCatalog`, `MobPathfinderQueue` (`MAX_ASTAR_EXPANSIONS_PER_TICK = 512`), `VoxelReservationTable` (`HashMap<[i32; 3], ReservationEntry>` com expiração em ticks), `DormantEntityStore` (`HashMap<ChunkCoordinate, Vec<DormantMobRecord>>`), `MobRenderProxyBuffer` (`Vec<MobProxyInstance>` extraído em `post_fixed_schedule`).

- **Invariantes e limites**:
  - Orçamento mesh shader em `mob_proxy.slang`: `1` cubo corpo + `1` cubo indicador frontal = `48 vértices / 24 triângulos` por mob (`<= 256v / 192t` garantido por construção — Regra 6).
  - `MAX_MOB_PROXY_INSTANCES = 1024` (`64 KiB` por frame em voo no ring buffer host-visible, `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`).
  - Contrato tri-state estrito do `MirrorManager`: `voxel_get` retornando `None` (página ausente ou `PendingReadback`) é sempre tratado como **intransponível** em `LocalNavWindow`, A\* e guarda de borda.
  - Ownership do mundo exclusivo na `voxel_worker` (Regra 12): mobs só alteram voxels via `PendingWorldCommands.block_edit_requests` e nunca solicitam streaming de chunks novos.
  - Estabilidade de arquétipos: nenhuma inserção/remoção de componentes-tag em transições de IA ou congelamento (`frozen` é campo escalar em `MobLocomotion`).
  - Zero comentários no código (exceto máscara de bit — Regra 0) e visibilidade mínima (Regra 10).
  - Paridade Tracy: zones CPU (`mob_locomotion`, `mob_steering`, `mob_astar_step`, `mob_utility_ai`, `mob_proxy_extract`) e GPU (`MobProxyDraw`).

## 4. Fases

- **Fase 1 — Infraestrutura de Mirror (`RwLock`) e Física Multi-Mob (`MOB-01`..`MOB-02`)**: migrar `MirrorManager` para `RwLock`, parametrizar `move_character_cuboid` com `CharacterControllerConfig` e implementar componentes base + stepper cinemático multi-mob com congelamento sem streaming. Gate: `cargo test -p vox-engine -- mob::tests` e `physics_world::tests` verdes.
- **Fase 2 — Contrato Thin G-Buffer Dinâmico e Proxy Visual de Cubos Coloridos (`MOB-03`..`MOB-05`)**: sentinela `4095u` + guardas OOB/AO/highlight/temporal nos shaders, `mob_proxy.slang` + ring buffer + passe `draw_mob_proxies` no `vox-framegraph` + wiring em `voxapp.rs`. Gate: `spirv-val --target-env vulkan1.4` em todos os `.spv` alterados/novos e `cargo test --workspace` verde.
- **Fase 3 — Janela Local Tri-State, A\* 3D *Time-Sliced* e Guarda de Borda (`MOB-06`..`MOB-07`)**: `LocalNavWindow`, solver A\* 3D com orçamento/tick (`max_step_up`/`max_safe_drop`), steering + guarda de borda a 20 Hz e simulador `tools/sim/mob_ai_sim.py`. Gate: `cargo test -p vox-engine -- mob_nav::tests` e `python tools/sim/mob_ai_sim.py` aprovados.
- **Fase 4 — Utility AI, Reservas TTL, Herbívoro Piloto e Hibernação (`MOB-08`..`MOB-10`)**: `VoxelReservationTable`, catálogo do herbívoro piloto, Utility AI com histerese + *staggering* (`Idle`/`Wander`/`Graze`/`Flee`), `MobAnimationIntent`, `DormantEntityStore` e spawner determinístico/debug na bolha materializada. Gate: `cargo test -p vox-engine -- mob_ai::tests` e testes integrados em `ecs::tests` verdes.
- **Fase 5 — Validação Integrada, Captura Tracy e Documentação (`MOB-11`..`MOB-12`)**: suíte completa (com e sem `--features tracy`), replay `--full-teardown` (`0 VUIDs`, `untracked_frees = 0`), captura Tracy comparativa e atualização da documentação raiz.

## 5. Critérios de Aceite

1. `cargo test --workspace` e `cargo test --workspace --features tracy` verdes com 0 warnings.
2. `mob_proxy.spv` e shaders alterados (`render.spv`, `entity_light.spv`, `wavefront_pt.spv`, `rt.spv`) compilados com `-O3` (0 warnings) e validados com `spirv-val --target-env vulkan1.4`; `python tools/sim/mob_ai_sim.py` aprovado.
3. Replay headless com `--full-teardown` encerrando com `EXIT_CODE=0`, `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`.
4. Captura Tracy em `bin/debug/<version>/tracy/` validando todas as novas zones CPU/GPU sem regressão de frame time frente à versão anterior.
