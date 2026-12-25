# worldgen-noise-graphs — Plano

## 1. Objetivo

Evoluir o pipeline de geração de mundo da Vox Engine para o fluxo topográfico (`Relevo -> Erosão -> Clima -> Bioma 3D`) orientado por **grafos modulares de ruído** (`*.vgraph.json`) compilados com *inlining* estático e VM `regs[16]` (paridade CPU/GPU via BDA), separado em passe compute 2D com halo (`34×34` + declividade $|\nabla h|$), com cache 2D no coarse LOD e editor visual de grafos em GPUI no Vox Mod Studio.

## 2. Escopo

- Correção do suporte multi-oitava (`FNL_FRACTAL_FBM`, `RIDGED`, `PINGPONG`) no `FastNoiseLite` em Slang e Rust.
- IR de grafos de ruído (`NoiseGraphDocument`), compilador com detecção de ciclos, *inlining* estático de `SubGraph` e alocação de registradores por *linear scan* (`regs[16]`), mais avaliador compartilhado (`eval_graph_value`) em `crates/vox-vpack` (CPU) e `worldgen_api.slang` (GPU via BDA).
- Extensão dos formatos `.vmod` (`VmodEntryKind::WorldgenGraph = 12`) e `.vpack` v5 (`VPCK_VERSION = 5`, 33 seções, `BiomeGlobals` 96 B com BDA e `BiomeDefinition` 80 B com `altura_ideal`/`peso_altura`), preservando decodificação retrocompatível de v2/v3/v4.
- Grafos padrão do `mod core` (`base_terrain`, `erosion`, `temperature`, `humidity`), `CoreTopographicPipeline` em `mods/core/worldgen/topographic_pipeline.slang` e evolução de `IWorldPipeline`/`IBiomeGenerator` com `ColumnSample` (`height`, `biome_index`, `raw_height`, `slope`).
- Passe compute 2D dedicado `worldgen_columns_2d` (`34×34` com halo em layout x-contíguo), `generate_voxels` leve com declividade $|\nabla h|$, cache 2D em `worldgen_lod.slang`, alocação VRAM BDA com paridade Tracy e telemetria GPU `WorldgenColumns2D`.
- Atalho de paridade CPU (`worldgen_column_topographic_cpu`) no `MultiblockRegistry` para eliminar o stall síncrono de `probe_worldgen_columns` quando o pipeline usa grafos padrão, mantendo `probe_worldgen_columns` como fallback para pipelines Slang customizados, além de `invalidate_allocation()` no `mirror_export_ring`.
- Editor visual de grafos (aba `Grafos` em GPUI com canvas interativo de nós/conexões, contador `ops`/`regs X/16` e preview 2D + corte transversal) no `tools/vox-mod-studio`.

### Não escopo

- Pós-processamento 3D pós-voxels na CPU (`CpuPostProcessing` sobre chunks empacotados) — registrado em `docs/obsidian/tracking/backlog.md` como `BLK-CPU-POST` para features futuras que precisem ler o volume 3D gerado.
- Geração AOT de código Slang a partir da IR de grafos via `slang_linker.rs` (otimização futura condicional a gargalo medido no Tracy).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - Shaders: `src/assets/shaders/lib/gpu_types.slang`, `src/assets/shaders/{worldgen_api,worldgen_chunk,worldgen_lod}.slang`.
  - Mod `core`: `mods/core/worldgen/graphs/{base_terrain,erosion,temperature,humidity}.vgraph.json`, `mods/core/worldgen/{topographic_pipeline,layered_biome,climate_pipeline}.slang`, `mods/core/mod.json`, `mods/core/biomes/*.json`.
  - Formatos & Compilador: `crates/vox-vpack/src/{types,vmod,format,worldgen,noise_graph,lib}.rs`, `tools/vpack/{types,vmod_format,vpack_format}.odin`, `tools/vox_mod/main.odin`, `tools/vox_pack/{resolver,builder}.odin`.
  - Engine: `crates/vox-engine/src/{slang_linker,voxel_assets,voxel_types,voxel_gpu,voxel_gpu_uploads,voxel_gpu_pipelines,voxel_worker,voxel_engine,voxel_multiblock}.rs`.
  - Vox Mod Studio: `tools/vox-mod-studio/src/{model,io,noise_preview}.rs`, `tools/vox-mod-studio/src/ui/{app_shell,manifest_tab,biomes_tab,graphs_tab}.rs`.
  - Simuladores: `tools/sim/{noise_graph_sim,biomes_sim,worldgen_link_sim}.py`.
- **Estruturas, componentes e interfaces**:
  - `NoiseGraphHeader` (`16 B`): `op_start`, `op_count`, `seed_salt`, `default_value`.
  - `NoiseNodeOp` (`64 B`): `kind`, `sub_op`, `dst_reg (0..15)`, `src_a/b/c`, `jump_if_false`, `seed_offset`, `noise_type`, `octaves`, `param0..3`, `extra0..1`.
  - `ColumnTileSample` (`8 B`): `packed_height_biome` (`bits 0..15 = height | bits 16..31 = biome_index`) + `raw_height: f32`.
  - `BiomeGlobals` (`96 B`): campos climáticos existentes (`0..36`), `num_graphs`, `terrain/erosion/temperature/humidity_graph_id`, `sea_level`, `lapse_rate`, `height_scale`, `cliff_slope_threshold`, e ponteiros BDA `graph_headers_address`, `graph_ops_address`, `column_tiles_address`.
  - `BiomeDefinition` (`80 B`): 64 B existentes (`0..64`) + `altura_ideal: f32`, `peso_altura: f32`, `topo_padding: [u32; 2]`.
  - `DESCRIPTOR_SET_BINDING_COUNT` permanece `51` (todos os novos buffers de grafo/tile usam BDA).
- **Invariantes e limites**:
  - Zero pilha de chamadas em runtime na GPU: todo `SubGraph` sofre *inlining* estático; limite rígido de `16` registradores (`regs[16]`).
  - Layout x-contíguo explícito no tile `34×34`: `(batch_job_offset + chunk_in_batch) * 1156 + tile_x + tile_z * 34`.
  - Toda alocação VRAM (`noise_graph_headers`, `noise_graph_ops`, `column_tiles_scratch`) via `GpuBuffer::create*` com destruição em `VoxelGpu::destroy` (paridade Tracy `untracked_frees = 0`).
  - `worldgen_columns_2d` e `lod_generate` consomem os mesmos grafos e parâmetros para evitar *pop-in* entre full e coarse LOD.

## 4. Fases

- **Fase 1 — FBM Multi-Oitava e IR/VM de Grafos (`WGN-01`..`WGN-02`)**: correção do `FastNoiseLite`, compilador com *inlining* + *linear scan* (`regs[16]`) e avaliador compartilhado em Rust e Slang. Gate: `cargo test -p vox-vpack`.
- **Fase 2 — `.vmod`/`.vpack` v5 e `mod core` Topográfico (`WGN-03`..`WGN-04`)**: formatos em Odin/Rust retrocompatíveis v2/v3/v4, 4 grafos padrão do `core`, `CoreTopographicPipeline` e simulador Python. Gate: build `vox_mod`/`vox_pack` + `noise_graph_sim.py` + `cargo test -p vox-vpack`.
- **Fase 3 — Passe 2D com Halo, BDA, LOD Cache e Paridade CPU (`WGN-05`..`WGN-07`)**: `worldgen_columns_2d` (`34×34`), `generate_voxels` leve, cache 2D em `worldgen_lod.slang`, BDA na engine, telemetria Tracy `WorldgenColumns2D` e atalho CPU para estruturas. Gate: `cargo test --workspace` + `--features tracy` + `spirv-val`.
- **Fase 4 — Editor Visual de Grafos no Vox Mod Studio (`WGN-08`..`WGN-09`)**: persistência `.vgraph.json`/`.vmod`, campos topográficos, aba `Grafos` em GPUI com canvas interativo e preview 2D + corte transversal. Gate: `cargo test -p vox-mod-studio -- --test-threads=1` + `cargo build --bin vox-mod-studio`.
- **Fase 5 — Validação Integrada, Captura Tracy e Documentação (`WGN-10`)**: build completo, `0 VUIDs`, `untracked_frees = 0`, captura Tracy e atualização da documentação raiz.

## 5. Critérios de Aceite

1. Testes unitários (`cargo test --workspace`, `cargo test --workspace --features tracy` e `cargo test -p vox-mod-studio -- --test-threads=1`) verdes com 0 warnings.
2. Shaders `.spv` validados com `spirv-val --target-env vulkan1.4` e reflexão `rspirv-reflect`; simuladores Python (`noise_graph_sim.py`, `biomes_sim.py`, `worldgen_link_sim.py`) passando.
3. Execução headless (`bin/vox.exe --full-teardown`) com `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` (`RAM`, `VRAM`, `VRAM_Blocks`).
4. Captura Tracy registrando `WorldgenColumns2D` sem regressão de frame time.
