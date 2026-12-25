# cull-vizinho-faces-internas — Tasks

- [x] T1 ABI: constantes das 3 flags em `vox-vpack/types.rs`, `voxel_types.rs`, `tools/vpack/types.odin`, `constants.slang`. Validação: `slangc` compila.
- [x] T2 Empacotador `tools/vox_pack/builder.odin`: `cull_neighbors`, `render_inner_faces`, `cull_same_block`.
- [x] T3 Simulação `tools/sim/render_sim.py` (`scenario_inner_faces_and_neighbor_cull`). Validação: `python tools/sim/render_sim.py`.
- [x] T4 Shaders `voxel_grid`, `voxel`, `edit`, `heavy`, `render`. Validação: `spirv-val --target-env vulkan1.4`.
- [x] T5 Blocos `mods/core` (grades, spawners, `tinted_glass`).
- [x] T6 Vox Mod Studio: campos em `model.rs` e checkboxes em `blocks_tab.rs`. Validação: `cargo check`.
- [ ] T7 Compilar `vox-pack` (Odin) e validar visualmente via `run.bat`.
- [ ] T8 Captura Tracy before/after: `build_brick_mesh` + `shade_voxel`, triângulos em floresta, 0 VUIDs, `untracked_frees=0`.
- [ ] T9 Atualizar `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md`, `manual-tecnico.md`, `docs/sdk`.
