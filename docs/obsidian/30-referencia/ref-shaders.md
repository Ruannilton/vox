---
id: REF-SHADERS
titulo: "Referência: shaders Slang (bindings, structs, entry points)"
tipo: referencia
ultima_atualizacao: 2026-11-29
---

# Referência: shaders Slang

Este é o documento de referência dos shaders do motor. Se você veio de pipelines clássicas vertex + fragment, prepare-se para uma mudança de paradigma — então vamos começar por ela, antes de qualquer tabela.

## Abertura: o que é um shader compute, um mesh shader, um fragment

No pipeline clássico que você provavelmente conhece, a GPU recebe **vértices prontos** (de um vertex buffer), transforma cada um num vertex shader, e pinta o resultado rasterizado num fragment shader. Este motor quase não usa esse caminho. Três tipos de shader aparecem aqui, e vale entender cada um com uma frase:

- **Compute shader** — um programa que roda na GPU sem desenhar nada: um grid de *threads* que lê e escreve buffers arbitrários. É a "CPU paralela dentro da GPU". Neste motor o compute gera terreno (`generate_voxels`), comprime chunks (`pack_chunk`), aplica edições (`apply_voxel_edits`) e monta a lista do que será desenhado (`build_work_queue`). Uma thread de compute aparece como `tid`; threads se agrupam em *workgroups* (ou *thread groups*), que podem dividir memória rápida compartilhada (`groupshared`).
- **Mesh shader** — o estágio que **fabrica** vértices e triângulos em vez de consumi-los. O mesh shader aqui (`build_brick_mesh`) recebe um único índice ("monte a subdivisão tal, da parte tal, do brick tal") e escreve, thread a thread, os vértices e triângulos daquela fatia de brick. Não existe vertex buffer de terreno na VRAM — a malha nasce por frame, on-the-fly.
- **Fragment shader** — este sim é o clássico: um programa por pixel rasterizado, que decide a cor. Aqui é o `shade_voxel`.

O fio condutor de todos os arquivos desta referência: **a geometria não é armazenada, é derivada de dicionários** (`BlockDefinition`, `MeshTemplate`). Se ainda não leu por que, [[sistema-renderizacao]] conta a história completa; [[sistema-streaming-mundo]] conta como os chunks chegam à GPU comprimidos.

## Os arquivos e o caminho de um voxel

Os shaders vivem em `src/assets/shaders/`:

- `common.slang` — a fonte única de verdade de constantes, layouts e helpers, importado por todos os outros;
- `voxel.slang` — worldgen + pack (geração e compressão de chunks);
- `render.slang` — fila de trabalho full (P1/P2), mesh e fragment (`depth_prepass`, `shade_voxel`);
- `lod.slang` — geração e rasterização coarse LOD 8³ (P1/P2);
- `heavy.slang` — fila e meshlets de templates heavy (P1/P2);
- `hiz.slang` — construção da pirâmide Hi-Z `R32_SFLOAT` (`hiz_build_mip0`, `hiz_downsample`);
- `entity_light.slang` — coleta GPU-driven (`chunk_emitter_masks` + `dynamic_entity_lights`), World-Space Light Grid 3D (`64×32×64` × `8³ u`) + `light_id_table`, ReSTIR DI (`light_direct_initial_temporal`, `light_direct_spatial`, `light_direct_atrous_1..3`) e fallback Top-K (VS-31);
- `lighting.slang` — visibilidade `trace_occluded_emitter` (`TRANSPARENT`/`CAST_SHADOWS`/`ignore_emitter_voxel`), perfis `Point`/`Spot`/`Directional`/`Aura` e `shade_surface`;
- `rt.slang` — path tracing da GI em compute (`rt_trace` com NEE na Light Grid, `rt_accumulate`, `rt_denoise`) e `composite_image`;
- `edit.slang` — aplicação de edições do jogador (E1);
- `lib/FastNoiseLite.slang` — biblioteca de ruído da worldgen.

A compilação é Slang → `bin/*.spv` via `run.bat`. Do lado Odin, os contratos são espelhados byte a byte: structs e asserts em [[ref-voxel-types]], buffers, descriptor set e pipelines em [[ref-voxel-gpu]].

Contexto para a leitura: [[visao-geral]], [[sistema-renderizacao]], [[sistema-streaming-mundo]], [[sistema-edicao-eventos]].

---

## `common.slang` — constantes e layouts

### Constantes numéricas

Tudo o que Odin e Slang precisam concordar numericamente nasce aqui. A tabela abaixo é a referência completa:

| Símbolo | Valor | Papel |
| --- | --- | --- |
| `CHUNK_SIZE` | 32 | Chunk cúbico; voxel = 1 unidade³ (regra 1). |
| `CHUNK_VOXEL_COUNT` | 32.768 | Voxels por chunk. |
| `BRICK_SIZE` | (4, 2, 4) | Brick de 32 voxels. |
| `VOXELS_PER_BRICK` | 32 | |
| `BRICKS_PER_CHUNK_AXIS` | (8, 16, 8) | |
| `BRICKS_PER_CHUNK` | 1024 | |
| `BRICKS_PER_COARSE_CELL` | (2, 4, 2) | 16 bricks por coarse cell. |
| `COARSE_CELLS_PER_CHUNK` | 64 | Células 4×4×4. |
| `COARSE_WORDS_PER_CHUNK` | 2 | |
| `SUBDIVISION_WORDS_PER_CHUNK` | 64 | 2 bits de subdivisão por brick (caminho B). |
| `OCCUPANCY_WORDS_PER_CHUNK` | 2114 | Layout do pool por slot: `[0..1024)` ocupação por brick, `[1024..1026)` coarse cells, `[1026..1090)` subdivisão (`SUBDIVISION_WORD_BASE`), `[1090..2114)` solidez (`SOLID_WORD_BASE`). |
| `MATERIAL_PLANE_COUNT_MAXIMUM` | 8 | Planos de bits de paleta. |
| `MATERIAL_WORDS_PER_CHUNK` | 8192 | 8 × 1024. |
| `PALETTE_SIZE_MAXIMUM` | 256 | Slot 0 é sempre AR (regra 2 / invariante B3). |
| `BLOCK_PRESENCE_WORDS` / `PACK_THREADS` / `PRESENCE_WORDS_PER_THREAD` | 2048 / 128 / 16 | Cobertura de presença de blocos no pack. |
| `SPECIAL_RECORDS_PER_CHUNK` | 256 | Escape para paleta cheia. |
| `CHUNK_FLAG_EMPTY` / `CHUNK_FLAG_PALETTE_OVERFLOW` | 1 / 2 | Flags do header; chunk com overflow é somente-leitura (regra 6). |
| `MESH_VERTEX_MAXIMUM` / `MESH_TRIANGLE_MAXIMUM` | 256 / 192 | Orçamento mesh shader por subdivisão (regra 5). |
| `MAX_TEMPLATE_VERTICES` / `MAX_TEMPLATE_TRIANGLES` | 32 / 24 | Pior caso por voxel; ×4 (subdivisão máx) = 256/192. |
| `TEMPLATE_FLAG_HAS_FLUSH_FACES` | 1 | Template com faces flush que participam do face-culling. |
| `CULL_FACE_NEVER` | 7 | Triângulo nunca cullado (interior/diagonal). |
| `BLOCK_DEFINITION_FLAG_TRANSPARENT` | 1 | Cutout alpha no fragment (VS-14). |
| `BLOCK_DEFINITION_FLAG_NON_SOLID` | 2 | Ocupado mas não sólido (planta). |
| `NO_TEMPLATE_UV_OFFSET` | 0xFFFFFFFF | Template sem pool de UVs → triplanar (VS-11). |
| `NEIGHBOR_SLOT_INVALID` | 0xFFFFFFFF | Vizinho sem slot publicado. |
| `WORK_QUEUE_STATE_WORDS` | 8 | Header da fila por frame. |
| `WORK_QUEUE_APPEND_COUNT_WORD` / `_OVERFLOW_WORD` / `_INDIRECT_X_WORD` | 0 / 1 / 2 | |
| `MAX_EDITS_PER_FLUSH` / `MAX_EDIT_JOBS_PER_FLUSH` / `MAX_EDITS_PER_CHUNK_PER_FLUSH` | 4096 / 256 / 1024 | |
| `EDIT_HASH_CAPACITY` / `_EMPTY` / `_TOMBSTONE` | 512 / 0xFFFFFFFF / 0xFFFFFFFE | Load factor ≤ 0,5. |
| `EDIT_REFCLAIMED` | 0x80000000 | Refcount reivindicado em fluxo (anti-ABA da alocação). |
| `EDIT_SLOT_NOOP` / `EDIT_SLOT_REJECTED` / `EDIT_COUNTED_FLAG` | 0xFFFFFFFF / 0xFFFFFFFE / 0x80000000 | Sentinelas de `shared_edit_new_slot`. |
| `EDIT_RESULT_*` | 0–3 | Códigos de resultado lidos pela CPU 2 frames depois. |
| `HIZ_MAX_MIP_LEVELS` | 16 | Máximo de mips suportados pela pirâmide Hi-Z (VS-30). |
| `HIZ_REJECTED_STATE_WORDS` | 8 | Header por slot nos buffers `hiz_rejected_*` (word 5 = `phase1_count`). |
| `HIZ_FLAG_VALID` / `HIZ_FLAG_USE_MINMAX_SAMPLER` | 1 / 2 | Bits de `HiZGlobals.hiz_dims.w`. |
| `HIZ_REJECTED_INDIRECT_X_WORD` / `HIZ_P2_INDIRECT_X_WORD` | 2 / 5 | Palavras de dispatch/draw indireto dos rejeitados e da Fase 2. |

### Structs (std430, espelhadas em Odin — [[ref-voxel-types]])

Cada struct abaixo existe duas vezes — em Slang e em Odin — e os `#assert`s de tamanho/offset garantem que as duas cópias não se desalinhem:

| Struct | Layout / asserts Odin | Campos |
| --- | --- | --- |
| `ChunkGenerationJob` | 32 B (`#assert` 32) | `chunk_world_origin` int3 @0, `storage_slot_index` u32 @12, `mirror_ring_slot` i32 @16, padding[3] @20. |
| `ChunkHeader` | 2064 B | `palette_size`, `plane_count`, `special_voxel_count`, `flags` + `palette[256]` + `refcount[256]`. |
| `SpecialVoxelRecord` | 12 B | `voxel_index`, `shape_and_orientation`, `block_identifier`. |
| `BlockDefinition` | 80 B | `mesh_template_index` @0, `pbr_texture_index` @4, `flags` @8, `albedo_faces[6]` @12 (ordem `FACE_NORMALS`, camada por face VS-21), `rotation` @36, padding @40–44, `emission_color` float3 @48 (alinhado a 16), `base_roughness` @60, `base_metallic` @64, padding @68–76. |
| `MeshTemplate` | 32 B | `vertex_offset`, `vertex_count` (≤32), `triangle_offset`, `triangle_count`, `worst_case_tris`, `flags` (bit 0 = flush faces), `uv_offset` (VS-11; `NO_TEMPLATE_UV_OFFSET` = sem pool), padding. |
| `PushConstants` | 92 B (ver abaixo) | |
| `VisibleChunk` | 48 B | `chunk_world_origin` int3, `storage_slot_index`, `neighbor_slots[6]` (ordem `FACE_NORMALS`), padding[2]. |
| `EditChunkJob` | 16 B | `storage_slot_index`, `first_edit`, `edit_count` (≤1024), padding. |
| `MeshVertex` | saída do mesh shader | `clip_position` (SV_Position), `world_position` (normais por derivadas), `block_id`, `uv` (TEXCOORD0; `(-1,-1)` = sentinela triplanar). 10 componentes, distante do limite de `maxMeshOutputComponents`. |
| `TargetHighlight` (binding 21) | 16 B, UBO | `target_voxel` int3 + `target_valid` (VS-20). |
| `RtGlobals` (`rt.slang`, set 1 binding 7) | 128 B (`#assert` 128; `albedo_mip_level` @112) | `previous_view_projection_matrix` @0 (64 B), `viewport_and_flags` @64, `gi_parameters` @80, `previous_camera_position` @96, `albedo_mip_level` uint @112 (último nível de mip do albedo: `albedo_mip_levels - 1` ou `0`, VS-29), `padding_0..2` @116..124. |
| `HiZGlobals` (set 2 binding 3) | 128 B (`#assert` 128 em `voxel_hiz.odin`) | `prev_view_projection` @0 (64 B), `hiz_dims` (`w, h, mips, flags`) @64, `full_dims` (`w, h, 0, 0`) @80, `reserved[2]` @96 (VS-30). |

### Push constants — `PushConstants`, 92 B

Push constants são os poucos bytes que a CPU grava direto no command buffer a cada draw/dispatch — o caminho mais rápido de passar parâmetros por frame, sem buffer. Os 92 bytes deste motor se dividem assim:

| Campo | Offset (B) | Tamanho | Uso |
| --- | --- | --- | --- |
| `view_projection_matrix` (column_major float4x4) | 0 | 64 | Frustum (VS-06) e transformação de vértices; mesma matriz nos dois caminhos. |
| `camera_position` (float3) | 64 | 12 | Face-visível por voxel e correção de sinal da normal. |
| `visible_chunk_offset` | 76 | 4 | Índice-base do ring de visíveis do frame em voo. |
| `batch_job_offset` | 80 | 4 | Índice-base do lote de jobs de geração/edição. |
| `edit_job_offset` | 84 | 4 | Índice-base dos `EditChunkJob`. |
| `visible_chunk_capacity` | 88 | 4 | Capacidade do frame (VS-08, REQ-CFG-06); usado para derivar o slot do ring da fila. |

Assert Odin: `#assert(size_of(VoxelPushConstants) == 92)` em `src/engine/voxel_types.odin:210`.

### Bindings 0–21 (set 0; escritos em `voxel_gpu_init`, [[ref-voxel-gpu]])

Os bindings são as "tomadas" do descriptor set: cada número liga um buffer da VRAM a um nome no shader. Esta tabela é o mapa completo do set 0 — quem escreve em cada buffer e quem lê:

| B | Buffer (recurso) | Tipo | Quem escreve → quem lê |
| --- | --- | --- | --- |
| 0 | `scratch_dense` | RW u32 | `generate_voxels` → `pack_chunk` (grid denso x-contíguo, regra 7). |
| 1 | `generation_jobs` (host-mapped) | RO `ChunkGenerationJob` | CPU → `generate_voxels`, `pack_chunk`. |
| 2 | `occupancy_pool` | RW u32 | `pack_chunk`/`edit` → `build_work_queue`, `build_brick_mesh` (ocupação/coarse/subdivisão/solidez). |
| 3 | `material_plane_pool` | RW u32 | `pack_chunk`/`edit` → `build_brick_mesh` (decode de paleta). |
| 4 | `chunk_headers` | RW `ChunkHeader` | `pack_chunk`/`edit` → mesh, edits, debug readback. |
| 5 | `special_voxel_records` | RW `SpecialVoxelRecord` | `pack_chunk` (paleta cheia) → consumidores de especiais. |
| 6 | `visible_chunks` (host-mapped) | RO `VisibleChunk` | CPU (frame) → `build_work_queue`, `build_brick_mesh`. |
| 7 | `block_registry` | RO `BlockDefinition` | CPU (init, assets/fallback) → `pack_chunk`, `edit`, mesh, fragment. |
| 8 | `albedo_palette_image` + sampler | `Sampler2DArray` | CPU (upload) → `shade_voxel` (UV/triplanar). |
| 9 | `pbr_dummy_image` + sampler | `Sampler2DArray` | CPU → placeholder PBR (ADR-B7, dummy nesta fatia). |
| 10 | `mesh_templates` | RO `MeshTemplate` | CPU → `pack_chunk`, `edit`, mesh. |
| 11 | `template_vertices` | RO float4 | CPU → mesh (posições locais, stride 16 B). |
| 12 | `template_triangles` | RO u32 packed | CPU → mesh (índices 3×8 bits + face 3 bits). |
| 13 | `edit_jobs` (host-mapped) | RO `EditChunkJob` | CPU → `apply_voxel_edits`. |
| 14 | `voxel_edits` (host-mapped) | RO u32 packed | CPU → `apply_voxel_edits`. |
| 15 | `edit_results` (host-mapped) | RW u32 | `apply_voxel_edits` → CPU (ring, lida 2 frames depois). |
| 16 | `mirror_export_ring` (host-mapped) | RW u16 | `generate_voxels` → CPU/mirror. 1 claim = 1 slot; só o handler de conclusão libera (regra 4). |
| 17 | `work_queue` | RW u32 | `build`/`finalize_work_queue` → `build_brick_mesh` (dispatch indireto). |
| 18 | `chunk_result_flags` (host-mapped) | RW u32 | `pack_chunk` → CPU (pós-timeline do lote, VS-10). |
| 19 | `template_uvs` | RO float2 | CPU → mesh (UVs, stride 8 B; VS-11). |
| 20 | `mirror_heightmap_ring` (host-mapped) | RW u16 | `generate_voxels` → CPU/mirror (mesmo índice de slot do 16, VS-13). |
| 21 | `target_highlight_ubo` (host-mapped, UBO dinâmico) | RO `TargetHighlight` | CPU (1×/frame) → `shade_voxel` (VS-20). |

### Bindings 0–9 (set 2 — Hi-Z Two-Phase, criados em `voxel_hiz.odin`)

| B | Recurso | Tipo | Quem escreve → quem lê |
| --- | --- | --- | --- |
| 0 | `depth_buffer_sampled` | `Sampler2D` | `depth_prepass` → `hiz_build_mip0` (`point_sampler` NEAREST). |
| 1 | `hiz_pyramid_sampled` | `Sampler2D` | `hiz.slang` → `aabb_occluded_by_hiz` (`minmax_sampler` MAX ou fallback `point_sampler`). |
| 2 | `hiz_mips[HIZ_MAX_MIP_LEVELS]` | `RWTexture2D<float>` (`r32f`) | `hiz_build_mip0` / `hiz_downsample` (`hiz_read_mip`/`hiz_write_mip`). |
| 3 | `hiz_globals` (UBO dinâmico) | `ConstantBuffer<HiZGlobals>` | CPU (1×/frame, `voxel_hiz_update_globals`) → builders P1/P2 e `hiz.slang`. |
| 4 | `hiz_rejected_full_chunks` | `RWStructuredBuffer<uint>` | `build_work_queue` (P1) → `build_work_queue_p2_chunks`. |
| 5 | `hiz_rejected_full_bricks` | `RWStructuredBuffer<uint>` | `build_work_queue` (P1) / `finalize` → `build_work_queue_p2_bricks` / `build_brick_mesh` (word 5 = `phase1_count`). |
| 6 | `hiz_rejected_coarse_chunks` | `RWStructuredBuffer<uint>` | `build_coarse_work_queue` (P1) → `build_coarse_work_queue_p2_chunks`. |
| 7 | `hiz_rejected_coarse_regions` | `RWStructuredBuffer<uint>` | `build_coarse_work_queue` (P1) / `finalize` → `build_coarse_work_queue_p2_regions` / `build_coarse_region_mesh`. |
| 8 | `hiz_rejected_heavy_chunks` | `RWStructuredBuffer<uint>` | `build_heavy_queue` (P1) → `build_heavy_queue_p2_chunks`. |
| 9 | `hiz_rejected_heavy_items` | `RWStructuredBuffer<uint>` | `build_heavy_queue` (P1) / `finalize` → `build_heavy_queue_p2_items` / `build_heavy_meshlet`. |

### Bindings 40–41 (set 0) e Set 3 (`0–9`, `voxel_entity_light.odin` / `entity_light.slang` — VS-31)

- **Set 0 binding 40 (`light_emitter_definitions`)**: `StructuredBuffer<LightEmitterDefinition>` (80 B × `LIGHT_EMITTER_CAPACITY`), escrito no init por `voxel_gpu_init`.
- **Set 0 binding 41 (`chunk_emitter_masks`)**: `RWStructuredBuffer<uint>` (33 words × `resident_slots`: `[0..31]` brick bits + `[32]` sumário 32 bits), mantido em `pack_chunk` e `apply_voxel_edits`.
- **Set 3 (`app.entityLightDescriptorSetLayout`)**: `0` `light_state` (`RWStructuredBuffer<uint>`, 16 words × `frames_in_flight` + readback sem stall), `1` `light_instances`, `2` `dynamic_entity_lights`, `3` `light_id_table` (65.536 entradas hash aberto `uint2(stable_id, idx+1)`), `4` `light_grid_headers` (131.072 células), `5` `light_grid_indices` (até 1.048.576 índices), `6..7` `di_reservoirs_a/b` (16 B/px ping-pong), `8` `direct_radiance_image` (`RGBA16F`), `9` `direct_filtered_image` (`RGBA16F`, lida por `shade_surface` no `composite`).

---

## Helpers de `common.slang` — por que cada um existe

Os helpers dividem-se em famílias. Em vez de listar função por função sem contexto, vamos apresentar cada família pela motivação.

### A fila de trabalho e seu ring

- **`work_queue_base_words()`** — base do slot do ring da fila do frame em voo: `(visible_chunk_offset / visible_chunk_capacity) × (WORK_QUEUE_STATE_WORDS + visible_chunk_capacity × BRICKS_PER_CHUNK)`. É uma derivação pura do push constant (VS-08): com um ring de 2 frames, cada frame precisa saber em qual metade do buffer escrever, e essa conta — divisão exata do offset pela capacidade — diz isso sem nenhum estado extra.

### Os três layouts de índice (regra 7)

Aqui está uma pergunta que confunde todo iniciante no código: **por que existem três fórmulas diferentes para converter coordenada em índice?** A resposta: são três consumidores diferentes, com padrões de acesso diferentes, e cada fórmula otimiza o seu.

- `brick_index_from_coordinate` / `brick_coordinate_from_index` — índice de brick: `x + 8(z + 8y)` (linear). O pack varre os bricks em sequência; o acesso linear basta.
- `bit_index_from_local_coordinate` / `local_coordinate_from_bit_index` — bit dentro do brick (4×2×4): `x + 4(z + 4y)`.
- `dense_index_from_coordinate` / `coordinate_from_dense_index` — **scratch GPU x-contíguo**: `x | z<<5 | y<<10`. Usado entre `generate_voxels` e `pack_chunk` e na decodificação de edições. Por x contíguo? O dispatch de geração avança em x dentro do workgroup (threads `8×8×8`); colocar x no bits baixo faz threads vizinhas escreverem em endereços vizinhos — coalescência de memória.
- `mirror_index_from_coordinate` — **mirror y-contíguo**: `y | z<<5 | x<<10`. O consumidor é a CPU do mirror, que lê coluna a coluna em y (o heightmap é por coluna!). O padrão de acesso oposto justifica a ordem oposta — e é por isso que a regra 7 diz para nunca misturar os dois.
- `coarse_cell_index_from_brick_coordinate` — brick → célula 4×4×4.

### Ocupação vs. solidez

A distinção que organiza tudo aqui: **ocupado** responde "há algum bloco neste voxel?" (1 bit por brick no pool); **sólido** responde "este bloco bloqueia passagem e esconde faces vizinhas?". Uma planta ocupa mas não é sólida. Por manter duas words separadas por brick? Porque os dois consumidores são diferentes: o culling de vazio só precisa de ocupação; o culling de oclusão e a máscara de faces precisam de solidez — e misturá-las numa word só obrigaria todo leitor a decodificar o que não quer.

- `read_brick_occupancy` e `read_brick_solidity` leem o pool com clamp de coordenada fora do chunk (retornam 0); `is_voxel_solid_local` testa o bit de solidez no brick local.
- **`resolve_brick_slot` / `read_brick_solidity_b2` (redirecionamento B2)** — resolve (slot, coord local) de um brick vizinho entre chunks a partir de `neighbor_slots[6]`; falso se o vizinho não tem slot. `read_brick_solidity_b2` retorna 0 nesse caso. Anti-ABA de vizinho é coord+geração no host (regra 3). Por que existe: faces na fronteira de um chunk dependem do vizinho, e o vizinho mora num slot diferente — estas funções são a ponte.
- **`brick_voxels_all_solid`** — word de solidez == 0xFFFFFFFF.
- **`is_brick_occluded`** — um brick só é ocultado se ocupação cheia (0xFFFFFFFF), todos os voxels sólidos **e** os 6 bricks vizinhos (via B2) também cheios e sólidos; vizinho sem slot → não ocultado (conservador). Por tão restritivo? Porque o teste barato só é correto no caso totalmente fechado; qualquer parcialidade exigiria ler voxel a voxel, mais caro que desenhar.
- **`block_is_solid(block_id)`** — id 0 (AR) nunca é sólido; `NON_SOLID` (planta) também não. Solidez é propriedade do tipo de bloco.
- **`is_voxel_solid(slot, coord, neighbor_slots)`** — solidez pré-calculada por bit (sem decodificar paleta): redireciona coordenadas fora do chunk ao vizinho (B2 em nível de voxel); sem vizinho → não sólido.
- **`compute_visible_face_mask`** — para cada face cujo vizinho **não** é sólido, testa se a câmera está do lado da face (plano no eixo dominante); máscara bit por face (`1<<face_index`). É a "culling por tag": o mesh shader decide quais faces emitir, em vez de confiar no winding — porque plantas, cantos e rotação yaw quebrariam qualquer regra de winding (história em [[sistema-renderizacao]]).

### Frustum — a matriz única

- **`frustum_planes_from_vp`** — Gribb-Hartmann sobre a **mesma** VP que transforma vértices (o frustum testado é o renderizado, REQ-CULL-01). Convenção Vulkan (z_ndc ∈ [0,1]), ordem left/right/bottom/top/near/far, planos normalizados. Atenção documentada: `vp[i]` é a **linha** i (indexação HLSL) — sem transposição; a versão que transpunha culpava geometria visível.
- **`aabb_outside_frustum`** — p-vertex clássico (REQ-CULL-04): só culla se o AABB está inteiramente fora de um único plano; AABBs que intersectam nunca são culados. Por conservador? Falso negativo custa um frame; falso positivo deixa um buraco no mundo.
- **`aabb_occluded_by_hiz`** (`common.slang`, VS-30) — projeta os 8 cantos do AABB pela matriz VP informada (`prev_view_projection` na Fase 1, `view_projection_matrix` na Fase 2); retorna `false` (não ocluído) se qualquer canto tiver `clip.w <= 0 || clip.z <= 0` ou se a pirâmide ainda não for válida. Calcula UV clampado em `[0,1]²`, `minimum_depth`, escolhe o mip por `ceil(log2(max(rect_w, rect_h)))` (incrementando `+1` se o footprint exceder 2×2 texels) e lê `hiz_maximum_depth` via `SampleLevel` com sampler `MAX` (ou 4× `Load` quando `!HIZ_FLAG_USE_MINMAX_SAMPLER`). Retorna `minimum_depth > hiz_maximum_depth`.
- **`hiz_read_mip` / `hiz_write_mip`** (`common.slang`) — helpers de leitura/escrita indexada em `hiz_mips[0..15]` via `switch`.

### O item de trabalho

- **`pack_work_item` / decode (VS-09, REQ-WID-01)** — item de 32 bits: `visible_index(16) | brick_index(10) | part(2) | subdivision(2)`; decodificado no início do mesh shader. Por um u32 empacotado em vez de uma struct legível? A fila é lida e escrita milhares de vezes por frame; o item inteiro num registrador é a diferença entre um scan rápido e um gargalo (detalhes em [[sistema-renderizacao]]).

### Rotação yaw e culling de faces

- **`rotate_vertex_yaw`** — rotação yaw por quadrantes (r=1: `(x,z) → (z, 1−x)`); `ROTATED_FACE[24]` mapeia face cullada pela mesma rotação.
- **`triangle_survives_culling`** — face do triângulo nos 3 bits altos; `CULL_FACE_NEVER` sempre passa; senão aplica `ROTATED_FACE[rotation*6 + face]` contra a máscara de faces visíveis.

### Decodificação de paleta

- **`read_block_identifier` / `read_palette_index_at`** — decodificam o índice de paleta varrendo `plane_count` planos de bits (bit do brick em cada plano) e indexam `header.palette[]` com clamp em `palette_size` (clamp defensivo; AR=0 fora do alcance).

### Amostragem

- **`AlbedoGradients` / `compute_albedo_gradients` (`render.slang`)** — struct (`uv_ddx`, `uv_ddy`, `world_pos_ddx`, `world_pos_ddy`) calculada por `ddx`/`ddy` de `input.uv` e `input.world_position` no topo de `shade_voxel` e `depth_prepass`, em fluxo uniforme e **antes** de `lod_transition_discard` e de qualquer branch (VS-29, REQ-MIP-08).
- **`face_normal_from_derivatives` (`render.slang`)** — calcula `normalize(cross(world_pos_ddx, world_pos_ddy))` a partir dos gradientes já avaliados no topo e corrige o sinal com `faceforward` pela câmera.
- **`fetch_albedo` e `sample_triplanar_albedo` (`render.slang`)** — recebem `AlbedoGradients` e executam `block_albedo_textures.SampleGrad(...)` (1 chamada UV com `uv_ddx`/`uv_ddy` em `fetch_albedo` e 3 projeções `zy/xz/xy` com `world_pos_ddx`/`world_pos_ddy` em `sample_triplanar_albedo`); **nenhum `Sample` implícito permanece em `render.slang`**.

---

## `voxel.slang` — worldgen e pack

### `generate_voxels` — compute, `numthreads(8,8,8)`

A história deste shader é a de um voxel nascendo. Cada grupo do grid cobre uma fatia 8×8×8×4 — quatro chunks empilhados em z por dispatch — e cada thread é responsável por **exatamente um voxel**: `chunk_in_batch = tid.z / 32`, `local_z = tid.z % 32`, e a coordenada local da thread é `(tid.x, tid.y, local_z)`.

**Groupshared:** `heights_gs[8][8]` (128 B/workgroup). Por groupshared para a altura? Todas as 8 threads de uma coluna (x,z) calculariam o mesmo ruído de terreno — 8× trabalho repetido. Em vez disso, as threads com `local_id.y == 0` (64 por workgroup) calculam a altura uma única vez, e depois do barrier todas as outras leem de graça (VS-13, equivalência bit a bit com o caminho antigo).

As fases, na ordem em que uma thread as executa:

1. **Ruído de terreno:** OpenSimplex2 2D (freq 0.02, ×10) + Perlin (freq 0.07, ×5) → `height = 32 + h1 + h2`. O estado do FastNoiseLite é criado uma vez por coluna e reusado (detalhes na seção da lib, abaixo).
2. **Export do heightmap** no ring 20 (topo **sólido** local, `0xFFFF` = coluna vazia — planta não conta, VS-14) — a ponte com o mirror na CPU.
3. **Classificação do voxel:** acima da altura → planta (id 4) se `y == height+1` e `plant_spawns(x,z)`, senão AR; `y < height−8` → pedra (3); `y < height` → terra (2); `y == height` → grama (1).
4. **Escrita:** no scratch denso (binding 0, índice x-contíguo) e no ring do mirror (binding 16, índice y-contíguo) quando `mirror_ring_slot >= 0`.

**Invariante importante:** `plant_spawns` é wang hash pura de (x,z) mundial — a fronteira entre chunks nasce igual dos dois lados (nada de planta cortada ao meio na borda); probabilidade 10%.

### `pack_chunk` — compute, `numthreads(128,1,1)`, 1 workgroup por chunk

Se `generate_voxels` escreve voxels soltos num grid denso, `pack_chunk` é a prensa: transforma os 32.768 voxels crus num chunk comprimido (bitmask + paleta + planos). Um único workgroup de 128 threads faz tudo — daí a quantidade de `groupshared`, que funciona como a bancada de trabalho do workgroup:

Groupshared: `shared_block_presence[2048]`, `shared_presence_prefix[2048]`, `shared_block_partials[128]`, `shared_palette_blocks[256]`, `shared_palette_size`, `shared_refcount[256]`.

O trabalho se divide em nove fases, todas com `GroupMemoryBarrierWithGroupSync` entre elas — cada fase só começa quando a anterior terminou para o workgroup inteiro:

1. **Init** — zera presença/refcounts/partials, zera coarse+subdivisão no pool.
2. **Passagem por brick (8 steps)** — cada thread processa 8 bricks: monta word de ocupação e word de **solidez** (bit ligado se o bloco não é `NON_SOLID`; planta ocupa mas não é sólida), marca presença global dos blocos, acumula vértices/triângulos por part (8 voxels cada) e decide a **subdivisão**: total > 256v/192t → 1; pior metade também estoura → 2 (regra 5 — garantia por subdivisão, sem culling direcional assumido). Grava occupancy/solidity e o campo de 2 bits de subdivisão.
3. **Coarse cells** — `InterlockedOr` no bit da coarse cell para todo brick ocupado.
4. **Prefixo de presença** — parciais por thread, scan serial pela thread 0, prefixo running por thread (`palette_rank_of_block` = prefixo da word + popcount abaixo do bit). É o que dá a cada bloco seu "rank" na paleta.
5. **Header** — thread 0: `palette_count = min(distintos, 255) + 1` (o +1 é o slot 0 = AR, regra 2), `plane_count = ceil(log2)`, flags `EMPTY`/`PALETTE_OVERFLOW`; escreve header e `chunk_result_flags[slot]` (VS-10).
6. **Paleta** — espalha blocos presentes por rank em `shared_palette_blocks` e copia para o header.
7. **Planos** — zera `plane_count × 1024` words do pool de material.
8. **Codificação voxel a voxel (256 steps)** — rank+1 = índice de paleta; se exceder a paleta, grava `SpecialVoxelRecord` (escape); senão `InterlockedOr` do bit nos planos correspondentes ao índice e refcount++.
9. **Refcount do AR** — `refcount[0] = CHUNK_VOXEL_COUNT − sólidos` e cópia final dos refcounts para o header.

---

## `render.slang` — fila de trabalho, mesh, fragment

### `build_work_queue` — compute, `numthreads(128,1,1)`, 1 grupo por chunk visível

Este é o builder: o filtro em três camadas (vazio → frustum → oclusão) que decide o que entra na pauta do frame. [[sistema-renderizacao]] explica o porquê de cada camada; aqui importa o *como* thread a thread.

**Groupshared:** `shared_item_offsets[1024]`, `shared_surviving_mask[32]` (bitmask por brick evitando duplicar testes entre contagem e escrita), `shared_chunk_item_total`, `shared_chunk_item_base`.

1. **Early-out de chunk** (REQ-CULL-02, teste uniforme): fora do frustum → return; `CHUNK_FLAG_EMPTY` → return. Se Hi-Z ativo (`HIZ_FLAG_VALID`) e `aabb_occluded_by_hiz` (chunk 32³ contra `prev_view_projection`) retornar `true`, grava `visible_index` em `hiz_rejected_full_chunks` e retorna (com fallback conservador na Fase 1 em caso de overflow).
2. **Seleção por brick** (REQ-CULL-03, ordem vazio → frustum → oclusão B2 → Hi-Z): testa cada um dos 8 bricks da thread; bricks rejeitados apenas por Hi-Z vão para `hiz_rejected_full_bricks`; sobreviventes marcam o bit em `shared_surviving_mask` e gravam `1 << subdivisão` em `shared_item_offsets`.
3. **Scan serial** pela thread 0 → offset de cada brick no lote do chunk.
4. **Alocação global:** thread 0 faz `InterlockedAdd` no `APPEND_COUNT` do ring do frame; marca `OVERFLOW` se extrapolar a capacidade.
5. **Emissão:** cada brick sobrevivente emite `parts` itens `pack_work_item(...)` em posições `base + offset + part`, guardadas pela capacidade.

### `finalize_work_queue` e Fase 2 (`build_work_queue_p2_chunks`, `build_work_queue_p2_bricks`, `finalize_work_queue_p2`)

- **`finalize_work_queue`** (`numthreads(1,1,1)`): fecha `phase1_count = min(append_count, max_bricks)` em `WORK_QUEUE_INDIRECT_X_WORD`, salva `phase1_count` em `hiz_rejected_full_bricks[base + 5]` e grava os comandos indiretos de `hiz_rejected_full_chunks` (`x = rejected_chunks`) e `hiz_rejected_full_bricks` (`x = ceil(rejected_bricks / 64)`).
- **`build_work_queue_p2_chunks`** / **`build_work_queue_p2_bricks`**: despachados via `vkCmdDispatchIndirect` após `hiz_build_p1`, retestam os candidatos contra a pirâmide Hi-Z do frame N (`push_constants.view_projection_matrix`) e anexam os desocluídos ao final de `work_queue` após `phase1_count`. `finalize_work_queue_p2` grava `total_count` em `WORK_QUEUE_INDIRECT_X_WORD` (word 2) e `phase2_count` em `HIZ_P2_INDIRECT_X_WORD` (word 5). Os mesmos estágios P1/P2 existem em `lod.slang` (`build_coarse_work_queue_p2_*`) e `heavy.slang` (`build_heavy_queue_p2_*`).

### `build_brick_mesh` — mesh shader, `numthreads(32,1,1)`

Usa a specialization constant `[[vk::constant_id(0)]] const uint MESH_PASS_PHASE = 0u`: na Fase 0 lê `work_queue` a partir do índice `0`; na Fase 1 (`depth_prepass_p2`) soma `phase1_count` ao `SV_GroupID` para processar apenas os itens recém-desocluídos. (Mesmo mecanismo em `build_coarse_region_mesh` e `build_heavy_meshlet`.)

---

## `hiz.slang` — construção da pirâmide Hi-Z (`numthreads(8,8,1)`)

- **`hiz_build_mip0`**: reduz `depth_buffer_sampled` (resolução total em `hiz_globals.full_dims.xy`) para o mip 0 de `hiz_mips[0]` (`hiz_globals.hiz_dims.xy`, `ceil(w/2) × ceil(h/2)`) tomando o `max` conservador (2×2 quando par; até 3×3 quando `source_size.x` ou `source_size.y` é ímpar).
- **`hiz_downsample`**: reduz `source_mip` → `destination_mip` via `hiz_read_mip`/`hiz_write_mip` (índices e dimensões de origem passados em `push_constants`), aplicando a mesma extensão 3×3 em dimensões ímpares. Compilado para `bin/hiz.spv` em `run.bat` e `run_tracy.bat`.

Aqui a malha nasce. Um workgroup recebe um item da fila e deve fabricar os vértices e triângulos de uma fração de brick.

- **Thread mapping:** 32 threads = até 32 voxels do brick; com subdivisão `s`, `voxels_in_group = 32 >> s` e threads excedentes ficam inativas (`active = local_id.x < voxels_in_group`); `voxel_slot = part × voxels_in_group + local_id.x` seleciona o subconjunto do brick. Cada thread ativa cuida de um voxel.
- **Decode do item** (16|10|2|2) → `visible_index`, `brick_idx`, `part`, `subdivision_log2` — o que a fila empacotou, o mesh shader desempacota no primeiro passo.
- **Contagem por thread:** decodifica `block_id` via planos de material; se o template tem triângulos: com `HAS_FLUSH_FACES`, computa `face_mask` (visível pela câmera e com vizinho não-sólido via B2); conta triângulos que sobrevivem ao culling; `t_cnt > 0 → v_cnt = vertex_count`. Por contar antes de emitir? O mesh shader precisa anunciar totais com `SetMeshOutputCounts`, e os offsets de cada thread vêm de um scan sobre essas contagens.
- **Scan serial** (thread 0, 32 entradas) → offsets de vértice/triângulo e totais; `SetMeshOutputCounts(total_v, total_t)`. Limites 256v/192t garantidos pela subdivisão decidida no pack/edit (regra 5).
- **Emissão de vértices:** posição local rotacionada (`rotate_vertex_yaw` por `def.rotation`), + `voxel_min_world`, clip via VP; `uv = template_uvs[uv_offset + i]` ou sentinela `(-1,-1)` (sem pool → triplanar, VS-11).
- **Emissão de triângulos:** índices 3×8 bits + offset do primeiro vértice; reaplica o culling com a `face_mask` compartilhada — o que foi contado no passo de contagem é exatamente o que é emitido.

### `shade_voxel` e `depth_prepass` — fragment

Por fim, o pixel. A história de um fragment:

1. **Gradientes e normal no topo** (`compute_albedo_gradients(input)` e `face_normal_from_derivatives(...)`) — `ddx`/`ddy` de `uv` e `world_position` são calculados em fluxo uniforme **antes** de `lod_transition_discard` e de qualquer branch; a correção de sinal por `faceforward` pela câmera garante normal outward em Vulkan y-down (VS-21, VS-29).
2. **Dither de transição LOD** (`lod_transition_discard`) — Bayer 4×4 (VS-27), idêntico em `shade_voxel` e `depth_prepass`.
3. **Face por eixo dominante** (REQ-TEX-06): maior `|componente|`; empate determinístico Y, X, Z; sinal escolhe ±; seleciona `albedo_faces[face_index]` (camada por face em `FACE_NORMALS`). Por eixo dominante? O mesh shader emite faces alinhadas ao voxel — a normal do triângulo *é* um eixo.
4. **Amostragem `SampleGrad`:** `resolve_albedo` → `fetch_albedo` usa `SampleGrad` por UV (`uv.x >= 0`) ou delega para `sample_triplanar_albedo` (`SampleGrad` em `zy/xz/xy`).
5. **Alpha-test** (REQ-PLT-01): bloco `TRANSPARENT` descarta `albedo.a < 0.5` — cutout opaco, sem blending (`CULL_MODE_NONE` permanece). `depth_prepass` sai cedo para blocos opacos após o `lod_transition_discard`, e aplica o mesmo `resolve_albedo(...).a < 0.5` nos transparentes.
6. **Saída G-buffer MRT** (VS-24): `gbuffer0` (posição mundo + `block_id`), `gbuffer1` (normal + `base_metallic`), `gbuffer2` (albedo RGB + `base_roughness`), combinados no `composite` com iluminação direta, GI e realce do alvo (VS-20).

---

## `rt.slang` — path tracing da GI (compute)

- **`rt_sample_triplanar_albedo(world_position, world_normal, texture_layer, mip_level)`** — projeta nas três faces (`zy`, `xz`, `xy`) usando **`block_albedo_textures.SampleLevel(..., float(rt_globals.albedo_mip_level))`** (3 chamadas `SampleLevel` com o último nível `mip_levels - 1`, ou `0` quando `mipmaps = false` — ADR-T6 D7-B, REQ-MIP-09). Nenhum `Sample` implícito permanece em `rt.slang`, eliminando a capability `ComputeDerivativeGroupQuadsKHR` do `rt.spv`.

---

## `edit.slang` — `apply_voxel_edits` (E1)

Compute, `numthreads(128,1,1)`, 1 grupo por `EditChunkJob` (cada chunk tocado no flush de edições). O desafio deste shader: aplicar até 1024 edições que podem trocar blocos — e portanto a paleta, os refcounts e os planos — **concorrentemente, sem corrida**. Daí o groupshared, que é onde a concorrência é domesticada: cópia da paleta/refcount, hash aberto de 512 buckets (chave → slot), arrays por edição (`new_slot`, `old_index`), dirty bricks e escalares de estado.

**O hash, função a função:**

- `edit_hash_bucket` (multiplicativo, máscara 511); `edit_hash_reserve` (reserva com `InterlockedCompareExchange`, probing linear que ignora tombstones); `edit_hash_tombstone`; `edit_hash_wait_slot` (spin ≤ 4096 até a publicação do slot). Proprietário do bucket aloca via `edit_alloc_slot`: varre slots com refcount 0, marca `EDIT_REFCLAIMED`, limpa o hash do bloco antigo, publica `hash_slot` **antes** de liberar o claim (ordem que evita ABA — um observador nunca vê o slot livre antes de saber a quem ele pertence), sem slot → `EDIT_SLOT_REJECTED`. `edit_claim_slot`/`edit_resolve_slot` resolvem com retries defensivos (contenção patológica → rejeitado).

**Fases do entry point:**

- **Fase 0 — cache do header:** copia paleta/refcount para shared (normalizando slots mortos para 0), zera hash e dirty bricks. Se `PALETTE_OVERFLOW` (regra 6: somente-leitura), rejeita todas as edições com `EDIT_RESULT_REJECTED_OVERFLOW` e sai. Depois publica os slots vivos existentes no hash.
- **Fase 1 — resolve:** por edição (`voxel_index` 15 bits | `new_block` 16 bits): lê índice de paleta antigo pelos planos, NOOP se bloco igual; senão resolve/aloca slot para o bloco novo (flag `EDIT_COUNTED_FLAG` marca refcount já contado).
- **Crescimento de planos:** se `palette_size` exigir mais planos, zera as words novas e atualiza `plane_count`.
- **Fase 2 — aplica:** por edição, flipa bits nos planos (`InterlockedOr/And`), atualiza occupancy e a word de **solidez** via `block_is_solid`, marca brick sujo, ajusta refcounts (novo +1 se não contado, antigo −1), escreve `EDIT_RESULT_APPLIED`.
- **Fechamento:** OR da occupancy → flag `EMPTY`; recompute das coarse cells (64 threads × 16 bricks); cópia dos refcounts de volta ao header (claim interrompido → 0, defensivo); thread 0 atualiza flags/`palette_size`/`plane_count`; **redecisão da subdivisão só dos bricks sujos** (mesma regra 256v/192t do pack), reescrita atômica dos 2 bits.

---

## `lib/FastNoiseLite.slang`

Port Slang da FastNoiseLite (Auburn/FastNoise) — a biblioteca de ruído que a worldgen usa. Funções usadas pelo motor:

- `fnlCreateState(seed = 1337)` — cria o estado com defaults (único construtor válido, por nota do próprio header).
- `fnlGetNoise2D(state, x, y)` — amostra ruído 2D com o estado.
- Campos configurados: `frequency` e `noise_type` (`FNL_NOISE_OPENSIMPLEX2`, `FNL_NOISE_PERLIN`).

**Estado por valor:** `fnlGetNoise2D` recebe `fnl_state` **por valor** — a struct não é modificada pela amostragem; apenas `fnlDomainWarp*` recebe `inout`. Isso permite criar o estado uma vez por coluna (VS-13, REQ-GEN-02) e reusá-lo; `fnlGetNoise3D` e domain warp existem na lib mas não são usados pelo motor hoje.

---

## Espelhamento Odin — onde cada contrato é assertido

Quando você mudar um shader, estas são as âncoras a atualizar junto:

| Contrato | Onde |
| --- | --- |
| Tamanhos/offsets das structs std430 (`ChunkGenerationJob` 32, `ChunkHeader` 2064, `BlockDefinition` 80 com `albedo_faces` @12 e `emission_color` @48, `MeshTemplate` 32, `VisibleChunk` 48, `EditChunkJob` 16, `RtGlobals` 128 com `albedo_mip_level` @112, `HiZGlobals` 128, `VoxelPushConstants` 92) | `#assert`s em `src/engine/voxel_types.odin:318–342` e `src/engine/voxel_hiz.odin:22–25`. |
| Constantes numéricas (`OCCUPANCY_WORDS_PER_CHUNK`, `MATERIAL_WORDS_PER_CHUNK`, `HIZ_*`, etc.) | Redeclaradas em `src/engine/voxel_types.odin` e `src/engine/voxel_hiz.odin`, usadas no dimensionamento em `voxel_gpu.odin` e `config.odin`. |
| Bindings 0–39 (set 0), set 1 (RT/GI) e set 2 (Hi-Z, 0–9) | Writes em `voxel_gpu_init`, `voxel_rt.odin` e `voxel_hiz.odin`; `target_highlight`, `light_globals`, `rt_globals` e `hiz_globals` como `UNIFORM_BUFFER_DYNAMIC`. |
| Orçamento mesh (256v/192t) e validação de templates | `validate_template` / `validate_template_uvs` (`log.assert`) nos uploads de `voxel_gpu.odin`. |
| Invariante AR (`palette[0] == 0`) | Checado no readback de debug (`debug_readback_validate`) e garantido por construção no pack/edit. |
| Layout y-contíguo do mirror (regra 7) | Índice `y|z<<5|x<<10` no shader × `debug_mirror_parity`/`debug_heights_parity` na CPU ([[ref-voxel-gpu]], VS-19). |
| Decode bit a bit do pack | Espelhado em `tools/sim/pack_sim.py` e no readback packed×denso (mesmo scratch GPU, C2). |

---

## Origem (specs e ADRs)

- VS-00 (fundação Vulkan), VS-01 (streaming generate/pack), VS-02 (task/mesh/templates), VS-03 (edição E1), VS-04 (mirror C2), VS-06 (culling/frustum), VS-08 (config/INI), VS-09 (visible index 16 bits), VS-10 (chunks vazios/virtuais), VS-11 (UVs/templates), VS-12 (assets JSON), VS-13 (heightmap/mirror), VS-14 (plantas/alpha-test), VS-20 (gameplay/seleção), VS-21 (texturas/faces), VS-24 (GI/path tracing), VS-27 (LOD coarse/dither), VS-29 (mipmaps/`SampleGrad`/`SampleLevel`), VS-30 (Hi-Z Two-Phase / ADR-HIZ1) — em `docs/obsidian/especificacoes/`.

## Para ir mais fundo

- [[visao-geral]] — o quadro macro: três threads, pipeline de um frame.
- [[sistema-renderizacao]] — a fila de trabalho, o mesh shader e o fragment como sistema (a história por trás das decisões).
- [[sistema-streaming-mundo]] — como os chunks chegam comprimidos às bindings deste documento.
- [[sistema-edicao-eventos]] — o journal E1 que o `edit.slang` aplica.
- [[ref-voxel-types]] — structs e constantes espelhadas com os asserts.
- [[ref-voxel-gpu]] — buffers, descriptor set, pipelines, uploads e debug readback.
