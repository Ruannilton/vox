# mob-bbmodel-textures — Plano

## 1. Objetivo

Levar UVs por face e texturas PNG Base64 de modelos Blockbench 5.0 (`.bbmodel`) para `mob_baker.rs`, buffers GPU BDA em `VoxelGpu` e `src/assets/shaders/mob_render.slang`, substituindo o fallback somente por `MobVertex.color_rgba` sem adicionar descriptor sets extras ao pipeline de mobs.

## 2. Escopo

- Simulador Python `tools/sim/mob_texture_sim.py`.
- Suporte por face (`face_textures`, `face_uv_rotations`) e helper `cuboid_face_uv_corners` em `crates/vox-vpack/src/bbmodel.rs`.
- ABI GPU `MobVertex` (48 B), `MobTextureDesc` (16 B) e `MobGpuTable` (64 B) em `voxel_types.rs` e `mob_render.slang`.
- Decodificação PNG e cache v4 em `mob_baker.rs` + testes com `bison.bbmodel`.
- Buffers BDA `mob_texture_descs` e `mob_texture_pixels` em `voxel_gpu.rs` e `voxel_gpu_uploads.rs`.
- Validação `spirv-val`, testes unitários, replay `--full-teardown` e captura Tracy.

### Não escopo

- Filtragem bilinear ou mipmaps para texturas de mobs.
- Novos descriptor sets no pipeline de mobs (100% BDA via `MobGpuTable`).

## 3. Contratos e Arquitetura

- `MOB_TEXTURE_INDEX_NONE = u32::MAX` (`0xFFFFFFFFu`).
- `MobVertex = 48 B`, `MobTextureDesc = 16 B`, `MobGpuTable = 64 B`.
- `MOB_BAKER_CACHE_VERSION = 4`.
- Amostragem nearest clamped (`saturate(uv)` + `min(floor(uv * dim), dim - 1)`), sem wrap seam e com cutout `alpha < 0.5`.

## 4. Fases

- **Fase 1 (`MBT-01`)**: `tools/sim/mob_texture_sim.py`.
- **Fase 2 (`MBT-02`..`MBT-05`)**: `bbmodel.rs`, `voxel_types.rs`, `mob_render.slang`, `mob_baker.rs`, `voxel_gpu.rs`, `voxel_gpu_uploads.rs`.
- **Fase 3 (`MBT-06`..`MBT-07`)**: `spirv-val`, testes, builds, replay `--full-teardown`, Tracy e documentação.

## 5. Critérios de Aceite

1. `python tools/sim/mob_texture_sim.py` com 0 falhas.
2. `bin/mob_render.spv` compilado com `-O3` e aprovado em `spirv-val --target-env vulkan1.4`.
3. Testes unitários (`vox-vpack`, `vox-engine`, `--features tracy`, `vox-mod-studio` não-rede) verdes.
4. `0 VUIDs`, `untracked_frees = 0` em `--full-teardown`.
