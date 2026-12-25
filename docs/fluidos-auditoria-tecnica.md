# Documentação Técnica e Auditoria — Sistema de Fluidos (Vox Engine)

> Documento técnico consolidado a partir do código-fonte atual (Vulkan 1.4 / Rust / Slang) para auditoria arquitetural, numérica e de performance do subsistema de fluidos.

---

## 1. Visão Geral e Arquitetura em 3 Camadas

O subsistema de fluidos é estruturado em três camadas complementares:

1. **Macro (Hidrologia Topográfica 2D)**: gera e armazena mapas de superfície de água (oceanos, lagos e rios), direção de fluxo e leito escavado por região (`512×512` voxels). É consumido na GPU pelo `worldgen` para escavar leitos e pelo mesh shader `build_macro_fluid_mesh` para renderizar água distante/inalterada.
2. **Meso (Simulação 3D Conservativa em CPU + Renderização por Voxel na GPU)**: executa um solver conservativo em ponto fixo (`u16`) em thread dedicada (`vox-fluid-sim`) sobre chunks hidratados sob demanda (`FluidDensePage`), com campo de correnteza (`drain_dist`), compressão hidrostática vertical e sincronização assíncrona via `FluidBridge` para a GPU.
3. **Micro / Coarse (Infraestrutura Alocada)**: buffers VRAM, structs ABI e shaders/pipelines para partículas micro (`fluid_particles.slang`) e água em LOD coarse (`build_coarse_fluid_mesh`) estão criados, mas **não estão despachados** no render loop atual.

```mermaid
flowchart TD
    WG_CPU["CPU Topográfica<br/>worldgen_column_topographic_cpu"] --> HYDRO["voxel_hydrology.rs<br/>HydroTile (128x128 texels / 512x512 voxels)"]
    HYDRO -->|"4x4 regioes [-2..=1] no boot"| GPU_HYDRO["voxel_gpu_uploads.rs<br/>hydrology_table_header/slots/tiles"]
    GPU_HYDRO --> WG_GPU["worldgen_chunk.slang<br/>apply_hydrology_carve_cached"]
    GPU_HYDRO --> MACRO_MESH["fluid_render.slang<br/>build_macro_fluid_mesh"]

    HYDRO -->|"prewarmed_hydro_tiles"| WORKER["voxel_fluid_worker.rs<br/>Thread vox-fluid-sim"]
    MIRROR["MirrorManager<br/>solid bitsets [u32; 1024]"] -->|"snapshot_solid_bits"| WORKER
    EDITS["vox-world-worker<br/>VoxelEdited / DehydrateChunk"] -->|"FluidBridge::commands"| WORKER

    WORKER --> SOLVER["voxel_fluid.rs<br/>FluidManager (20 Hz x 4 substeps)"]
    SOLVER -->|"pack_fluid_page_y_to_x"| BRIDGE["FluidBridge<br/>gpu_deltas + read_snapshot"]
    BRIDGE -->|"try_read (nao bloqueante)"| ECS["ecs.rs / wasm_ecs_runtime.rs<br/>Nado, Correnteza, camera_fluid_state"]
    BRIDGE -->|"try_take_gpu_deltas"| GPU_SYNC["voxel_fluid_gpu.rs<br/>staging_ring -> fluid_cell_pool"]

    GPU_SYNC --> BUILD_WQ["fluid_render.slang<br/>build_fluid_work_queue / finalize"]
    BUILD_WQ --> MESO_MESH["fluid_render.slang<br/>build_fluid_mesh (indirect)"]
    MACRO_MESH --> WBOIT["render.slang<br/>oit_accum / oit_reveal -> composite"]
    MESO_MESH --> WBOIT
```

### Mapa de Arquivos, Responsabilidades e Status

| Arquivo | Camada | Responsabilidade | Status |
| :--- | :--- | :--- | :--- |
| [voxel_hydrology.rs](file:///d:/Dev/projects/vox/crates/vox-engine/src/voxel_hydrology.rs) | Macro | Priority-Flood, lagos, D8, rios (Leopold-Maddock), cache LRU | Ativo |
| [voxel_gpu_uploads.rs](file:///d:/Dev/projects/vox/crates/vox-engine/src/voxel_gpu_uploads.rs) | Macro | Pré-aquecimento `4×4` no boot e upload da hash table de hidrologia | Ativo |
| [worldgen_chunk.slang](file:///d:/Dev/projects/vox/src/assets/shaders/worldgen_chunk.slang) / [worldgen_api.slang](file:///d:/Dev/projects/vox/src/assets/shaders/worldgen_api.slang) | Macro | Escavação suave de leitos de lagos e rios via `groupshared` | Ativo |
| [voxel_fluid.rs](file:///d:/Dev/projects/vox/crates/vox-engine/src/voxel_fluid.rs) | Meso | `FluidManager`, `FluidDensePage`, `DormantFluidStore`, solver e `drain_dist` | Ativo |
| [voxel_fluid_worker.rs](file:///d:/Dev/projects/vox/crates/vox-engine/src/voxel_fluid_worker.rs) | Meso | Thread `vox-fluid-sim` e ponte concorrente `FluidBridge` | Ativo |
| [voxel_fluid_bodies.rs](file:///d:/Dev/projects/vox/crates/vox-engine/src/voxel_fluid_bodies.rs) | Topologia | `WaterBodyRegistry`, union/split BFS, modo `Reservoir` (Torricelli) | Parcial (não integrado ao tick do worker) |
| [voxel_fluid_gpu.rs](file:///d:/Dev/projects/vox/crates/vox-engine/src/voxel_fluid_gpu.rs) | GPU | Buffers VRAM, ring de slots com timeline, packing y→x, `FluidGlobals` | Ativo |
| [render_graph_bridge.rs](file:///d:/Dev/projects/vox/crates/vox-engine/src/render_graph_bridge.rs) | Render | Passes `fluid_build_wq` e `draw_fluid`, cálculo da grade Macro | Ativo |
| [fluid_render.slang](file:///d:/Dev/projects/vox/src/assets/shaders/fluid_render.slang) | Render | Work queues e mesh shaders Macro/Meso/Coarse, `shade_fluid` | Ativo (debug opaco) |
| [fluid_particles.slang](file:///d:/Dev/projects/vox/src/assets/shaders/fluid_particles.slang) | Micro | Simulação e mesh shader de partículas | Alocado, não despachado |
| [render.slang](file:///d:/Dev/projects/vox/src/assets/shaders/render.slang) | Composite | Composição WBOIT e neblina subaquática Beer-Lambert | Ativo |
| [ecs.rs](file:///d:/Dev/projects/vox/crates/vox-engine/src/ecs.rs) | Física | `FluidHandle`, nado/arrasto/correnteza e `sample_camera_fluid_state` | Ativo (apenas Meso) |
| [config.rs](file:///d:/Dev/projects/vox/crates/vox-engine/src/config.rs) | Config | Parâmetros `[fluids]` e validação/orçamento VRAM | Ativo |

---

## 2. Camada 1 — Hidrologia Macro e Escavação do Terreno

### 2.1 Constantes Reais (`voxel_hydrology.rs`)

| Constante | Valor | Significado |
| :--- | :---: | :--- |
| `HYDRO_REGION_SIZE` | `512` | Tamanho da região em voxels (X e Z) |
| `HYDRO_MACRO_STEP` | `8` | Espaçamento da grade de amostragem topográfica |
| `HYDRO_INTERIOR_CELLS` | `65` | Células interiores (`64×8 = 512`) |
| `HYDRO_HALO_CELLS` | `16` | Halo em cada borda para drenagem consistente entre regiões |
| `HYDRO_GRID_DIM` | `97` | `65 + 2 × 16` células por eixo |
| `HYDRO_TILE_RES` | `128` | Resolução do tile GPU (`16.384` texels; cada texel = `4×4` voxels) |
| `HYDRO_CACHE_DEFAULT_CAPACITY` | `16` | Capacidade do cache LRU de `HydroTile` |
| `HYDRO_MIN_LAKE_CELLS` | `3` | Mínimo de células conectadas para classificar lago |
| `HYDRO_SPRING_AREA_THRESHOLD` | `28` | Acumulação D8 mínima para nascer um rio |
| `HYDRO_DEFAULT_SPRING_DISCHARGE` | `256` | Descarga padrão de nascente por tick |

Tipos de água (`water_kind_and_bank & 0x03`):
- `0` = `HYDRO_WATER_KIND_DRY`
- `1` = `HYDRO_WATER_KIND_OCEAN`
- `2` = `HYDRO_WATER_KIND_LAKE`
- `3` = `HYDRO_WATER_KIND_RIVER`

### 2.2 Pipeline de Geração de `HydroTile`

Executado em `build_hydro_tile_with_sampler`:
1. Amostra a altura topográfica na grade `97×97` via `worldgen_column_topographic_cpu`.
2. `seed_inland_lake_bowls`: semeia depressões determinísticas para lagos continentais.
3. `priority_flood`: algoritmo Priority-Flood com `BinaryHeap<Reverse<(height, gx, gz)>>` a partir das bordas e células abaixo de `sea_level`.
4. `classify_lakes`: flood-fill cardinal identificando bacias planas (`filled == target_y && filled > heights && filled >= sea_level`) com pelo menos `HYDRO_MIN_LAKE_CELLS`.
5. `compute_d8_and_accumulation`: direção de fluxo D8 (8 vizinhos) e acumulação de área ordenada da maior para a menor cota.
6. Classificação de rios: células entre `[sea_level, sea_level + 42)` com `accumulation >= 28` fora de lagos; profundidade/largura via `leopold_maddock_width_depth`.
7. Detecção de `SpringSource` (células de rio com `inflow_count == 0`) e carimbo dos segmentos contínuos via `stamp_river_segments`.

### 2.3 Estruturas ABI e Pré-aquecimento no Boot (`voxel_gpu_uploads.rs`)

No boot (quando `config.fluids_enabled && assets.can_use_cpu_worldgen_parity`), o motor pré-aquece **16 regiões** fixas: `region_x ∈ [-2..=1]` e `region_z ∈ [-2..=1]` (cobrindo `[-1024, 1024)` em X e Z).

- `HydroTileSample` (8 bytes):
  - `river_bed_y: i16`, `water_surface_y: i16`
  - `flow_dir_x: i8`, `flow_dir_z: i8`
  - `water_kind_and_bank: u8` (`bits 0..2 = water_kind | bits 2..8 = bank_factor`)
  - `fluid_id: u8`
- `HydrologyTableSlot` (16 bytes): `{ region_x, region_z, tile_index, reserved }`, tabela hash com 32 slots (`slot_mask = 31`, sondagem linear até 32 passos).
- `HydrologyTableHeader` (32 bytes): endereços BDA `slots_address`, `tiles_address`, `slot_mask`, `tile_capacity = 16`, `region_size = 512`, `tile_res = 128`.
- `BiomeGlobals.hydrology_table_address` aponta para `HydrologyTableHeader`.

### 2.4 Escavação no Worldgen GPU e Amostragem para Hidratação

- `worldgen_chunk.slang` carrega os 4 tiles de hidrologia relevantes para o chunk em `groupshared` e chama `apply_hydrology_carve_cached` (`worldgen_api.slang`).
- A escavação realiza interpolação bilinear sobre os 4 centros de célula `4×4` mais próximos (`hydro_kind == 2 || 3`), aplicando `smoothstep(0.05, 0.80, carve_weight)` para mesclar suavemente a altura do terreno com `avg_bed`.
- Na CPU, `HydrologyCache::sample_water_for_hydration(world_x, world_z)` retorna:
  - Hit exato (`is_exact = true`) se o texel exato for úmido.
  - Caso contrário, interpolação bilinear sobre a vizinhança `4×4`, exigindo `wet_weight >= 0.55` (`is_exact = false`).

---

## 3. Camada 2 — Estruturas de Dados e Layouts de Memória

### 3.1 `FluidChunkStorage` e `FluidDensePage` (`voxel_fluid.rs`)

Cada chunk no `FluidManager` assume um estado:
- `Empty`
- `UniformStatic { fluid_id, surface_local_y, body_id, is_open_ocean }`
- `Dense(page_index)` (índice no pool pré-alocado `pages: Vec<FluidDensePage>`, tamanho padrão `fluid_max_dense_pages = 256`).

Cada `FluidDensePage` armazena `CHUNK_VOXEL_COUNT = 32.768` voxels (~200 KiB):

| Campo | Tipo | Papel |
| :--- | :--- | :--- |
| `fluid_id` | `Box<[u8; 32768]>` | ID do fluido (`0` = ar/vazio) |
| `mass` | `Box<[u16; 32768]>` | Massa em ponto fixo (`FLUID_MASS_UNIT = 1024`, teto `32768`) |
| `flow_xz` | `Box<[[i8; 2]; 32768]>` | Velocidade horizontal suavizada (`-127..127` → `-1.0..1.0`) |
| `drain_dist` | `Box<[u8; 32768]>` | Distância horizontal até a queda livre mais próxima (`0..24`, `255 = nenhuma`) |
| `local_body_id` | `Box<[u16; 32768]>` | ID local do corpo d'água (mapeado por `local_to_global_body`) |
| `boundary_flags` | `Box<[u8; 32768]>` | `bit 0 = OCEAN`, `bit 1 = RIVER_INFLOW`, `bit 2 = SPRING_SOURCE`, `bit 3 = SINK_OUTFLOW` |
| `active_bricks` | `[u32; 32]` | Bitset de `1024` bricks ativos (`4×2×4` voxels por brick) |
| `sleep_counter` | `Box<[u8; 1024]>` | Contador de inatividade por brick (dorme ao atingir `8`) |
| `dirty_revision` | `u64` | Revisão incremental para marcação de páginas sujas |

### 3.2 Convenções de Indexação (Regra 8 de `AGENTS.md`)

- **CPU (`fluid_local_index`) — y-contíguo**: `y | (z << 5) | (x << 10)`
- **Brick (`fluid_brick_index`)**: `(x >> 2) | ((z >> 2) << 3) | ((y >> 1) << 6)` (grade `8×16×8` = 1024 bricks de `4×2×4` voxels)
- **GPU (`pack_fluid_page_y_to_x`) — x-contíguo**: `x | (z << 5) | (y << 10)`
- **Bit de ocupação no brick GPU**: `(x & 3) | ((z & 3) << 2) | ((y & 1) << 4)`

### 3.3 `DormantFluidStore` e `FluidSolidChunkCache`

- **`DormantFluidStore`**: ao desidratar um chunk (`dehydrate_chunk`), converte a página densa em runs RLE (`DormantFluidRun { start_index, count, fluid_id, mass }`) e devolve a página ao `free_pages`.
- **`FluidSolidChunkCache`**: armazena cópias de bitsets sólidos `[u32; 1024]` vindas do `MirrorManager`. Chunks ausentes no cache são tratados conservadoramente como **sólidos** (`true`).

---

## 4. Camada 3 — Hidratação, Solver Conservativo e Campo de Correnteza

### 4.1 Hidratação Sob Demanda (`hydrate_chunk_from_hydrology`)

1. Escaneia as `1024` colunas `(lx, lz)` do chunk usando `sample_water_for_hydration`. Aborta se não houver nenhuma coluna exata com `surface_y > origin_y`.
2. Empilha na fila BFS 3D todos os voxels não-sólidos das colunas `is_exact` entre `0` e `(surface_y - 1 - origin_y)`.
3. Propaga nos 6 vizinhos cardinais dentro do chunk respeitando `is_solid` e `origin_y + ny < min(surface_y, nsurf)`.
4. Preenche cada voxel com `mass = FLUID_MASS_UNIT (1024)` e `drain_dist = FLUID_DRAIN_NONE (255)`. Para oceano, associa `local_ocean_body` e marca `FLUID_BOUNDARY_OCEAN` nas bordas `x/z ∈ {0, 31}`.

### 4.2 Constantes Físicas do Solver (`voxel_fluid.rs`)

| Constante | Valor | Função |
| :--- | :---: | :--- |
| `FLUID_MASS_UNIT` | `1024` | 1 bloco cheio de fluido |
| `FLUID_MAX_COMPRESSION_PER_LAYER` | `16` | Compressão hidrostática por camada de profundidade |
| `FLUID_MASS_HARD_CAP` | `32768` | Teto absoluto de massa por célula |
| `FLUID_SLEEP_TICKS` | `8` | Ticks sem transferência até dormir o brick |
| `LATERAL_SCALE` | `1 / 5` (`0.20`) | Difusão lateral neutra (< `0.25` limite CFL 2D) |
| `CURRENT_DOWNSTREAM` | `1 / 3` | Taxa lateral a favor da correnteza |
| `CURRENT_UPSTREAM` | `1 / 10` | Taxa lateral contra a correnteza |
| `CURRENT_PULL_MASS` | `256` | Força máxima de puxão advectivo na boca de um ralo |
| `FLUID_MIN_LATERAL_SPREAD_MASS` | `64` | Película mínima contida em terreno plano |
| `FLUID_LATERAL_EQUILIBRIUM_THRESHOLD` | `24` | Zona morta de diferença lateral para evitar tremor |
| `FLUID_VERTICAL_COMPRESSION_THRESHOLD` | `8` | Zona morta de compressão vertical |
| `FLUID_UPWARD_PRESSURE_THRESHOLD` | `64` | Excesso mínimo sobre `1024` para subir contra ar |
| `FLUID_DRAIN_MAX_DIST` | `24` | Alcance máximo de propagação de `drain_dist` |
| `FLUID_CURRENT_PULL_RANGE` | `16` | Alcance do puxão advectivo de correnteza |
| `FLUID_BELOW_OPEN_MAX_MASS` | `512` | Massa abaixo da qual a célula inferior é considerada queda aberta |

### 4.3 Ciclo de `step_simulation_with_seeder`

O solver opera por **bricks ativos** com orçamento `active_brick_budget` (round-robin entre chunks ativos via `brick_cursor`):

1. **Seeding de fronteiras**: para voxels ativos nas faces do chunk (`lx/ly/lz ∈ {0, 31}`), chama `ensure_neighbor` nos chunks vizinhos não-sólidos.
2. **Fase 0 — Relaxação do campo de correnteza (`drain_dist`)**:
   - Para cada célula não-sólida em bricks escalonados, `cell_below_is_open` verifica se o voxel abaixo é não-sólido e tem `mass < 512` (`FLUID_BELOW_OPEN_MAX_MASS`). Se aberto, `next_drain = 0`.
   - Caso contrário, calcula o mínimo `min_nb` entre os 4 vizinhos horizontais não-sólidos usando `effective_drain(stored_drain, nb_open)`. Se `min_nb < 24`, grava `min_nb + 1`; senão `255`.
3. **Fase 1 — Geração de fluxos (Jacobi)**:
   - Deduplica arestas entre bricks escalonados usando `brick_is_scheduled`.
   - **Vertical (`push_vertical_flux`)**: calcula `stable_bottom_mass(bottom + top)`:
     $$\text{target} = \left\lfloor \frac{\text{total} \cdot U + U \cdot C}{2U + C} \right\rfloor, \quad U = 1024, \; C = 16$$
     Impede subida contra ar acima enquanto `bottom_mass <= U + 64`.
   - **Horizontal (`push_lateral_flux` / `directional_lateral_flux`)**:
     - Quando `dst_drain < src_drain` (`is_downstream`): aplica `pull_strength = 256 * (16 - dst_drain) / 16` e taxa `1/3`. Para `dst_drain <= 4`, `floor_keep = 0` (permite drenar até a última gota no vertedouro).
     - Em terreno plano (neutro): difusão `1/5`, retendo `FLUID_MIN_LATERAL_SPREAD_MASS = 64` contra células vazias.
     - Quando `is_upstream`: taxa reduzida `1/10`.
4. **Fase 2 — Normalização conservativa + Princípio do Máximo Discreto (DMP)**:
   - Grava snapshot de massa por timestamp (`snapshot_stamp_flat` / `snapshot_mass_flat`) para src e dst.
   - **Passada 1 (saída)**: escala fluxos de saída por `f_out = (f * avail) / out_total` quando `out_total > avail`. Acumula `incoming_vert_flat[dst]`, `incoming_lat_flat[dst]` e `max_lat_src_flat[dst] = max(avail)`.
   - **Passada 2 (entrada horizontal)**: limita a soma horizontal ao espaço até a maior célula fonte (`cap = max(0, max_lat_src - (dst_mass + in_vert))`): `scaled = (f_out * cap) / in_lat` se `in_lat > cap`.
   - Aplica exatamente `mass[src] -= scaled` e `mass[dst] += scaled` (conservação inteira exata). Atualiza `flow_xz` com filtro exponencial `(old * 3 + dir * mag) / 4`. Ao esvaziar uma célula, reseta `fluid_id = 0`, `flow_xz = [0, 0]` e `drain_dist = 255`.
   - Limpeza O(dirty) de `outgoing_flat`, `incoming_vert_flat`, `incoming_lat_flat` e `max_lat_src_flat`.
5. **Fase 3 — Dormência e liberação**:
   - Bricks sem transferência incrementam `sleep_counter` e dormem em `8`.
   - Páginas densas sem bricks ativos e totalmente vazias são liberadas para `FluidChunkStorage::Empty`.
   - A cada `250 ms`, `audit_sleeping_frontiers` audita 2 chunks densos para acordar bricks dormentes adjacentes a aberturas ou desníveis.

### 4.4 Edições e Condições de Contorno

- `on_voxel_edit`: ao colocar sólido, executa `displace_solid_bfs` (raio máximo `4` voxels) e enfileira `WaterBodyTopologyEvent::SolidPlaced`. Ao remover sólido, promove vizinhos `UniformStatic` para `Dense` e acorda os voxels adjacentes.
- `apply_boundary_conditions`: mantém bordas marcadas com `FLUID_BOUNDARY_OCEAN` preenchidas até `sea_level` com compressão hidrostática e drena `FLUID_BOUNDARY_SINK_OUTFLOW` acima de `FLUID_MASS_UNIT`.

---

## 5. Camada 4 — Thread Dedicada e Concorrência (`voxel_fluid_worker.rs`)

```mermaid
sequenceDiagram
    participant WW as vox-world-worker
    participant FB as FluidBridge
    participant FW as vox-fluid-sim
    participant MR as Main / Render + ECS

    WW->>FB: enqueue_voxel_edit / enqueue_dehydrate
    FB-->>FW: wake_condvar.notify_one()
    FW->>FW: snapshot_solid_bits (MirrorManager::read)
    FW->>FW: hydrate_chunk_from_hydrology + on_voxel_edit
    FW->>FW: audit_sleeping_frontiers (4 Hz, 2 chunks)
    FW->>FW: 4x step_simulation_with_seeder (20 Hz)
    FW->>FW: pack_fluid_page_y_to_x
    FW->>FB: gpu_deltas.insert (coalesced) + read_snapshot.insert
    MR->>FB: sample_at (try_read, nao bloqueante)
    MR->>FB: try_take_gpu_deltas (try_lock, ate upload_chunks_per_frame)
```

- **`FluidBridge`**:
  - `commands: Mutex<VecDeque<FluidCommand>>` + `Condvar`.
  - `gpu_deltas: Mutex<HashMap<ChunkCoordinate, FluidGpuDelta>>`: coalescing por chunk (evita uploads redundantes).
  - `read_snapshot: RwLock<FluidReadSnapshot>`: cópia de `fluid_id`, `mass` e `flow_xz` para física de entidades e câmera via `try_read`.
- **Cadência da thread `vox-fluid-sim`**:
  - `sim_hz` padrão `20 Hz`, com `FLUID_SUBSTEPS_PER_TICK = 4` (até `80` substeps/s quando há bricks ativos).
  - Espera adaptativa na `Condvar`: `16 ms` quando há bricks ativos, `250 ms` quando há apenas páginas dormentes ou nenhuma página densa.

---

## 6. Camada 5 — GPU, VRAM, FrameGraph e Renderização

### 6.1 Alocação VRAM em `VoxelFluidGpu` (`voxel_fluid_gpu.rs`)

Valores padrão (`config.rs`): `fluid_gpu_slots = 128`, `fluid_upload_chunks_per_frame = 8`, `fluid_micro_particle_capacity = 65536`.

| Buffer | Tipo | Tamanho (fórmula) | Uso |
| :--- | :--- | :--- | :--- |
| `fluid_definitions` | Device | `def_count × 64 B` | Propriedades físicas/ópticas |
| `fluid_occupancy_pool` | Device | `slots × 1024 × 4 B` (`512 KiB` @ 128) | Bitset de ocupação por brick `4×2×4` |
| `fluid_cell_pool` | Device | `slots × 32768 × 4 B` (`16 MiB` @ 128) | Células empacotadas x-contíguas |
| `fluid_chunk_slots` | Host Seq | `fif × visible_cap × 4 B` | Mapeamento de slots |
| `fluid_work_queue` | Device | `fif × (8 + max_work_items) × 4 B` | Fila de bricks/quarters + draw indirect |
| `macro_water_chunks` | Host Seq | `fif × slots × 64 B` | Descritores `MacroWaterChunkDesc` |
| `micro_particles` | Device | `micro_cap × 32 B` (`2 MiB` @ 65536) | Pool de partículas micro |
| `micro_particle_state` | Device | `64 B` | Draw indirect de partículas |
| `coarse_fluid_*` | Device | Dummy fixo (`64 B` + `512 B` + `288 B`) | Placeholders coarse |
| `fluid_globals_buffer` | Host Seq | `fif × 144 B` | Struct `FluidGlobals` por frame |
| `staging_ring` | Host Seq | `fif × upload_per_frame × 135 KiB` | Upload por frame |

### 6.2 Empacotamento e Ciclo de Vida de Slots

- `acquire_slot` / `retire_slot` / `collect_retired_slots` garantem que nenhum slot seja reciclado antes de `completed_graphics_timeline >= release_timeline_value` (Regra 5 C2).
- `pack_fluid_page_y_to_x` converte de y-contíguo para x-contíguo e aplica `FLUID_VISUAL_MIN_MASS = 24` (massas residuais `< 24` são omitidas da GPU mantendo a massa conservada na CPU):
  - `bits 0..8 = fluid_id`
  - `bits 8..16 = visual_level` (`mass * 255 / 1024`, clamp `1..255`)
  - `bits 16..24 = flow_x` (`i8`)
  - `bits 24..32 = flow_z` (`i8`)
- `MacroWaterChunkDesc` (64 bytes) inclui `neighbor_slots: [u32; 6]` na ordem `+X, -X, +Y, -Y, +Z, -Z` para consultas contínuas entre chunks.

### 6.3 Passes no FrameGraph (`render_graph_bridge.rs`) e Shaders (`fluid_render.slang`)

1. **`fluid_build_wq`**: executa `build_fluid_work_queue` (1 workgroup por chunk Meso ativo, frustum culling e expansão em 4 quarters de 8 voxels por brick) + `finalize_fluid_work_queue` (grava `groupCountX/Y/Z` no cabeçalho indirect).
2. **`draw_fluid`**: attachments `oit_accum` (`LOAD/STORE`), `oit_reveal` (`LOAD/STORE`), depth read-only (`CompareOp::GREATER` reverse-Z, `depth_write = false`, `cull_mode = NONE`).
   - **Macro (`build_macro_fluid_mesh`)**: grade 2D centrada na câmera `(2R + 1)²` com `R = clamp(max(radius_generation, radius_vision), 8, 24)` (máx. `49×49`). Tiles `(cx, cz)` presentes em `active_meso` são suprimidos. Superfície deslocada em `-0.12`. Três caminhos: oceano distante (`> 192m`, `4v/2t`), oceano próximo (`25v/32t` com onda senoidal) e misto (`81v`, até `128t`).
   - **Meso (`build_fluid_mesh`, draw indirect)**: 1 thread ativa por voxel no quarter (`local_id.x < 8`). Usa `meso_sample_packed` para ler vizinhos no mesmo chunk, em `neighbor_slots[6]` ou via fallback `eval_macro_water_column` quando o vizinho não está hidratado. `meso_corner_top_height` faz média dos 4 cantos e multiplica por `0.88` (alinhado ao `-0.12` do Macro). Face `+Y` é emitida **apenas** quando `!meso_has_fluid_neighbor(p + (0, 1, 0))`. Faces laterais e inferior usam culling baseado no lado da câmera.
   - **Fragment (`shade_fluid`)**: atualmente em **modo debug opaco** (`reveal = 1.0`, cor ciano interpolada entre `float3(0.05, 0.72, 0.95)` e `float3(0.55, 0.95, 1.0)` conforme `length(flow_xz)`).
3. **Composite (`render.slang`)**: mescla `oit_accum`/`oit_reveal` e, quando `fg.camera_fluid_state.x > 0.5`, aplica neblina subaquática Beer-Lambert com `FluidDefinition.absorption_rgb` e `scattering_tint_and_alpha`.

---

## 7. Camada 6 — Física ECS, Topologia, Configuração e Testes

- **ECS (`ecs.rs`)**:
  - `FluidHandle` envolve `Arc<FluidBridge>`.
  - No passo de movimento do jogador, amostra o torso (`body_min + (0.3, 0.8, 0.3)`). Se `fluid_id != 0 && fill_fraction > 0.25`: velocidade horizontal vira `desired * 0.65 + flow_xz * 3.5`, gravidade cai para `0.25×` e espaço sobe a `4.5`.
  - `sample_camera_fluid_state` amostra a posição dos olhos para alimentar `FluidGlobals.camera_fluid_state`.
- **Topologia de Corpos (`voxel_fluid_bodies.rs`)**:
  - Define `WaterBodyState` (`Sleeping`, `Reservoir`, `Active`), `WaterBodyRegistry`, `label_chunk_and_merge`, `union_bodies`, `try_interleaved_bfs_split` e modo reservatório com vazão de orifício de Torricelli ($Q = A \sqrt{2 g h}$).
- **Configuração (`config.rs`)**:
  - `fluids.enabled`, `fluids.sim_hz = 20`, `fluids.max_dense_pages = 256`, `fluids.gpu_fluid_slots = 128`, `fluids.micro_particle_capacity = 65536`, `fluids.active_brick_budget_per_tick = 4096`, `fluids.upload_chunks_per_frame = 8`.
- **Instrumentação Tracy**:
  - CPU: `hydrology_build`, `fluid_sim_step`, `fluid_frontier_audit`, `fluid_pack_delta`, `fluid_upload`, `fluid_gpu_sync`, `fluid_body_topology`.
  - GPU: `TELEMETRY_TAG_FLUID_BUILD_WQ` (44), `TELEMETRY_TAG_DRAW_FLUID` (45), `TELEMETRY_TAG_DRAW_COARSE_FLUID` (46).
- **Testes unitários dedicados**:
  - `voxel_fluid`: `closed_conservation_and_symmetry_in_dense_chunk`, `displacement_and_dormant_roundtrip_preserve_mass`, `cross_chunk_flow_conserves_mass`, `budgeted_active_bricks_conserve_mass_across_ticks`, `water_settles_and_sleeps_with_equilibrium_threshold`, `periodic_frontier_audit_wakes_overhanging_sleeping_water`, `surface_never_pops_above_initial_level_and_current_accelerates_drain`, `elevated_basin_drains_fast_into_lower_basin_without_ledge_carpet`.
  - `voxel_fluid_bodies`: `reservoir_mode_conserves_volume`, `interleaved_bfs_split_preserves_volume_and_larger_id`.
  - `voxel_fluid_gpu`: `pack_fluid_page_y_to_x_matches_layout_and_bits`.
  - `voxel_hydrology`: `hydro_tile_is_deterministic_and_has_flat_lakes_and_ocean`, `hydrology_cache_evicts_lru_and_handles_region_boundaries`.

---

## 8. Achados de Auditoria Técnica (Gaps, Riscos e Pontos de Atenção)

| Severidade | Item | Evidência no Código | Impacto |
| :---: | :--- | :--- | :--- |
| **Alta** | Topologia de corpos (`WaterBodyRegistry`) desconectada do loop de simulação | `voxel_fluid_worker.rs` nunca chama `label_chunk_and_merge`, `process_topology_events` nem `Reservoir` | Split/merge de corpos d'água e modo reservatório existem apenas nos testes unitários. |
| **Alta** | Nascentes (`springs`) não são injetadas | `voxel_fluid_worker.rs`: `fluid.apply_boundary_conditions(sea_level, &[], &bodies)` | Rios hidratados perdem alimentação contínua após escoar. |
| **Alta** | Hidrologia pré-aquecida fixa em `4×4` regiões | `voxel_gpu_uploads.rs`: loop `for region_x in -2..=1 { for region_z in -2..=1 }` | Fora de `[-1024, 1024)` não há tiles de lagos/rios (fallback vira oceano plano no `fluid_render.slang`). |
| **Média** | Física subaquática e neblina ignoram água Macro | `ecs.rs`: `FluidHandle::sample_at` consulta apenas `FluidReadSnapshot` (Meso) | Entrar em oceano/lago Macro não hidratado não ativa nado, arrasto nem neblina subaquática. |
| **Média** | Shading ainda em modo debug opaco | `fluid_render.slang::shade_fluid`: `output.reveal = 1.0` e cor ciano fixa | Não há transparência real, refração ou absorção Beer-Lambert na superfície da água. |
| **Média** | Pipelines Coarse Fluid e Micro Particles não despachados | `render_graph_bridge.rs::record_fluid_pass` só executa Macro e Meso | Recursos GPU alocados sem renderização de partículas/LOD coarse. |
| **Média** | Custo CPU de snapshot e contenção em `FluidBridge` | `voxel_fluid_worker.rs`: `snapshot_solid_bits` limpa e recopia todos os chunks ativos+vizinhos a cada tick; `collect_active_and_neighbors` usa `Vec::contains` (`O(n²)`); `snap.chunks.insert` clona `~128 KiB` por chunk sujo | Pode gerar picos de CPU/alocação quando dezenas de chunks estiverem ativos simultaneamente. |
| **Baixa** | Supressão de parede lateral no fallback Macro | `fluid_render.slang::meso_sample_packed`: consulta `eval_macro_water_column` se `neighbor_slot == INVALID` | Se um chunk vizinho sobre um lago Macro for totalmente drenado e liberado, a borda do chunk adjacente pode continuar ocultando a face lateral. |
| **Baixa** | Divergência visual vs. física para películas `< 24` | `voxel_fluid_gpu.rs`: `FLUID_VISUAL_MIN_MASS = 24` | Massa residual inferior a ~2,3% continua existindo fisicamente na CPU sem ser desenhada na GPU. |
| **Baixa** | Teste ABI `RtGlobals` desatualizado | `voxel_types::tests::test_gpu_struct_abi_layouts`: `400 != 384` (pré-existente) | Não afeta `MacroWaterChunkDesc` (cujo `assert!(size_of == 64)` compila), mas mantém o teste geral quebrado. |

---

## Anexo A — Cópia dos Algoritmos de Simulação

Cópia literal das rotinas centrais de simulação presentes no repositório no momento desta auditoria.

### A.1 Constantes e Solver Conservativo 3D (`crates/vox-engine/src/voxel_fluid.rs`)

#### Constantes

```rust
pub const FLUID_MASS_UNIT: u16 = 1024;
pub const FLUID_MAX_COMPRESSION_PER_LAYER: u16 = 16;
pub const FLUID_MASS_HARD_CAP: u16 = 32768;
pub const FLUID_SLEEP_TICKS: u8 = 8;
pub const FLUID_DISPLACE_BFS_MAX_RADIUS: i32 = 4;

pub const FLUID_BOUNDARY_OCEAN: u8 = 1 << 0;
pub const FLUID_BOUNDARY_RIVER_INFLOW: u8 = 1 << 1;
pub const FLUID_BOUNDARY_SPRING_SOURCE: u8 = 1 << 2;
pub const FLUID_BOUNDARY_SINK_OUTFLOW: u8 = 1 << 3;

const LATERAL_SCALE_NUM: i32 = 1;
const LATERAL_SCALE_DEN: i32 = 5;
const CURRENT_DOWNSTREAM_NUM: i32 = 1;
const CURRENT_DOWNSTREAM_DEN: i32 = 3;
const CURRENT_UPSTREAM_NUM: i32 = 1;
const CURRENT_UPSTREAM_DEN: i32 = 10;
const CURRENT_PULL_MASS: i32 = 256;
const FLUID_MIN_LATERAL_SPREAD_MASS: i32 = 64;
const FLUID_LATERAL_EQUILIBRIUM_THRESHOLD: i32 = 24;
const FLUID_VERTICAL_COMPRESSION_THRESHOLD: i32 = 8;
const FLUID_UPWARD_PRESSURE_THRESHOLD: i32 = 64;
const FLUID_DRAIN_MAX_DIST: u8 = 24;
const FLUID_CURRENT_PULL_RANGE: u8 = 16;
const FLUID_BELOW_OPEN_MAX_MASS: u16 = FLUID_MASS_UNIT / 2;
const FLUID_DRAIN_NONE: u8 = 255;
```

#### Funções de Fluxo, Correnteza e Compressão Vertical

```rust
fn push_vertical_flux(
    bottom_page: usize,
    bottom_idx: usize,
    bottom_mass: i32,
    bottom_fluid: u8,
    top_page: usize,
    top_idx: usize,
    top_mass: i32,
    top_fluid: u8,
    fluxes: &mut Vec<(usize, usize, usize, usize, i32, u8, i8, i8)>,
    outgoing_flat: &mut [i32],
    dirty_outgoing: &mut Vec<usize>,
) {
    let flux_up = stable_bottom_mass(bottom_mass + top_mass) - bottom_mass;
    if bottom_mass >= FLUID_MASS_UNIT as i32
        && top_mass > 0
        && flux_up.abs() <= FLUID_VERTICAL_COMPRESSION_THRESHOLD
    {
        return;
    }
    if flux_up < 0 && bottom_fluid != 0 {
        let f = if top_mass == 0 {
            let pressure_limit = (FLUID_MASS_UNIT as i32) + FLUID_UPWARD_PRESSURE_THRESHOLD;
            if bottom_mass <= pressure_limit {
                return;
            }
            (-flux_up).min(bottom_mass - pressure_limit)
        } else {
            (-flux_up).min(bottom_mass)
        };
        if f > 0 {
            fluxes.push((bottom_page, bottom_idx, top_page, top_idx, f, bottom_fluid, 0, 0));
            let flat = bottom_page * CHUNK_VOXEL_COUNT + bottom_idx;
            if outgoing_flat[flat] == 0 {
                dirty_outgoing.push(flat);
            }
            outgoing_flat[flat] += f;
        }
    } else if flux_up > 0 && top_fluid != 0 {
        let f = flux_up.min(top_mass);
        if f > 0 {
            fluxes.push((top_page, top_idx, bottom_page, bottom_idx, f, top_fluid, 0, 0));
            let flat = top_page * CHUNK_VOXEL_COUNT + top_idx;
            if outgoing_flat[flat] == 0 {
                dirty_outgoing.push(flat);
            }
            outgoing_flat[flat] += f;
        }
    }
}

fn push_lateral_flux(
    a_page: usize,
    a_idx: usize,
    a_mass: i32,
    a_fluid: u8,
    a_drain: u8,
    b_page: usize,
    b_idx: usize,
    b_mass: i32,
    b_fluid: u8,
    b_drain: u8,
    dir_x: i8,
    dir_z: i8,
    fluxes: &mut Vec<(usize, usize, usize, usize, i32, u8, i8, i8)>,
    outgoing_flat: &mut [i32],
    dirty_outgoing: &mut Vec<usize>,
) {
    let a_to_b = if a_fluid != 0 {
        directional_lateral_flux(a_mass, b_mass, a_drain, b_drain)
    } else {
        0
    };
    let b_to_a = if b_fluid != 0 {
        directional_lateral_flux(b_mass, a_mass, b_drain, a_drain)
    } else {
        0
    };
    if a_to_b > b_to_a {
        fluxes.push((a_page, a_idx, b_page, b_idx, a_to_b, a_fluid, dir_x, dir_z));
        let flat = a_page * CHUNK_VOXEL_COUNT + a_idx;
        if outgoing_flat[flat] == 0 {
            dirty_outgoing.push(flat);
        }
        outgoing_flat[flat] += a_to_b;
    } else if b_to_a > a_to_b {
        fluxes.push((b_page, b_idx, a_page, a_idx, b_to_a, b_fluid, -dir_x, -dir_z));
        let flat = b_page * CHUNK_VOXEL_COUNT + b_idx;
        if outgoing_flat[flat] == 0 {
            dirty_outgoing.push(flat);
        }
        outgoing_flat[flat] += b_to_a;
    }
}

fn cell_below_is_open<F>(
    chunks: &HashMap<ChunkCoordinate, FluidChunkStorage>,
    pages: &[FluidDensePage],
    target_page: usize,
    local_x: usize,
    local_y: usize,
    local_z: usize,
    world_pos: [i32; 3],
    is_solid: &F,
) -> bool
where
    F: Fn([i32; 3]) -> bool,
{
    let below_world = [world_pos[0], world_pos[1] - 1, world_pos[2]];
    if is_solid(below_world) {
        return false;
    }
    if local_y > 0 {
        return pages[target_page].mass[fluid_local_index(local_x, local_y - 1, local_z)]
            < FLUID_BELOW_OPEN_MAX_MASS;
    }
    let (below_coord, below_local) = fluid_chunk_and_local(below_world);
    match chunks.get(&below_coord) {
        Some(FluidChunkStorage::Dense(below_page)) => {
            pages[*below_page].mass[fluid_local_index(below_local[0], below_local[1], below_local[2])]
                < FLUID_BELOW_OPEN_MAX_MASS
        }
        Some(FluidChunkStorage::UniformStatic {
            surface_local_y, ..
        }) => below_local[1] > *surface_local_y as usize,
        Some(FluidChunkStorage::Empty) | None => true,
    }
}

fn effective_drain(stored_drain: u8, below_open: bool) -> u8 {
    if below_open {
        0
    } else {
        stored_drain
    }
}

fn directional_lateral_flux(src_mass: i32, dst_mass: i32, src_drain: u8, dst_drain: u8) -> i32 {
    let is_downstream = dst_drain < src_drain && dst_drain < FLUID_DRAIN_NONE;
    let is_upstream = src_drain < dst_drain && src_drain < FLUID_DRAIN_NONE;
    if is_downstream {
        let pull_strength = if dst_drain < FLUID_CURRENT_PULL_RANGE {
            (CURRENT_PULL_MASS * (FLUID_CURRENT_PULL_RANGE - dst_drain) as i32)
                / (FLUID_CURRENT_PULL_RANGE as i32)
        } else {
            0
        };
        if dst_mass == 0 {
            if dst_drain == 0 {
                return ((src_mass * CURRENT_DOWNSTREAM_NUM) / CURRENT_DOWNSTREAM_DEN)
                    .max(src_mass.min(pull_strength));
            }
            let floor_keep = if dst_drain <= 4 {
                0
            } else {
                FLUID_MIN_LATERAL_SPREAD_MASS
            };
            let excess = (src_mass - floor_keep).max(0);
            return ((excess * CURRENT_DOWNSTREAM_NUM) / CURRENT_DOWNSTREAM_DEN)
                .max(excess.min(pull_strength));
        }
        let diff = src_mass - dst_mass;
        let base_flow = if diff > FLUID_LATERAL_EQUILIBRIUM_THRESHOLD {
            (diff * CURRENT_DOWNSTREAM_NUM) / CURRENT_DOWNSTREAM_DEN
        } else {
            0
        };
        let capacity = ((FLUID_MASS_UNIT as i32) - dst_mass).max(0);
        let current_pull = if dst_drain == 0 {
            pull_strength.min(capacity).min(src_mass)
        } else if capacity > FLUID_LATERAL_EQUILIBRIUM_THRESHOLD {
            let floor_keep = if dst_drain <= 4 {
                0
            } else {
                FLUID_MIN_LATERAL_SPREAD_MASS
            };
            let available = (src_mass - floor_keep).max(0);
            pull_strength.min(capacity).min(available)
        } else {
            0
        };
        return base_flow.max(current_pull);
    }
    if dst_mass == 0 {
        if src_mass <= FLUID_MIN_LATERAL_SPREAD_MASS {
            return 0;
        }
        let excess = src_mass - FLUID_MIN_LATERAL_SPREAD_MASS;
        return (excess * LATERAL_SCALE_NUM) / LATERAL_SCALE_DEN;
    }
    let diff = src_mass - dst_mass;
    if diff <= FLUID_LATERAL_EQUILIBRIUM_THRESHOLD {
        return 0;
    }
    if is_upstream {
        (diff * CURRENT_UPSTREAM_NUM) / CURRENT_UPSTREAM_DEN
    } else {
        (diff * LATERAL_SCALE_NUM) / LATERAL_SCALE_DEN
    }
}

fn stable_bottom_mass(total: i32) -> i32 {
    let unit = FLUID_MASS_UNIT as i32;
    if total <= unit {
        return total;
    }
    let compression = FLUID_MAX_COMPRESSION_PER_LAYER as i32;
    let numerator = total * unit + unit * compression;
    let denominator = 2 * unit + compression;
    let target = numerator / denominator;
    target.clamp(unit, total.min(FLUID_MASS_HARD_CAP as i32))
}
```

#### Normalização Conservativa + DMP (Fase 2 de `step_simulation_with_seeder`)

```rust
for &(src_page, src_idx, dst_page, dst_idx, f, _, dir_x, dir_z) in &self.fluxes_scratch {
    let src_flat = src_page * CHUNK_VOXEL_COUNT + src_idx;
    let avail = self.snapshot_mass_flat[src_flat] as i32;
    let out_total = self.outgoing_flat[src_flat];
    let f_out = if out_total > avail && out_total > 0 {
        (f * avail) / out_total
    } else {
        f
    };
    if f_out > 0 {
        let dst_flat = dst_page * CHUNK_VOXEL_COUNT + dst_idx;
        if self.incoming_vert_flat[dst_flat] == 0 && self.incoming_lat_flat[dst_flat] == 0 {
            self.dirty_incoming.push(dst_flat);
        }
        if dir_x == 0 && dir_z == 0 {
            self.incoming_vert_flat[dst_flat] += f_out;
        } else {
            self.incoming_lat_flat[dst_flat] += f_out;
            self.max_lat_src_flat[dst_flat] = self.max_lat_src_flat[dst_flat].max(avail);
        }
    }
}

let mut touched_pages: HashMap<usize, [bool; 1024]> = HashMap::new();
for &(src_page, src_idx, dst_page, dst_idx, f, fid, dir_x, dir_z) in &self.fluxes_scratch {
    let src_flat = src_page * CHUNK_VOXEL_COUNT + src_idx;
    let dst_flat = dst_page * CHUNK_VOXEL_COUNT + dst_idx;
    let avail = self.snapshot_mass_flat[src_flat] as i32;
    let out_total = self.outgoing_flat[src_flat];
    let f_out = if out_total > avail && out_total > 0 {
        (f * avail) / out_total
    } else {
        f
    };
    let scaled = if (dir_x != 0 || dir_z != 0) && f_out > 0 {
        let dst_mass = self.snapshot_mass_flat[dst_flat] as i32;
        let in_vert = self.incoming_vert_flat[dst_flat];
        let in_lat = self.incoming_lat_flat[dst_flat];
        let cap = (self.max_lat_src_flat[dst_flat] - (dst_mass + in_vert)).max(0);
        if in_lat > cap && in_lat > 0 {
            (f_out * cap) / in_lat
        } else {
            f_out
        }
    } else {
        f_out
    };
    if scaled > 0 {
        let s_page = &mut self.pages[src_page];
        s_page.mass[src_idx] = s_page.mass[src_idx].saturating_sub(scaled as u16);
        if s_page.mass[src_idx] == 0 {
            s_page.fluid_id[src_idx] = 0;
            s_page.flow_xz[src_idx] = [0, 0];
            s_page.drain_dist[src_idx] = FLUID_DRAIN_NONE;
        }
        let d_page = &mut self.pages[dst_page];
        d_page.mass[dst_idx] = d_page.mass[dst_idx].saturating_add(scaled as u16);
        if d_page.fluid_id[dst_idx] == 0 {
            d_page.fluid_id[dst_idx] = fid;
        }
        if dir_x != 0 || dir_z != 0 {
            let mag = ((scaled * 100) / FLUID_MASS_UNIT as i32).clamp(1, 100) as i32;
            let old_fx = d_page.flow_xz[dst_idx][0] as i32;
            let old_fz = d_page.flow_xz[dst_idx][1] as i32;
            let new_fx = ((old_fx * 3 + (dir_x as i32) * mag) / 4).clamp(-127, 127) as i8;
            let new_fz = ((old_fz * 3 + (dir_z as i32) * mag) / 4).clamp(-127, 127) as i8;
            d_page.flow_xz[dst_idx] = [new_fx, new_fz];
        }
        let (sx, sy, sz) = fluid_local_coord(src_idx);
        let (dx, dy, dz) = fluid_local_coord(dst_idx);
        touched_pages.entry(src_page).or_insert([false; 1024])
            [fluid_brick_index(sx, sy, sz)] = true;
        touched_pages.entry(dst_page).or_insert([false; 1024])
            [fluid_brick_index(dx, dy, dz)] = true;
    }
}
```

### A.2 Loop de Execução da Thread Dedicada (`crates/vox-engine/src/voxel_fluid_worker.rs`)

```rust
const FLUID_FRONTIER_AUDIT_INTERVAL_MS: u64 = 250;
const FLUID_FRONTIER_AUDIT_CHUNKS_PER_TICK: usize = 2;
const FLUID_SUBSTEPS_PER_TICK: usize = 4;

let has_active = fluid.has_active_dense_pages();
if has_active && last_step.elapsed() >= step_interval {
    last_step = Instant::now();
    let active_and_neighbors = collect_active_and_neighbors(&fluid);
    snapshot_solid_bits(&mirror, &active_and_neighbors, &mut solid_cache);
    let is_solid = |p: [i32; 3]| solid_cache.is_solid_world(p);
    for _ in 0..FLUID_SUBSTEPS_PER_TICK {
        fluid.apply_boundary_conditions(sea_level, &[], &bodies);
        fluid.step_simulation_with_seeder(is_solid, |fm, nb_coord| {
            if !fm.hydrate_chunk_from_hydrology(
                nb_coord,
                &mut |x, z| hydrology.sample_water_for_hydration(x, z),
                &is_solid,
                &mut bodies,
            ) {
                let _ = fm.ensure_dense_page(nb_coord);
            }
        });
    }
}
```

### A.3 Hidrologia Macro (`crates/vox-engine/src/voxel_hydrology.rs`)

```rust
fn priority_flood(heights: &[i32], sea_level: i32) -> Vec<i32> {
    let cell_count = HYDRO_GRID_DIM * HYDRO_GRID_DIM;
    let mut filled = heights.to_vec();
    let mut visited = vec![false; cell_count];
    let mut heap = BinaryHeap::new();

    for gx in 0..HYDRO_GRID_DIM {
        for gz in 0..HYDRO_GRID_DIM {
            let is_edge = gx == 0 || gz == 0 || gx == HYDRO_GRID_DIM - 1 || gz == HYDRO_GRID_DIM - 1;
            let idx = grid_index(gx, gz);
            if is_edge || heights[idx] < sea_level {
                visited[idx] = true;
                heap.push(Reverse((heights[idx], gx, gz)));
            }
        }
    }

    while let Some(Reverse((current_height, gx, gz))) = heap.pop() {
        for (dx, dz) in D8_OFFSETS {
            let nx = gx as isize + dx;
            let nz = gz as isize + dz;
            if nx < 0 || nz < 0 || nx >= HYDRO_GRID_DIM as isize || nz >= HYDRO_GRID_DIM as isize {
                continue;
            }
            let nux = nx as usize;
            let nuz = nz as usize;
            let nidx = grid_index(nux, nuz);
            if visited[nidx] {
                continue;
            }
            visited[nidx] = true;
            let neighbor_height = heights[nidx];
            filled[nidx] = neighbor_height.max(current_height);
            heap.push(Reverse((filled[nidx], nux, nuz)));
        }
    }
    filled
}

fn classify_lakes(filled: &[i32], heights: &[i32], sea_level: i32) -> Vec<i32> {
    let cell_count = HYDRO_GRID_DIM * HYDRO_GRID_DIM;
    let mut lake_water_y = vec![i32::MIN; cell_count];
    let mut visited = vec![false; cell_count];
    let mut stack = Vec::new();
    let mut component = Vec::new();

    for gx in 1..(HYDRO_GRID_DIM - 1) {
        for gz in 1..(HYDRO_GRID_DIM - 1) {
            let start = grid_index(gx, gz);
            if visited[start] || filled[start] <= heights[start] || filled[start] < sea_level {
                continue;
            }
            let target_y = filled[start];
            visited[start] = true;
            stack.push((gx, gz));
            component.clear();

            while let Some((cx, cz)) = stack.pop() {
                let cidx = grid_index(cx, cz);
                component.push(cidx);
                for (dx, dz) in CARDINAL_OFFSETS {
                    let nx = cx as isize + dx;
                    let nz = cz as isize + dz;
                    if nx < 0
                        || nz < 0
                        || nx >= HYDRO_GRID_DIM as isize
                        || nz >= HYDRO_GRID_DIM as isize
                    {
                        continue;
                    }
                    let nux = nx as usize;
                    let nuz = nz as usize;
                    let nidx = grid_index(nux, nuz);
                    if visited[nidx] || filled[nidx] != target_y || filled[nidx] <= heights[nidx] {
                        continue;
                    }
                    visited[nidx] = true;
                    stack.push((nux, nuz));
                }
            }

            if component.len() >= HYDRO_MIN_LAKE_CELLS {
                for &idx in &component {
                    lake_water_y[idx] = target_y;
                }
            }
        }
    }
    lake_water_y
}

fn compute_d8_and_accumulation(
    filled: &[i32],
    sea_level: i32,
) -> (Vec<Option<usize>>, Vec<u32>) {
    let cell_count = HYDRO_GRID_DIM * HYDRO_GRID_DIM;
    let mut flow_dir = vec![None; cell_count];
    let mut order = Vec::with_capacity(cell_count);

    for gx in 0..HYDRO_GRID_DIM {
        for gz in 0..HYDRO_GRID_DIM {
            let idx = grid_index(gx, gz);
            order.push((filled[idx], idx));
            let is_edge = gx == 0 || gz == 0 || gx == HYDRO_GRID_DIM - 1 || gz == HYDRO_GRID_DIM - 1;
            if is_edge || filled[idx] < sea_level {
                continue;
            }
            let mut best_drop = -1;
            let mut best_target = None;
            for (dx, dz) in D8_OFFSETS {
                let nx = (gx as isize + dx) as usize;
                let nz = (gz as isize + dz) as usize;
                let nidx = grid_index(nx, nz);
                let drop = filled[idx] - filled[nidx];
                if drop > best_drop {
                    best_drop = drop;
                    best_target = Some(nidx);
                }
            }
            if best_drop >= 0 {
                flow_dir[idx] = best_target;
            }
        }
    }

    order.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    let mut accumulation = vec![1u32; cell_count];
    for (_, idx) in order {
        if let Some(target_idx) = flow_dir[idx] {
            accumulation[target_idx] = accumulation[target_idx].saturating_add(accumulation[idx]);
        }
    }
    (flow_dir, accumulation)
}
```
