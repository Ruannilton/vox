# dynamic-subvoxels — Plano

## 1. Objetivo

Adicionar suporte a **subvoxels dinâmicos `16×16×16`** no pipeline da Vox Engine: cada bloco subvoxel ocupa o bounding box unitário `[0, 1]³`, armazena **1 bit de ocupação + 16 bits de cor (RGB565 sRGB) + 4 bits de transparência** por subvoxel, possui **quebra integral** (quebrar qualquer parte remove o voxel inteiro via E1) e **colisão configurável** (`none`, `bounding_box`, `tight_aabb` ou `exact` no `rapier3d`). A geração de formas dinâmicas (ex.: plantas com filamentos variados) segue arquitetura **híbrida**: receitas procedurais leves (CPU/WASM) materializadas sob demanda em um **pool compartilhado `16³` com cache LRU e deduplicação**, renderizadas na GPU via **Proxy Tight-AABB (Mesh Shader) + DDA 3D hierárquico de 2 níveis no Fragment Shader**, sem troca de função ou dispatch dinâmico na GPU.

## 2. Escopo

- **Formato `SubvoxelGrid16` (SoA alinhado, `10.768 B`) e Simulador Python**:
  - Layout x-contíguo `idx = x | (z << 4) | (y << 8)` (Regra 8) separado em 3 planos alinhados + header de `16 B`: `coarse_mask [u32; 2]` (`4³`), tight sub-AABB empacotado + flags, `occupancy [u32; 128]` (`512 B`), `color_rgb565 [u16; 4096]` (`8.192 B`, sRGB decodificado para linear no shader via `storageBuffer16BitAccess`) e `alpha4 [u32; 512]` (`2.048 B`, 8 nibbles por `u32`).
  - Simulador de referência `tools/sim/subvoxel_sim.py` validando empacotamento, `coarse 4³`, tight AABB, conversão RGB565 sRGB→linear, DDA 2 níveis opaco, composição front-to-back translúcida e extração de superfície `16³`.
- **Flags de Conteúdo e Orçamento Runtime (sem quebrar `.vpack` v13)**:
  - Adicionar `BLOCK_DEFINITION_FLAG_SUBVOXEL = 1 << 9`, `PHYSICS_FLAG_SUBVOXEL_EXACT = 1 << 4` e `PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB = 1 << 5` com paridade Rust (`crates/vox-vpack`) e Odin (`tools/vpack`, `tools/vox_pack`), parseando `"subvoxel": true` e `"physics.collision_shape": "none" | "bounding_box" | "tight_aabb" | "exact"` em `blocks/*.json`.
  - Adicionar seção `[subvoxels]` em `crates/vox-config` (`max_shapes`, `max_instances`, `render_radius`, `exact_collider_rebuild_budget`) contabilizada em `resource_cost.rs` e no orçamento `VK_EXT_memory_budget`.
- **Pool de Shapes `16³` com Cache LRU + Instâncias ECS**:
  - `SubvoxelShapePool` (`crates/vox-engine/src/subvoxel_pool.rs`): alocador de slots fixos (`10.768 B`) com `SubvoxelShapeId { slot, generation }` anti-ABA, refcount, deduplicação/cache LRU por chave `(generator_id, seed_bucket, params_hash)`, upload via staging ring por `frames_in_flight`, aposentadoria de slots pela `graphics_timeline` (Regras 4 e 5) e paridade Tracy VRAM (`untracked_frees = 0`, Regra 14).
  - `SubvoxelWorldIndex` + componentes ECS (`SubvoxelRecipe`, `SubvoxelInstanceState`) desacoplados do formato de chunk (o chunk guarda apenas o `block_id` do tipo, preservando `PALETTE_SIZE_MAXIMUM = 256` e evitando `CHUNK_FLAG_PALETTE_OVERFLOW` — Regra 7), publicando `SubvoxelRenderInstance` (`32 B`) em `WorldFrameInput`.
- **Renderização GPU-Driven (`subvoxel.slang` + `lib/subvoxel_dda.slang` + `vox-framegraph`)**:
  - `subvoxel_cull` (compute): frustum culling + Hi-Z contra a tight AABB, gerando 3 listas indiretas (`opaque_outside`, `opaque_inside`, `translucent`).
  - `draw_subvoxels_opaque` (mesh + fragment) após `draw_mesh_p2` e antes de `hiz_build_p2`/`entity_light`/`wf_raygen`: mesh shader expande até `16` tight AABBs por workgroup (`128v / 192t`, dentro de `256v / 192t` por construção — Regra 6); fragment executa DDA 2 níveis (`4³` → `16³`, máx. 48 passos) com `CullMode::BACK` + `SV_DepthLessEqual` em Reversed-Z (`CompareOp::GREATER`) preservando Early-Z contra o terreno (e sub-passe `opaque_inside` com `CullMode::FRONT` para caixas contendo a câmera), gravando `guide_normal_block` (normal exata do eixo de entrada + `block_id` real) e `albedo_roughness`.
  - `draw_subvoxels_translucent` (passe WBOIT): limita o DDA ao `depth_image` opaco, compõe front-to-back em ordem exata todos os subvoxels com `1 <= alpha <= 14`, sombreia via `shade_translucent_surface` e grava um único `WboitOutput`.
  - Ajustes em `render.slang` (`compute_voxel_ray_origin`, `voxel_ao`, `target_highlight`) para suportar `BLOCK_DEFINITION_FLAG_SUBVOXEL` sem artefatos.
  - `subvoxel_hash_build` + integração em `lib/ray_intersection.slang`: tabela hash espacial aberta GPU (`world_voxel → shape_slot`, padrão `light_id_table`) consultada em `trace_occluded_emitter` e `wf_intersect` **apenas** quando `BLOCK_DEFINITION_FLAG_SUBVOXEL != 0`, reutilizando `subvoxel_dda_16` para sombras e Wavefront PT/ReSTIR GI.
- **Física Dual (`rapier3d`) e Mira com Quebra Integral**:
  - `VoxelColliderCache` / `SubvoxelColliderCache` (`crates/vox-engine/src/physics_world.rs`): suporte aos modos `None` (sem colisor), `BoundingBox` (`MirrorChunkPage.solid`), `TightAabb` (`ColliderBuilder::cuboid`) e `Exact` (`extract_surface_subvoxels_16` → `SharedShape::voxels(Vector::splat(1.0 / 16.0), &coords)` cacheado por `shape_id`, restrito à bolha de simulação e com orçamento de rebuild por frame).
  - `physics_raycast_with_mirror` (`crates/vox-engine/src/physics.rs`): mini-DDA CPU de `16³` sobre os `512 B` de ocupação para voxels `SUBVOXEL` (atravessando espaços vazios internos e retornando `Hit` do voxel inteiro `[x, y, z]`); clique de quebra em `gameplay.rs` dispara `request_voxel_edit([x, y, z], 0)` removendo todo o bloco e liberando a instância/refcount via `WorldLifecycleEvent`.
- **Extensibilidade para Mods (WASM ECS), Planta Piloto e Persistência**:
  - Expor `vox:subvoxel_recipe` e hostcalls de criação/vinculação de grid `16³` em `vox-mod-abi`, `vox-mod-sdk` e `wasm_ecs_runtime.rs`.
  - Criar bloco piloto de planta dinâmica com filamentos procedurais em `mods/core/` (demonstrando variação por seed, transparência 4-bit e troca de forma por estágio de crescimento).
  - Persistência em `DormantVoxelStore` e `crates/vox-save`: receitas paramétricas salvas com poucos bytes; grids arbitrários opcionais comprimidos com `deflate` apenas nos subvoxels ocupados.

### Não escopo

- Quebra ou edição individual de subvoxels internos pelo jogador.
- Avaliação procedural arbitrária on-the-fly no fragment shader ou hot-swap de shaders Vulkan em runtime.
- Geradores de matriz `16³` via Slang Compute Shader na GPU (o pool BDA fica preparado para receber escritas de compute futuramente — Regra 1).
- Editor visual de subvoxels no `Vox Mod Studio`.
- Animação contínua de vento por deformação de raio no shader.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - Formatos, Config & Empacotamento: `crates/vox-vpack/src/types.rs`, `tools/vpack/vpack_format.odin`, `tools/vox_pack/builder.odin`, `crates/vox-config/src/config.rs`, `crates/vox-config/src/catalog.rs`, `crates/vox-config/src/resource_cost.rs`.
  - Engine (novos): `crates/vox-engine/src/subvoxel_grid.rs`, `crates/vox-engine/src/subvoxel_pool.rs`, `crates/vox-engine/src/subvoxel_render.rs`.
  - Engine (alterados): `crates/vox-engine/src/lib.rs`, `crates/vox-engine/src/voxel_types.rs`, `crates/vox-engine/src/voxel_assets.rs`, `crates/vox-engine/src/voxel_gpu.rs`, `crates/vox-engine/src/voxel_gpu_pipelines.rs`, `crates/vox-engine/src/render_graph_bridge.rs`, `crates/vox-engine/src/stateful_voxel.rs`, `crates/vox-engine/src/ecs.rs`, `crates/vox-engine/src/physics.rs`, `crates/vox-engine/src/physics_world.rs`, `crates/vox-engine/src/gameplay.rs`, `crates/vox-engine/src/wasm_ecs_runtime.rs`, `crates/vox-engine/src/world_save/ecs_state.rs`, `crates/vox-app/src/voxapp.rs`.
  - ABI / SDK / Save: `crates/vox-mod-abi/src/lib.rs`, `crates/vox-mod-sdk/src/lib.rs`, `crates/vox-save/src/lib.rs`.
  - Shaders: `src/assets/shaders/lib/subvoxel_dda.slang` (novo), `src/assets/shaders/subvoxel.slang` (novo), `src/assets/shaders/lib/constants.slang`, `src/assets/shaders/lib/gpu_types.slang`, `src/assets/shaders/lib/bindings.slang`, `src/assets/shaders/lib/ray_intersection.slang`, `src/assets/shaders/render.slang`, `src/assets/shaders/voxel.slang`.
  - Conteúdo & Simulador: `mods/core/blocks/` (bloco piloto), `mods/core/ecs/` (sistema piloto WASM), `tools/sim/subvoxel_sim.py` (novo).

- **Estruturas GPU e CPU alinhadas (`#[repr(C)]`, `Pod`/`Zeroable`, asserts de tamanho)**:
  - `SubvoxelGridHeader` (`16 B`): `coarse_mask: [u32; 2]`, `packed_bounds_and_flags: u32` (bits `0..3` min_x, `4..7` min_y, `8..11` min_z, `12..15` max_x, `16..19` max_y, `20..23` max_z, bit `24` `has_opaque`, bit `25` `has_translucent`), `occupied_count: u32`.
  - `SubvoxelSlotGpu` (`10.768 B`): `header: SubvoxelGridHeader` (`16 B`), `occupancy: [u32; 128]` (`512 B`), `color_rgb565: [u16; 4096]` (`8.192 B`), `alpha4: [u32; 512]` (`2.048 B`).
  - `SubvoxelRenderInstance` (`32 B`): `world_voxel: [i32; 3]`, `block_id: u32`, `shape_slot: u32`, `packed_bounds_and_flags: u32`, `rotation_and_meta: u32` (bits `0..1` yaw, bits `2..3` collision_mode), `reserved: u32`.
  - `SubvoxelHashEntry` (`16 B`): `world_voxel: [i32; 3]`, `slot_and_rot: u32` (`0xFFFF_FFFF` = vazio; bits `0..23` shape_slot, bits `24..25` yaw).
  - `SubvoxelGlobals` (`96 B`, endereço em `RtGlobals.subvoxel_globals_address`, ocupando o campo `fluid_reserved` sem alterar o tamanho de `RtGlobals`): endereços BDA de `shape_slots`, `instances`, `opaque_outside_items`, `opaque_inside_items`, `translucent_items`, `indirect_cmds`, `hash_table`, mais `instance_count`, `max_instances`, `hash_mask`, `render_distance_sq`, `flags`.
  - `SubvoxelRecipe` (`32 B`, ECS + `vox-mod-abi`): `generator_hash: u64`, `seed: u32`, `stage: u16`, `flags: u16`, `params: [u32; 4]`.

- **Invariantes e limites**:
  - Layout `16³` estritamente x-contíguo (`x | (z << 4) | (y << 8)`) em CPU, GPU e simulador (Regra 8).
  - Orçamento mesh shader: `16` tight AABBs/workgroup = `128v / 192t` (`<= 256v / 192t` por construção — Regra 6).
  - Reversed-Z (`vk::CompareOp::GREATER`), `SV_DepthLessEqual` no passe `opaque_outside` (`CullMode::BACK`) e `CullMode::FRONT` no `opaque_inside`.
  - Nenhum slot GPU liberado ou sobrescrito em voo: aposentadoria via `graphics_timeline` + anti-ABA por `(slot, generation)` (Regras 4 e 5).
  - Chunk intacto: blocos `SUBVOXEL` usam template vazio (`triangle_count = 0`) ignorado por `build_brick_mesh` e nunca multiplicam entradas na paleta do chunk (Regra 7).
  - Defaults de pool: `max_shapes = 4096` (~42 MiB VRAM), `max_instances = 32768` (~1 MiB), `hash_capacity = 65536` (~1 MiB), `exact_collider_rebuild_budget = 4` / frame.
  - Zero comentários no código (exceto máscara de bit — Regra 0), visibilidade mínima (Regra 10), ownership do mundo na `voxel_worker` (Regra 12) e `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks` (Regra 14).

## 4. Fases

- **Fase 1 — Contratos, Simulador Python e Flags de Conteúdo (`SUBV-01`..`SUBV-03`)**: `SubvoxelGrid16`, empacotamento 1b+16b+4b, `tools/sim/subvoxel_sim.py`, flags em `vox-vpack`/`vox_pack` e `[subvoxels]` em `vox-config`. Gate: `python tools/sim/subvoxel_sim.py` e `vox test subvoxel_grid`.
- **Fase 2 — `SubvoxelShapePool` CPU/GPU, Cache LRU e Instâncias ECS (`SUBV-04`..`SUBV-06`)**: pool com deduplicação LRU e aposentadoria por `graphics_timeline`, buffers BDA + paridade Tracy VRAM, índice ECS `SubvoxelWorldIndex` e extração para `WorldFrameInput`. Gate: `vox test subvoxel_pool` e `cargo check --bin vox`.
- **Fase 3 — Shaders DDA `16³` e Passe Opaco no Frame Graph (`SUBV-07`..`SUBV-09`)**: `lib/subvoxel_dda.slang`, `subvoxel.slang` (`subvoxel_cull`, `draw_subvoxels_opaque` outside/inside), integração em `render_graph_bridge.rs` e ajustes em `render.slang`. Gate: `spirv-val --target-env vulkan1.4 bin\subvoxel.spv` e `bin\render.spv`.
- **Fase 4 — Transparência 4-bit (WBOIT) e Sombras / Wavefront PT (`SUBV-10`..`SUBV-11`)**: passe `draw_subvoxels_translucent` front-to-back no WBOIT, `subvoxel_hash_build` e integração DDA `16³` em `lib/ray_intersection.slang`. Gate: `spirv-val --target-env vulkan1.4 bin\subvoxel.spv` e `bin\wavefront_pt.spv`.
- **Fase 5 — Colisão Dual (`rapier3d`), Mira Precisa e Quebra Integral (`SUBV-12`..`SUBV-13`)**: modos `None`/`BoundingBox`/`TightAabb`/`Exact` (`SharedShape::voxels(1/16)`), mini-DDA `16³` em `physics_raycast_with_mirror` e quebra integral E1 com limpeza automática de instância. Gate: `vox test physics` e `vox test subvoxel`.
- **Fase 6 — ABI WASM/Mods, Planta Piloto, Persistência e Validação Tracy (`SUBV-14`..`SUBV-15`)**: `vox-mod-abi`/`vox-mod-sdk`, planta dinâmica piloto em `mods/core/`, persistência em `DormantVoxelStore`/`vox-save`, replay `--validation --full-teardown`, captura Tracy (`vox perf`) e atualização da documentação raiz.

## 5. Critérios de Aceite

1. `vox test` (`cargo test --workspace`) e `vox test --tracy` verdes com 0 warnings.
2. `python tools/sim/subvoxel_sim.py` aprovado (paridade DDA 2-níveis vs brute-force, RGB565 sRGB→linear, composição front-to-back e extração de superfície).
3. `subvoxel.spv`, `render.spv` e `wavefront_pt.spv` compilados e validados com `spirv-val --target-env vulkan1.4`.
4. Replay headless com `--validation --full-teardown` encerrando com `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`.
5. Captura Tracy (`vox perf`) validando zonas CPU (`subvoxel_pool_sync`, `subvoxel_collider_sync`) e GPU (`SubvoxelCull`, `SubvoxelDrawOpaque`, `SubvoxelDrawTranslucent`, `SubvoxelHashBuild`) sem regressão de frame time.
6. Planta dinâmica piloto em `mods/core/` demonstrando variação procedural de filamentos, transparência 4-bit, troca de forma em runtime, colisão configurável e quebra integral.
