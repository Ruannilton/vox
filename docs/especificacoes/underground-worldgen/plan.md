# underground-worldgen — Plano

## 1. Objetivo

Evoluir o subsolo da Vox Engine para um sistema completamente configurável por mods: geração de cavernas com múltiplas camadas de ruído e extensão opcional de `NoiseGraph` para 3D, biomas subterrâneos 3D independentes com revestimento completo na GPU (rocha profunda, chão, parede e teto) e atmosfera própria, e um sistema declarativo de geração de minérios (`ores/*.json`) análogo às regras de vegetação, com editores e preview em corte 2D no Vox Mod Studio e conteúdo padrão no mod `core`.

## 2. Escopo

- **Geração de cavernas configurável (`worldgen.caves`)**:
  - Camadas estruturadas (`tunnel` / *spaghetti*, `cavern` / *cheese*, `fissure` / *ravine*) configuráveis em `mod.json` (`worldgen.caves`) com tipo de ruído (`simplex`, `perlin`, `cellular`), tipo de fractal (`none`, `fbm`, `ridged`, `pingpong`), oitavas, lacunaridade, ganho, frequência, estiramento vertical, limiar, alargamento por profundidade, faixas de profundidade e altitude, *domain warp* 3D e controle de entradas.
  - Parâmetros globais de segurança: `enabled`, `world_floor`, `maximum_depth`, `minimum_roof`, `sea_margin`, `water_guard_radius` e ruído de entradas (`entrances`).
  - Extensão opcional de `NoiseGraphDocument` (`.vgraph.json`) para 3D: novos nós `Noise3D` e `DomainWarp3D` e entradas de contexto `WorldY`, `Depth` e `ColumnHeight`, integrados via `cave_graph`, `cave_graph_mode` (`or` / `and` / `replace`) e `cave_graph_threshold`.
  - Paridade CPU/GPU para FastNoiseLite 3D (`fnl_get_noise_3d`) e `eval_graph_value_3d`.
- **Biomas subterrâneos 3D independentes**:
  - Campo climático 3D próprio do subsolo (`temperature`, `humidity`, `weirdness`) configurável em `worldgen.underground_biomes` (com suporte opcional a grafos 3D), avaliado em grade de 4 voxels com interpolação trilinear idêntica na GPU (`groupshared` `3×3×3` por workgroup `8×8×8`) e na CPU (`BiomeLookup`).
  - Regras por bioma subterrâneo (`biomes/*.json` com `"underground": true`): faixas `depth` e `altitude`, ponto climático 3D (`temperature`, `humidity`, `weirdness`), filtro opcional `surface_biomes`, revestimento completo (`deep_block`, `floor_block`/`surface_block`, `subsurface_block`, `floor_depth`, `wall_block`, `ceiling_block`), modificador de caverna (`cave_modifier`: `width_scale`, `carving`) e `atmosphere`/`particles`.
  - Pintura de rocha profunda, chão, parede e teto diretamente na GPU (substituindo o remendo de chão exposto na CPU em `voxel_cave_life.rs`), mantendo `voxel_cave_life.rs` focado em vegetação de caverna e `WorldAtmosphere` sensível ao bioma subterrâneo quando a câmera está sob cobertura.
- **Geração de minérios por regras (`ores/*.json` e `overrides/ores/*.json`)**:
  - Formato declarativo espelhando `vegetation/*.json`: `block`, `replace_map` (mapeamento por bloco hospedeiro, ex.: `stone` → `iron_ore`, `deepslate` → `deepslate_iron_ore`), `host_blocks` (nomes ou `#tags`), `biomes`, `biome_chances` (multiplicador de probabilidade por bioma), `altitude`, `depth`, `distribution` (`uniform` ou `triangular` com pico), `temperature`, `humidity`, `veins_per_chunk`, `chance`, `vein_size`, `vein_shape` (`cluster`, `ellipsoid`, `sheet`, `scattered`), `air_exposure` (`any`, `avoid`, `require`), `air_exposure_discard_chance`, `avoid_blocks` (bloco ou `#tag` + raio, incluindo `air` e água hidrológica), `near_blocks`, `priority` e `tags`.
  - Execução 100% determinística na GPU em passe compute (`generate_ores`) baseado em células 3D de `16³` voxels (independe da ordem de carregamento dos chunks), com resolução determinística de prioridade sem *data races* e atualização sincronizada de `temporary_dense_chunks` e `mirror_export_ring`.
- **Empacotamento e formato (base `origin/main` com `vox-mod-cli` / `vox-pack-cli` em Rust)**:
  - `.vmod`: novo `VmodEntryKind::OreJson = 23` para `ores/*.json`.
  - `.vpack` v17 (55 seções, retrocompatível v2–v16) com seções `52 = CaveConfig`, `53 = UndergroundBiomes` e `54 = OreRules`, preservando integralmente o layout de `BiomeGlobals` (112 B) e `BiomeDefinition` (80 B).
- **Conteúdo padrão no mod `core` (`tools/core_content/` + `mods/core/`)**:
  - Configuração `worldgen.caves` com camadas (túneis, salões profundos e fissuras) + grafo 3D de exemplo (`worldgen/graphs/cave_detail.vgraph.json`).
  - Atualização de `gruta_de_musgo` e `gruta_de_cristal` + 3 novos biomas subterrâneos (`abismo_de_ardosia`, `caverna_de_estalactites`, `gruta_vulcanica`) usando blocos já existentes no `core`.
  - Conjunto inicial de 10 regras de minérios em `mods/core/ores/` (`coal`, `copper`, `iron`, `gold`, `lapis`, `redstone`, `diamond`, `emerald`, `amethyst_vein`, `sulfur`) e tags `#core:natural_stone` e `#core:ore`.
- **Vox Mod Studio (`tools/vox-mod-studio/`)**:
  - Nova aba `Minérios` (`ores_tab.rs`) com `ListPanel` com pastas, presets, formulário completo e corte vertical 2D (`X × Y`) usando o avaliador CPU compartilhado de `vox-vpack`.
  - Controles de `worldgen.caves` e `worldgen.underground_biomes` com preview de corte 2D no `Manifesto`, campos subterrâneos + corte 2D na aba `Biomas`, e suporte aos nós 3D (`Noise3D`, `DomainWarp3D`, `WorldY`/`Depth`/`ColumnHeight`) na aba `Grafos`.

### Não escopo

- Lagos/rios subterrâneos ou aquíferos gerados dinamicamente (permanece fora do escopo; água existente continua protegida por `sea_margin` e `water_guard_radius`).
- Cavernas ou minérios representados no LOD coarse distante (`worldgen_lod.slang` mantém `allows_carving = 0`).
- Estruturas subterrâneas procedurais / salas WFC escavadas em cavernas (permanecem no sistema de estruturas existente).
- Mineração com itens/drops ou tabela de loot (pertence a `inventory-items` / `BLK-114`).

## 3. Contratos e Arquitetura

### Módulos e arquivos afetados

- **Core compartilhado (`crates/vox-vpack/src/`)**:
  - `types.rs`, `format.rs`, `vmod.rs`: `VmodEntryKind::OreJson = 23`, `.vpack` v17 (`VPCK_VERSION = 17`, `VPACK_SECTION_COUNT = 55`, `VPACK_HEADER_BYTES = 1292`, seções `52..=54`, `ore_rule_count`), structs GPU POD (`UndergroundGlobals`, `CaveConfigGpu`, `CaveLayerGpu`, `UndergroundClimateGpu`, `UndergroundBiomeGpu`, `OreRuleGpu`, `OreBlockRuleEntry`, `OreReplacePair`).
  - `worldgen.rs`: port bit-exato de FastNoiseLite 3D (`fnl_get_noise_3d` com `OpenSimplex2`, `Perlin`, `Cellular` e fractais `None`/`FBM`/`Ridged`/`PingPong`).
  - `noise_graph.rs`: `NOISE_OP_NOISE_3D = 13`, `NOISE_OP_DOMAIN_WARP_3D = 14`, `CONTEXT_INPUT_WORLD_Y = 8`, `CONTEXT_INPUT_DEPTH = 9`, `CONTEXT_INPUT_COLUMN_HEIGHT = 10`, `GraphEvalContext` 3D e `eval_graph_value_3d_cpu`.
  - `caves.rs` (novo): schema, validação, defaults retrocompatíveis, compilação para GPU e avaliador CPU (`evaluate_cave_carve_cpu`).
  - `underground.rs` (novo): schema de `worldgen.underground_biomes` e campos subterrâneos de `biomes/*.json`, compilação para GPU e avaliador CPU com grade trilinear de 4 voxels (`evaluate_underground_biome_cpu`).
  - `ores.rs` (novo): schema `ores/*.json`, validação, resolução de tags/biomas/blocos, compilação para GPU em ordem decrescente de `(priority, name)` e avaliador CPU para preview e testes (`evaluate_chunk_ores_cpu`).
- **Empacotadores Rust (na `origin/main`)**:
  - `tools/vox-mod-cli/src/main.rs`: coletar e validar `ores/*.json` como `VmodEntryKind::OreJson`.
  - `tools/vox-pack-cli/src/resolver.rs`, `builder.rs`, `builder_world.rs`: resolver `ores/*.json`, `overrides/ores/*.json`, `worldgen.caves`, `worldgen.underground_biomes`, novos campos de biomas subterrâneos e gravar seções `52..=54` no `.vpack` v17.
- **Shaders Slang (`src/assets/shaders/` e `mods/core/worldgen/`)**:
  - `lib/gpu_types.slang`, `lib/bindings.slang`: `UndergroundGlobals` em `[[vk::binding(52, 0)]]` e structs BDA de cavernas, biomas subterrâneos e minérios.
  - `worldgen_api.slang`: `worldgen_noise_3d_fractal`, extensão de `eval_graph_value` para `NOISE_OP_NOISE_3D` / `NOISE_OP_DOMAIN_WARP_3D` / contexto 3D, `column_allows_caves`, `cave_carves`, `sample_underground_climate_3d` e `select_underground_biome`.
  - `worldgen_chunk.slang` e `mods/core/worldgen/topographic_pipeline.slang`: grade `groupshared` `3×3×3` de clima 3D subterrâneo em `generate_voxels`, modulação de caverna por bioma subterrâneo e preenchimento de `deep_block` do bioma subterrâneo.
  - `worldgen_underground.slang` (novo): entrypoints compute `decorate_underground` (`[numthreads(8,8,8)]`, pintura de chão/subsuperfície/parede/teto sem *data race* via máscara `groupshared` de solidez) e `generate_ores` (`[numthreads(64,1,1)]`, geração determinística por células `16³` em ordem de prioridade com suporte a `host_blocks`, `replace_map`, `avoid_blocks`, `near_blocks` e `air_exposure`, atualizando `temporary_dense_chunks` e `mirror_export_ring`).
- **Engine (`crates/vox-engine/src/`)**:
  - `voxel_assets.rs`, `content_check.rs`: carregamento e validação de `CaveConfig`, `UndergroundBiomes` e `OreRules` com defaults seguros para `.vpack` v2–v16.
  - `voxel_gpu.rs`, `voxel_gpu_uploads.rs`, `voxel_gpu_pipelines.rs`, `slang_linker.rs`: alocação via `GpuBuffer` (paridade Tracy VRAM), binding `52`, upload dos buffers BDA e criação dos pipelines `decorate_underground_pipeline` e `generate_ores_pipeline`.
  - `voxel_worker.rs`, `telemetry.rs`: gravação condicional de `decorate_underground` e `generate_ores` entre `generate_voxels` e `stamp_chunk_voxels`, com barreiras `sync2` e spans GPU Tracy (`DecorateUnderground`, `GenerateOres`).
  - `biome_lookup.rs`: atualização de `cave_biome_at` / `underground_biome_at` para usar o avaliador 3D de `vox_vpack::underground`.
  - `voxel_cave_life.rs`: remover a substituição de chão exposto (`exposed_ground`, agora feita na GPU) e consultar o bloco real da face já pintada para validar `soil` das plantas de caverna.
  - `atmosphere.rs`: quando a câmera estiver abaixo da superfície com cobertura mínima, misturar neblina e partículas do bioma subterrâneo ativo.
- **Conteúdo `core` (`tools/core_content/` + `mods/core/`)**:
  - `tools/core_content/biomes.py`, `ores.py` (novo), `blocks.py`, `generate.py`, `check.py`, `mods/core/mod.json`, `mods/core/biomes/`, `mods/core/ores/`, `mods/core/worldgen/graphs/cave_detail.vgraph.json`.
- **Vox Mod Studio (`tools/vox-mod-studio/src/`)**:
  - `model.rs`, `io.rs`, `disk_index.rs`, `presets.rs`, `item_folders.rs`: suporte completo a `ores/*.json`, `worldgen.caves`, `worldgen.underground_biomes` e campos estendidos de biomas subterrâneos.
  - `ore_model.rs` (novo), `ore_preview.rs` (novo), `ui/ores_tab.rs` (novo), `ui/app_shell_ores.rs` (novo), `ui/app_shell.rs`: nova aba `Minérios` + corte vertical 2D (`X × Y`) reutilizável para cavernas/biomas subterrâneos/minérios.
  - `ui/manifest_tab.rs`, `ui/biomes_tab.rs`, `ui/graphs_tab.rs`: edição de camadas de cavernas, clima subterrâneo 3D, propriedades de biomas subterrâneos e nós 3D no editor de grafos, seguindo integralmente `tools/vox-mod-studio/AGENTS.md`.
- **Simulações (`tools/sim/`)**:
  - `tools/sim/caves_sim.py` (estendido) e `tools/sim/ores_sim.py` (novo).

### Estruturas, componentes e interfaces principais

- **Layout de binding GPU**:
  - `[[vk::binding(52, 0)]] StructuredBuffer<UndergroundGlobals> underground_globals;`
  - `UndergroundGlobals` (`#[repr(C)]`, alinhamento 16 B, BDA):
    - `cave_config_address: u64`, `cave_layers_address: u64`, `underground_climate_address: u64`, `underground_biomes_address: u64`, `underground_surface_filters_address: u64`
    - `ore_rules_address: u64`, `ore_host_blocks_address: u64`, `ore_replace_pairs_address: u64`, `ore_biome_chances_address: u64`, `ore_proximity_rules_address: u64`, `ore_proximity_blocks_address: u64`
    - `cave_layer_count: u32`, `underground_biome_count: u32`, `ore_rule_count: u32`, `surface_biome_count: u32`
    - `cave_graph_id: u32`, `cave_graph_mode: u32`, `cave_graph_threshold: f32`, `flags: u32`
- **Resolução de minérios sem conflito por ordem de carregamento**:
  - Célula 3D fixa `ORE_CELL_SIZE = 16`. Cada chunk `32³` avalia as `4×4×4 = 64` células cobrindo `[chunk_cell - 1 ..= chunk_cell + 2]` (veios com raio máximo `<= 8` nunca ultrapassam a célula vizinha).
  - Regras compiladas em ordem decrescente de `priority` (desempate por `canonical_name`). No shader `generate_ores`, os `64` threads processam as `64` células de uma regra por vez com `GroupMemoryBarrierWithGroupSync()` entre regras: regras mais prioritárias escrevem primeiro, e regras menos prioritárias só substituem blocos ainda elegíveis em `host_blocks` e respeitam minérios mais prioritários em `avoid_blocks`.
  - Verificações de `avoid_blocks` / `near_blocks` / `air_exposure` leem `temporary_dense_chunks` dentro do chunk e avaliam `column_height` / `cave_carves` / `sample_hydrology_tile` para vizinhos fora de `[0..32)³`.
- **Clima subterrâneo 3D com paridade CPU/GPU**:
  - Grade global de passo `4` voxels (`floor_div(coord, 4)`). Em `generate_voxels`, os 27 primeiros threads do workgroup `8×8×8` avaliam `(T, H, W)` nos `3×3×3` cantos da grade de 4 voxels em `groupshared`, e os 512 threads interpolam trilinearmente. `vox_vpack::underground::evaluate_underground_biome_cpu` usa exatamente a mesma grade de 4 voxels e interpolação.

### Invariantes e limites

- Regras `0..16` de `AGENTS.md` (zero comentários além de máscaras de bit, slot `0` = AR, ownership exclusivo da `voxel_worker`, layouts de grid preservados, paridade Tracy `untracked_frees = 0`, `0 VUIDs`, conformidade total com `tools/vox-mod-studio/AGENTS.md`).
- **Retrocompatibilidade**: `.vpack` v2–v16 e mods sem `worldgen.caves` / `ores/` continuam abrindo com o comportamento padrão de cavernas intacto.
- **Limites explícitos**:
  - `MAX_CAVE_LAYERS = 16`, `octaves` `1..=6` em cavernas, `water_guard_radius <= 32`.
  - `MAX_UNDERGROUND_BIOMES = 64`, `floor_depth` `1..=4`, `cave_modifier.width_scale` `0.25..=2.5`.
  - `MAX_ORE_RULES = 128`, `vein_size` `1..=64`, `veins_per_chunk` `0.0..=64.0`, `avoid_blocks`/`near_blocks` `radius` `1..=6`.
- **Orçamento de geração**: `generate_voxels` + `decorate_underground` + `generate_ores` dão *early-out* imediato para chunks acima da altura máxima da superfície e mantêm orçamento GPU compatível com 60–120 FPS (sem regressão no p99 de teleporte).
- **Determinismo**: resultado bit-idêntico para cavernas, biomas subterrâneos e minérios sob qualquer ordem de carregamento de chunks.
- **Base de branch**: trabalho deve partir de uma branch criada a partir de `origin/main` (que já possui `vox-mod-cli` e `vox-pack-cli` em Rust).

## 4. Fases

- **Fase 1 — Simulações Python e Núcleo 3D (`UGW-01`..`UGW-03`)**: validar algoritmos de cavernas configuráveis, biomas 3D e minérios em `tools/sim/`, portar FastNoiseLite 3D e estender `NoiseGraphDocument` para 3D em `vox-vpack`.
  - *Gate*: `caves_sim.py`, `ores_sim.py` e `vox test noise_graph` / `worldgen` verdes.
- **Fase 2 — Schemas, `.vmod` e `.vpack` v17 (`UGW-04`..`UGW-06`)**: implementar `caves.rs`, `underground.rs` e `ores.rs` em `vox-vpack`, formato `.vmod`/`.vpack` v17 (retrocompatível v2–v16) e suporte completo em `vox-mod-cli` e `vox-pack-cli`.
  - *Gate*: `vox test` em `vox-vpack`, `vox-mod-cli` e `vox-pack-cli` verdes com roundtrip v17 e leitura de v16.
- **Fase 3 — Shaders Slang e Pipeline GPU (`UGW-07`..`UGW-10`)**: binding `52` (`UndergroundGlobals`), cavernas configuráveis + `NoiseGraph` 3D em `worldgen_api.slang`, biomas 3D em `generate_voxels`, novos passes `decorate_underground` e `generate_ores` em `worldgen_underground.slang`, wiring Vulkan + Tracy GPU em `vox-engine`.
  - *Gate*: `spirv-val --target-env vulkan1.4` em todos os `.spv`, `vox build --tracy` verde e teste de paridade CPU/GPU.
- **Fase 4 — Integração CPU, Atmosfera e Conteúdo `core` (`UGW-11`..`UGW-13`)**: `BiomeLookup` 3D, simplificação de `voxel_cave_life.rs`, atmosfera/partículas subterrâneas em `atmosphere.rs`, conteúdo padrão em `tools/core_content/` e `mods/core/` (cavernas, 5 biomas subterrâneos, 10 minérios e grafo 3D).
  - *Gate*: `python tools/core_content/generate.py`, `vox build`, `vox run --check-content` e `vox test` verdes.
- **Fase 5 — Vox Mod Studio (`UGW-14`..`UGW-16`)**: persistência/validação em `io.rs`/`model.rs`, nova aba `Minérios` com corte 2D, edição de cavernas e clima subterrâneo no `Manifesto`, campos subterrâneos + corte 2D em `Biomas` e nós 3D em `Grafos`.
  - *Gate*: `vox test` do workspace incluindo `vox-mod-studio`, checklist de `tools/vox-mod-studio/AGENTS.md` e abertura do mod `core` sem erros de validação.
- **Fase 6 — Validação Final, Performance e Documentação (`UGW-17`..`UGW-18`)**: replay com `--validation --full-teardown`, verificação via `vox-debug-api`, captura Tracy comparativa e atualização da documentação raiz.
  - *Gate*: `0 VUIDs`, `untracked_frees = 0`, sem regressão de frame time no Tracy, `vox test --tracy` verde e docs atualizados.

## 5. Critérios de Aceite

1. `vox test` e `vox test --tracy` verdes em todo o workspace com 0 warnings novos.
2. `tools/sim/caves_sim.py` e `tools/sim/ores_sim.py` verdes, comprovando invariantes de teto/água/piso, faixas de altitude/profundidade, `biome_chances`, `avoid_blocks`/`near_blocks`, `air_exposure` e determinismo em 3 ordens de carregamento de chunk.
3. Todos os shaders `.spv` aprovados por `spirv-val --target-env vulkan1.4` e reflexão `rspirv-reflect`.
4. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` (`RAM`, `VRAM`, `VRAM_Blocks`) com `--validation --full-teardown`.
5. Captura Tracy (`vox perf`) comparada com a versão anterior sem regressão relevante de frame time nem de p99 em teleporte, exibindo zonas GPU `DecorateUnderground` e `GenerateOres`.
6. No jogo (conferido via `vox-debug-api` e inspeção visual), cavernas refletem camadas configuradas, biomas subterrâneos vestem rocha/chão/parede/teto e mudam a neblina/partículas ao entrar, e minérios respeitam bioma, altitude/profundidade, tamanho de veio e restrições de vizinhança.
7. Vox Mod Studio abre, edita, pré-visualiza em corte 2D, valida e exporta `.vmod` com cavernas, biomas subterrâneos, grafos 3D e minérios em conformidade com `tools/vox-mod-studio/AGENTS.md`.
