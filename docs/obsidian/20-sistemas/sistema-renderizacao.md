---
id: SISTEMA-RENDERIZACAO
titulo: Renderização
tipo: docs
ultima_atualizacao: 2026-11-29
---

# Renderização

Bem-vindo à renderização. Este documento responde, em ordem: **o que** a GPU desenha (geometria como dado, não como malha), **como** ela descobre o que desenhar (a fila de trabalho global), **como** monta a geometria de cada bloco (o mesh shader) e **como** pinta cada pixel (o fragment). Este é a visão de **Sistema**: para o quadro macro das três threads e dos cinco passos por frame, leia primeiro [[visao-geral]]; para os contratos struct-a-struct (Slang e Odin), a Referência cobre em [[ref-voxel-render]] e [[ref-shaders]].

## O ponto de partida: geometria não se guarda, se fabrica

A primeira coisa que você precisa entender é o que **não** existe neste motor: mesh caches. Você não vai encontrar arrays de vértices prontos na VRAM. A renderização nasceu de uma decisão arquitetural (spec [[VS-02-task-mesh-templates|VS-02]], historia completa nos links do fim do documento): **a geometria não é armazenada, é gerada por mesh shader a cada frame, a partir de dicionários**.

Por que não guardar a malha pronta? Porque a malha de um voxel é previsível a partir de duas coisas baratas de guardar: qual bloco ocupa aquele espaço e qual template de malha desse bloco. Guardar a malha pronta triplicaria a memória de vídeo com dados que se derivam em microssegundos, e ainda sairia errada assim que alguém removesse um voxel vizinho (a face escondida teria que ser regenerada de qualquer jeito). Guardando dicionários, edição = escrever um id na paleta; a geometria se corrige sozinha no próximo frame, porque ela nunca era "armazenada" para começar.

Os dois dicionários:

- `BlockDefinition` — "o que é este bloco": qual `MeshTemplate` usa, quais texturas em cada face, flags (transparente, não-sólido) e rotação yaw. Uma struct de **80 B** espelhada byte a byte entre Odin e Slang, descrita no fim do documento (contratos de trabalho).
- `MeshTemplate` — "como este bloco se desenha": pools de vértices/triângulos/UVs, incluindo os templates especiais para plantas, escadas e cantos. Os blocos "especiais" do Minecraft são só templates; nada de geometria hard-coded.

O que a VRAM guarda por chunk, então, é só o **pack comprimido** produzido pelo pipeline de streaming (detalhes em [[sistema-streaming-mundo]]): uma **bitmask de ocupação** (1 bit por voxel: há bloco aqui?), a **paleta** de ids (slot 0 é ar — invariante do AGENTS.md, nunca reciclar) e os **planos de material** para os blocos que têm camadas de material por voxel. Tudo que a GPU precisa para "expandir" isso em malha, o mesh shader sabe fazer.

## Mesh shader e task shader: duas peças, uma foi descartada

Antes de continuar, dois termos da pipeline Vulkan que este motor usa (e um que ele usou e abandonou):

- **Mesh shader** (`src/assets/shaders/render.slang`, entry `build_brick_mesh`): um estágio de Vulkan onde a GPU *produz* vértices e triângulos programaticamente, em vez de consumir buffers pré-gravados. A analogia útil: em vez de ler um livro de geometria, o mesh shader *escreve* o livro a cada frame, cópia por cópia. Neste motor, cada "cópia" é um workgroup que monta a malha de uma fração de brick.
- **Task shader**: um estágio opcional que roda *antes* do mesh shader e decide quantos workgroups de mesh serão emitidos — o "gerente" que distribui tarefas para os "operários". Foi assim que a VS-02 desenhou a renderização: o task shader varria os chunks visíveis e emitia um grupo de mesh por brick.
- **Brick**: a sub-unidade de chunk que a GPU processa. Um chunk de 32³ voxels é dividido em bricks menores; cada brick carrega 1 bit de ocupação por voxel numa word única, o que torna testes de "está vazio?" e "está cheio?" uma única comparação de inteiro. É a granularidade natural tanto do culling quanto da montagem de malha.

Por que o task shader foi eliminado? Na validação visual da VS-02, o **payload** — o mecanismo por que o task shader passa dados (por exemplo, qual brick) ao mesh shader — **provou-se quebrado no driver**: o payload chegava zerado. Em vez de contornar um driver complicado, a [[ADR-B10-fila-trabalho-global|ADR-B10]] trocou o paradigma inteiro por uma **fila de trabalho global**: um compute shader (o *builder*, ver abaixo) pré-seleciona os bricks e grava uma lista explícita de trabalhos num buffer; o draw passa a ser um único comando mesh indireto que consome essa lista. A lição didática: quando o hardware não entrega um canal confiável de dados entre estágios, materialize o canal — um buffer explícito é verificável, depurável e driver-independent.

## A fila de trabalho: a lista do que vale a pena desenhar

A **fila de trabalho** é um buffer device-local (binding 17) que funciona como a pauta do frame: cada entrada diz "renderize a subdivisão tal, da parte tal, do brick tal, do chunk visível tal". Quem escreve nela é o builder; quem lê é o draw.

Três propriedades que vale entender desde já:

1. **Comando único** (`vk.CmdDrawMeshTasksIndirectEXT`, emitido em `voxel_render_record`, `src/engine/voxel_render.odin:267`): a CPU grava *um* comando indireto e aponta para o buffer da fila. A GPU lê o comando, vê quantos workgroups pedir e executa. A CPU não sabe (nem precisa saber) quantos bricks sobreviveram ao culling — por isso existe o passo finalize.
2. **Finalize com clamp**: `finalize_work_queue` (1 thread de compute) fecha o campo `x` do comando indireto com clamp na capacidade. Se a fila ficou vazia (nada visível), `x` vira 0 e o comando é um no-op perfeito. Cuidado que a ADR-B10 registra: `CmdDrawMeshTasksIndirectCountEXT` não serve aqui — sua semântica é "N comandos", não "um comando cujo x = count". Detalhe fácil de errar, fácil de evitar.
3. **Formato do item — u32 no layout `16|10|2|2`**: `visible_index (16b) | brick (10b) | parte (2b) | subdivisão (2b)`. Você não precisa decorar; precisa entender que 16 bits para o índice de chunk limitam a visão prática a `r ≤ 25` (a esfera de raio 25 tem ~65 mil chunks — exatamente o teto do formato). Por que um u32 empacotado em vez de uma struct legível? Porque a fila é lida e escrita milhares de vezes por frame na GPU; empacotar o item inteiro num registrador é a diferença entre um scan rápido e gargalo. Histórico: [[VS-09-visible-index-16-bits|VS-09]], [[ADR-B12-visible-index-16-bits|ADR-B12]]. A capacidade vem do push constant `visible_chunk_capacity`, derivada do INI ([[VS-08-config-ini-provisionamento|VS-08]]).

Por que 16 bits bastam para o índice de chunk mas não para o identificador global? Porque a fila guarda o *índice no array de chunks visíveis do frame*, não a coordenada do mundo. O array visível tem no máximo a capacidade da esfera de visão — um número pequeno e controlado. A coordenada fica no `VisibleChunk`, e o item só aponta para ele.

O **subdivisão** (2 bits, gravada pelo pack, caminho B) é a resposta do motor ao orçamento do mesh shader: um brick cujos blocos têm templates pesados demais para caber num único workgroup é quebrado em até 4 partes × 8 voxels, e a subdivisão diz ao mesh shader qual fração ele monta. Um brick sobrevivente ao culling contribui `1 << subdivisão` itens à fila.

## A sequência no frame (main)

Tudo isso se encaixa em `voxel_render_prepare` e `voxel_render_record` (`src/engine/voxel_render.odin`), junto com os recursos de [[VS-30-oclusao-hiz|VS-30]] em `src/engine/voxel_hiz.odin`:

1. **Edições pendentes e relight** (se houver): dispatch de `apply_voxel_edits` + barreira compute→compute, seguido de `light_relight` (`light_seed` + `light_propagate`). Só existe quando a worker fez flush naquele frame (journal E1 — ver [[sistema-edicao-eventos]]).
2. **Reset das filas e buffers de rejeitados**: `CmdFillBuffer` zera as 8 words de estado do slot do ring do frame nas filas principais e nos 6 buffers `hiz_rejected_*` (Set 2) + barreira. Por um ring de `frames_in_flight` slots? Regra de coordenação geral do motor: o slot só é reescrito depois que a timeline gráfica confirma que o uso anterior terminou — sem corrida, sem esperar uma rodada inteira.
3. **Builders Fase 1** (`build_work_queue`, `build_coarse_work_queue`, `build_heavy_queue`, compute na fila gráfica): testam vazio → frustum → B2 → Hi-Z do frame N−1 (`HiZGlobals.prev_view_projection`). Sobreviventes entram no trecho `[0 .. phase1_count)` e candidatos ocluídos vão para os buffers `hiz_rejected_*`.
4. **Finalize Fase 1 + `depth_prepass` Fase 1**: cada `finalize_*` fecha `WORK_QUEUE_INDIRECT_X_WORD` (`phase1_count`) e os comandos indiretos dos rejeitados; `depth_prepass` Fase 1 (`CLEAR` 1.0 → `STORE`) rasteriza apenas os oclusores `[0 .. phase1_count)`.
5. **Pirâmide Hi-Z P1 (`hiz_build_p1`)**: `hiz.slang` (`hiz_build_mip0` + `hiz_downsample`) constrói a pirâmide `R32_SFLOAT` em meia resolução (`ceil(w/2) × ceil(h/2)`) com redução `MAX`.
6. **Builders Fase 2 + `depth_prepass_p2` + Pirâmide Hi-Z P2**: dispatches indiretos (`*_p2_chunks`, `*_p2_bricks`/`*_p2_regions`/`*_p2_items`, `finalize_*_p2`) reavaliam apenas os rejeitados contra a pirâmide Hi-Z do frame N (`view_projection_matrix` atual) e anexam os desocluídos em `[phase1_count .. total_count)`. `depth_prepass_p2` (`LOAD` → `STORE`, specialization constant `MESH_PASS_PHASE = 1`) preenche o depth desses itens, e `hiz_build_p2` atualiza a pirâmide para o frame N+1.
7. **G-buffer MRT único (`shade_voxel`)**: com o depth buffer completo em `DEPTH_READ_ONLY_OPTIMAL` (`LESS_OR_EQUAL`), um **único** passe desenha `[0 .. total_count)` gerando os 3 targets do G-buffer antes da iluminação direta unificada por entidades/Aura (`voxel_entity_light.odin`: coleta via `chunk_emitter_masks` + `dynamic_entity_lights`, Light Grid 3D `64×32×64` e ReSTIR DI + filtro à-trous no Set 3), path tracing GI (`rt_trace` com NEE na Light Grid / `rt_accumulate` / `rt_denoise`), `composite` e `ui_pass`.

A espera da timeline de compute usa `COMPUTE_SHADER | MESH_SHADER_EXT` — quem primeiro lê a ocupação é o builder (consequência direta da ADR-B10: sem task shader, o primeiro toque na ocupação mudou de estágio).

## O builder: culling vazio → frustum → oclusão → Hi-Z Two-Phase

O **builder** é o compute shader `build_work_queue` (`src/assets/shaders/render.slang`, com pares equivalentes em `lod.slang` e `heavy.slang`). Pense nele como um filtro em camadas ordenadas da mais barata para a mais cara — eliminar cedo o que é trivial de eliminar:

1. **Early-out de chunk por frustum**: os planos do frustum são derivados por Gribb-Hartmann da **mesma** `view_projection_matrix` dos push constants (`frustum_planes_from_vp`, `common.slang`). "Mesma" é a palavra que importa: o frustum testado é exatamente o frustum renderizado — não pode haver divergência entre o que o builder cullou e o que a câmera enxerga. O teste (`aabb_outside_frustum`) é conservador p-vertex: só cull se o AABB estiver inteiramente fora de *um* plano. Por conservador? Porque um falso negativo (desenhar algo fora de vista) custa um frame; um falso positivo (cullar algo visível) deixa um buraco no mundo. O teste é uniforme no workgroup — nenhuma thread diverge; chunk fora retorna antes de ler header/ocupação, sem custo de memória.
2. **Culling de vazio**: a word de ocupação do brick = 0 (com a flag `CHUNK_FLAG_EMPTY` do header). Um teste de inteiro contra zero — a bitmask de ocupação existir como word única é exatamente para tornar issto quase de graça.
3. **Culling de frustum por brick**: o mesmo teste de AABB, agora sobre o AABB 4×2×4 do brick individual. Por repetir? Porque um chunk parcialmente visível tem bricks fora do frustum: cullar por chunk desperdiçaria; cullar por voxel custaria demais. Brick é a granularidade certa.
4. **Culling de oclusão estrutural** ([[ADR-B2-fronteiras-chunks|B2]]): `is_brick_occluded` só cull bricks **100% ocupados, 100% sólidos, com os 6 vizinhos também 100% sólidos**. Por tão restritivo? Porque testar parcialmente dentro do brick exigiria ler cada voxel e cada vizinho — mais caro que simplesmente desenhar. O caso coberto (bloco sólido enterrado em blocos sólidos) é o comum em cavernas e montanhas.
5. **Oclusão hierárquica por Hi-Z em duas fases** ([[VS-30-oclusao-hiz|VS-30]], [[ADR-HIZ1-oclusao-hiz-two-phase|ADR-HIZ1]]): o que sobreviveu ao frustum e à oclusão estrutural ainda pode estar escondido atrás de uma montanha ou parede próxima. Por que **duas fases** em vez de apenas reprojetar o depth do frame N−1? Porque reprojetar o frame anterior sozinho causaria **pop-in de 1 frame** quando a câmera gira rápido ou quando uma edição E1 remove um bloco oclusor. Na Fase 1, `aabb_occluded_by_hiz` testa chunk 32³ e brick 4×2×4 (ou região coarse 8³ / meshlet heavy) contra a pirâmide do frame N−1 (`prev_view_projection`); quem falha não é perdido — vai para `hiz_rejected_*` (com fallback conservador na Fase 1 em caso de overflow). Depois que a Fase 1 preenche o depth dos oclusores e `hiz_build_p1` atualiza a pirâmide `R32_SFLOAT` (`MAX`, pegada conservadora 3×3 em dimensões ímpares), a Fase 2 retesta só os rejeitados com `view_projection_matrix` atual e recupera qualquer candidato recém-desocluído no mesmo frame. O suporte a `samplerFilterMinmax` (`VK_SAMPLER_REDUCTION_MODE_MAX`) acelera a leitura por `SampleLevel`, com fallback determinístico 4× `Load` quando ausente. `[occlusion] hiz` no INI controla o recurso e **F4** alterna em runtime.

A escalação: contagem e escrita usam scan exclusivo em groupshared (com bitmask de bricks sobreviventes em `groupshared` para não duplicar testes). Thread 0 faz o scan serial e reserva a faixa do chunk com um único `InterlockedAdd` no contador global; a fase de escrita rederiva os itens deterministicamente. Estouro seta a word de overflow e os itens além da capacidade são descartados — clamps tanto no builder quanto no finalize, redundância de propósito.

## O mesh shader: montagem por template

`build_brick_mesh` (`render.slang:125`): 1 workgroup por item da fila (32 threads = `VOXELS_PER_BRICK`), 1 thread por voxel (ou por fração do brick quando subdividido). Cada thread faz três coisas:

- resolve o item por `SV_GroupID` e o chunk por `visible_index`;
- lê o id do bloco na **paleta** (`read_block_identifier`) — paleta é o array que mapeia "posição no brick → id de bloco", comprimido pelo pack; e lê o **template** (`mesh_templates`);
- para templates com `TEMPLATE_FLAG_HAS_FLUSH_FACES`, computa a **máscara de faces visíveis** (`compute_visible_face_mask`). **Culling tags** é o nome que damos a esta ideia: em vez de a rasterização descartar faces por winding (o `CULL_MODE_BACK` clássico), o mesh shader *decide por tag* quais faces emitir — uma face só é emitida se o vizinho não for sólido **e** a câmera estiver do lado de fora do plano da face. Por tag e não por winding? Porque plantas e cantos precisam de regras de visibilidade por vizinho, não por orientação — e porque a rotação yaw dos blocos faria o winding variar. `CULL_MODE_NONE` na pipeline: o culling por face é todo por tags, no mesh shader.
- conta triângulos que sobrevivem ao culling por tag de face (com rotação yaw aplicada via `ROTATED_FACE`).

Scan em groupshared dá os offsets de vértice/triângulo de cada thread; thread 0 chama `SetMeshOutputCounts`. A emissão posiciona os vértices do template com `rotate_vertex_yaw` no canto mundo do voxel e grava `clip_position` com a mesma VP do frustum — de novo, a mesma matriz em toda parte.

**Orçamento garantido por construção** (regra 5 do AGENTS.md): templates limitados a 32 vértices/24 triângulos por voxel, e o pack subdivide qualquer brick que excederia. Por isso a pipeline pode fixar `MESH_VERTEX_MAXIMUM = 256` / `MESH_TRIANGLE_MAXIMUM = 192` por workgroup — e o culling direcional nunca precisa ser *assumido* (o orçamento vale para o pior caso, não para o caso esperado).

**UVs** ([[VS-11-uvs-templates|VS-11]], [[ADR-U1-uvs-templates-malha|ADR-U1]]): templates com pool de UVs (binding 19) emitem a UV do pool; sem pool (`uv_offset == NO_TEMPLATE_UV_OFFSET`) emitem a sentinela `(-1,-1)` e o fragment cai no triplanar — mods procedurais sem unwrap continuam funcionando. Por uma sentinela em vez de um flag separado? Porque a UV já viaja no vertex como está; um valor convencido de "-1" custa zero bytes extras e zero ramificações no mesh shader.

## O fragment: seleção de camada por face

`shade_voxel` (`render.slang:233`) pinta um pixel. Seis passos:

1. **Gradientes e normal no topo do fragment** (`compute_albedo_gradients` e `face_normal_from_derivatives`, antes de `lod_transition_discard` e de qualquer branch): `shade_voxel` e `depth_prepass` calculam `ddx`/`ddy` de `input.uv` e `input.world_position` em fluxo uniforme (`AlbedoGradients`) e corrigem a normal com `faceforward` pela câmera. Calcular antes do dither/discard evita derivadas indefinidas na seleção de mip level em quads parcialmente descartados ([[ADR-T6-mipmaps-texturas-blocos|ADR-T6]], [[VS-29-mipmaps-texturas-blocos|VS-29]]). Detalhe sutil que a VS-21 corrigiu: sem o sinal, a derivada aponta para *dentro* (convenção y-down de Vulkan) e trocava +/−.
2. **Camada por face** — a "**face selection**": o eixo dominante da normal mundial (maior |componente|; empate determinístico Y, X, Z; sinal escolhe ±) indexa `BlockDefinition.albedo_faces[6]` em ordem `FACE_NORMALS` (+X, −X, +Y, −Y, +Z, −Z). Por eixo dominante e não por face real do triângulo? Porque o mesh shader emite faces alinhadas ao voxel — a normal do triângulo *é* um eixo; extrair o eixo da derivada de tela é mais barato que carregar um atributo de face por vértice. E "topo" é +Y mundial, não eixo local após rotação — a textura de cima de um bloco rotacionado continua sendo a de cima.
3. **Amostragem com `SampleGrad` e cadeia de mipmaps** ([[VS-29-mipmaps-texturas-blocos|VS-29]], [[ADR-T6-mipmaps-texturas-blocos|ADR-T6]]): `fetch_albedo` e `sample_triplanar_albedo` recebem `AlbedoGradients` e usam `SampleGrad` sobre `block_albedo_textures` (UV usa `uv_ddx`/`uv_ddy`; triplanar usa `world_pos_ddx`/`world_pos_ddy` em `zy`, `xz` e `xy`) — não há `Sample` implícito em `render.slang`. O sampler único usa sempre `magFilter = NEAREST` (preservando a estética pixelada de perto, [[ADR-T5-texturas-stb-face|ADR-T5]]) e minificação configurável via `[textures]` (padrão `trilinear` + anisotropia `8`). No compute de GI (`rt.slang`), `rt_sample_triplanar_albedo` usa `SampleLevel` explícito no último nível (`rt_globals.albedo_mip_level`), sem depender de derivadas em compute.
4. **Alpha-test cutout** ([[VS-14-plantas-alpha-test-spawn|VS-14]], [[ADR-P1-plantas-alpha-test-spawn|ADR-P1]]): blocos com `BLOCK_DEFINITION_FLAG_TRANSPARENT` descartam fragmentos com `albedo.a < 0.5` (limiar fixo). **Alpha-test** é o nome da técnica: em vez de blending translúcido (que exigiria ordenar os fragmentos de trás para frente), o pixel é opaco ou não existe — a folha da planta tem borda ou não tem. Sem blending nem ordenação; `CULL_MODE_NONE` permanece (as duas faces das plantas em X são necessárias). A solidez é separada (`NON_SOLID`, bit 1) da ocupação: uma planta ocupa o voxel (você não pode colocar outro bloco ali) mas não é sólida (você atravessa).
5. **Shading**: Lambert com luz direcional fixa + ambiente 0.2 + `emission_color`.
6. **Highlight da mira** ([[VS-20-gameplay-selecao-construcao-pulo|VS-20]]): `floor(world_position)` igual ao voxel-alvo publicado no UBO `target_highlight` (binding 21, offset dinâmico por frame) clareia a cor em 1.4×; `target_valid = 0` (miss/fora da bolha) é bit a bit o caminho antigo — por bit a bit? Para que o shader seja uma única linha de multiplicação, sem branch.

Saída opaca (`alpha = 1`), depth `LESS` com escrita.

## Fronteiras entre chunks (B2)

`VisibleChunk` carrega `neighbor_slots[6]` (mesma ordem de `FACE_NORMALS`), preenchidos pela CPU a cada frame com os slots dos vizinhos `CACHED`/`RENDERABLE` ([[ADR-B2-fronteiras-chunks|B2]]). `resolve_brick_slot` redireciona leituras de ocupação/solidez fora do chunk ao vizinho publicado; vizinho ausente ou em geração (`NEIGHBOR_SLOT_INVALID`) é tratado como ar.

Por tratar "não sei" como ar? Porque é o valor neutro: desenhar uma face a mais (que talvez devesse estar escondida) é visivelmente correto por um frame; *não* desenhar uma face necessária deixaria um buraco. E a geometria é corrigida naturalmente um frame depois, porque é reconstruída on-the-fly — nada para invalidar, nada para marcar sujo. O culling de oclusão e a máscara de faces usam esse mesmo redirecimento (nível de brick e de voxel).

## Contratos de trabalho

- **`BlockDefinition` — 80 B** (std430, espelhado Odin/Slang byte a byte): template, flags (`TRANSPARENT`, `NON_SOLID`, `CAST_SHADOWS`), `albedo_faces[6]`, rotação, `emitter_def_index` @40 (`0` = não emissor; `1..M` = índice em `light_emitter_definitions`), `emission_color` (float3 alinhado a 16 @48), roughness/metallic.
- **`LightEmitterDefinition` (80 B) & `LightInstance` (64 B)** ([[VS-31-emissores-entidades-luz|VS-31]], [[ADR-L2-emissores-entidades-luz|ADR-L2]]): perfis `Point`, `Spot`, `Directional` e `Aura` (caixa/elipsoide sem singularidade $1/d^2$); `chunk_emitter_masks` (Set 0 binding 41, 33 words/slot em ciclo B1); World-Space Light Grid 3D `64×32×64` + ReSTIR DI ping-pong + à-trous no Set 3 (`voxel_entity_light.odin`, `entity_light.slang`).
- **`PushConstants` — 92 B**: `view_projection_matrix` (64), `camera_position` (12), `visible_chunk_offset`, `batch_job_offset`, `edit_job_offset`, `visible_chunk_capacity`. Estágios: mesh + fragment no gráfico (compute usa só `.COMPUTE`).
- **Bindings de render**: Set 0 inclui 6 (`visible_chunks`), 8 (`block_albedo_textures`), 17 (`work_queue`), 18–21, 25–28 (`light_globals`, `chunk_grid`, `light_pool` legado opcional), 29–33 (heavy), 34–39 (coarse) e 40–41 (`light_emitter_definitions`, `chunk_emitter_masks`); Set 1 agrupa G-buffer/RT/GI (`RtGlobals`); Set 2 (`app.hizDescriptorSetLayout`, [[VS-30-oclusao-hiz|VS-30]]) agrupa `depth_buffer_sampled` (0), `hiz_pyramid_sampled` (1), `hiz_mips[16]` (2), `hiz_globals` (3, UBO dinâmico 128 B) e os 6 buffers `hiz_rejected_*` (4–9); Set 3 (`app.entityLightDescriptorSetLayout`, [[VS-31-emissores-entidades-luz|VS-31]]) agrupa `light_state`, `light_instances`, `dynamic_entity_lights`, `light_id_table`, `light_grid_headers`, `light_grid_indices`, `di_reservoirs_a/b` e `direct_radiance_image`/`direct_filtered_image`.

## Coordenação

O ring de `frames_in_flight` slots da fila de trabalho e dos buffers `hiz_rejected_*` só é reescrito após a timeline gráfica confirmar o uso anterior; a main renderiza com o último publish válido da worker e nunca espera uma rodada inteira ([[visao-geral]], [[sistema-streaming-mundo]]). A telemetria GPU (`telemetry_timestamp_begin/end`) e as zones Tracy (`build_work_queue`, `finalize_work_queue`, `depth_prepass`, `hiz_build_p1`, `build_work_queue_p2`, `lod_build_work_queue_p2`, `build_heavy_queue_p2`, `depth_prepass_p2`, `hiz_build_p2`, `draw_mesh`, `lod_draw_mesh`, `light_collect_emitters`, `light_grid_build`, `light_direct_restir`, `light_direct_denoise` + plots `hiz_valid` e `light_*`) marcam cada passo por frame — se você estiver medindo, é por aí.

## Para ir mais fundo

Specs: [[VS-02-task-mesh-templates|VS-02]] (templates + fila), [[VS-06-culling-frustum|VS-06]] (frustum), [[VS-09-visible-index-16-bits|VS-09]] (item 16 bits), [[VS-11-uvs-templates|VS-11]] (UVs), [[VS-14-plantas-alpha-test-spawn|VS-14]] (alpha-test), [[VS-20-gameplay-selecao-construcao-pulo|VS-20]] (highlight), [[VS-21-texturas-nearest-flip-stb-faces|VS-21]] (faces/NEAREST/flip), [[VS-29-mipmaps-texturas-blocos|VS-29]] (mipmaps/SampleGrad/SampleLevel), [[VS-30-oclusao-hiz|VS-30]] (Hi-Z Two-Phase), [[VS-31-emissores-entidades-luz|VS-31]] (emissores unificados/Aura/ReSTIR DI).
ADRs: B10 (fila global), B11 (frustum no builder), B12 (visible_index 16 bits), B2 (fronteiras), U1 (UVs com fallback), P1 (cutout), T5 (stb/flip/NEAREST/6 faces), T6 (mipmaps e filtragem de minificação), [[ADR-HIZ1-oclusao-hiz-two-phase|ADR-HIZ1]] (Hi-Z em duas fases), [[ADR-L2-emissores-entidades-luz|ADR-L2]] (emissão unificada e Light Grid + ReSTIR DI).
Referência: [[ref-voxel-render]] (Odin), [[ref-shaders]] (Slang: bindings, structs, entry points).
