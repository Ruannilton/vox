# conservative-fluids — Plano

## 1. Objetivo

Entregar ponta-a-ponta o sistema de fluidos conservadores 3D da Vox Engine (`ADR-FL1`) em **arquitetura de 3 camadas (Macro / Meso / Micro)**, suportando **oceanos**, **lagos planos** e **rios descendentes** com conservação bit-exata de massa ($\sum \Delta m = 0$), fluxo simétrico por face na CPU autoritativa, identidade `WaterBody` com Modo Reservatório (vasos comunicantes), renderização dedicada Full + Coarse LOD (`r = 24`), partículas Micro, física aquática e extensibilidade data-driven via `.vmod`/`.vpack` v11 e WASM ECS.

## 2. Escopo

- Simuladores Python prévios à integração (`tools/sim/fluid_sim.py` e `tools/sim/hydrology_sim.py`) validando fluxo simétrico por face, pressão hidrostática, *counting islands* 6-vizinhos + Union-Find cross-chunk, BFS alternada de divisão, não-fusão em cachoeiras, Modo Reservatório e hidrografia *Priority-Flood* + D8.
- Schema `.vmod`/`.vpack` v11 com `FluidDefinition` (64 B POD, `fluid_id = 0` sempre vazio), parsing em `tools/vox_mod`/`tools/vox_pack`, definição padrão `mods/core/fluids/water.json` e roundtrip em `tools/vox-mod-studio/src/model.rs`.
- Seção `[fluids]` em `vox.ini` com orçamento revisado (`gpu_fluid_slots = 512` ≈ 66 MiB VRAM + ring buffer Micro `2 MiB`, `max_dense_pages = 256` ≈ 64 MiB RAM) e validação em `config_validate_machine`.
- Macro-rede hidrográfica determinística por região (`512×512` = `16×16` chunks) com cache LRU `HydrologyCache` na `voxel_worker`, *Priority-Flood* (Barnes 2014), D8 + acumulação de drenagem $A(x,z)$, leis de Leopold-Maddock ($w \propto A^{0.4}$, $d \propto A^{0.3}$), `SpringSource`s e upload de `HydroTile` (`128×128×8 B`) via BDA em `BiomeGlobals`.
- Solver conservador 3D CPU (`FluidManager` em `Arc<RwLock<FluidManager>>`) com 3 estados esparsos `FluidChunkStorage::{Empty, UniformStatic, Dense}`, fluxo simétrico por face (dono único por face), pressão hidrostática, fluxo "acordar/dormir" devolvendo slots ao pool, condições de contorno (`OCEAN_BOUNDARY`, `SPRING_SOURCE`, `RIVER_INFLOW_BOUNDARY`, `SINK_OUTFLOW`), deslocamento conservador via BFS (raio ≤ 4) em edições E1 e `DormantFluidStore`.
- Camada de identidade `WaterBodyRegistry` (`voxel_fluid_bodies.rs`): rotulagem inicial 6-vizinhos + Union-Find cross-chunk, fusão Union-Find preservando `id` maior, fila pós-tick + BFS alternada de divisão ($O(\text{lado menor})$), não-fusão em fios de cachoeira e Modo Reservatório (histograma de área por camada Y, vazão por orifício, conservação na entrada/saída).
- Pools GPU BDA (`MacroWaterChunkDesc` sem slot denso para Macro, `fluid_pool` Meso com `512` slots + B1/anti-ABA, ring buffer Micro de `65.536` partículas = `2 MiB`, `coarse_fluid_*`), shaders `fluid_render.slang` + extensão `worldgen_chunk.slang`/`worldgen_lod.slang`/`lod.slang`/`render.slang` e passes no Frame Graph (`fluid_build_wq`, `draw_fluid`, `draw_coarse_fluid`, `fluid_micro_particles`).
- Física aquática (empuxo, natação, correnteza em `PlayerController`, mobs e `rapier3d`), custo aquático em `LocalNavWindow`, syscalls WASM (`host_fluid_get`, `host_fluid_add_mass`), telemetria/HUD e validação completa com captura Tracy.

### Não escopo

- Persistência em disco entre sessões (será acoplada a `BLK-22` quando implementada).
- Refração screen-space por ray-march e cáusticas volumétricas completas.
- Reações químicas entre múltiplos fluidos (ex.: água + lava → obsidiana — extensível via mod WASM futuro).
- Barcos ou veículos flutuantes compostos por múltiplos voxels.
- Erosão dinâmica de terreno esculpida por rios em runtime.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - **Simuladores**: `tools/sim/fluid_sim.py`, `tools/sim/hydrology_sim.py`.
  - **Schema/Pack/Mods**: `crates/vox-vpack/src/{types,format,vmod,lib}.rs`, `tools/vpack/types.odin`, `tools/vox_mod/main.odin`, `tools/vox_pack/builder.odin`, `mods/core/fluids/water.json`, `tools/vox-mod-studio/src/model.rs`.
  - **Engine CPU**: `crates/vox-engine/src/{voxel_hydrology.rs,voxel_fluid.rs,voxel_fluid_bodies.rs,voxel_fluid_gpu.rs,config.rs,voxel_types.rs,voxel_engine.rs,voxel_worker.rs,voxel_lod.rs,voxel_gpu.rs,voxel_gpu_pipelines.rs,render_graph_bridge.rs,ecs.rs,physics.rs,physics_world.rs,mob.rs,mob_nav.rs,gameplay.rs,telemetry.rs,ui_hud.rs}`.
  - **WASM ABI/Runtime**: `crates/vox-mod-abi/src/lib.rs`, `crates/vox-mod-sdk/src/lib.rs`, `crates/vox-engine/src/wasm_ecs_runtime.rs`.
  - **Shaders Slang**: `src/assets/shaders/lib/{constants,gpu_types,bindings}.slang`, `src/assets/shaders/{fluid_render,worldgen_chunk,worldgen_lod,lod,render}.slang`.
- **Estruturas, layouts e interfaces**:
  - `FluidDefinition` (**64 B POD**): `absorption_rgb: [f32; 3]`, `viscosity: f32`, `scattering_tint_and_alpha: [f32; 4]`, `density: f32`, `flow_drag: f32`, `roughness: f32`, `ior: f32`, `emission_and_flags: [f32; 4]` (slot `0` sempre vazio).
  - `HydroTileSample` (**8 B**): `river_bed_y: i16`, `water_surface_y: i16`, `flow_dir_x: i8`, `flow_dir_z: i8`, `water_kind_and_bank: u8` (bits `0..2` = tipo `0` seco/`1` oceano/`2` lago/`3` rio, bits `2..8` = margem), `fluid_id: u8`.
  - `WaterBody` (CPU): `id: u32`, `fluid_id: u8`, `state: WaterBodyState` (`Sleeping`, `Reservoir`, `Active`), `total_volume: u64`, `surface_y: f32`, `bounds_min/max: [i32; 3]`, `is_open_ocean: bool`, `touches_unloaded_boundary: bool`, `layer_areas: Vec<(i32, u32)>` (curva volume→altura por camada Y).
  - `FluidChunkStorage`: `Empty` (0 B), `UniformStatic` (camada Macro, 0 B densos) e `Dense(Box<FluidDensePage>)` (camada Meso, ~256 KiB/página, layout **y-contíguo** `y | z<<5 | x<<10`): `fluid_id: [u8; 32768]`, `mass: [u16; 32768]`, `flow_xz: [[i8; 2]; 32768]`, `local_body_id: [u16; 32768]` + tabela chunk-local `u16 -> WaterBodyId`, `active_bricks: [u32; 32]`, `sleep_counter: [u8; 1024]`.
  - `MacroWaterChunkDesc` (**32 B GPU BDA**): `chunk_world_origin: [i32; 3]`, `water_surface_y: f32`, `fluid_id: u32`, `body_id: u32`, `mask_flags: u32`, `reserved: u32` (renderiza oceanos e lagos Macro sem alocar slot denso no `fluid_pool`).
  - `FluidCellGpu` (`u32`, layout **x-contíguo** `x | z<<5 | y<<10`): bits `0..8` = `fluid_id` | bits `8..16` = `visual_level` (`0..255`) | bits `16..24` = `flow_x` (`i8`) | bits `24..32` = `flow_z` (`i8`).
  - `FluidMicroParticle` (**32 B GPU BDA**): `position: [f32; 3]`, `ttl: f32`, `velocity: [f32; 3]`, `packed_color_size: u32` (ring buffer fixo de `65.536` partículas = `2 MiB` VRAM).
  - `FluidGlobals` (BDA via `RtGlobals.fluid_globals_address`): `fluid_definitions`, `fluid_occupancy_pool`, `fluid_cell_pool`, `fluid_chunk_slots`, `fluid_work_queue`, `macro_water_chunks_address`, `macro_water_chunk_count`, `micro_particles_address`, `micro_particle_state_address`, `coarse_fluid_occupancy_pool`, `coarse_fluid_id_pool`, `coarse_fluid_work_queue`, `camera_fluid_state`.
  - `BiomeGlobals`: estendido com `hydrology_table_address: uint64_t` e `hydrology_table_meta`.
  - Constantes: `FLUID_MASS_UNIT = 1024u16`, `FLUID_MAX_COMPRESSION_PER_LAYER = 16u16`, `FLUID_MASS_HARD_CAP = 32768u16`, `FLUID_SLEEP_TICKS = 8u8`, `FLUID_DISPLACE_BFS_MAX_RADIUS = 4`.
  - Config `[fluids]` em `vox.ini`: `enabled = true`, `sim_hz = 20`, `max_dense_pages = 256` (~64 MiB RAM), `gpu_fluid_slots = 512` (~66 MiB VRAM), `micro_particle_capacity = 65536` (2 MiB VRAM), `active_brick_budget_per_tick = 4096`, `upload_chunks_per_frame = 32`.
  - ABI WASM: `host_fluid_get(x, y, z, out_ptr) -> i32` (incluindo `body_id`) e `host_fluid_add_mass(x, y, z, fluid_id, delta_mass) -> i32`.
- **Invariantes e limites**:
  - Fluxo simétrico por face (1 dono único por face): conservação bit-exata ($\sum \Delta m = 0$) e simetria ±X/±Z em domínio fechado.
  - Preservação de volume bit-exata em divisões, fusões e transições `Active ↔ Reservoir`.
  - Devolução automática de slots Meso (CPU e GPU) ao estabilizar (`Sleeping` / Macro).
  - `fluid_id = 0` sempre vazio; nunca reciclar.
  - Orçamento mesh shader garantido por construção: `256v/192t` no `build_fluid_mesh` (máx. 16 voxels/grupo) e `192v/96t` no `draw_coarse_fluid` (região `2³`).
  - Dispatch achatado / work-queue por item nos shaders (nunca derivar `slot_idx` de `group_id.z / 4` em dispatches 3D).
  - Ciclo de vida B1 + anti-ABA por `(coord, fluid_slot, generation)` e aposentadoria via timeline gráfica para `fluid_pool` e staging ring de upload.
  - `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`; `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`).
  - Zonas Tracy CPU/GPU obrigatórias: `hydrology_build`, `fluid_sim_step`, `fluid_body_topology`, `fluid_upload`, `fluid_build_wq`, `draw_fluid`, `draw_coarse_fluid`, `fluid_micro_particles`.

## 4. Fases

- **Fase 1 — Simuladores de Validação Matemática (`FLU-01`..`FLU-02`)**: validar fluxo simétrico por face, tubo em "U", *counting islands* + Union-Find, BFS alternada, não-fusão em cachoeiras, Modo Reservatório e hidrografia *Priority-Flood* + D8.
- **Fase 2 — Schema `.vmod`/`.vpack` v11, `vox.ini` e Assets Core (`FLU-03`..`FLU-04`)**: estender formato v11, ferramentas Odin/Rust/Mod Studio, `mods/core/fluids/water.json` e `[fluids]` (`gpu_fluid_slots = 512`, Micro `65536`).
- **Fase 3 — Macro-Rede Hidrográfica CPU + Tile BDA (`FLU-05`..`FLU-06`)**: implementar `voxel_hydrology.rs`, cache LRU, `SpringSource`s e exposição BDA de `HydroTile` em `BiomeGlobals`.
- **Fase 4 — Solver Conservador 3D, `WaterBodyRegistry` e Contornos (`FLU-07`..`FLU-09`)**: implementar `FluidManager` (3 estados, fluxo simétrico por face, acordar/dormir), `WaterBodyRegistry` (Union-Find, BFS alternada, Modo Reservatório) e contornos/deslocamento E1.
- **Fase 5 — Pools GPU, Shaders Worldgen + Render Macro/Meso e Camada Micro (`FLU-10`..`FLU-12`)**: `voxel_fluid_gpu.rs` (`MacroWaterChunkDesc`, `512` slots Meso B1/anti-ABA, ring Micro `2 MiB`), `fluid_render.slang` (Macro Gerstner + Meso WBOIT `256v/192t` + subaquático) e partículas balísticas Micro.
- **Fase 6 — Coarse LOD de Fluidos e Integração no Frame Graph (`FLU-13`..`FLU-14`)**: `coarse_fluid_*` em `lod.slang`/`voxel_lod.rs` (dither Bayer 250 ms) e registro completo de `fluid_build_wq`, `draw_fluid`, `draw_coarse_fluid` e `fluid_micro_particles` em `render_graph_bridge.rs`.
- **Fase 7 — Física Aquática, IA de Mobs, Gameplay e ABI WASM (`FLU-15`..`FLU-16`)**: empuxo/natação/correnteza, custo aquático em `LocalNavWindow` e syscalls WASM `host_fluid_get`/`host_fluid_add_mass`.
- **Fase 8 — Validação E2E, `--full-teardown`, Captura Tracy e Documentação (`FLU-17`..`FLU-18`)**: `spirv-val`, `cargo test`, replay `--full-teardown`, captura Tracy `conservative_fluids.tracy` comparada com baseline e atualização da documentação consolidada.

## 5. Critérios de Aceite

1. `python tools/sim/fluid_sim.py` e `python tools/sim/hydrology_sim.py` passam 100% (fluxo simétrico, conservação bit-exata, BFS alternada, Modo Reservatório, *Priority-Flood* plano e rios descendentes).
2. Todos os shaders `.spv` (incluindo `fluid_render.spv`) compilados com `-O3` passam em `spirv-val --target-env vulkan1.4`.
3. `cargo test --workspace` e `cargo test --workspace --features tracy` verdes com 0 warnings.
4. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` em `--full-teardown`.
5. Captura Tracy `conservative_fluids.tracy` gerada e comparada com a baseline anterior sem regressão não justificada de frame time.
