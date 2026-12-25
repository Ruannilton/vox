# mob-bbmodel-textures — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Fase 1 — Simulação

- [x] **MBT-01 — Criar e validar simulador `tools/sim/mob_texture_sim.py`**
  - **Depende de**: —
  - **Validação**: `python tools/sim/mob_texture_sim.py` sai com 0 falhas.

## Fase 2 — Parser, ABI, Shader e Baker

- [x] **MBT-02 — Adicionar `face_textures`, `face_uv_rotations` e `cuboid_face_uv_corners` em `bbmodel.rs`**
  - **Depende de**: `MBT-01`
  - **Validação**: `cargo test -p vox-vpack`.

- [x] **MBT-03 — Atualizar ABI GPU (`voxel_types.rs`) e `mob_render.slang`**
  - **Depende de**: `MBT-02`
  - **Validação**: `spirv-val --target-env vulkan1.4 bin\mob_render.spv`.

- [x] **MBT-04 — Implementar decodificação PNG, UVs por face e cache v4 em `mob_baker.rs`**
  - **Depende de**: `MBT-03`
  - **Validação**: `cargo test -p vox-engine --lib mob_baker`.

- [x] **MBT-05 — Alocar e popular `mob_texture_descs` e `mob_texture_pixels` em `VoxelGpu`**
  - **Depende de**: `MBT-04`
  - **Validação**: `cargo build --bin vox` e `--features tracy`.

## Fase 3 — Validação & Fechamento

- [x] **MBT-06 — Validar `mob_render.spv`, simulador e testes unitários**
  - **Depende de**: `MBT-05`
  - **Validação**: todos os comandos com código 0.

- [x] **MBT-07 — Validar runtime (`--full-teardown`), capturar Tracy e atualizar docs**
  - **Depende de**: `MBT-06`
  - **Validação**: `0 VUIDs`, `untracked_frees = 0`, `.tracy` salvo e backlog atualizado.
