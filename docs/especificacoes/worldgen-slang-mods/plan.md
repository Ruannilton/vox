# worldgen-slang-mods — Plano

## 1. Objetivo

Permitir que mods customizem o pipeline de geração de mundo (por bioma ou substituindo o pipeline global) via **Slang Link-Time Specialization** e **Interfaces (`IBiomeGenerator` / `IWorldPipeline`)**, tratando a geração padrão da engine como parte do mod `core` (`mods/core/worldgen/`).

## 2. Escopo

- Contrato Slang da engine (`worldgen_api.slang`) e kernels isolados (`worldgen_chunk.slang`, `worldgen_lod.slang`, `worldgen_probe.slang`).
- Port da geração padrão de terreno/biomas para `mods/core/worldgen/` (`CoreLayeredBiomeGen` + `CoreClimatePipeline`).
- Extensão dos formatos `.vmod` (`VmodEntryKind::WorldgenSlang = 11`) e `.vpack` v4 (`VPCK_VERSION = 4`, 32 seções, `BiomeDefinition` 64 B com `generator_type_id`, `custom_params_size` e `custom_params_address` BDA), mantendo decode retrocompatível v2/v3.
- Linker Slang no host (`crates/vox-engine/src/slang_linker.rs`) com `-conformance`, especialização de link-time, validação via `rspirv-reflect` e cache SPIR-V em disco (`bin/cache/worldgen/`).
- Upload GPU com BDA (`biome_custom_params`) e paridade CPU ↔ GPU via compute shader `probe_worldgen_columns` para spawn inicial e ancoragem de estruturas/multiblocks.

### Não escopo

- Integração visual / editor `.slang` no Vox Mod Studio (registrado como item futuro em `docs/obsidian/tracking/backlog.md`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - Shaders: `src/assets/shaders/{worldgen_api,worldgen_chunk,worldgen_lod,worldgen_probe,voxel,lod}.slang`, `src/assets/shaders/lib/{gpu_types,bindings}.slang`.
  - Mod `core`: `mods/core/worldgen/{layered_biome,climate_pipeline}.slang`, `mods/core/mod.json`.
  - Formatos: `tools/vpack/{types,vmod_format,vpack_format}.odin`, `tools/vox_mod/main.odin`, `tools/vox_pack/{resolver,builder}.odin`, `crates/vox-vpack/src/{vmod,types,format,lib}.rs`.
  - Engine: `crates/vox-engine/src/{slang_linker,voxel_assets,voxel_types,voxel_gpu,voxel_gpu_uploads,voxel_gpu_pipelines,voxel_worker,voxel_lod,voxel_multiblock,vulkan/context}.rs`, `crates/vox-app/src/main.rs`.
- **Estruturas e layouts**:
  - `BiomeDefinition`: 64 bytes (`[f32; 2]`, `f32`, `11 x u32`, `u64` BDA em offset 56).
  - `WorldgenProbeGlobals`: 32 bytes (`request_address: u64`, `result_address: u64`, `count: u32`, `padding: [u32; 3]`), vinculado em `binding(50, 0)` (`DESCRIPTOR_SET_BINDING_COUNT = 51`).
  - `IBiomeGenerator` (`[anyValueSize(16)]`) e `IWorldPipeline` em `worldgen_api.slang`.
- **Invariantes e limites**:
  - Todas as alocações VRAM via `GpuBuffer::create*` (paridade Tracy `untracked_frees = 0`).
  - `probe_worldgen_columns` executa antes de `VoxelEngine::start` (spawn) e exclusivamente na worker thread (multiblocks), sem contenção de fila e com `0 VUIDs`.
  - Zero overhead de despacho dinâmico quando todos os biomas usam um único `IBiomeGenerator` (`HAS_DYNAMIC_BIOME_DISPATCH = false`).

## 4. Fases

- **Fase 1 — Shaders Slang e Mod `core` (`WG-01`..`WG-02`)**: contrato `worldgen_api.slang`, kernels isolados, `mods/core/worldgen/`, simulador Python e validação `spirv-val`.
- **Fase 2 — `.vmod` e `.vpack` v4 (`WG-03`..`WG-04`)**: suporte em Odin e Rust com decode retrocompatível v2/v3 e rebuild de `core.vmod` + `game.vpack`.
- **Fase 3 — Linker Slang no Host (`WG-05`)**: `slang_linker.rs` com cache em disco, `rspirv-reflect` e testes automatizados (single-gen, multi-gen com BDA e override de pipeline).
- **Fase 4 — Vulkan, BDA e GPU Probe (`WG-06`..`WG-07`)**: upload de `biome_custom_params`, criação dos pipelines a partir do SPIR-V linkado e `probe_worldgen_columns` para spawn e estruturas.
- **Fase 5 — Validação Final e Documentação (`WG-08`)**: testes workspace + tracy, captura Tracy headless com `0 VUIDs` / `untracked_frees = 0` e atualização da documentação raiz.

## 5. Critérios de Aceite

1. Testes unitários (`cargo test --workspace` e `--features tracy`) verdes com 0 warnings.
2. Validação funcional (`spirv-val --target-env vulkan1.4`, `rspirv-reflect`, simuladores Python e testes de linkagem com mod customizado) passando sem regressão.
3. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` (`--full-teardown`).
4. Captura Tracy sem regressão de frame time.
