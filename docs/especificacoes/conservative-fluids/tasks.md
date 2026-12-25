# conservative-fluids — Tasks

Checklist de execução derivado de [`plan.md`](plan.md) e [`ADR-FL1`](../../decisoes/ADR-FL1-sistema-fluidos-conservadores.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, ordem de declaração, visibilidade mínima, layouts da Regra 8, B1/anti-ABA e paridade Tracy).
- Nos shaders de fluido, usar dispatch achatado ou work-queue por item (nunca derivar `slot_idx` de `group_id.z / 4` em dispatches 3D).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Simuladores de Validação Matemática

- [x] **FLU-01 — Criar e validar simulador `tools/sim/fluid_sim.py`**
  - **Depende de**: —
  - **Escopo**: simular o solver conservador 3D em 2 fases com **fluxo simétrico por face** (`FLUID_MASS_UNIT = 1024`, `FLUID_MAX_COMPRESSION_PER_LAYER = 16`, `FLUID_MASS_HARD_CAP = 32768`), testando conservação bit-exata ($\sum \Delta m = 0$), simetria ±X/±Z, tubo em "U" (pressão hidrostática), *counting islands* 6-vizinhos + Union-Find cross-chunk, **BFS alternada** de divisão ($O(\text{lado menor})$, preservação do `id` maior, baía isolada por dique desconectada do oceano), não-fusão em fio de cachoeira, **Modo Reservatório** (curva volume→altura + vazão por orifício + conservação na entrada/saída), deslocamento BFS (raio ≤ 4) e *sleeping* com devolução de slot.
  - **Validação**: `python tools/sim/fluid_sim.py` sai com código 0 e 100% dos invariantes aprovados.

- [x] **FLU-02 — Criar e validar simulador `tools/sim/hydrology_sim.py`**
  - **Depende de**: —
  - **Escopo**: simular geração da região macro `512×512` (grade `65×65` passo 8 + halo 128), *Priority-Flood* (Barnes 2014) para lagos planos acima de `sea_level`, D8 + acumulação de drenagem $A(x,z)$, monotonicidade descendente de rios, leis de Leopold-Maddock ($w \propto A^{0.4}$, $d \propto A^{0.3}$), emissão de `SpringSource`s e rasterização de `HydroTile` (`128×128×8 B`).
  - **Validação**: `python tools/sim/hydrology_sim.py` sai com código 0 com zero inversões de gradiente nos rios e lagos nivelados.

## Fase 2 — Schema `.vmod`/`.vpack` v11, `vox.ini` e Assets Core

- [x] **FLU-03 — Estender schema `.vmod`/`.vpack` v11 com `FluidDefinition` e `mods/core/fluids/water.json`**
  - **Depende de**: `FLU-01`, `FLU-02`
  - **Escopo**: adicionar `FluidDefinition` (64 B POD, slot `0` sempre vazio) e seção de fluidos em `crates/vox-vpack/src/{types,format,vmod,lib}.rs` (decode retrocompatível v2–v10), `tools/vpack/types.odin`, `tools/vox_mod/main.odin`, `tools/vox_pack/builder.odin`, criar `mods/core/fluids/water.json` (água padrão: `ior=1.333`, absorção espectral, densidade, viscosidade) e adicionar roundtrip em `tools/vox-mod-studio/src/model.rs`.
  - **Validação**: build de `vox-mod`/`vox-pack`, empacotamento `core.vmod` → `bin/game.vpack` v11 e `cargo test -p vox-vpack`.

- [x] **FLU-04 — Adicionar seção `[fluids]` em `vox.ini` e provisionamento em `config.rs`**
  - **Depende de**: `FLU-03`
  - **Escopo**: adicionar em `crates/vox-engine/src/config.rs` os campos `enabled`, `sim_hz` (default `20`), `max_dense_pages` (default `256` ≈ 64 MiB RAM), `gpu_fluid_slots` (default `512` ≈ 66 MiB VRAM), `micro_particle_capacity` (default `65536` = 2 MiB VRAM), `active_brick_budget_per_tick` (default `4096`), `upload_chunks_per_frame` (default `32`), contabilizar memória em `config_validate_machine` e atualizar `vox.ini` quando aplicável.
  - **Validação**: `cargo test -p vox-engine config` validando defaults, limites e soma de budgets VRAM/RAM.

## Fase 3 — Macro-Rede Hidrográfica CPU + Tile BDA

- [x] **FLU-05 — Implementar `voxel_hydrology.rs` com cache LRU e extração de nascentes**
  - **Depende de**: `FLU-02`, `FLU-04`
  - **Escopo**: criar `crates/vox-engine/src/voxel_hydrology.rs` com `HydroTileSample` (8 B), `HydroTile` (`128×128`), `SpringSource`, `HydrologyCache` (LRU na `voxel_worker`), avaliação da grade `65×65` + halo 128 via `worldgen_column_topographic_cpu`, *Priority-Flood*, D8, acumulação de drenagem, Leopold-Maddock e zone Tracy `hydrology_build`.
  - **Validação**: testes unitários em `voxel_hydrology.rs` validando determinismo por seed, lagos planos, monotonicidade dos rios e teto do cache LRU.

- [x] **FLU-06 — Expor tabela de `HydroTile`s via BDA em `BiomeGlobals`**
  - **Depende de**: `FLU-05`
  - **Escopo**: estender `BiomeGlobals` em `crates/vox-vpack/src/types.rs`, `crates/vox-engine/src/voxel_types.rs`, `crates/vox-engine/src/voxel_gpu_uploads.rs` e `src/assets/shaders/lib/gpu_types.slang` com `hydrology_table_address: uint64_t` e `hydrology_table_meta`; subir tiles sob demanda na `voxel_worker`/`voxel_fluid_gpu.rs` mantendo paridade Tracy de VRAM.
  - **Validação**: `cargo test -p vox-engine` verificando `size_of`/alinhamento de `BiomeGlobals` e lookup correto de tile na fronteira de regiões `512×512`.

## Fase 4 — Solver Conservador 3D, `WaterBodyRegistry` e Contornos

- [x] **FLU-07 — Implementar `FluidManager` e fluxo simétrico por face em `voxel_fluid.rs`**
  - **Depende de**: `FLU-01`, `FLU-04`
  - **Escopo**: criar `crates/vox-engine/src/voxel_fluid.rs` com `FluidChunkStorage::{Empty, UniformStatic, Dense}`, `FluidDensePage` (layout y-contíguo `y | z<<5 | x<<10`, `fluid_id`, `mass`, `flow_xz`, `local_body_id`, `active_bricks: [u32; 32]`, `sleep_counter: [u8; 1024]`), pool `max_dense_pages`, `DormantFluidStore`, solver 2 fases com **fluxo simétrico por face** (dono único por face) + pressão hidrostática, fluxo "acordar/dormir" devolvendo slot ao pool e zone Tracy `fluid_sim_step`.
  - **Validação**: testes unitários em `voxel_fluid.rs` comprovando $\sum \Delta m = 0$ bit-exato, simetria ±X/±Z, tubo em "U", sleeping com devolução de slot e `DormantFluidStore`.

- [ ] **FLU-08 — Implementar `WaterBodyRegistry` e Modo Reservatório em `voxel_fluid_bodies.rs`**
  - **Depende de**: `FLU-07`
  - **Escopo**: criar `crates/vox-engine/src/voxel_fluid_bodies.rs` com `WaterBody`, *counting islands* 6-vizinhos + Union-Find cross-chunk na carga inicial, fusão Union-Find (preservando `id` maior), fila de eventos pós-tick + **BFS alternada** de divisão ($O(\text{lado menor})$, preservando `id` e `is_open_ocean` do lado maior), não-fusão em fios de cachoeira, **Modo Reservatório** (histograma `layer_areas`, vazão por orifício, conservação exata na entrada/saída) e zone Tracy `fluid_body_topology`.
  - **Validação**: testes unitários validando *counting islands*, fusão/divisão preservando volume total e `id` maior, não-fusão em cachoeira e entrada/saída do Modo Reservatório.

- [ ] **FLU-09 — Integrar condições de contorno e deslocamento conservador E1**
  - **Depende de**: `FLU-05`, `FLU-07`, `FLU-08`
  - **Escopo**: conectar `HydrologyCache`, `voxel_edit.rs` e `voxel_worker.rs` ao `FluidManager`/`WaterBodyRegistry`: chunks oceânicos nascem em `UniformStatic` (`is_open_ocean = true`, `OCEAN_BOUNDARY` em `y <= sea_level` apenas na borda externa), baías isoladas por dique perdem `is_open_ocean` e secam, lagos fechados conservam massa, `SPRING_SOURCE` piezométrico (`discharge_per_tick`/`head_y`), `RIVER_INFLOW_BOUNDARY`/`SINK_OUTFLOW`; ao colocar sólido em fluido via E1, deslocamento BFS conservador (raio ≤ 4) e enfileiramento de divisão/fusão pós-tick.
  - **Validação**: testes unitários validando baía isolada secando, nascente represada estabilizando em `head_y`, rio contínuo e deslocamento E1 com `mass_before == mass_after`.

## Fase 5 — Pools GPU, Shaders Worldgen + Render Macro/Meso e Camada Micro

- [x] **FLU-10 — Implementar `voxel_fluid_gpu.rs` (Macro descriptors, Meso `512` slots B1, Micro ring)**
  - **Depende de**: `FLU-06`, `FLU-08`
  - **Escopo**: criar `crates/vox-engine/src/voxel_fluid_gpu.rs` gerenciando `fluid_definitions`, `MacroWaterChunkDesc` (32 B, zero slot denso para Macro), `fluid_occupancy_pool`/`fluid_cell_pool` Meso (`512` slots, x-contíguo `x | z<<5 | y<<10`, devolução de slot ao dormir, staging ring `upload_chunks_per_frame`, anti-ABA `(coord, fluid_slot, generation)` + aposentadoria pela timeline gráfica), ring buffer fixo Micro (`65.536` `FluidMicroParticle`s × 32 B = `2 MiB`), `camera_fluid_state`, `FluidGlobals` via `RtGlobals.fluid_globals_address`, hooks VRAM `tracy-client` e zone Tracy `fluid_upload`.
  - **Validação**: `cargo test -p vox-engine --features tracy` validando ciclo B1, conversão y-contíguo → x-contíguo, devolução de slots e `untracked_frees = 0`.

- [x] **FLU-11 — Estender worldgen Slang e criar `fluid_render.slang` (Macro + Meso) + subaquático**
  - **Depende de**: `FLU-06`, `FLU-10`
  - **Escopo**: atualizar `src/assets/shaders/lib/{constants,gpu_types,bindings}.slang`, estender `worldgen_chunk.slang` e `worldgen_lod.slang` para esculpir leitos/cotas usando `HydroTile` BDA, criar `src/assets/shaders/fluid_render.slang` com caminho **Macro** (superfície analítica Gerstner/normais animadas) e caminho **Meso** (`build_fluid_work_queue`, `finalize_fluid_work_queue`, `build_fluid_mesh` com máx. 16 voxels/grupo respeitando `256v/192t` e dispatch achatado/work-queue, `shade_fluid` WBOIT com Beer-Lambert via `depth_image`, normal animada por fluxo, Fresnel Schlick `ior=1.333`, GGX solar e espuma), e adicionar pós-processamento subaquático em `composite_image` (`render.slang`).
  - **Validação**: compilação `slangc -O3` e `spirv-val --target-env vulkan1.4` em todos os `.spv` alterados e em `bin/fluid_render.spv`.

- [ ] **FLU-12 — Implementar Camada Micro de partículas balísticas**
  - **Depende de**: `FLU-10`, `FLU-11`
  - **Escopo**: adicionar compute de emissão e atualização balística (`TTL` curto, gravidade, colisão simples) para respingos na base de cachoeiras e corredeiras no ring buffer fixo (`65.536` partículas, `2 MiB` VRAM), com render WBOIT restrito ao frustum próximo e zero alteração de massa no solver CPU.
  - **Validação**: compilação `slangc -O3` + `spirv-val --target-env vulkan1.4` e verificação de wrap-around do ring buffer sem overflow.

## Fase 6 — Coarse LOD de Fluidos e Integração no Frame Graph

- [ ] **FLU-13 — Estender Coarse LOD `8³` para oceanos, lagos e rios**
  - **Depende de**: `FLU-11`
  - **Escopo**: adicionar `coarse_fluid_occupancy_pool` (`16 words/slot`, x-contíguo `8³`), `coarse_fluid_id_pool` e `coarse_fluid_work_queue` em `voxel_lod.rs`, `voxel_fluid_gpu.rs` e `src/assets/shaders/lod.slang` (orçamento `192v/96t` por região `2³`, transição dither Bayer 250 ms complementar na fronteira full↔coarse).
  - **Validação**: compilação `slangc -O3` + `spirv-val --target-env vulkan1.4` em `lod.spv`/`worldgen_lod.spv` e teste unitário de agregação coarse de água.

- [ ] **FLU-14 — Integrar passes de fluidos no Frame Graph**
  - **Depende de**: `FLU-11`, `FLU-12`, `FLU-13`
  - **Escopo**: registrar pipelines em `crates/vox-engine/src/voxel_gpu_pipelines.rs` e `voxel_gpu.rs` (Reversed-Z `CompareOp::GREATER`, `depth_write = false`, WBOIT `oit_accum`/`oit_reveal`), declarar e conectar `fluid_build_wq`, `draw_fluid` (Macro + Meso), `draw_coarse_fluid` e `fluid_micro_particles` em `crates/vox-engine/src/render_graph_bridge.rs` com barreiras `sync2`, tags de telemetria (`telemetry.rs`), contadores HUD (`ui_hud.rs`) e zonas GPU Tracy.
  - **Validação**: `cargo build --bin vox` e `cargo build --bin vox --features tracy` com 0 warnings e reflexão `rspirv-reflect` válida.

## Fase 7 — Física Aquática, IA de Mobs, Gameplay e ABI WASM

- [ ] **FLU-15 — Integrar empuxo, natação, correnteza e navegação aquática**
  - **Depende de**: `FLU-07`, `FLU-14`
  - **Escopo**: compartilhar `Arc<RwLock<FluidManager>>` com `ecs.rs`, `physics.rs`, `physics_world.rs`, `mob.rs`, `mob_nav.rs` e `gameplay.rs`; aplicar empuxo, arrasto, correnteza (`flow_xz`) e natação (Space para subir) em `PlayerController`, mobs e corpos `rapier3d`; adicionar custo aquático em `LocalNavWindow`; atualizar `camera_fluid_state` para transição subaquática limpa.
  - **Validação**: testes unitários em `physics_world.rs`/`mob_nav.rs` validando empuxo, correnteza empurrando corpo e custo aquático no A\*.

- [x] **FLU-16 — Expor ABI WASM ECS para consulta e manipulação conservadora de fluidos**
  - **Depende de**: `FLU-08`, `FLU-15`
  - **Escopo**: adicionar `host_fluid_get(x, y, z, out_ptr) -> i32` (retornando `fluid_id`, `mass`, `flow_xz`, `body_id`) e `host_fluid_add_mass(x, y, z, fluid_id, delta_mass) -> i32` em `crates/vox-mod-abi/src/lib.rs`, wrappers seguros em `crates/vox-mod-sdk/src/lib.rs` e implementação sandboxed em `crates/vox-engine/src/wasm_ecs_runtime.rs` (acordando bricks afetados e debitando fuel).
  - **Validação**: `cargo test -p vox-mod-abi -p vox-mod-sdk -p vox-engine wasm_ecs`.

## Fase 8 — Validação E2E, Teardown, Tracy e Documentação

- [x] **FLU-17 — Validar shaders SPIR-V, simuladores e testes unitários**
  - **Depende de**: `FLU-14`, `FLU-15`, `FLU-16`
  - **Escopo**: executar `python tools/sim/fluid_sim.py`, `python tools/sim/hydrology_sim.py`, `spirv-val --target-env vulkan1.4` em todos os `.spv`, `cargo test --workspace` e `cargo test --workspace --features tracy`.
  - **Validação**: todos os comandos saem com código 0 e 0 warnings.

- [ ] **FLU-18 — Validar `--full-teardown`, capturar Tracy e atualizar documentação**
  - **Depende de**: `FLU-17`
  - **Escopo**: rodar replay headless com `--full-teardown` confirmando `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0`, capturar `conservative_fluids.tracy` via `run_perf_capture.ps1`, extrair/comparar métricas com baseline via `extract_tracy_data.py` e atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: `log.txt` limpo (`0 VUIDs`, `untracked_frees = 0`) e relatório comparativo Tracy registrado.
