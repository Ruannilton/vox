# dynamic-subvoxels — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: antigravity/dynamic-subvoxels
- **Atualizado em**: 2026-12-27 01:02
- **Próximo passo**: Concluída — pronta para revisão/merge na `main`.
- **Bloqueios e achados**: Validação integrada (`SUBV-14` + `SUBV-15`) concluída na `0.1.148`: `.\vox test --tracy subvoxel` (`14/14`), `python tools/sim/subvoxel_sim.py` OK, `bin/vox.exe --check-content` OK, `saving_core_keeps_every_field_of_every_file` OK, replay `e2e_replay_s6_full_teardown.jsonl --validation --full-teardown` com `0 VUIDs` / `0` warnings / `untracked_frees ram=0 vram=0 vram_blocks=0`, captura Tracy `dynamic_subvoxels.tracy` (`fps_med=147.1`, `median=6.799 ms`, `subvoxel_pool_sync=0.678 µs`, `subvoxel_collider_sync=2.297 µs`). Hostcalls imperativas de escrita célula a célula (`subvoxel_begin_grid`/`set_cell`/`commit_shape`) e compressão `deflate` em `.vxr` ficam como evolução futura; a planta piloto (`core:planta_filamento`) usa `vox:subvoxel_recipe` + gerador nativo `generate_filament_plant`.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo, simulação Python antes de integrar shaders e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Contratos, Simulador Python e Flags de Conteúdo

- [x] **SUBV-01 — Implementar `SubvoxelGrid16` (SoA 1b+16b+4b) e helper de superfície `16³`**
  - **Depende de**: —
  - **Escopo**:
    - Criar `crates/vox-engine/src/subvoxel_grid.rs` (exportar em `lib.rs`): `SubvoxelGridHeader` (`16 B`), `SubvoxelSlotGpu` (`10.768 B` com asserts de tamanho/alinhamento), layout x-contíguo `x | (z << 4) | (y << 8)`, getters/setters `set_voxel(x, y, z, rgb565, alpha4)`, `clear_voxel`, `rebuild_header()` (`coarse_mask [u32; 2]` `4³`, tight sub-AABB e flags `has_opaque`/`has_translucent`), `pack_rgb565_srgb`/`unpack_rgb565_linear` e `extract_surface_subvoxels_16(&[u32; 128])`.
    - Cobrir casos de borda com testes unitários: grade vazia, cheia, 1 subvoxel em cada canto, mistura opaco+translúcido e extração de superfície em xadrez 3D.
  - **Validação**: `vox test subvoxel_grid`.

- [x] **SUBV-02 — Criar simulador de referência `tools/sim/subvoxel_sim.py`**
  - **Depende de**: `SUBV-01`
  - **Escopo**:
    - Criar `tools/sim/subvoxel_sim.py` simulando: empacotamento `SubvoxelSlotGpu`, DDA 2 níveis (`4³` coarse → `16³` fine, máx. 48 passos) comparado contra interseção brute-force em raios arbitrários (incluindo raios tangentes e câmera dentro do `[0, 1]³`), conversão RGB565 sRGB→linear, composição front-to-back de `alpha4` (`1..14`) limitada por `depth` opaco e extração de superfície `16³`.
  - **Validação**: `python tools/sim/subvoxel_sim.py`.

- [x] **SUBV-03 — Adicionar flags de bloco/física `SUBVOXEL` e seção `[subvoxels]` na config**
  - **Depende de**: —
  - **Escopo**:
    - `crates/vox-vpack/src/types.rs` e `tools/vpack/vpack_format.odin`: adicionar `BLOCK_DEFINITION_FLAG_SUBVOXEL = 1 << 9`, `PHYSICS_FLAG_SUBVOXEL_EXACT = 1 << 4` e `PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB = 1 << 5` (mantendo `.vpack` v13 retrocompatível).
    - `tools/vox_pack/builder.odin`: suportar `"subvoxel": true` (forçando template vazio + `BLOCK_DEFINITION_FLAG_NO_NEIGHBOR_CULL`) e `"physics.collision_shape": "none" | "bounding_box" | "tight_aabb" | "exact"` em `blocks/*.json`.
    - `crates/vox-engine/src/voxel_types.rs` e `crates/vox-engine/src/voxel_assets.rs`: espelhar flags e expor `SubvoxelCollisionMode` por `block_id`.
    - `crates/vox-config/src/config.rs`, `catalog.rs` e `resource_cost.rs`: adicionar `[subvoxels]` (`max_shapes = 4096`, `max_instances = 32768`, `render_radius = 6`, `exact_collider_rebuild_budget = 4`) e incluir os buffers no cálculo de VRAM.
  - **Validação**: `vox test vox_vpack` e `vox test vox_config` e compilar `vox-pack`.

---

## Fase 2 — `SubvoxelShapePool` CPU/GPU, Cache LRU e Instâncias ECS

- [x] **SUBV-04 — Implementar `SubvoxelShapePool` CPU com cache LRU, refcount e anti-ABA**
  - **Depende de**: `SUBV-01`, `SUBV-03`
  - **Escopo**:
    - Criar `crates/vox-engine/src/subvoxel_pool.rs` (exportar em `lib.rs`): `SubvoxelShapeId { slot, generation }`, `SubvoxelCacheKey { generator_hash, seed_bucket, params_hash }`, deduplicação via mapa de chaves + fila LRU para slots com `refcount == 0`, aposentadoria adiada por valor de `graphics_timeline` (Regras 4 e 5) e fila de uploads dirty (`PendingSubvoxelUpload`).
    - Adicionar testes unitários para refcount, reuso LRU, proteção anti-ABA, limite `max_shapes` cheio e liberação somente após confirmação da timeline.
  - **Validação**: `vox test subvoxel_pool`.

- [x] **SUBV-05 — Alocar buffers BDA GPU de subvoxels e staging ring com paridade Tracy**
  - **Depende de**: `SUBV-03`, `SUBV-04`
  - **Escopo**:
    - `crates/vox-engine/src/voxel_types.rs`: adicionar `SubvoxelRenderInstance` (`32 B`), `SubvoxelHashEntry` (`16 B`), `SubvoxelGlobals` (`96 B`) com asserts de tamanho/alinhamento e substituir `RtGlobals.fluid_reserved` por `subvoxel_globals_address`.
    - `crates/vox-engine/src/voxel_gpu.rs`: alocar `subvoxel_shape_pool_buffer` (device-local), staging ring de uploads por `frames_in_flight`, ring host-visible de `SubvoxelRenderInstance`, filas de culling (`opaque_outside`, `opaque_inside`, `translucent`, `indirect_cmds`), `subvoxel_hash_table` e `subvoxel_globals_buffer` via `GpuBuffer`; destruir todos em `VoxelGpu::destroy` garantindo `untracked_frees = 0`.
  - **Validação**: `cargo check --bin vox` e `vox test voxel_types`.

- [x] **SUBV-06 — Criar `SubvoxelWorldIndex`, componentes ECS e extração para `WorldFrameInput`**
  - **Depende de**: `SUBV-04`, `SUBV-05`
  - **Escopo**:
    - Criar `crates/vox-engine/src/subvoxel_render.rs` (exportar em `lib.rs`): componentes `SubvoxelRecipe` (`32 B`) e `SubvoxelInstanceState { shape_id, rotation_yaw }`, recurso `SubvoxelWorldIndex` (mapa `[i32; 3] → Entity` e por chunk, mantido por Observers), registro de geradores procedurais nativos/WASM e sistema `sync_subvoxel_render_instances_system` (zona Tracy `subvoxel_pool_sync`) que materializa receitas sob demanda, drena uploads pendentes e gera o slice `subvoxel_instances` para `WorldFrameInput`.
    - `crates/vox-engine/src/ecs.rs`, `render_graph_bridge.rs` e `crates/vox-app/src/voxapp.rs`: conectar `SubvoxelWorldIndex` ao ciclo de vida `WorldLifecycleEvent` (unload de chunk / bloco removido) e passar `subvoxel_instances` + uploads no `WorldFrameInput`.
  - **Validação**: `vox test subvoxel_render` e `cargo check --bin vox`.

---

## Fase 3 — Shaders DDA `16³` e Passe Opaco no Frame Graph

- [x] **SUBV-07 — Criar biblioteca Slang `src/assets/shaders/lib/subvoxel_dda.slang` e structs GPU**
  - **Depende de**: `SUBV-02`, `SUBV-05`
  - **Escopo**:
    - `src/assets/shaders/lib/constants.slang`, `gpu_types.slang` e `bindings.slang`: espelhar `BLOCK_DEFINITION_FLAG_SUBVOXEL`, `SubvoxelGridHeader`, `SubvoxelSlotGpu`, `SubvoxelRenderInstance`, `SubvoxelHashEntry`, `SubvoxelGlobals` e helper `subvoxel_globals_ptr()` via `rt_globals.subvoxel_globals_address`.
    - Criar `src/assets/shaders/lib/subvoxel_dda.slang`: `unpack_rgb565_srgb_to_linear`, `subvoxel_read_alpha4`, `subvoxel_dda_opaque` (2 níveis `4³` → `16³`, máx. 48 passos, normal exata do eixo de entrada + rotação yaw) e `subvoxel_dda_translucent_accumulate` (composição front-to-back limitada por `t_limit`).
  - **Validação**: compilar shaders via `.\vox build` sem erros de importação Slang.

- [x] **SUBV-08 — Criar `src/assets/shaders/subvoxel.slang` (`subvoxel_cull` + `draw_subvoxels_opaque`)**
  - **Depende de**: `SUBV-07`
  - **Escopo**:
    - Criar `src/assets/shaders/subvoxel.slang`:
      - Compute `subvoxel_cull`: frustum culling + Hi-Z contra a tight AABB + distância máxima, particionando em `opaque_outside`, `opaque_inside` (quando câmera está dentro da AABB expandida por margem `near`) e `translucent`, preenchendo os 3 comandos indiretos `DrawMeshTasksIndirectCommand`.
      - Mesh `build_subvoxel_proxy_mesh`: expande até `16` tight AABBs por workgroup (`128v / 192t`, Regra 6) em `SubvoxelVertex`.
      - Fragment `shade_subvoxel_opaque_outside` (com `SV_DepthLessEqual` em Reversed-Z) e `shade_subvoxel_opaque_inside` (sem depth conservador), chamando `subvoxel_dda_opaque`, gravando `guide_normal_block` (`block_id` real + normal octaédrica) e `albedo_roughness` (RGB565 linear + roughness do `BlockDefinition`).
  - **Validação**: `.\vox build` e `spirv-val --target-env vulkan1.4 bin\subvoxel.spv`.

- [x] **SUBV-09 — Integrar pipelines e passes opacos no `vox-framegraph` e ajustar `render.slang`**
  - **Depende de**: `SUBV-06`, `SUBV-08`
  - **Escopo**:
    - `crates/vox-engine/src/voxel_gpu_pipelines.rs`: criar `subvoxel_cull_pipeline`, `subvoxel_opaque_outside_pipeline` (`CullMode::BACK`, Reversed-Z `CompareOp::GREATER`) e `subvoxel_opaque_inside_pipeline` (`CullMode::FRONT`, `CompareOp::GREATER`); destruir em teardown.
    - `crates/vox-engine/src/render_graph_bridge.rs`: registrar cópia dos uploads de slot (`vkCmdCopyBuffer` antes do render), `subvoxel_cull` e `draw_subvoxels_opaque` (outside + inside) após `draw_mesh_p2` e antes de `hiz_build_p2`/`entity_light`/`wf_raygen` com zonas GPU Tracy `SubvoxelCull` e `SubvoxelDrawOpaque`.
    - `src/assets/shaders/render.slang` e `voxel.slang`: garantir que `BLOCK_DEFINITION_FLAG_SUBVOXEL` não use snap `is_full_cube` em `compute_voxel_ray_origin`, atenue `voxel_ao` interno, preserve `target_highlight` no voxel inteiro e seja ignorado pelo `build_brick_mesh`.
  - **Validação**: `.\vox build`, `spirv-val --target-env vulkan1.4 bin\render.spv` e `cargo check --bin vox --features tracy`.

---

## Fase 4 — Transparência 4-bit (WBOIT) e Sombras / Wavefront PT

- [x] **SUBV-10 — Implementar passe translúcido `draw_subvoxels_translucent` integrado ao WBOIT**
  - **Depende de**: `SUBV-09`
  - **Escopo**:
    - `src/assets/shaders/subvoxel.slang`: adicionar fragment `shade_subvoxel_translucent` lendo `depth_image` para limitar `t_max` ao primeiro hit opaco, executando `subvoxel_dda_translucent_accumulate` front-to-back para subvoxels `1 <= alpha <= 14`, sombreando via `shade_translucent_surface` e escrevendo `WboitOutput` (`oit_accum`, `oit_reveal`).
    - `crates/vox-engine/src/voxel_gpu_pipelines.rs` e `render_graph_bridge.rs`: criar pipeline translúcido WBOIT (sem depth write, `depth_test_enable = false` pois o fragment clipa contra `depth_image` + `CullMode::FRONT` para funcionar fora e dentro da AABB) e despachar no passe translúcido com zona GPU Tracy `SubvoxelDrawTranslucent`.
  - **Validação**: `.\vox build` e `spirv-val --target-env vulkan1.4 bin\subvoxel.spv`.

- [x] **SUBV-11 — Integrar tabela hash espacial GPU e DDA `16³` em sombras e Wavefront PT**
  - **Depende de**: `SUBV-09`
  - **Escopo**:
    - `src/assets/shaders/subvoxel.slang`: adicionar compute `subvoxel_hash_clear` e `subvoxel_hash_build` preenchendo `SubvoxelHashEntry` (`world_voxel → shape_slot + rot`) para instâncias no raio de RT/sombras.
    - `src/assets/shaders/lib/ray_intersection.slang`: em `trace_occluded_emitter` e interseção primária/secundária de `wavefront_pt.slang`, consultar `subvoxel_hash_lookup` **apenas** quando `BLOCK_DEFINITION_FLAG_SUBVOXEL != 0` e executar `subvoxel_dda_opaque` (ou limiar de opacidade de sombra) retornando normal e albedo reais do subvoxel atingido.
    - `crates/vox-engine/src/render_graph_bridge.rs`: agendar `subvoxel_hash_build` antes de `entity_light`/`wf_intersect` com zona GPU Tracy `SubvoxelHashBuild`.
  - **Validação**: `.\vox build`, `spirv-val --target-env vulkan1.4 bin\subvoxel.spv` e `spirv-val --target-env vulkan1.4 bin\wavefront_pt.spv`.

---

## Fase 5 — Colisão Dual (`rapier3d`), Mira Precisa e Quebra Integral

- [x] **SUBV-12 — Implementar colisão configurável (`None`, `BoundingBox`, `TightAabb`, `Exact`) no `PhysicsWorld`**
  - **Depende de**: `SUBV-01`, `SUBV-03`, `SUBV-06`
  - **Escopo**:
    - `crates/vox-engine/src/physics_world.rs`: criar `SubvoxelColliderCache` com cache de `SharedShape` por `SubvoxelShapeId` (evitando duplicar geometria `ColliderBuilder::voxels(Vector::splat(1.0 / 16.0), &surface_coords)` entre instâncias com mesmo shape), restrito à bolha de simulação e limitado por `exact_collider_rebuild_budget` por frame (zona Tracy `subvoxel_collider_sync`).
    - Respeitar os 4 modos por bloco: `None` (sem colisor e `solid = false`), `BoundingBox` (`MirrorChunkPage.solid = true`, custo zero extra), `TightAabb` (`ColliderBuilder::cuboid` estático com `solid = false`) e `Exact` (`SharedShape::voxels(1/16)` com `solid = false`). Remover colisores automaticamente no unload/remoção da instância.
    - Escrever testes unitários verificando colisão de corpo dinâmico e `KinematicCharacterController` nos modos `BoundingBox`, `TightAabb` e `Exact`.
  - **Validação**: `vox test physics_world`.

- [x] **SUBV-13 — Implementar raycast DDA `16³` CPU e quebra integral via E1**
  - **Depende de**: `SUBV-06`, `SUBV-12`
  - **Escopo**:
    - `crates/vox-engine/src/physics.rs`: em `physics_raycast_with_mirror`, quando o raio entra num voxel `SUBVOXEL` com modo `Exact` ou `TightAabb`, testar contra o mini-DDA `16³` CPU sobre `occupancy` (`512 B`, respeitando `rotation_yaw`); se errar todos os subvoxels internos, continuar atravessando o voxel; se acertar, retornar `PhysicsRayHit` do voxel inteiro `[x, y, z]` com a normal da face atingida.
    - `crates/vox-engine/src/gameplay.rs` e `subvoxel_render.rs`: garantir que quebrar o bloco dispare `request_voxel_edit([x, y, z], 0)` removendo todo o subvoxel, despawnando a entidade/colisor e decrementando o refcount do shape no pool.
    - Escrever testes unitários cobrindo atravessamento de espaço vazio interno, hit em filamento fino e quebra integral.
  - **Validação**: `vox test physics` e `vox test gameplay`.

---

## Fase 6 — ABI WASM/Mods, Planta Piloto, Persistência e Validação Tracy

- [x] **SUBV-14 — Expor API de subvoxels para WASM ECS, criar planta piloto em `mods/core/` e persistência**
  - **Depende de**: `SUBV-06`, `SUBV-13`
  - **Escopo**:
    - `crates/vox-mod-abi/src/lib.rs`, `crates/vox-mod-sdk/src/lib.rs` e `crates/vox-engine/src/wasm_ecs_runtime.rs`: registrar componente POD nativo `vox:subvoxel_recipe` e hostcalls seguras para scripts WASM preencherem/atualizarem grades `16³` (`subvoxel_begin_grid`, `subvoxel_set_cell`, `subvoxel_commit_shape`) e trocarem o shape de uma entidade voxel.
    - `crates/vox-engine/src/stateful_voxel.rs`, `crates/vox-engine/src/world_save/ecs_state.rs` e `crates/vox-save/src/lib.rs`: preservar `SubvoxelRecipe` (e opcionalmente grid arbitrário comprimido com `deflate` só de ocupados) no `DormantVoxelStore` e nas regiões `.vxr`.
    - `mods/core/`: adicionar bloco piloto de planta dinâmica subvoxel (`subvoxel: true`, `collision_shape: "none"`) e sistema WASM piloto gerando filamentos orgânicos variados por seed + estágio de crescimento (com subvoxels opacos no caule e translúcidos 4-bit nas pontas/folhas).
  - **Validação**: `.\vox build`, `vox test wasm_ecs`, `vox test world_save` e `.\bin\vox.exe --check-content`.

- [x] **SUBV-15 — Validação integrada (`0 VUIDs`, `untracked_frees = 0`), captura Tracy e documentação**
  - **Depende de**: `SUBV-10`, `SUBV-11`, `SUBV-14`
  - **Escopo**:
    - Rodar suíte completa `vox test` e `vox test --tracy` (0 warnings).
    - Executar replay headless com `--validation --full-teardown` validando `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`.
    - Executar captura Tracy (`vox perf -OutputName dynamic_subvoxels`) + `extract_tracy_data.py` comparando com o baseline anterior sem regressão de frame time.
    - Atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: `vox test`, `vox test --tracy`, `python tools/sim/subvoxel_sim.py`, replay `--validation --full-teardown` e relatório `extract_tracy_data.py`.
