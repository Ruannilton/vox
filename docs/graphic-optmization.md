Ran list shader and render source sizes
Analyzed render.slang:L1-569
Analyzed culling.slang:L1-112
Analyzed voxel_grid.slang:L1-252
Analyzed hiz.slang:L1-79
Analyzed lighting.slang:L1-103
Analyzed rt.slang:L1-230
Ran map render graph passes and dispatches
Analyzed render_graph_bridge.rs:L556-700
Analyzed render_graph_bridge.rs:L1100-1185
Analyzed render_graph_bridge.rs:L1670-1760
Analyzed render_graph_bridge.rs:L2240-2300
Analyzed render_graph_bridge.rs:L2960-3070
Ran check G-buffer formats and RT sampling
Analyzed rt.slang:L330-436
Viewed lod.slang:200-120
Ran check formats and rt_trace body
Ran check queue usage and depth state

Fiz só leitura de código, sem captura Tracy nem medição. Os ganhos abaixo são estimativas e precisam ser confirmados com o profiler antes de priorizar.

O pipeline roda em 40 passes, todos na fila `Graphics`: culling em duas fases com Hi-Z, mesh shaders, G-buffer, luz direta ReSTIR, GI por trace e composite.

## 1. Geometria (mesh shaders)

**A. Mesh shader executado 2 vezes por frame**
- [render_graph_bridge.rs](file:///d:/Dev/projects/vox/crates/vox-engine/src/render_graph_bridge.rs#L1104) roda `depth_prepass` e `depth_prepass_p2`, e depois `draw_mesh` roda a mesma geometria de novo.
- O prepass usa o mesmo `build_brick_mesh`, com leitura de paleta, máscara de faces e todos os atributos do vértice, e só difere no fragment shader.
- O que se ganha: o `draw_mesh` sombreia cada pixel uma vez, com teste `LESS_OR_EQUAL`.
- Opções, da mais barata para a mais cara:
  1. Variante de mesh só de posição para o prepass, que pule `uv`, `color`, `transition` e leitura de template colors. Só blocos com alpha-test precisariam dos atributos.
  2. Quando o prepass só tem blocos opacos sem transição de LOD, desligar o fragment shader. Isso dá o caminho depth-only do hardware, mais rápido.
  3. O padrão de duas fases com Hi-Z não exige prepass separado. A fase 1 poderia desenhar direto no G-buffer, com o Hi-Z construído a partir desse depth. Em troca, perde-se a garantia de zero overdraw de sombreamento.

**B. Vizinhança por face lida da memória global**
- [voxel_grid.slang](file:///d:/Dev/projects/vox/src/assets/shaders/lib/voxel_grid.slang#L129) faz `compute_visible_face_mask` com 6 chamadas a `is_voxel_solid` por voxel. Cada uma lê `occupancy_pool` e, na borda do chunk, resolve o slot do vizinho.
- Os 32 threads de um brick leem quase os mesmos words de solidez.
- Dá para carregar 3×3×3 words de solidez dos bricks vizinhos em `groupshared`, cerca de 27 leituras por grupo, e resolver tudo localmente.
- Esse é o candidato com melhor retorno por esforço em `build_brick_mesh`.

**C. Vértices emitidos sem aproveitamento**
- O mesh emite `mesh_template.vertex_count` vértices inteiros se sobrar qualquer triângulo (ex.: 8 vértices de um cubo com 1 a 3 faces visíveis).
- Os vértices não referenciados ainda passam por `mul(view_projection)` e escrevem o `MeshVertex` completo (~64 B).
- Compactar para os vértices realmente usados reduz saída do mesh e ALU, mas exige uma segunda máscara de uso.

**D. Prefixo serial**
- `thread 0` percorre 32 posições para somar vértices e triângulos antes do `SetMeshOutputCounts`. Dá para trocar por `WavePrefixSum` ou scan paralelo. O ganho é pequeno, mas o custo de implementar também.

**E. `ChunkHeader` inteiro por valor**
- `ChunkHeader header = chunk_headers[slot]` aparece em `build_brick_mesh` e `build_work_queue`.
- O struct tem `palette[256]` e `refcount[256]` (~2 KB). Se o compilador não eliminar as leituras não usadas, vira tráfego e registradores à toa.
- Passar só `plane_count`, `palette_size` e a leitura direta da paleta remove o risco. Dá para conferir no SPIR-V antes de mexer.

## 2. G-buffer e fragment shader

**A. Banda do G-buffer**
- `gbuffer0` é `RGBA32F` (posição mundial + `block_id`, 16 B/px), `gbuffer1` é `RGBA16F` (8 B) e `gbuffer2` é `RGBA8` (4 B). São 28 B/px, relidos no composite, no ReSTIR, nos 3 à-trous diretos, no `rt_trace`, na acumulação e nos 3 denoise.
- Alternativa: reconstruir a posição a partir do depth e da inversa da view-projection, e empacotar `block_id` em outro canal.
- Risco: com depth padrão 0..1 e `CompareOp::LESS`, a precisão longe da câmera é ruim. Os `floor(world_position - normal*0.01)` do AO e dos shadow rays são sensíveis a isso. Reverse-Z com `D32` seria pré-requisito.
- Opção mais simples e segura: normal octaédrica em `RG16`, o que libera `gbuffer1` para `block_id` e metallic.

**B. Normal por derivadas**
- `face_normal_from_derivatives` roda por pixel e `normalize(cross(ddx, ddy))` fica instável em silhuetas e bordas de quad. Já está no backlog como `BLK-09`.
- Como o mesh shader conhece a geometria, a normal pode sair como atributo de primitiva (`SV_PrimitiveID`/primitive output), sem derivadas por pixel.

**C. Sem backface culling**
- O `cull_mode` do pipeline de mesh é `NONE` ([voxel_gpu_pipelines.rs](file:///d:/Dev/projects/vox/crates/vox-engine/src/voxel_gpu_pipelines.rs#L414)). Cubos já filtram faces pela máscara de câmera. Já templates `vmesh` com faces internas ainda rasterizam os dois lados.
- Vale medir antes de ligar `BACK`, porque a ordem dos triângulos dos templates não é garantida.

## 3. Iluminação (composite)

**A. AO com 8 consultas independentes**
- [lighting.slang](file:///d:/Dev/projects/vox/src/assets/shaders/lighting.slang#L19) chama `opaque_at_world` 8 vezes por pixel. Cada uma refaz `chunk_slot_at`, ou seja, uma leitura em `chunk_grid`, mais outra em `occupancy_pool`.
- As 8 posições quase sempre caem no mesmo chunk. Resolver o slot uma vez e reaproveitar quando `(voxel >> 5)` não muda corta cerca de 7 leituras por pixel.

**B. Sombra do sol no passe gráfico**
- O `shade_surface` roda num fragment shader de tela cheia e faz `trace_occluded` com DDA hierárquico por pixel.
- Mover para compute com ordem por tile melhora a coerência. Outra opção é traçar em meia resolução e reaproveitar a acumulação temporal que o GI já tem.

## 4. GI e luz direta

**A. `rt_trace` em resolução cheia**
- Cada pixel dentro do raio faz um raio primário de GI (até 192 iterações), mais um shadow ray do sol e outro raio de sombra no NEE do ponto de impacto.
- A saída já passa por acumulação temporal e 3 à-trous. Traçar em xadrez ou meia resolução e reconstruir nos à-trous dá cerca de 2 a 4× nesse passe.
- Contra: mais ruído no começo e exige edge-stopping robusto na borda do raio.

**B. `trace_ray` relê o grid a cada passo**
- A cada iteração chama `chunk_slot_at(chunk_coordinate)` e lê `chunk_headers[slot].flags`. Dentro do mesmo chunk isso se repete sem necessidade.
- Guardar o slot e o chunk atual, e só recalcular ao cruzar de chunk, reduz leituras no hot loop do DDA.

**C. Muitos passes de tela cheia**
- São 8 a 9 dispatches em 16F, só no caminho de iluminação direta e GI, mais 3 à-trous de luz direta, spatial e initial.
- Fundir passes vizinhos economiza barreiras e idas à memória. Candidatos naturais são os dois primeiros à-trous diretos, ou acumulação com o primeiro denoise do GI.

## 5. Escalonamento e fila

**A. Tudo em `QueueType::Graphics`**
- Os 40 passes usam a fila gráfica. O construtor do render graph suporta async compute, mas nenhum passe o usa.
- Os passes de grade de luz de entidades (`entity_light_clear`, `light_collect_emitters`, `light_grid_count`, `light_grid_allocate`, `light_grid_scatter`) não dependem do G-buffer. Dá para sobrepô-los ao `depth_prepass`/`draw_mesh` numa fila de compute.
- O mesmo vale para a atualização do light grid de voxels, se existir fora desse trecho.
- Exige semáforos de timeline entre filas e cuidado com a regra C2 de liberação de recursos.

**B. Culling serial por chunk**
- `emit_surviving_bricks_to_work_queue` faz o prefixo de 1024 bricks numa única thread (`thread == 0`, laço de 1024 iterações) por chunk visível.
- Trocar por scan paralelo no grupo de 128 threads, com `WavePrefixSum` ou scan de 2 níveis, corta esse trecho serial.
- Isso afeta `build_work_queue` e `build_work_queue_p2_chunks`.

## Ordem sugerida (esforço × retorno estimado)

| # | Item | Esforço | Risco |
|---|---|---|---|
| 1 | Cache de slot no AO e no `trace_ray` (3A, 4B) | Baixo | Baixo |
| 2 | Scan paralelo no work queue (5B) | Baixo | Baixo |
| 3 | Máscara de faces com 3×3×3 em `groupshared` (1B) | Médio | Baixo |
| 4 | Prepass leve e depth-only quando possível (1A) | Médio | Médio |
| 5 | Async compute para a grade de luz de entidades (5A) | Médio | Médio |
| 6 | `rt_trace` em xadrez ou meia resolução (4A) | Médio | Médio |
| 7 | G-buffer compacto e reverse-Z (2A) | Alto | Alto |

Antes de qualquer coisa, vale uma captura Tracy pela skill de performance para ver `GenerateVoxels` (já otimizado), `draw_mesh`, `depth_prepass*`, `composite` e `rt_trace`. A prioridade real depende de qual pesa mais.

Se quiser, implemento os itens 1 e 2, que são locais, sem mudança de bindings nem de ciclo de vida.