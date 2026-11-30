---
id: REF-VOXEL-GPU
titulo: "Referência: voxel_gpu — repositório de recursos GPU"
tipo: referencia
ultima_atualizacao: 2026-11-29
---

# Referência: `voxel_gpu` — repositório de recursos GPU

Este módulo é o **depósito de recursos GPU** do motor: o lugar onde todos os buffers, imagens, pipelines e o descriptor set da renderização de voxels são criados, carregados e nomeados. Ele não orquestra trabalho (isso é da worker — [[ref-voxel-engine-worker|voxel_engine/worker]], narrativa em [[sistema-streaming-mundo]]) nem desenha (isso é da render — [[ref-voxel-render|voxel_render]], narrativa em [[sistema-renderizacao]]). Ele é o inventário: se existe um handle Vulkan que o pipeline de voxels usa, foi aqui que ele nasceu.

Se você está lendo pela primeira vez, a ordem sugerida é [[visao-geral]] → [[sistema-renderizacao]] → [[sistema-suporte]] → este documento. Os três primeiros explicam *por que* esses recursos existem; aqui é a lista exata do que existe, binding por binding.

Módulo: `src/engine/voxel_gpu.odin` (package `engine`).

---

## Constantes e dados built-in

Antes dos buffers, três capacidades fixas e os quatro arrays de geometria embutida — os dados que alimentam o caminho de fallback (seção mais abaixo):

| Símbolo | Valor | Papel |
| --- | --- | --- |
| `BLOCK_REGISTRY_CAPACITY` | 256 | Capacidade fixa do `block_registry` (256 definições de bloco). |
| `MESH_TEMPLATE_CAPACITY` | 256 | Capacidade fixa do `mesh_templates`. |
| `BUILTIN_CUBE_VERTICES` | `[24][3]f32` | Cubo built-in: 24 vértices (4 por face), UV implícito `[0,1]²` por face (correção VS-21 — a projeção planar da VS-11 deixava U/V constantes nas laterais). |
| `BUILTIN_CUBE_TRIANGLES` | `[12][4]u32` | 12 triângulos do cubo; o 4º componente é o índice de face (0–5, ordem `FACE_NORMALS`) usado na triagem de faces ocultas. Winding outward corrigido na VS-21 (+X e −Z). |
| `BUILTIN_PLANT_VERTICES` | `[8][3]f32` | Planta built-in: 2 quads diagonais em cruz. |
| `BUILTIN_PLANT_TRIANGLES` | `[4][4]u32` | 4 triângulos da planta; índice de face = `CULL_FACE_NEVER` (sempre desenhada, sem culling por face). |

O que é um template de malha e por que a geometria vive como dicionário em vez de malha pronta, você já viu em [[sistema-renderizacao]] — aqui só registramos os dados embutidos que replicam os templates do `assets/blocks.json`.

---

## `VoxelGpu` — a struct central

Uma instância global única, `voxel_gpu: VoxelGpu`, é criada em `voxel_gpu_init` e destruída em `voxel_gpu_destroy`. Pense nela como a ficha de estoque do depósito: um campo por recurso, um binding por buffer. Os tamanhos de todos os buffers derivam do `Config` (lido do `vox.ini` — a narrativa do dimensionamento está em [[sistema-suporte]], espec VS-08).

### Buffers

Estes são os 21 bindings do descriptor set (o que um descriptor set é: a "tomada" Vulkan que conecta buffers e imagens aos shaders; um único set é compartilhado por todos os pipelines, escrito uma vez no init). Para cada buffer abaixo, a pergunta que importa é sempre a mesma: **quem escreve, quem lê, quando**.

| Campo | Binding | Quem escreve / quem lê / quando |
| --- | --- | --- |
| `scratch` | 0 | Grid denso u32 de trabalho (`config.scratch_chunks × 32768`). O compute `generate_voxels` **escreve** a worldgen nele; o compute `pack_chunk` **lê** para compactar. Layout **x-contíguo** (diferente do mirror y-contíguo — regra 7 do AGENTS.md). |
| `generation_jobs` (host-mapped) | 1 | Um `ChunkGenerationJob` por chunk em geração. A **CPU** (worker, ao montar o lote) escreve; a **compute** de geração consome. Host-mapped = mapeado na RAM, escrito por ponteiro direto (`generation_jobs_mapped`). |
| `occupancy_pool` | 2 | Bitmask de ocupação por slot residente (`config.resident_slots × OCCUPANCY_WORDS_PER_CHUNK`). O **pack** escreve; builder e mesh shader leem. `TRANSFER_SRC/DST` — fonte de readback de debug e exportação. |
| `material_plane_pool` | 3 | Planos de bits de paleta por slot (`MATERIAL_WORDS_PER_CHUNK` words). O **pack** escreve a codificação packed; o mesh shader decodifica. |
| `chunk_headers` | 4 | Um `ChunkHeader` por slot (paleta, `plane_count`, flags). O **pack** escreve; todos os estágios seguintes leem. |
| `special_voxel_records` | 5 | Registros de voxels especiais por slot (`SPECIAL_RECORDS_PER_CHUNK`). O **pack** escreve; consumidores de voxels especiais leem. |
| `block_registry` | 6 | 256 `BlockDefinition` (template de mesh, faces de albedo, flags). Preenchido **uma vez no init** (por `upload_asset_registry` ou `upload_block_registry`). `TRANSFER_DST`. |
| `visible_chunks` (host-mapped) | 7 | Lista de chunks visíveis por frame em voo (`NUM_FRAMES_IN_FLIGHT × config.visible_capacity`). A **CPU** monta o frame no publish; o builder da fila de trabalho consome. |
| `mesh_templates` | 10 | 256 `MeshTemplate` (offsets de vértices/triângulos/UVs, `worst_case_tris`, flags). Preenchido **no init**; lido pelo mesh shader todo frame. |
| `template_vertices` | 11 | Pool de vértices dos templates (stride 16 B, `float4` std430). Preenchido **no init**; lido pelo mesh shader. |
| `template_triangles` | 12 | Pool de triângulos packed (`pack_template_triangle`: índices + face). Preenchido **no init**; lido pelo mesh shader. |
| `template_uvs` | 19 | Pool de UVs paralelo a `template_vertices`, indexado por `MeshTemplate.uv_offset` (VS-11). Preenchido **no init**. `TRANSFER_SRC` para o readback de validação (VS-12). |
| `work_queue` | 17 | Fila de trabalho indireta por frame em voo (`NUM_FRAMES_IN_FLIGHT × config.work_queue_slot_words`). O **builder** (compute `build_work_queue`) escreve; o draw mesh indireto consome (`INDIRECT_BUFFER`). Narrativa completa em [[sistema-renderizacao]]. |
| `edit_jobs` (host-mapped) | 13 | `EditChunkJob` por flush (`NUM_FRAMES_IN_FLIGHT × MAX_EDIT_JOBS_PER_FLUSH`). A **CPU** grava no flush da worker; o compute de edição consome. |
| `voxel_edits` (host-mapped) | 14 | Edições voxel a voxel (`MAX_EDITS_PER_FLUSH` por frame). A **CPU** grava no flush; o compute de edição consome. |
| `edit_results` (host-mapped) | 15 | Feedback por edição. O compute de edição escreve; a **CPU lê o resultado 2 frames depois**. `HOST_ACCESS_RANDOM`. |
| `mirror_export_ring` (host-mapped) | 16 | Ring de exportação denso u16 (`config.mirror_ring_slots × 32768`). O compute de geração escreve (a escrita **é** o readback — a ponte GPU→RAM de [[visao-geral]]); a worker lê para atualizar o mirror. 1 claim = 1 slot; só o handler de conclusão libera (regra 4). |
| `mirror_heightmap_ring` (host-mapped) | 20 | Ring paralelo de heightmaps u16 (1.024 por slot, 2 KiB); **mesmo índice de slot** do ring denso (VS-13). Mesmo protocolo de quem escreve/lê acima. |
| `chunk_result_flags` (host-mapped) | 18 | Flags de resultado do pack por slot residente (VS-10). O pack escreve; a **CPU lê após a timeline do lote** (B1). `HOST_ACCESS_RANDOM`. |
| `target_highlight_ubo` (host-mapped) | 21 | UBO dinâmico do realce de alvo (VS-20). `NUM_FRAMES_IN_FLIGHT` slots com stride `target_highlight_alignment` (≥ `minUniformBufferOffsetAlignment`); a CPU grava o alvo a cada frame, e o offset do slot vem do bind por frame. |
| `light_emitter_definitions` | 40 | `LightEmitterDefinition` (80 B × `LIGHT_EMITTER_CAPACITY`, entrada `0` reservada). Preenchido no init (`upload_emitter_definitions`); lido em `entity_light.slang`. |
| `chunk_emitter_masks` | 41 | `RWStructuredBuffer<uint>` (33 words × `resident_slots` — `[0..31]` bits por brick, `[32]` sumário 32 bits). Zerado no init e mantido em `pack_chunk`/`apply_voxel_edits`. |
| `voxel_entity_light` (`src/engine/voxel_entity_light.odin`) | Set 3 (0–9) | Buffers/imagens de iluminação unificada (`light_state`, `light_instances`, `dynamic_entity_lights` ring, `light_id_table`, `light_grid_headers`, `light_grid_indices`, `di_reservoirs_a/b` ping-pong, `direct_radiance`/`direct_filtered` `RGBA16F`), inicializados ao fim de `voxel_gpu_init`, redimensionados em `recreate_swapchain` (`voxel_entity_light_resize`) e destruídos antes de `voxel_gpu_destroy` com `tracing_vram_alloc`/`tracing_vram_free`. `light_pool`/`light_jobs` (27/28) são omitidos (substituídos por `dummy_buffer`) quando `config.legacy_block_light == false`. |
| `dummy_buffer` | — | Buffer de 16 B sem binding — placeholder para writes/binds que precisam de um handle válido (inclusive bindings 27/28 quando `legacy_block_light=false`). |

### Imagens e sampler

| Campo | Binding | Papel |
| --- | --- | --- |
| `albedo_palette_image` (+ allocation/view) | 8 | `Texture2DArray` `R8G8B8A8_UNORM` multi-nível (`mipLevels = albedo_mip_levels`): uma camada por textura de albedo (ordem de definição no JSON) ou as camadas de paleta procedural do fallback (VS-12, VS-29). Uso `SAMPLED \| TRANSFER_DST \| TRANSFER_SRC` (o `SRC` é para o readback de paridade por nível, VS-21/VS-29). Decodificação e geração CPU de mips: [[sistema-suporte]]. |
| `albedo_mip_levels` | — | `u32` retido em `VoxelGpu` com o total de níveis da cadeia carregada (`1` com `mipmaps=false`); alimenta `RtGlobals.albedo_mip_level` (`albedo_mip_levels - 1`) para `SampleLevel` em `rt.slang`. |
| `pbr_dummy_image` (+ allocation/view) | 9 | Textura 1×1 preta (`1` nível) que ocupa o slot PBR do layout — o caminho de amostragem PBR existe sem custo real. |
| `texture_sampler` | 8/9 | Criado por `create_block_texture_sampler(mip_levels)` conforme `[textures]`: `magFilter = NEAREST` sempre, `minFilter`/`mipmapMode` segundo `filter` (`trilinear`, `nearest_mip_linear` ou `nearest`), `maxLod = mip_levels - 1`, `mipLodBias` com clamp em `device_max_sampler_lod_bias`, anisotropia opcional (`samplerAnisotropy`, clamp em `device_max_sampler_anisotropy`, fallback `1` com warning) e `REPEAT` nos 3 eixos. Com `mipmaps = false` (`1` nível, `maxLod = 0`, `NEAREST`, sem anisotropia), reproduz a VS-21. |

### Vulkan "plumbing"

O acervo da struct vai além de buffers: aqui moram os objetos que os shaders e a fila usam diretamente.

| Campo | Papel |
| --- | --- |
| `descriptor_pool` / `descriptor_set` | **Descriptor pool** é a reserva de memória de onde descriptor sets são alocados; aqui o pool tem `maxSets = 1` e existe exatamente **um** descriptor set, compartilhado por todos os pipelines. Um set só precisa porque todo shader do motor lê os mesmos buffers — um único ponto de ligação, escrito uma vez no init (detalhes na seção "Descriptor set" abaixo). |
| `shader_module` | `voxel.spv` — entry points `generate_voxels` e `pack_chunk`. |
| `edit_shader_module` | `edit.spv` — entry point `main`. |
| `render_shader_module` | `render.spv` — entry points compute `build_work_queue`/`finalize_work_queue` e gráficos `build_brick_mesh`/`shade_voxel`. |
| `generation_pipeline` | Compute `generate_voxels` (worldgen no scratch). |
| `packing_pipeline` | Compute `pack_chunk` (scratch denso → occupancy/planos/header). |
| `build_work_queue_pipeline` | Compute `build_work_queue` (monta a fila indireta do frame). |
| `finalize_work_queue_pipeline` | Compute `finalize_work_queue`. |
| `edit_pipeline` | Compute `main` do `edit.spv` (aplica edições). |
| `mesh_pipeline` | Pipeline gráfico mesh/fragment criado por `voxel_render_pipeline_create()` (ver [[ref-voxel-render]]). |
| `compute_command_pool` | Pool da família compute, flags `TRANSIENT | RESET_COMMAND_BUFFER`. |
| `compute_command_buffers` | `[config.batches_in_flight]` (VS-08, REQ-CFG-05). O **índice 0** é reusado como command buffer one-shot de staging/upload/readback no init e nos debugs. |

---

## `voxel_gpu_init` — ordem e por quê

O init é uma sequência deliberada — cada etapa só funciona porque a anterior já criou o que ela usa:

1. **Command pool + buffers** (`config.batches_in_flight`, VS-08) — precisam existir antes de tudo porque os uploads de assets usam `compute_command_buffers[0]`.
2. **Criação de todos os buffers** — tamanhos derivados do `Config` (VS-08); host-mapped onde a CPU escreve/lê diretamente. `target_highlight_alignment` = `max(256, minUniformBufferOffsetAlignment)`.
3. **Upload de assets com fallback built-in** — se `voxel_assets.loaded` (VS-12): `upload_asset_templates` + `upload_asset_registry` + `upload_asset_textures`; senão: `upload_builtin_templates` + `upload_block_registry` + `upload_palette_textures`. Paridade total entre os dois caminhos (seção abaixo).
4. **Módulos de shader + pipelines** — assets antes, pipelines depois; `voxel_render_pipeline_create()` por último dos pipelines.
5. **Descriptor pool/set** — pool com 3 `poolSizes` (STORAGE × `DESCRIPTOR_SET_BINDING_COUNT`, COMBINED_IMAGE_SAMPLER × 2, UNIFORM_BUFFER_DYNAMIC × 1) e writes (ver abaixo).
6. **Telemetria de nomes** — `telemetry_name_object` em buffers e pipelines (VK_EXT_debug_utils, via [[ref-physics-tracing|telemetry]]).
7. **`debug_texture_parity()`** — validação da textura ao final do init, com device recém-populado.

## `voxel_gpu_destroy` — ordem inversa

Descriptor pool → pipelines (mesh, edit, finalize, build, pack, generate) → módulos de shader → free/destroy do command pool → sampler → views/imagens VMA → **todos os buffers na ordem inversa da criação** → zera a struct global. Invariante: nenhum trabalho em voo (chamado no shutdown do engine). Repare que no uso diário esse caminho nem roda — o motor faz fast-exit; o teardown completo é validado com `--full-teardown` (smokes/CI), como explica [[sistema-suporte]].

---

## Helper de buffer e staging/upload

Nenhum buffer nasce de um `vk.CreateBuffer` solto: todos passam por estes helpers, que encapsulam a alocadora VMA (Vulkan Memory Allocator — quem gerencia as heaps de VRAM; introduzida em [[sistema-suporte]]). Duas ideias unem a tabela: **device-local** significa que só a GPU acessa de forma eficiente (a CPU precisa de staging), e **staging** é o padrão de upload em dois passos — a CPU escreve num buffer mapeado na RAM, depois um `CmdCopyBuffer` transfere para o buffer device-local.

| Proc | Visibilidade | Contrato |
| --- | --- | --- |
| `gpu_buffer_create` | package (`gpu_buffer.odin`) | Cria `GpuBuffer` device-local via VMA (`usage = .AUTO`, sem flags). |
| `gpu_buffer_destroy` | package | `vma.DestroyBuffer` + zera a struct; no-op se handle vazio. |
| `gpu_buffer_create_host` | privada | Wrapper de `gpu_buffer_create_host_flags` com `HOST_ACCESS_SEQUENTIAL_WRITE | .MAPPED`. |
| `gpu_buffer_create_host_flags` | privada | Cria buffer mapeado com flags VMA arbitrárias; retorna o ponteiro mapeado (`info.pMappedData`). É assim que nascem os "host-mapped" da tabela de buffers. |
| `upload_to_device_buffer` | privada | Staging host-mapped → `CmdCopyBuffer` → submit na fila compute → `DeviceWaitIdle`. Caminho síncrono de upload; usado no init e nos readbacks. |
| `gpu_image_2d_array_create` | privada | `R8G8B8A8_UNORM`, `mipLevels = mip_levels`, `OPTIMAL`, uso `SAMPLED\|TRANSFER_DST\|TRANSFER_SRC`. Se as famílias graphics/compute diferirem, `sharingMode = .CONCURRENT` com as duas famílias. |
| `gpu_image_2d_array_view_create` | privada | View `D2_ARRAY` cobrindo `levelCount = mip_levels` e todas as camadas. |
| `upload_to_device_image` | privada | Staging → barrier `UNDEFINED→TRANSFER_DST_OPTIMAL` (`levelCount = mip_levels`) → `CmdCopyBufferToImage` com uma `vk.BufferImageCopy` por nível (todas as camadas) → barrier `→SHADER_READ_ONLY_OPTIMAL` (`dstStageMask = .ALL_COMMANDS`, `dstAccessMask = .SHADER_READ`, `levelCount = mip_levels`) → submit + `DeviceWaitIdle`. |
| `upload_albedo_and_dummy_textures` | privada ao arquivo | Recebe `^Texture_Mip_Chain`: define `albedo_mip_levels`, cria `albedo_palette_image`/view, `pbr_dummy_image`/view (`1` nível), chama `create_block_texture_sampler(chain.level_count)` e sobe os dois buffers (zone Tracy `assets_texture_mip_upload` no upload do albedo). |
| `create_block_texture_sampler` | privada ao arquivo | Função única (substitui os dois `vk.CreateSampler` anteriores) que configura `magFilter = .NEAREST` fixo, min/mip, `maxLod`, `mipLodBias` e anisotropia opcional a partir de `config` e dos limites em `app`. |
| `load_shader_module` | privada | Lê arquivo `.spv` do disco e cria o `vk.ShaderModule`. |

Todos os uploads/readbacks de debug usam `compute_command_buffers[0]` com `ONE_TIME_SUBMIT` e espera síncrona (`DeviceWaitIdle`/`QueueWaitIdle`) — código de init/validação, não de hot path. Nada disso acontece no meio de um frame.

---

## Upload de assets e fallback built-in

Aqui está a ponte entre "clonei o repo" e "criei meu primeiro bloco", narrada em [[sistema-suporte]]: se `assets/blocks.json` existir, o jogo sobe com ele; se não, sobe com dados embutidos — e os dois caminhos produzem **paridade total** (mesmos bindings, mesmos layouts, zero mudança de shader). A seleção é feita por `voxel_assets.loaded` (VS-12):

**Assets (`assets/blocks.json` presente):**
- `upload_asset_templates` — templates, vértices (stride 16), triângulos e UVs do JSON para os pools 10–12 e 19.
- `upload_asset_registry` — `voxel_assets.registry` (array de 256 `BlockDefinition`) para o binding 6.
- `upload_asset_textures` — após decode/flip (zone `assets_texture_decode`), gera `voxel_assets.texture_mip_chain` via `texture_mip_chain_generate`, registra o resumo/cobertura com `texture_mip_chain_log("JSON", ...)` e chama `upload_albedo_and_dummy_textures` (cria a `Texture2DArray` multi-nível, o dummy PBR 1×1 e o sampler único). Caminho de amostragem idêntico ao do fallback — **zero mudança de shader** (REQ-AST-03/05, VS-29).

**Fallback built-in (paridade total com o JSON):**
- `upload_builtin_templates` — 3 templates: índice 0 = AR (`NO_TEMPLATE_UV_OFFSET`, nada emite), 1 = cubo (24 vértices, 12 triângulos, `TEMPLATE_FLAG_HAS_FLUSH_FACES`), 2 = planta (8 vértices, 4 triângulos). Monta os arrays de vértices/UVs (cubo 24 + planta 8 = 32) e triângulos packed (12 + 4 = 16), validando tudo com `validate_template` / `validate_template_uvs` (`log.assert`).
- `upload_block_registry` — registry procedual: 1 = grama (cubo, top = camada 1 grama, demais faces camada 2 terra, ordem `FACE_NORMALS`), 2 = terra, 3 = pedra, 4 = planta (template cruz, `TRANSPARENT | NON_SOLID`, camada 4 — VS-14).
- `upload_palette_textures` — gera a paleta procedural `ALBEDO_PALETTE_LAYER_SIZE² × ALBEDO_PALETTE_LAYERS` camadas (0 preto AR, 1 grama, 2 terra, 3 pedra, 4 planta), executa `texture_mip_chain_generate` + `texture_mip_chain_log("built-in", ...)` e chama `upload_albedo_and_dummy_textures` (mesmo caminho multi-nível do JSON, retendo `voxel_assets.texture_mip_chain` para paridade).

### Cadeia de mipmaps CPU (`src/engine/texture_mips.odin`)

Módulo dedicado (VS-29, REQ-MIP-01/02) que produz o buffer contíguo **nível-major** (nível → camadas → linhas) compartilhado entre o caminho JSON e o fallback built-in:

| Símbolo | Papel |
| --- | --- |
| `TEXTURE_MIP_LEVELS_CAP` | Teto de níveis (`9`, cobrindo até `256×256` → `1×1`). |
| `Texture_Mip_Level_Info` / `Texture_Mip_Chain` | Metadados por nível (`width`, `height`, `offset`, `size`), `pixels: []u8`, `level_count`, `total_bytes`, `mip0_bytes`, `generation_ms`. |
| `texture_mip_chain_generate` | Zone Tracy `assets_texture_mip_generate`; redução determinística por box filter `REPEAT` com suporte a dimensões ímpares (pesos proporcionais), aritmética inteira no espaço UNORM; camadas com `a < 255` usam RGB ponderado por alfa e busca binária Q8 (`find_alpha_scale_q8`, limiar `128`) para preservar cobertura do alpha-test; camadas opacas mantêm `a = 255`. |
| `texture_mip_chain_destroy` | Libera `chain.pixels` e zera a struct (chamada em `assets_destroy`). |
| `texture_mip_fnv1a_64` | Hash FNV-1a de 64 bits (`proc "contextless"`) usado em `debug_texture_parity` por nível. |
| `texture_mip_chain_log` | Loga dimensões, níveis, bytes, razão VRAM, tempo de geração e cobertura por nível das camadas com alfa. |

---

## Descriptor set — writes por binding

Como anunciado na tabela de plumbing: **um único set**, layout `app.descriptorSetLayout`, pool `maxSets = 1`, escrito uma vez no init e compartilhado por todos os pipelines. Os writes dizem, binding a binding, qual recurso da struct acima ocupa cada "tomada":

- **Bindings 0–7, 10–20**: `STORAGE_BUFFER`, `range = WHOLE_SIZE`, escritos em loop sobre `binding_buffers` (pulando 8/9 e 21).
- **Binding 8**: `COMBINED_IMAGE_SAMPLER` com `albedo_palette_view` + sampler.
- **Binding 9**: `COMBINED_IMAGE_SAMPLER` com `pbr_dummy_view` + sampler.
- **Binding 21**: `UNIFORM_BUFFER_DYNAMIC`, `range = target_highlight_alignment` (stride do slot; o offset do frame vem do bind dinâmico no command buffer gráfico — VS-20).

Um único `vk.UpdateDescriptorSets` aplica todas as writes. O layout e os bindings espelham [[ref-shaders|common.slang]], fonte única de verdade dos layouts — se um dia adicionar um buffer novo, os dois lados mudam juntos.

---

## Pipelines

Um **pipeline** Vulkan é o objeto compilado que junta um shader a um estado fixo (layouts, formatos, modos de cull). Aqui ficam os seis do módulo — o que cada um faz no frame você já viu narrado passo a passo em [[sistema-renderizacao]]:

| Pipeline | Módulo / entry point | Papel |
| --- | --- | --- |
| `generation_pipeline` | `voxel.spv` / `generate_voxels` | Worldgen GPU: escreve o grid denso no `scratch`. |
| `packing_pipeline` | `voxel.spv` / `pack_chunk` | Compacta scratch → occupancy + planos de material + header por slot. |
| `build_work_queue_pipeline` | `render.spv` / `build_work_queue` | Monta a fila de trabalho indireta do frame a partir dos chunks visíveis. |
| `finalize_work_queue_pipeline` | `render.spv` / `finalize_work_queue` | Finaliza a fila (contagens/offsets) após o build. |
| `edit_pipeline` | `edit.spv` / `main` | Aplica o lote de edições (jobs + voxel_edits → edit_results). |
| `mesh_pipeline` | `render.spv` / `build_brick_mesh` + `shade_voxel` | Pipeline gráfico mesh/fragment; criado em `voxel_render_pipeline_create` ([[ref-voxel-render]]), destruído aqui. |

Todos os computes usam `app.computePipelineLayout` — o mesmo layout do descriptor set acima.

---

## Debug readback e paridade

Fecho da visita: como o depósito se audita. **Readback** é a operação inversa do staging — copiar um buffer device-local de volta para a RAM e inspecionar. Estas validações síncronas (staging + copy + wait) rodam no init ou sob demanda; o **F7** (`key_handler` em `main.odin`) chama `debug_validate_run` + `debug_heights_parity` (VS-19, AC-04). A regra de ouro: a CPU nunca reproduz o worldgen — a comparação é sempre packed×denso, ambos derivados do mesmo scratch GPU (C2).

| Proc | Visibilidade | O que valida |
| --- | --- | --- |
| `debug_readback_validate` | privada | Escolhe um chunk concluído (preferência: página `MATERIALIZED` na faixa y ≤ 0) e faz dois readbacks. **(a)** `template_vertices` (+ `template_uvs` quando há assets) contra os dados-fonte (JSON ou built-ins — VS-12). **(b)** Header + occupancy + planos do slot; se a página do mirror está `MATERIALIZED`, decodifica o packed voxel a voxel (mesmo decode bit a bit de `tools/sim/pack_sim.py`) e compara com o grid denso u16 do mirror, incluindo o bit sólido (mirror exclui planta — VS-14). Sem página, só invariantes estruturais. Checa também o **invariante AR**: `palette[0] == 0`. |
| `debug_texture_parity` | package | Readback multi-nível da `albedo_palette_image` (barriers `levelCount = mip_levels` e 1 `BufferImageCopy` por nível para `readback`), comparação byte a byte com `voxel_assets.texture_mip_chain.pixels` e log de hash FNV-1a (`texture_mip_fnv1a_64`) por nível — **cobre tanto JSON quanto built-in** (VS-21, VS-29 AC-02). Executada ao final de todo `voxel_gpu_init`. |
| `debug_texture_validate` | package | Ponto de entrada público: apenas chama `debug_texture_parity`. |
| `debug_validate_run` | package | Ponto de entrada público da validação packed×denso (a rotina é privada deste arquivo); usada pelo hook F7. |
| `debug_readback_decode_voxels` | privada | Readback de header+planos e log do id decodificado de voxels locais específicos (diagnóstico pontual). |
| `debug_mirror_parity` | privada | Mesma decodificação packed, comparando os 32.768 voxels do chunk contra a página do mirror (índice y-contíguo, regra 7). |
| `debug_heights_parity` | package — em `voxel_mirror.odin` | Varredura CPU-only em todas as páginas `MATERIALIZED`: `heights[x\|z<<5]` deve ser o topo sólido derivado do bitmask de sólidos (0xFFFF se coluna vazia). Acionada pelo F7 ao lado de `debug_validate_run`. |

---

## Telemetria de nomes

Ao final do init, `telemetry_name_object` ([[ref-physics-tracing|telemetry.odin]], VK_EXT_debug_utils) nomeia os handles — é o que faz um frame aparecer legível no RenderDoc/Nsight e no Tracy GPU:

- **Buffers**: `scratch_dense`, `occupancy_pool`, `material_plane_pool`, `chunk_headers`, `visible_chunks`, `work_queue`, `edit_jobs`, `voxel_edits`, `edit_results`, `mirror_export_ring`, `mirror_heightmap_ring`, `chunk_result_flags`, `template_uvs`, `target_highlight_ubo`.
- **Pipelines**: `pipeline_generate`, `pipeline_pack`, `pipeline_apply_voxel_edits`, `pipeline_build_work_queue`, `pipeline_finalize_work_queue`, `pipeline_mesh_draw`.

Note que `generation_jobs`, `mesh_templates`, `template_vertices`, `template_triangles`, `block_registry`, `special_voxel_records`, `voxel_edits` (parcial) e `dummy_buffer` **não** recebem nome — ao adicionar um buffer novo, siga a lista acima ou a estenda conscientemente.

---

## Vizinhos

- [[ref-engine]] — `app` (device, filas, VMA, layouts), `vk_check`.
- [[ref-voxel-types]] — `ChunkGenerationJob`, `EditChunkJob`, `VisibleChunk`, `ChunkHeader`, `MeshTemplate`, `BlockDefinition` e as constantes de words por chunk.
- [[ref-voxel-render]] — criação/uso do `mesh_pipeline` e da fila de trabalho.
- [[ref-assets-config-events]] — `voxel_assets`, `config` (dimensionamento VS-08).
- [[ref-shaders]] — bindings 0–21 espelhados em `common.slang`.

## Para ir mais fundo

- [[visao-geral]] para o macro do motor, [[sistema-renderizacao]] para a narrativa dos passos por frame, [[sistema-suporte]] para assets/config/telemetria.
- Genealogia: `../especificacoes/` (VS-08 para o dimensionamento, VS-12 para o fallback, VS-21 para texturas, VS-29 para mipmaps e filtragem) e `../decisoes/` (ADR-T5, ADR-T6).
