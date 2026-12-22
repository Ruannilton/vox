# mob-ai-core — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Infraestrutura de Mirror (`RwLock`) e Física Multi-Mob

- [x] **MOB-01 — Migrar `MirrorManager` compartilhado de `Mutex` para `RwLock`**
  - **Depende de**: —
  - **Escopo**:
    - `crates/vox-engine/src/voxel_engine.rs`, `crates/vox-engine/src/voxel_worker.rs`, `crates/vox-engine/src/physics.rs`, `crates/vox-engine/src/ecs.rs` e `crates/vox-engine/src/wasm_ecs_runtime.rs`: trocar `Arc<parking_lot::Mutex<MirrorManager>>` por `Arc<parking_lot::RwLock<MirrorManager>>` (incluindo `MirrorHandle`), usando `.read()` nos leitores (raycast, `VoxelColliderCache::sync_from_mirror`, `is_aabb_ready`, *host functions* WASM) e `.write()` apenas nos pontos de mutação na `voxel_worker`.
  - **Validação**: `cargo test -p vox-engine -- voxel_mirror::tests`, `cargo test -p vox-engine -- physics::tests` e `cargo test -p vox-engine -- wasm_ecs_runtime::tests`.

- [x] **MOB-02 — Parametrizar `move_character_cuboid` e implementar locomoção multi-mob a 60 Hz**
  - **Depende de**: `MOB-01`
  - **Escopo**:
    - `crates/vox-engine/src/physics_world.rs`: introduzir `CharacterControllerConfig { max_step_up, min_step_width, snap_to_ground }` com `player_default()` (`1.05 / 0.25 / 0.5`) e método `move_character_cuboid_with_config(...)` mantendo compatibilidade de `move_character_cuboid`.
    - Criar `crates/vox-engine/src/mob.rs` (e registrar em `crates/vox-engine/src/lib.rs`) com componentes fatiados `MobSpeciesId`, `MobLocomotion` (com `frozen: bool` escalar), `MobVitals`, `MobBrainState`, `MobNavigation`, `MobAnimationIntent`, `MobSpeciesSpec` e `MobSpeciesCatalog`.
    - Implementar `mob_locomotion_system` em `crates/vox-engine/src/mob.rs` e registrar em `FixedTickSet::EveryTick` (`ecs.rs`, zona Tracy `mob_locomotion`): verifica `VoxelColliderCache::is_aabb_ready` sob `mirror.read()`, congela via `locomotion.frozen = true` sem chamar `request_physics_chunks`, aplica gravidade/pulo/autostep via `move_character_cuboid_with_config` e atualiza `PreviousTransform` + `Transform` + `Velocity`.
  - **Validação**: `cargo test -p vox-engine -- physics_world::tests` e `cargo test -p vox-engine -- mob::tests` (gravidade, autostep parametrizado, congelamento em chunk ausente sem streaming e estabilidade de arquétipo).

---

## Fase 2 — Contrato Thin G-Buffer Dinâmico e Proxy Visual de Cubos Coloridos

- [x] **MOB-03 — Reservar `GUIDE_BLOCK_ID_DYNAMIC_ENTITY = 4095u` e blindar shaders de G-Buffer/iluminação/RT**
  - **Depende de**: —
  - **Escopo**:
    - `src/assets/shaders/lib/gbuffer_guides.slang`: adicionar `static const uint GUIDE_BLOCK_ID_DYNAMIC_ENTITY = 4095u;` e `bool is_dynamic_entity_guide(uint block_id)`.
    - `src/assets/shaders/lib/ray_intersection.slang`: em `compute_voxel_ray_origin`, tratar `is_dynamic_entity_guide(block_id)` sem indexar `global_block_registry`, retornando `world_position + normal * 0.01` e `own_voxel = int3(2147483647)`.
    - `src/assets/shaders/lighting.slang` e `src/assets/shaders/render.slang`: em `shade_surface` e `composite_image`, zerar `emission`, pular `voxel_ao` e ignorar `target_highlight` quando `is_dynamic_entity_guide(block_id)` for verdadeiro.
    - `src/assets/shaders/entity_light.slang` e `src/assets/shaders/wavefront_pt.slang`: rejeitar reprojeção temporal quando `is_dynamic_entity_guide(block_id)` ou `is_dynamic_entity_guide(prev_block_id)` for verdadeiro para eliminar *ghosting*.
    - Recompilar `render.spv`, `entity_light.spv`, `wavefront_pt.spv` e `rt.spv` com `-O3`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin\render.spv`, `spirv-val --target-env vulkan1.4 bin\entity_light.spv`, `spirv-val --target-env vulkan1.4 bin\wavefront_pt.spv` e `spirv-val --target-env vulkan1.4 bin\rt.spv`.

- [x] **MOB-04 — Criar `mob_proxy.slang`, ring buffer de instâncias e pipeline Vulkan**
  - **Depende de**: `MOB-03`
  - **Escopo**:
    - `crates/vox-engine/src/voxel_types.rs`: definir `MAX_MOB_PROXY_INSTANCES = 1024`, `#[repr(C)] pub struct MobProxyInstance` (64 B, `Pod`/`Zeroable`) e `#[repr(C)] pub struct MobProxyPushConstants` (matriz `view_projection` + endereço BDA do buffer de instâncias + `instance_count`).
    - Criar `src/assets/shaders/mob_proxy.slang`: mesh shader `[numthreads(32, 1, 1)]` emitindo 1 cubo de corpo (AABB rotacionada por `yaw_radians`) + 1 cubo indicador frontal (`48v / 24t` por mob, `<= 256v / 192t`), e fragment shader gravando `guide_normal_block` com `pack_guide_normal_block(normal, GUIDE_BLOCK_ID_DYNAMIC_ENTITY)` e `albedo_roughness`.
    - `crates/vox-engine/src/voxel_gpu.rs` e `crates/vox-engine/src/voxel_gpu_pipelines.rs`: criar ring buffer host-visible de `MobProxyInstance` por `frames_in_flight` (com paridade de memória Tracy), carregar `bin/mob_proxy.spv` e criar pipeline gráfico mesh compatível com os attachments do G-Buffer (`depth`, `guide_normal_block`, `albedo_roughness`, `CompareOp::LESS`, `depth_write = true`).
  - **Validação**: compilar `mob_proxy.slang` → `bin/mob_proxy.spv` com `-O3`, validar com `spirv-val --target-env vulkan1.4 bin\mob_proxy.spv` e rodar `cargo test -p vox-engine -- voxel_types::tests`.

- [x] **MOB-05 — Integrar `draw_mob_proxies` no `vox-framegraph` e extração interpolada no `EcsWorld`**
  - **Depende de**: `MOB-02`, `MOB-04`
  - **Escopo**:
    - `crates/vox-engine/src/ecs.rs` e `crates/vox-engine/src/mob.rs`: adicionar `MobRenderProxyBuffer` e sistema `extract_mob_render_proxies_system` no `post_fixed_schedule` (zona Tracy `mob_proxy_extract`), interpolando `PreviousTransform → Transform` por `FixedTimeAccumulator::render_alpha` e expondo `EcsWorld::mob_render_proxies(&self) -> &[MobProxyInstance]`.
    - `crates/vox-engine/src/render_graph_bridge.rs`: adicionar `mob_proxies: &'a [MobProxyInstance]` em `WorldFrameInput`, copiar para o ring do frame atual e declarar passe `draw_mob_proxies` (`QueueType::Graphics`, `LOAD` nos attachments do G-Buffer, zona GPU Tracy `MobProxyDraw`) após `draw_mesh_p2`/`hiz_build_p2` e antes de `entity_light`/`wf_raygen`.
    - `crates/vox-app/src/voxapp.rs`: passar `ecs.mob_render_proxies()` em `WorldFrameInput`.
  - **Validação**: `cargo test --workspace` e verificação de compilação com `cargo build --bin vox --features tracy`.

---

## Fase 3 — Janela Local Tri-State, A\* 3D *Time-Sliced* e Guarda de Borda

- [x] **MOB-06 — Implementar `LocalNavWindow` tri-state e solver A\* 3D *time-sliced***
  - **Depende de**: `MOB-02`
  - **Escopo**:
    - Criar `crates/vox-engine/src/mob_nav.rs` (e registrar em `crates/vox-engine/src/lib.rs`) com `LocalNavWindow` extraindo solidez e `block_id` de uma sub-região em torno do mob sob um único `mirror.read()`, marcando qualquer voxel fora de páginas `Materialized` como `Unknown` (intransponível).
    - Implementar `MobPathfinderQueue` (`MAX_ASTAR_EXPANSIONS_PER_TICK = 512`) com avaliação de vizinhos 3D respeitando altura livre da AABB, `max_step_up` e `max_safe_drop`, executando em `FixedTickSet::Fast` ou `EveryTick` (zona Tracy `mob_astar_step`).
  - **Validação**: `cargo test -p vox-engine -- mob_nav::tests` (subida de 1 bloco, rejeição de queda `> max_safe_drop`, tratamento de página `PendingReadback`/ausente como intransponível e retomada *time-sliced* entre múltiplos ticks).

- [x] **MOB-07 — Implementar steering com guarda de borda (20 Hz) e simulador `tools/sim/mob_ai_sim.py`**
  - **Depende de**: `MOB-06`
  - **Escopo**:
    - `crates/vox-engine/src/mob_nav.rs` e `crates/vox-engine/src/ecs.rs`: implementar `mob_steering_system` em `FixedTickSet::Fast` (20 Hz, zona Tracy `mob_steering`) avançando waypoints, atualizando `yaw_radians` e `desired_velocity_xz`, e executando guarda de borda imediata (checagem do chão à frente sob `mirror.read()` — se houver buraco `> max_safe_drop` ou chunk desconhecido, zera intenção horizontal e invalida a rota para replanejamento).
    - Criar `tools/sim/mob_ai_sim.py` simulando cenários determinísticos: A\* tri-state, rejeição de penhasco `> max_safe_drop`, guarda de borda reagindo a bloco quebrado no caminho, histerese da Utility AI e disputa de alvo com reserva TTL.
  - **Validação**: `cargo test -p vox-engine -- mob_nav::tests` e `python tools/sim/mob_ai_sim.py`.

---

## Fase 4 — Utility AI, Reservas TTL, Herbívoro Piloto e Hibernação

- [x] **MOB-08 — Implementar `VoxelReservationTable`, catálogo do herbívoro piloto e Utility AI com histerese**
  - **Depende de**: `MOB-07`
  - **Escopo**:
    - `crates/vox-engine/src/mob.rs`: implementar `VoxelReservationTable` (`try_reserve`, `release_owner`, `prune_expired`) com TTL em ticks e inicialização de `MobSpeciesCatalog` resolvendo `core:grama` e `core:terra` via `BlockNameLookup`.
    - Criar `crates/vox-engine/src/mob_ai.rs` (e registrar em `crates/vox-engine/src/lib.rs` e `ecs.rs`): implementar decaimento de vitais, percepção de jogador (medo/distância) e busca de bloco comestível na janela local, Utility AI com histerese escalonada por `ai_phase` (`FixedTickSet::Medium`/`Slow`, zona Tracy `mob_utility_ai`), executor `Seeking → Moving → Executing` para `Idle`, `Wander`, `Graze` (enfileirando `core:grama` → `core:terra` em `PendingWorldCommands.block_edit_requests` ao concluir) e `Flee`, e atualização de `MobAnimationIntent`.
  - **Validação**: `cargo test -p vox-engine -- mob_ai::tests` (histerese mantém `Graze` até saciedade, `Flee` interrompe `Graze` sob aproximação do jogador, dois mobs não disputam o mesmo voxel reservado e edição `core:grama` → `core:terra` entra em `PendingWorldCommands`).

- [x] **MOB-09 — Implementar hibernação por chunk (`DormantEntityStore`) acoplada a `ChunkUnloaded`/`ChunkLoaded`**
  - **Depende de**: `MOB-08`
  - **Escopo**:
    - `crates/vox-engine/src/mob.rs` e `crates/vox-engine/src/ecs.rs`: implementar `DormantEntityStore` (`dehydrate_mobs_in_chunk`, `hydrate_mobs_in_chunk`) acionado em `WorldLifecycleEvent::ChunkUnloaded` e `ChunkLoaded` dentro de `EcsWorld::step_and_update`, liberando reservas ativas no unload e restaurando posição, espécie, vitais e estado base no reload na mesma sessão.
  - **Validação**: `cargo test -p vox-engine -- mob::tests` (unload de chunk hiberna mob e libera reserva TTL; reload reativa mob preservando vitais e espécie).

- [x] **MOB-10 — Adicionar spawner inicial/debug de herbívoros piloto e cores de diagnóstico por ação**
  - **Depende de**: `MOB-09`, `MOB-05`
  - **Escopo**:
    - `crates/vox-engine/src/mob.rs` e `crates/vox-engine/src/ecs.rs`: implementar spawner determinístico/debug populando herbívoros piloto sobre superfície sólida materializada na bolha inicial ao redor do jogador (respeitando limite máximo de instâncias ativas), e mapear cor de debug em `extract_mob_render_proxies_system` por ação ativa (`Idle`, `Wander`, `Graze`, `Flee`, `Frozen`) com cubo indicador de frente distinto.
  - **Validação**: `cargo test -p vox-engine -- ecs::tests` e `cargo test -p vox-engine -- mob::tests`.

---

## Fase 5 — Validação Integrada, Captura Tracy e Documentação

- [x] **MOB-11 — Executar bateria completa de testes, validação SPIR-V e replay `--full-teardown`**
  - **Depende de**: `MOB-10`
  - **Escopo**:
    - Rodar `cargo test --workspace` e `cargo test --workspace --features tracy` com 0 warnings.
    - Validar `mob_proxy.spv`, `render.spv`, `entity_light.spv`, `wavefront_pt.spv` e `rt.spv` com `spirv-val --target-env vulkan1.4` e executar `python tools/sim/mob_ai_sim.py`.
    - Executar replay headless com `--full-teardown` verificando `EXIT_CODE=0`, `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`.
  - **Validação**: todos os comandos acima verdes sem warnings, `0 VUIDs` e `untracked_frees = 0`.

- [x] **MOB-12 — Rodar captura Tracy comparativa e atualizar documentação raiz**
  - **Depende de**: `MOB-11`
  - **Escopo**:
    - Executar captura headless via `.agents/skills/vox-performance-analysis/scripts/run_perf_capture.ps1` salvando em `bin/debug/<version>/tracy/`, extrair métricas via `extract_tracy_data.py` e comparar performance com a versão anterior (verificando zonas `mob_*` e `MobProxyDraw`).
    - Atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: relatório comparativo Tracy sem regressão de frame time e documentação sincronizada.
