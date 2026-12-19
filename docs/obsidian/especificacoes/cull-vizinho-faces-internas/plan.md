# cull-vizinho-faces-internas — Plano

## Problema
- Blocos `transparent: true` + `solid: true` (folhas, grades) entravam em `SOLID_WORD_BASE` e faziam o vizinho opaco culls a própria face (buraco para o céu sob a grade, tronco sob folhas).
- Faces traseiras de blocos vazados nunca eram emitidas: `compute_visible_face_mask_cached` descarta direcionalmente faces voltadas para longe da câmera.

## Decisão
Três flags ortogonais em `BlockDefinition.flags` (sem mudar 64 B nem versão do `.vpack`):

| Bit | Flag | JSON (`.vmod`) | Efeito |
|---|---|---|---|
| `1<<4` | `BLOCK_DEFINITION_FLAG_NO_NEIGHBOR_CULL` | `cull_neighbors` (padrão `!transparent && solid`) | bit 0 em `SOLID_WORD_BASE`; colisão/mirror CPU intactos |
| `1<<5` | `BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES` | `render_inner_faces` (padrão `false`) | emite faces opostas à câmera |
| `1<<6` | `BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK` | `cull_same_block` (padrão `false`) | suprime face entre dois blocos de mesmo `block_id` |

Folhas: `cull_neighbors=false` (automático), `render_inner_faces=false`, `cull_same_block=false` (faces internas entre folhas visíveis; escolha do usuário).
Grades, spawners e vidros: `render_inner_faces=true`, `cull_same_block=true`.

## Shaders
- `voxel_grid.slang`: `block_occludes_neighbor_faces`, `resolve_voxel_slot`, `read_neighbor_block_id`; `compute_visible_face_mask` recebe `block_id` e `flags`.
- `voxel.slang`/`edit.slang`: `SOLID_WORD_BASE` via `block_occludes_neighbor_faces`; `part_tris += triangle_count` com `RENDER_INNER_FACES` (Regra 6: cubo 192v/96t no pior caso com subdivisão 2).
- `render.slang`: `build_brick_mesh` usa `compute_visible_face_mask` seletivo somente quando `RENDER_INNER_FACES|CULL_SAME_BLOCK`; blocos opacos mantêm o caminho LDS (`compute_visible_face_mask_cached`).
- Face geométrica em `MeshVertex.transition` bits 16..18: `0` = derivar da normal, `1..6` = `face_index + 1` (somente faces de cubo rápido com `RENDER_INNER_FACES`); `fetch_albedo` prioriza o valor codificado. (Diverge do rascunho "7 = derivar" para não alterar emissores `heavy`/`lod`, que gravam 0.)
- Regra de face interna: emitida só se o vizinho for ar ou não-full-cube (vizinho full-cube já emite a face frontal no plano, evitando Z-fighting).

## Validação
- `python tools/sim/render_sim.py` (cenário `scenario_inner_faces_and_neighbor_cull`).
- `slangc` + `spirv-val --target-env vulkan1.4` em `render`, `heavy`, `voxel`, `edit`, `lod`.
- `cargo check` em `tools/vox-mod-studio`.
- Tracy before/after (0 VUIDs, `untracked_frees=0`) — pendente.

## Contingência
Se Tracy mostrar regressão por `discard` em `shade_voxel`, fase 2: separar fragment opaco (Early-Z) do cutout.
