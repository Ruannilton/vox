# pbr-cook-torrance-and-translucency — Plano

## 1. Objetivo

Implementar em conjunto `BLK-02` (BRDF físico Cook-Torrance GGX com amostragem real de `roughness`, `metallic` e `block_pbr_textures`) e `BLK-29` (translucidez real independente de ordem via Weighted Blended OIT — McGuire & Bavoil 2013 — sobre o Thin G-Buffer em Reversed-Z), preservando 0 VUIDs, `untracked_frees = 0`, orçamento de mesh shaders `256v/192t` e baixo overhead de VRAM via aliasing no `TransientResourcePool`.

## 2. Escopo

- Simulador Python `tools/sim/pbr_oit_sim.py` validando Cook-Torrance GGX e WBOIT antes da integração nos shaders.
- Extensão de `BlockDefinition` (80 B preservados) com `BLOCK_DEFINITION_FLAG_TRANSLUCENT` (`1 << 7`) e `base_opacity: f32` reutilizando `padding_3`.
- Parsing de `roughness`, `metallic`, `opacity` e `translucent` em `tools/vox_pack/builder.odin`, blocos showcase em `mods/core/blocks/` e roundtrip em `tools/vox-mod-studio/src/model.rs`.
- Módulo Slang `src/assets/shaders/lib/pbr.slang` e avaliação Cook-Torrance GGX + Fresnel IBL em `render.slang`, `lighting.slang` e `wavefront_pt.slang`.
- Pass WBOIT translúcido (`draw_translucent`) com `oit_accum` (`R16G16B16A16_SFLOAT`) e `oit_reveal` (`R8_UNORM`) transientes aliasáveis, depth read-only em Reversed-Z (`CompareOp::GREATER`, `STORE_OP_NONE`), e composição linear HDR em `composite_image`.
- Validação SPIR-V (`spirv-val --target-env vulkan1.4`), testes unitários, replay `--full-teardown` e captura Tracy.

### Não escopo

- Alteração visual de UI no Vox Mod Studio (apenas roundtrip no modelo `BlockAsset`).
- Refração screen-space ou caustics para blocos translúcidos.
- Novas texturas PBR em `mods/core` (mantendo `pbr_texture_index = 0` por padrão com suporte pronto no shader).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `tools/sim/pbr_oit_sim.py`
  - `crates/vox-vpack/src/types.rs`, `crates/vox-vpack/src/lib.rs`, `tools/vpack/types.odin`, `tools/vox_pack/builder.odin`, `tools/vox-mod-studio/src/model.rs`
  - `mods/core/blocks/{tinted_glass,frosted_ice,ice,cristal,iron_block,gold_block,copper_block}.json`
  - `src/assets/shaders/lib/{constants,gpu_types,bindings,pbr}.slang`, `src/assets/shaders/{lighting,render,heavy,wavefront_pt}.slang`
  - `crates/vox-engine/src/{voxel_types,voxel_gpu,voxel_gpu_pipelines,render_graph_bridge}.rs`, `crates/vox-engine/src/vulkan/context.rs`
- **Estruturas e bindings**:
  - `BlockDefinition` mantém 80 bytes: `padding_3` passa a ser `base_opacity: f32`.
  - `BLOCK_DEFINITION_FLAG_TRANSLUCENT = 1 << 7` (`128`).
  - Set 1 Push Descriptors sobe de 14 para 16 bindings: binding 14 = `oit_accum_image` (`SAMPLED_IMAGE`), binding 15 = `oit_reveal_image` (`SAMPLED_IMAGE`).
  - Specialization constant `constant_id(2)`: `MESH_PASS_TRANSLUCENT` (`0u` opaco, `1u` translúcido).
- **Invariantes e limites**:
  - Reversed-Z obrigatório: `CompareOp::GREATER`, `depth_write_enable = false`, `attach_depth(..., LOAD, NONE, ..., true)`.
  - Segurança `fp16` no `oit_accum`: `weight` em `[1e-2, 128.0]` e radiância HDR limitada a `32.0`.
  - `R8_UNORM` lido apenas como `SAMPLED_IMAGE` (`SHADER_READ_ONLY_OPTIMAL`).
  - `base_roughness` com default `0.85` e clamp `[0.04, 1.0]`.

## 4. Fases

- **Fase 1 — Simulação (`PBT-01`)**: `tools/sim/pbr_oit_sim.py` validando matemática PBR e WBOIT.
- **Fase 2 — Schema & Assets (`PBT-02`)**: flag translúcida, `base_opacity`, parsing `vox-pack`, blocos showcase e roundtrip Mod Studio.
- **Fase 3 — Shaders PBR (`PBT-03`)**: `lib/pbr.slang`, `lighting.slang`, `render.slang`, `wavefront_pt.slang`.
- **Fase 4 — Shaders WBOIT (`PBT-04`)**: `build_brick_mesh`, `build_heavy_meshlet`, `shade_translucent`, composição em `composite_image`.
- **Fase 5 — Vulkan & Frame Graph (`PBT-05`)**: push descriptors 14/15, pipelines translúcidos e pass `draw_translucent`.
- **Fase 6 — Validação & Fechamento (`PBT-06`..`PBT-08`)**: `spirv-val`, `cargo test`, `--full-teardown`, captura Tracy e documentação.

## 5. Critérios de Aceite

1. `python tools/sim/pbr_oit_sim.py` e demais simuladores passando.
2. Todos os `.spv` recompilados com `-O3` validados por `spirv-val --target-env vulkan1.4`.
3. `cargo test` nos crates afetados (e `--features tracy` em `vox-engine`) verdes.
4. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` em `--full-teardown`.
5. Captura Tracy `pbr_translucency.tracy` gerada e comparada com `mob_hybrid_animation.tracy`.
