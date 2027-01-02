# Motor de Voxels Next-Gen

## Arquitetura Data-Driven com Rust (Edition 2024), Vulkan 1.3, Compute Assíncrono e Mesh Shaders

**Versão 3.1 — dezembro de 2026** · runtime migrado para Rust (`crates/vox-vpack`, `crates/vox-tracy`, `crates/vox-framegraph`, `crates/vox-ui`, `crates/vox-engine`, `crates/vox-app`) sobre `ash`, `vk-mem`, `winit`, `bevy_ecs`, `glam`, `bytemuck`, `rspirv-reflect`, `egui` e `tracy-client`, mantendo shaders Slang (`src/assets/shaders/`), ferramentas auxiliares Odin (`tools/vpack`, `tools/vox_mod`, `tools/vox_pack`) e C++ (`tools/vox2vmesh`), e simuladores/E2E Python (`tools/sim/`, `tests/e2e_vs34/`).

**Resumo executivo:** este motor inverte o paradigma clássico. Para renderizar, a CPU não sabe o que há dentro de um bloco — ela apenas orquestra onde os dados devem ir. A geometria não é armazenada em memória; ela é fabricada instantaneamente no silício da placa de vídeo, usando Task/Mesh Shaders que leem dicionários de blocos e templates de malha. A v3.0+ completa o desenho com o verso dessa moeda: tudo que não é desenho — física, IA de NPCs, ferramentas, persistência — passa a ter onde morar, num mirror CPU-side do mundo (C2). As duas pontas deixam de ser cópias que precisam se reconciliar: a verdade é a função de geração mais o journal de edições (E1), e GPU e RAM são views materializadas dessa mesma fonte. Dois princípios continuam governando tudo: **GPU-driven** (a GPU decide o que existe e o que é desenhado) e **data-driven** (geometria e materiais são dados, não código).

## 1. Visão geral do pipeline (macro)

O trabalho é dividido estritamente entre a CPU (orquestração e estado) e a GPU (força bruta, geração procedural e montagem de geometria). A ponte entre os dois mundos é um par de **timeline semaphores** — um para a fila de computação, outro para a fila gráfica.

```
Thread Principal (streaming de chunks, draw, journal de edições E1)
        │  fila de prioridade
        ▼
Worker Thread (lotes de até 16 chunks — B4)
        │
        ▼
Timeline Semaphores (Vulkan 1.3) — Compute + Gráfica: aposentadoria dual de slots (B1)
        │ geração de dados                │ desenho do frame
        ▼                                 ▼
Compute Shaders (async) ──ocupação+paleta──▶ Task / Mesh Shaders
Generate → Scratch → Pack: paleta,          Culling hierárquico + geometria
ocupação, coarse e subdivisão;              on-the-fly via templates (Caminho B)
export denso u16 (C2)                               ▲
        │ readback (pós-timeline)                   │
        ▼                                           │
Ring de staging → Mirror RAM (C2)          apply_voxel_edits (E1)
ring host-visible → ChunkPages             flush do journal a 100 ms, no command
(bolha de simulação)                       buffer do frame, antes do render pass
```

*Figura 1 — Pipeline macro v3.0: CPU orquestra, GPU fabrica; o journal de edições (E1) alimenta o frame, e o mirror CPU (C2) recebe o grid denso por readback.*

**O que mudou na v3.0:** dois novos fluxos cruzam o pipeline. O journal de edições da thread principal é flushado em lotes e aplicado por um compute shader no command buffer do frame, antes do render pass (E1) — a edição aparece na malha no mesmo frame. E o compute de geração ganhou uma saída secundária: o grid denso de IDs que alimenta, por readback assíncrono, o mirror do mundo em RAM (C2). Permanecem da v2.0: a worker thread submete lotes reais de até 16 chunks por `vkQueueSubmit2` (B4) e o ciclo de vida dos slots é blindado contra corridas (B1, detalhado na Etapa 2).

## 2. Etapa 1: Chunk streaming incremental (histerese + cursor VS-17)

O jogador movimenta a câmera e o mundo precisa carregar. Para evitar que blocos apareçam e desapareçam na borda da visão (efeito sanfona), aplicamos histerese com três zonas de raio: **Visão (8)** — o que é desenhado; **Geração (9)** — o que existe em memória; **Descarga (10)** — o que é devolvido ao pool. Desde a VS-08 esses raios (e os lotes do worker) vêm de `vox.ini` com provisionamento runtime — ver o Manual Técnico §10.

**Fila de prioridade + orçamento incremental + ownership worker:** a VS-17 substitui a varredura síncrona por um cursor persistente com fatias de ~6 ms. Na VS-18 a worker é a única dona de `active_chunks`: streaming, completions/B1, mirror, E1 e visibilidade rodam nela (com `ve.pending_tasks` particionado em 64 buckets radiais de distância, vizinhos B2 pré-calculados em `ve.slot_neighbors[slot][6]` e `ve.mirror.mutex`/`ve.edit.mutex` desacoplados da `frame_mutex`). O handoff worker→main usa **3 `PublishSnapshotSlot`s sem bloqueio (`wait_published_cond` eliminado)**: `voxel_engine_request_frame` publica câmera/frame por troca atômica e a main adquire apenas um lease breve sob `frame_mutex` (`copy_published_ring` copia para o ring da placa apenas quando `publish_id` muda). O staging de `LightJob`s também roda fora da `frame_mutex` via `ve.light_stage_mutex` (`light_stage_jobs` na worker / `light_ring_write` na main), e a worker evita spinning usando `light_needs_staging` + sono adaptativo.

**Horizonte completo e câmera dinâmica:** em 2026-11-29 também foi corrigida a ausência do flag geométrico `TEMPLATE_FLAG_FULL_CUBE` em cubos carregados via `assets/blocks.json` (`mesh_is_unit_full_cube` em `voxel_assets.odin`) e o `far_plane` da câmera passou a escalar com `max(streaming.vision, lod.radius_coarse) + 3` chunks (`864 u` para `r=24`), habilitando o anel distante `r = 8..24` sem truncamento.

**Novo na v3.0 — duas bolhas independentes:** à bolha de render acima soma-se a bolha de simulação do mirror CPU (Etapa 7), centrada nos agentes ativos e com raio próprio. Um chunk pode existir na VRAM sem existir na RAM (horizonte distante) e vice-versa (uma sala atrás da câmera onde um NPC está).

**Física de gameplay sobre o mirror (VS-19, ADR-F1):** o primeiro consumidor autoritativo da bolha de simulação é o solver de física CPU-side (`physics.odin`), executado na thread principal em passos fixos (1/60 s, teto de 5 passos/frame). Corpos AABB varrem o mundo eixo a eixo sobre o bitmask `solid` + tabela `PhysicsDefinition` (CPU-only, carregada do `blocks.json`), com sliding, step-up e grounded recalculado por contato; o apoio em terreno aberto usa o `ChunkPage.heights` como fast-path com fallback ao sweep, e as 1.024 colunas passam a ser **medidas do bitmask na materialização** (o ring de export do binding 20 permanece apenas como reserva futura). O desconhecido nunca é ar: o corpo congela sem deslocamento parcial e coalesce o pedido de página para a worker; o raycast DDA (tri-state hit/miss/unknown) decide atingibilidade pela tabela, alcançando plantas não-sólidas. Detalhes no Manual Técnico §13.

**Interação de gameplay sobre o solver (VS-20, ADR-G2):** a mira central (DDA origem câmera/direção view, 12 u) roda uma vez por frame na main após física/câmera e publica o voxel-alvo num UBO dinâmico de 16 B (binding 21, fragment); o realce é um tint por `floor(world_position)` no `shade_voxel`, bit a bit inerte sem alvo. Cliques consomem o mesmo snapshot (esquerdo coloca pedra id 3 em `hit+normal` com guardas de destino/AABB do jogador; direito remove o hit) pelo intake E1, e SPACE aplica impulso de 1,5 bloco ao corpo grounded — tudo via bus da VS-07, sem callback GLFW executando física/edição. Detalhes no Manual Técnico §14.

**Texturas por face, orientação corrigida e mipmaps (VS-21/ADR-T5, VS-29/ADR-T6):** decode via `stb_image` (RGBA8) com flip explícito de linhas, registry de blocos de 80 B (`albedo_faces[6]` em ordem `FACE_NORMALS`) e cadeia de mipmaps gerada deterministicamente na CPU (`src/engine/texture_mips.odin`, box filter `REPEAT` com suporte a ímpares, RGB ponderado por alfa e busca binária Q8 para preservar cobertura do alpha-test), validada por readback multi-nível com hash FNV-1a por nível (JSON e built-in). O sampler único (`create_block_texture_sampler`) preserva `magFilter = NEAREST` e configura minificação/mip/anisotropia opcional pela seção `[textures]` do `.ini` (padrão `trilinear`, `anisotropy=8`; `mipmaps=false` reproduz exatamente a VS-21); o fragment calcula derivadas no topo antes de `lod_transition_discard` e amostra via `SampleGrad`, enquanto `rt.slang` usa `SampleLevel` explícito no último nível via `RtGlobals.albedo_mip_level`. Detalhes no Manual Técnico §15.

**Bolhas e slots (B5 absorvida pela VS-08; desacoplamento Etapa 1 em 2026-11-29):** os slots de chunk deixaram de ser um teto fixo de 4.096 e passam a ser derivados em runtime (VS-08, emendada 2026-11-06: `⌈|esfera(unload)| × 1,05⌉`). A partir de 2026-11-29, com o LOD ativo cobrindo o horizonte (`lod.radius_coarse`), a residência FULL (`full_radius_vision`/`full_radius_generation`/`full_radius_unload`) é derivada de `lod.radius_full`, `simulation` e `lighting.path_tracing_radius` (evitando provisionar geometria FULL até `streaming.unload` distante), enquanto `vram/light_pool` passa a ter um pool próprio de `light_resident_slots` (`light_radius`/`light_unload_radius`, empacotado nos 16 bits superiores de `chunk_grid` e `LightJob.packed_slots` e aposentado pela timeline gráfica). `config_validate_machine` deduplica `heapIndex` ao somar budgets Vulkan e contabiliza `light_pool`, alvos RT/G-buffer de tela, pools esparsos e rings de UI no cálculo `config_device_bytes_required`.

**Chunks vazios virtuais (VS-10, ADR-V1, 2026-11-06):** chunk que conclui a geração composto só de ar deixa de ocupar slot, de ser publicado e de despachar builder — vira um registro `EMPTY` no map de chunks, sem slot (`storage_slot_index` inválido), custando só índice na CPU. O pack exporta as flags de cada chunk num buffer host-visible minúsculo (`chunk_result_flags`, binding 18) e o handler de conclusão (já ordenado pela timeline, B1) devolve o slot ao pool no instante da conclusão quando `CHUNK_FLAG_EMPTY` e não há edições pendentes. Edição em chunk `EMPTY` materializa o chunk (aloca slot + geração + pendência do E1, com retry por frame se o pool estiver seco); ar-em-ar é no-op. No terreno atual ~metade da bolha de visão é ar puro (medido: 9,5–11 mil chunks `EMPTY` com vision=20 em câmera alta, readback da fila caindo de ~3,9 mil para 1.911 itens por frame).

## 3. Etapa 2: A ponte (Vulkan 1.3 Sync)

A submissão de trabalho usa **timeline semaphores** e o `vkQueueSubmit2`. Em vez de bloquear a CPU esperando a placa, usamos frames em voo num sistema de anel: lotes de compute são despachados e incrementam um valor na linha do tempo; a worker lê esse valor para saber quando um chunk pode sair de GENERATING para CACHED. Na fila gráfica, a GPU só lê blocos cuja fabricação já foi sinalizada (tanto `computeTimelineSemaphore` quanto `coarse_timeline_semaphore`). No handoff lock-free de 3 snapshot slots, a main consome o `publish_id` mais recente com `compute_value`/`coarse_compute_value` compatíveis, mantém `visible_chunks_mapped`/`coarse_visible_chunks_mapped` sincronizados por slot de frame (`gpu_ring_publish_id[ring_slot]`) e a reescrita do ring só ocorre após `vkGetSemaphoreCounterValue` confirmar a conclusão de `frames_in_flight` frames atrás. No E1, cada slot de `EditRingCounts` guarda seu `submitted_timeline_value` para que `edit_collect_feedback` leia o resultado exatamente uma vez após a conclusão gráfica.

### 3.1 Correção B1 — ciclo de vida dos slots

**O defeito original:** ao descarregar um chunk ainda em geração, seu slot voltava de imediato ao pool livre enquanto a GPU podia ter um lote de compute em voo escrevendo nele — e, pior, um chunk recriado na mesma coordenada herdava o slot e era promovido indevidamente (problema ABA). A solução combina três mecanismos:

- **Geração por slot (anti-ABA):** cada alocação incrementa um contador de geração; conclusões só são aceitas se coordenada, slot e geração baterem.
- **Claim atômico:** a worker publica o lote submetido no mesmo trecho crítico em que retira a tarefa da fila — toda tarefa está em exatamente um dos dois conjuntos, nunca em ambos.
- **Aposentadoria dual:** slots de chunks em GENERATING são liberados contra a timeline de compute do lote que os referencia; slots CACHED/RENDERABLE aposentam pela timeline gráfica (Figura 2).

```
UNLOADED → GENERATING → CACHED ⇄ RENDERABLE
              │            (entra no raio de visão → RENDERABLE;
              │             sai do raio/histerese → CACHED)
              ├─ descarregar em GENERATING: aposentadoria pela timeline de COMPUTE
              └─ descarregar em CACHED/RENDERABLE: aposentadoria pela timeline GRÁFICA
```

*Figura 2 — Máquina de estados com aposentadoria dual (B1).*

## 4. Etapa 3: Geração e compactação (GPU Compute)

Quando a GPU recebe o lote, ela opera em duas fases via Compute Shaders, transformando matemática procedural num formato binário compacto. A primeira fase (**generate**) materializa um scratch denso temporário de 131 KB por chunk (1 uint por voxel); a segunda (**pack**) comprime tudo nas estruturas definitivas do slot. Na v3.0 o generate ganha uma terceira saída, condicionada à bolha de simulação: o **export denso u16** que alimenta o mirror CPU (Figura 3).

```
1. Generate (ruído procedural) → Scratch denso (131 KB — 1 uint/voxel) → 2. Pack (128 threads/chunk)
                                              │                             │
                                              └──▶ Export u16: grid denso y-major (C2, só bolha de simulação)
                                                   Fases do pack:
                                                   A  ocupação do brick + presença de blocos + custo geométrico pior-caso (Caminho B)
                                                   B1/B2  coarse cells + scan de prefixo (popcount) → ranking da paleta sem busca linear
                                                   B3  paleta no header — INVARIANTE: slot 0 = AR; overflow → flag + contador
                                                   C  planos de material (índice = rank + 1) + bits de subdivisão por brick
```

*Figura 3 — Fluxo generate → scratch → pack, com as fases do pack completo (B3) e a ramificação de export denso (C2).*

**Correção B3 — pack completo:** o pack shader era um esboço; agora implementa quatro fases reais. A paleta é montada por ranking de prefixo popcount — cada voxel descobre seu índice em O(1), sem busca linear. Duas invariantes:

- **O slot 0 da paleta é sempre AR.** Sem isso, voxels de ar decodificariam como o primeiro bloco sólido e o mesh shader desenharia geometria no céu. Capacidade efetiva: 255 tipos + AR.
- **Overflow vira dado, não corrupção:** chunks com mais de 255 tipos recebem a flag `CHUNK_FLAG_PALETTE_OVERFLOW` e contam os excedentes em `special_voxel_count` (degradam para ar na renderização — seguro por construção).

**Caminho B — custo geométrico por brick:** como cada voxel pode ter uma malha customizada, o pack também soma o custo pior-caso de geometria de cada brick e grava 2 bits de subdivisão por brick na região de ocupação (Etapa 4).

**Biomas procedurais data-driven (VS-22, ADR-B12 — aprovada, Opção A):** a composição do terreno (hoje hardcoded: dois ruídos fixos e blocos grama/terra/pedra) passa a vir de `assets/biomes.json` — biomas com centro climático (temperatura/umidade), pilha de camadas de ruído e blocos de superfície/subsolo/fundo, classificados por distância eíclidiana contínua com blending no ecótono (sem paredões entre biomas). Config padrão: 5 biomas (planícies, deserto, pantano, gelado, montanhoso), sem vegetação. Detalhes na spec VS-22.

## 5. Etapa 4: Culling e geometria on-the-fly (mesh shading)

No loop gráfico, enviamos um único comando: `vkCmdDrawMeshTasksEXT`. Daqui em diante não há CPU, vertex buffers ou index buffers.

### 5.1 O task shader (o filtro)

Cada workgroup de 128 threads avalia um chunk visível: células grossas vazias descartam 512 voxels de uma vez; bricks vazios morrem na word de ocupação. O task shader lê os bits de subdivisão gravados pelo pack e despacha 1, 2 ou 4 mesh groups por brick, conforme o custo geométrico — bricks leves (cubos) seguem em grupos de 32 voxels; bricks com malhas complexas (escadas, móveis) usam grupos de 16 ou 8, garantindo o orçamento de hardware de **256 vértices / 192 triângulos por grupo por construção**, e não por sorte.

### 5.2 O mesh shader (a usina) e o Caminho B

**Correção B2 — fronteiras:** leituras que cruzam a borda do chunk são redirecionadas à ocupação real dos 6 vizinhos (publicada por frame pela CPU). Faces internas entre chunks sólidos não são mais emitidas em dobro. Como a geometria é refeita a cada frame, um vizinho ainda em geração é tratado como ar e a face some sozinha no frame em que ele concluir — sem dirty flags. Desde a VS-10, vizinhos no estado `EMPTY` (chunk de ar virtual, sem slot) publicam `NEIGHBOR_SLOT_INVALID` — que o shader já trata como ar — com resultado visual idêntico ao chunk de ar com slot.

**Culling de frustum e oclusão por Hi-Z em duas fases (VS-06/ADR-B11, VS-30/ADR-HIZ1):** os compute builders (`build_work_queue`, `build_coarse_work_queue`, `build_heavy_queue`) derivam os 6 planos do frustum (Gribb-Hartmann) da `view_projection_matrix` já presente nos push constants — a mesma matriz que leva `clip_position` no mesh shader — e aplicam culling conservador (p-vertex) na ordem vazio → frustum → oclusão estrutural B2 → Hi-Z:
- **Fase 1 (oclusores):** testa cada chunk 32³ e cada brick 4×2×4 (ou região coarse 8³ / meshlet heavy) contra a pirâmide Hi-Z do frame N−1 (`HiZGlobals.prev_view_projection`, quando `hiz_valid == true`); sobreviventes entram no trecho `[0 .. phase1_count)` da fila principal e candidatos rejeitados pelo Hi-Z são gravados nos buffers transientes 1× de rejeitados (`hiz_rejected_*`, acessados por BDA via `HiZGlobals`). Em seguida, **`draw_mesh_p1`** (G-buffer MRT direto com `CLEAR` 1.0 → `STORE`, `depthWriteEnable = true`, `CompareOp::LESS`) rasteriza e sombreia `[0 .. phase1_count)` em um único pass (`shade_voxel`), eliminando o `depth_prepass` duplicado.
- **Pirâmide Hi-Z (`hiz.slang`):** `hiz_build_p1` (`hiz_build_mip0` + `hiz_downsample`, standalone com `hizPipelineLayout` de 3 Push Descriptors + 16 B push constants) constrói uma pirâmide `R32_SFLOAT` em meia resolução (`ceil(w/2) × ceil(h/2)` até `1×1`) com redução `MAX` (Standard-Z `LESS`), pegada conservadora 3×3 quando a dimensão fonte é ímpar e amostragem `VK_SAMPLER_REDUCTION_MODE_MAX` quando `samplerFilterMinmax` é suportado (fallback determinístico 4× `Load`).
- **Fase 2 (desoclusão sem pop-in):** os builders P2 (`*_p2_chunks`, `*_p2_bricks`/`*_p2_regions`/`*_p2_items`, `finalize_*_p2`) rodam via `vkCmdDispatchIndirect` sobre os rejeitados contra a pirâmide Hi-Z do frame N (`view_projection_matrix` atual) e anexam os sobreviventes no trecho `[phase1_count .. total_count)`. **`draw_mesh_p2`** (`LOAD` → `STORE`, specialization constant `MESH_PASS_PHASE = 1`, `HIZ_P2_INDIRECT_X_WORD`) rasteriza e sombreia apenas os desocluídos diretamente no mesmo G-buffer MRT (`shade_voxel`, `depthWriteEnable = true`, `CompareOp::LESS`), e `hiz_build_p2` atualiza a pirâmide para o frame N+1. Invalidação automática no frame 0, após resize, corte de câmera (`dist² > RT_CAMERA_CUT_DISTANCE_SQUARED`) ou `[occlusion] hiz=false` (alternável em runtime por **F4**). Todos os shaders Slang compilam por padrão em `-O3` (`VOX_SHADER_DEBUG=1` para `-g2 -O0`), o mesh shader `build_brick_mesh` usa cache `groupshared` de solidez 7 words + caminho analítico rápido para cubos sólidos + prefix-sum de wave, e o mesh coarse aplica backface culling por câmera no shader e `CullModeFlags::BACK` no hardware.

**Caminho B — templates de malha:** a geometria deixou de ser um switch hardcoded (CUBO/PLANTA) e virou dado. Uma tabela global de templates em SSBO descreve, para cada tipo de bloco, vértices e triângulos. Cada triângulo carrega uma tag de culling: colado numa face do voxel (some quando o vizinho é sólido ou a câmera está atrás) ou interior (nunca culpado). O cubo e a planta são apenas os templates 1 e 2; mods registram novos sem tocar nos shaders.

**Regra do voxel unitário:** todo voxel ocupa exatamente 1 unidade³; os vértices de um template vivem em [0,1]³ — validado no carregamento. Se um objeto precisa de mais espaço (porta, cama, mesa), ele é dividido em múltiplos voxels, cada um com seu template-parte. Orientações (0°/90°/180°/270°) são um campo de rotação do bloco, não IDs novos.

## 6. Etapa 5: Orientação a dados e PBR (fragment)

Para o jogo não ser engessado, o motor é data-driven: durante o loading, a CPU lê os mods e envia à GPU um SSBO (Dicionário Global) com textura, rugosidade, template de malha e propriedades de luz de cada bloco — ao lado da tabela de templates, que segue o mesmo princípio: geometria também é dado.

Desde a **VS-12 (ADR-A1)** esse data-driven deixou de ser promessa: `assets/blocks.json` (versionado na raiz, copiado para `bin/assets` pelo `vox run`) define **objetos de malha** reaproveizáveis (vértices/triângulos/cull_tags/UVs), **objetos de textura** (PNG única por bloco) e **blocos** com referências por nome; o carregador (`src/engine/voxel_assets.odin`, parse `core:encoding/json`, decode `core:image/png`) formata tudo nos contratos atuais do pipeline (`MeshTemplate` 32 B + pools, `BlockDefinition` 48 B, registry) e o upload GPU decide no init: JSON presente → templates/registry definidos + `Texture2DArray` de albedo com uma camada por textura (ordem de definição); ausente → warning + built-ins (cubo/planta) + paleta procedural (paridade total com builds anteriores, verificada pixel a pixel). Validações (bounds [0,1]³/[0,1]², ≤32v/≤24t, cull_tags 0..5|7, ids 1..255 sem duplicatas nem 0 — AR, contrato do worldgen ids 1–3, dimensões uniformes ≤256×256, capacidades 256) rodam **antes** de `CreateEngine` (erro fatal sem janela) e têm espelho offline em `tools/sim/assets_check.py`.

O albedo é amostrado por **UVs por vértice** vindas dos templates de malha (VS-11, ADR-U1): cada template pode carregar um pool de UVs (`template_uvs`, binding 19, paralelo a `template_vertices`) e o mesh shader escreve a UV no `MeshVertex` (`TEXCOORD0`); o fragment calcula `AlbedoGradients` (`ddx`/`ddy` de `uv` e `world_position`) e a normal por derivadas no topo — **antes** de `lod_transition_discard` e de qualquer branch — e amostra a camada `albedo_faces[face_index]` por `SampleGrad` (UV quando presente, ou fallback **triplanar** quando a sentinela `(-1,-1)` é emitida). O sampler único preserva magnificação `NEAREST` e usa minificação/mipmaps/anisotropia configuráveis por `[textures]` (VS-29). **Limitação conhecida (B7):** o sombreamento atual é Lambert + emissão; as texturas PBR (roughness/metallic) já chegam à GPU mas ainda não são amostradas — o dummy PBR de 1×1 acompanha ambos os caminhos. **Questão aberta:** semântica de UV sob rotação yaw (unwraps precisam ser simétricos à rotação ou exigir templates por rotação).

### 6.1 G-Buffer Mínimo de Guias, Wavefront Path Tracing e ReSTIR GI (VS-24, `vram-gbuffer-wavefront-pt`)

A saída de cor do fragment foi deslocada para um **composite** fullscreen: `RenderTargets` é único global (sem duplicação por `frames_in_flight`) e o pass principal (`shade_voxel`) escreve um **G-Buffer Mínimo de Guias** com 2 MRTs + depth (`depth_buffer[2]` `D32_SFLOAT` ping-pong com reconstrução de `world_position` via `inv_view_projection_matrix`, `guide_normal_block[2]` `R32_UINT` ping-pong com normal octaédrica 20 bits + `block_id` 12 bits, e `albedo_roughness` `R8G8B8A8_UNORM`; céu = `block_id 0`). Os intermediários HDR (`rt_radiance` em meia largura, `rt_filtered_output`, `rt_denoise_scratch`, `direct_radiance`, `direct_filtered`) usam `B10G11R11_UFLOAT_PACK32` (fallback `RGBA16F`) e compartilham blocos VMA via aliasing transiente real no `vox-framegraph`.

O transporte indireto (1 bounce difuso, 1/2 resolução checkerboard) roda em **Wavefront Path Tracing** (`wavefront_pt.slang`) com filas compactadas por `WavePrefixCountBits` + `vkCmdDispatchIndirect` e buffers BDA aliased no Frame Graph (`wf_ray_queue` 24 B aliased com `wf_shadow_queue` 28 B; `wf_hit_queue` 24 B aliased com `gi_reservoirs_temp` 24 B; `wf_counters` 64 B): **`wf_raygen`** → **`wf_intersect`** (DDA hierárquico para cubos, sparse vmesh e heavy) → **`wf_hit_shade`** (albedo no mip reduzido, emissão e seleção estocástica unbiased Sol/1-light NEE via World-Space Light Grid) → **`wf_shadow_traverse`** (visibilidade booleana acumulando em `rt_radiance`). Em seguida, **ReSTIR GI** em 1/2 resolução (`gi_restir_temporal` + `gi_restir_spatial` sobre reservatórios persistentes `gi_reservoirs_a/b` de 24 B/px, Jacobian geométrico e validação de visibilidade) alimenta **`rt_denoise_0/1/2`** (`rt.slang`, à-trous 5 taps em cruz guiado por `depth` + `guide_normal_block`), consumido pelo `composite`. `RtGlobals` (**384 B**, Set 1 binding 7) carrega `inv_view_projection_matrix`, `prev_inv_view_projection_matrix` e todos os ponteiros BDA de luz/Wavefront/ReSTIR GI. O orçamento total de buffers de tela em 1080p cai de `~532 MiB` para `~228,13 MiB` (`<= 240 MiB`), com `DIRECT_RESERVOIR_BYTES = 16` e `provisioned_device_bytes` real em `config.rs`. **F10** liga/desliga a GI e **F12** cicla o debug do composite; histórico invalidado por edição E1, corte de câmera e resize. Detalhes no Manual Técnico §16.

### 6.2 LOD do raster por mesh coarse (VS-27, ADR-LOD1)

O horizonte do raster primário dobrou (12 → 24 chunks) sem ampliar streaming, física ou raios: dois anéis de representação. Até `lod.radius_full` (8) o pipeline full atual é intocado (com `full_radius_vision`/`generation`/`unload` derivados de `lod.radius_full`, `simulation` e `lighting.path_tracing_radius` em vez de alocar geometria FULL para todo o `streaming.unload`); de 8 a `lod.radius_coarse` (24) o raster usa uma aproximação 4× por **grade coarse 8³ por chunk** (célula = 4³ voxels, índice x-contíguo `x|z<<3|y<<6`, occupancy de 16 words + 512 materiais u16 + header de 16 B por slot — sem paleta B3, planos ou mirror). A fila coarse ordena offsets priorizando a banda de superfície (`|dy| <= 4` primeiro), salta tasks obsoletas em O(1) com compactação em descarga e submete até `4 × 64` chunks sem bloqueio (`COARSE_BATCHES_IN_FLIGHT × COARSE_CHUNKS_PER_BATCH`); `cached_entries` e `slot_neighbors` incrementais alimentam `coarse_lod_publish_visible` sem lookups de hash map. A geração roda na fila de compute com **timeline própria** (contador/lotes separados do B1 full, mesma disciplina claim=lote=timeline) e agrega 4³→1 com o **mesmo worldgen** (`worldgen.slang`, extraído da geração full): célula ocupada se algum voxel fonte é opaco e `FULL_CUBE`, ou se ao menos `COARSE_CUTOUT_MIN_VOXELS` (6) dos 64 são cubos recortados, como folhas; material é a moda com desempate pelo menor ID; AR, translúcidos, plantas e vmesh não-cúbicos não ocupam. Células de folhas são desenhadas opacas. O ciclo de vida espelha B1: geração aposenta pela timeline de compute, slot publicado aposenta pela gráfica, conclusões validam coord+slot+geração.

A fila coarse é própria (state de 8 words + `visíveis×64` itens por frame; item `visible16|região6|transição2`), com `build_coarse_work_queue` (frustum de chunk, descarte uniforme de chunks 100% soterrados com 6 vizinhos sólidos, frustum por região `2³`, `coarse_region_has_exposed_face` e prefix sum em `groupshared` para 1 único `InterlockedAdd` por chunk visível) e `finalize` gerando o indirect. O mesh shader faz **greedy particionado por região 2³** (12 planos = 6 direções × 2 camadas; fusão 2×2 só dentro do plano com mesmo material), com culling de faces contra a grade global de 8³ e redirecionamento aos 6 vizinhos coarse (ausente = ar); o pior caso sem fusão é 48 quads = 192 vértices/96 triângulos por região — dentro de 256/192 **por construção**. O fragment é o `shade_voxel`/`depth_prepass` do full (iluminação lê só o `chunk_grid` full; além dele vale o miss/céu existente).

A fronteira full↔coarse usa **histerese sticky** (banda `radius_full ± h/2`, mesmo mapa consultado pelos dois publishes na worker) e **transição dither de 250 ms**: Bayer 4×4 complementar (modo sai/entra + peso 0..255 por vértice, mesmo teste no depth pre-pass e no G-buffer, discard antes do shading), com pesos reescritos por frame nos rings enquanto a transição dura, início somente com ambos os níveis prontos, reversão sem flash e cancelamento em teleporte/recenter. E1 aplicado no full marca o coarse **dirty** e regenera em **slot novo** agregando do próprio slot full (que carrega as edições materializadas), com swap atômico, aposentadoria gráfica do slot antigo e coalescing por revisão; edição endereçada a chunk coarse-only permanece pendente no E1 e é reportada stale. Se o full já foi descarregado quando o lote é enviado, a regeneração usa o worldgen com as alterações registradas em `WorldEditStore`. O coarse continua desenhando a malha anterior enquanto regenera, desde que o full não possa cobrir o chunk. Sombras, AO, block light, GI e path tracing permanecem no streaming full (VS-23/VS-24 inalteradas). Detalhes no Manual Técnico §17.

### 6.3 Iluminação unificada por entidades e luzes de área / Aura (VS-31, ADR-L2)

Substituindo o modelo pontual hardcoded anterior, todo emissor — blocos declarados em `assets/blocks.json` (`"emitters"`, `"light"`, `"emission"`, `"cast_shadows"`), entidades dinâmicas submetidas por `voxel_light_submit_entity` (como a tocha do jogador em `F6`) e futuras partículas GPU — converge para um único contrato **`LightInstance` (64 B)** e dicionário **`LightEmitterDefinition` (80 B)** (Set 0 binding 40) nos quatro perfis ópticos **`Point`**, **`Spot`**, **`Directional`** e **`Aura`** (luz suave difusa em caixa/elipsoide sem singularidade $1/d^2$ e com penumbra física proporcional à extensão).

- **Descoberta B1 sem teto artificial:** `pack_chunk` (`voxel.slang`) e `dirty_bricks` de `apply_voxel_edits` (`edit.slang`) mantêm `chunk_emitter_masks` (`33 words/slot` em Set 0 binding 41). Por frame, `entity_light.slang` coleta `dynamic_entity_lights` (`light_collect_dynamic`) e varre os chunks visíveis descartando `EMPTY`/`sumário == 0` em 1 leitura (`light_collect_chunks`), aplicando flicker/pulso em GPU e coalescendo múltiplos voxels `Aura` idênticos do mesmo brick.
- **World-Space Light Grid 3D e `light_id_table`:** `light_grid_count` → `light_grid_allocate` → `light_grid_scatter` constroem uma grade `64×32×64` células de `8×8×8 u` centrada na câmera e uma tabela hash aberta de `65.536` entradas por `stable_id` de 20 bits (rastreando luzes móveis com zero ghosting e descartando blocos removidos por E1 em 1 frame).
- **ReSTIR DI + NEE no RT + Visibilidade:** sob `[lighting] direct_restir=true` (`F3`), o solver usa os buffers `di_reservoirs_a/b` (`16 B/px`) via BDA em `RtGlobals` + imagens `direct_radiance`/`direct_filtered` (`RGBA16F`) via Push Descriptors no Set 1 para resolver iluminação direta escalável com RIS inicial na célula, reuso temporal validado, 3 vizinhos espaciais sem loop de correlação e 3 passes à-trous (`0,029 ms` coleta + `0,051 ms` grid + `0,626 ms` ReSTIR + `0,527 ms` à-trous médios na captura `VS-31`; os passes espacial e à-trous rodam só nos blocos de 8×8 com luz por perto, `di_tile_activity`); sob `direct_restir=false`, avalia o fallback determinístico Top-K por célula. `trace_occluded_emitter` (`lighting.slang`) e `trace_ray` (`rt.slang`) ignoram blocos `TRANSPARENT` sem `CAST_SHADOWS`, evitam auto-oclusão com `ignore_emitter_voxel` e aplicam `shadow_max_distance` (incluído em `desired_full_vision`; anel coarse `VS-27` sem raios). `rt_trace` consulta a World-Space Light Grid para 1-light NEE na GI difusa. `[lighting] legacy_block_light=false` (default) omite `light_pool`/`light_jobs` e economiza ~244 MiB líquidos de VRAM device-local vs baseline.

## 7. Etapa 6: Edição de voxels (E1) — novo na v3.0

Quebrar um bloco, construir uma parede, abrir um túnel: toda alteração do mundo, de qualquer origem (input do jogador, IA, física, script), vira uma única chamada — `request_voxel_edit(world_voxel, block_id)`. Daí nasce o **journal de edições**: um stream append-only com dedup «última escrita vence» por voxel, flushado em lotes a cada 100 ms (configurável; 0 = todo frame, e um flag força o flush imediato para ações de latência mínima).

**Aplicação no mesmo frame:** o flush agrupa as edições por chunk (lotes de 16B por chunk; edições packed em u32) e despacha o compute `apply_voxel_edits` no próprio command buffer do frame, antes do render pass, com barreira COMPUTE → TASK|MESH. Como a malha é refeita on-the-fly a cada frame, a geometria já nasce refletindo a edição — não existe dirty flag nem re-mesh assíncrono, e o culling de fronteira (B2) se ajusta sozinho porque o vizinho lê a ocupação ao vivo.

- **Paleta dinâmica com refcount:** o header do chunk ganhou um contador de referência por entrada de paleta (256 × u8). Uma edição que introduz um bloco novo aloca um slot livre por CAS; a que remove o último voxel de um tipo libera o slot (reciclagem preguiçosa com tombstones). A invariante do B3 é preservada: o slot 0 (AR) nunca é reciclado.
- **Tetos de segurança:** 4.096 edições por flush, 256 chunks por flush, 1.024 edições por chunk por flush — o excedente espera o próximo ciclo. Chunks em geração não participam do lote (preserva o B1); suas edições ficam pendentes e reintegram quando o chunk conclui.
- **Feedback:** um ring de resultados (lido 2 frames depois) reporta edições aplicadas, no-ops e rejeições — chunks em overflow de paleta são somente-leitura e rejeitam com código próprio. É esse canal que o mirror (Etapa 7) usa para reconciliar.
- **Journal mantém o heightmap (VS-13):** a aplicação dual no mirror (mesma sequência do flush, Etapa 7) atualiza, por edição, o campo `ChunkPage.heights` — colocar sólido acima do topo da coluna sobe a altura; remover o bloco do topo rescanza a coluna (32 leituras do bitmask) para o novo topo; demais casos não tocam o campo. O `apply_voxel_edits` da GPU não mantém heightmap (C2: o ring só alimenta o materialize; o journal é a verdade).

## 8. Etapa 8: Input intermediado por eventos, gravação e replay (VS-07) — novo na v3.0

Toda interação usuário↔aplicação é intermediada por um **bus de eventos** (`src/engine/events.odin`): os callbacks GLFW (teclado, mouse, botões, fechamento da janela) são produtores puros — sem contexto de runtime, sem alocação, sem efeitos — que apenas empurram eventos tipados numa fila anel de 4.096 entradas. Uma vez por frame, após `glfw.PollEvents()`, o loop principal **drena** a fila: acumula os eventos JSONL em buffer de memória (`record_buffer` com flush periódico a cada `32 KiB` ou `1.000 ms`, além de `events_flush` no shutdown/fast-exit — eliminando stalls de I/O síncrono por evento em `events_drain`) para `bin/debug/<versao>/events/events_<timestamp>.jsonl` e despacha aos handlers registrados por tipo.

- **Tempo de emissão relativo:** todo evento carrega `t = glfw.GetTime() − t0` (t0 fixado no fim da inicialização); eventos de um mesmo dreno compartilham o `t` do dreno.
- **Polling eliminado:** o conjunto de teclas pressionadas é estado derivado de `KeyPress`/`KeyRelease`; o movimento WASD (SHIFT ×8, diagonal normalizada, `speed × deltaTime`) consome esse estado. Rotação de câmera sai do handler de `MouseMove` (delta, sensibilidade 0.07).
- **Comandos no mesmo pipeline:** `TeleportTo`, `LookAt`, `AddBlock`, `RemoveBlock` (journal E1), `ToggleTelemetry`, `TelemetrySnapshot` e `Wait` são eventos como quaisquer outros — gravam e replayam igual.
- **Replay best-effort 1×:** `--replay <arquivo.jsonl>` carrega e valida o arquivo antes de criar a janela (ausente/ilegível ou JSON inválido na linha 1 = fatal, exit ≠ 0); um cursor ordenado por `t` despacha os devidos a cada frame. `KeyPress{duration}` agenda o `KeyRelease` em `t + duration`; `Wait{seconds}` segura o cursor. Linha inválida ou tipo desconhecido é pulada com warning e contagem no sumário — nunca fatal. `--exit-after-replay` fecha a aplicação ao fim do stream; `--record`/`--no-record` controlam a gravação (default ligada, inclusive durante replay, sempre com o tempo da sessão corrente). O validador `tools/sim/events_check.py` verifica qualquer arquivo (schema por tipo, `t` monotônico).

## 9. Etapa 7: Mirror CPU-side (C2) — novo na v3.0

**Motivação:** pathfinding de NPCs, física, colisão de câmera, ferramentas de debug e serialização de save precisam responder «que bloco há em (x,y,z)?» na CPU — sem stall de readback e sem entender o formato packed da GPU (bitmask + paleta + planos, ótimo para culling, péssimo para consulta pontual). O C2 mantém uma segunda materialização do mundo em RAM, otimizada para leitura, atualizada pelo mesmo journal que alimenta a GPU.

**O princípio que evita a dupla autoridade:** nem a VRAM nem a RAM são «a verdade». A verdade é o worldgen (semente/função) mais o journal de edições, append-only. GPU e CPU são views materializadas dessa fonte — a primeira no formato packed de render, a segunda num grid denso de consulta (Figura 4). Como ambas aplicam exatamente a mesma sequência de edições (mesma ordenação, mesmo dedup), elas convergem por construção; um contador de versão por chunk (`edit_seq`) permite verificar isso em build de debug.

```
              A VERDADE: worldgen (semente/função) + JOURNAL de edições
              append-only · dedup última-escrita-vence · ordenado por chunk
                │ edições: flush E1 (100 ms)        │ edições: aplicação imediata
                ▼                                    ▼
   View de RENDER — VRAM (GPU)          View de GAMEPLAY — RAM (CPU)
   slot packed: ocupação+planos+        ChunkPage: grid denso u16 + bitmask solid
   paleta+coarse · slots derivados de   ~500 chunks ≈ 34 MiB · bolha de simulação ·
   ⌈|esfera(unload)|×1,05⌉ (4.378 nos     formato otimizado p/ consulta voxel(x,y,z)
   defaults) · bolha de render ·        ▲
   formato otimizado p/ culling e mesh          │ readback: export u16 → ring host-visible
                └──────── Compute generate (GPU) ┘ → memcpy + replay do journal pendente
                    produz o grid denso + o formato packed
   mesma sequência de edições nos dois lados → convergência por construção (edit_seq paritário)
```

*Figura 4 — Dupla materialização: a verdade é worldgen + journal; GPU e RAM derivam views independentes, em formatos e bolhas próprios.*

**Formato da página:** cada chunk espelhado ocupa uma ChunkPage de ~70,1 KiB (Figura 5; emenda VS-13 2026-11-07, era 68,1 KiB): grid denso de 32³ u16 (ID de bloco direto — sem paleta na RAM, o que elimina toda divergência de paleta e faz a query de ponto custar um único load), mais um bitmask de sólidos de 4 KiB derivado do dicionário de blocos, que responde a consulta mais frequente de todas («ocupa espaço?») testando 32 voxels por load, mais o **heightmap da coluna** (VS-13): 1.024 u16 de 2 KiB, índice z-contíguo `x | z<<5`, guardando o y do sólido mais alto de cada coluna (`0xFFFF` = coluna vazia) — a altura do chão vira consulta O(1) e o journal do E1 o mantém (colocar acima do topo sobe; remover o topo rescanza 32 leituras; demais casos inalterados). A indexação do grid denso é **y-major**, de modo que uma coluna vertical inteira são 64 bytes contíguos — uma linha de cache.

```
ChunkPage — 32³ voxels · total ≈ 70,1 KiB · alinhada a 64 B · alocada em pool de tamanho fixo
┌ Header — 64 B: coord[3], edit_seq, state, pending
├ Bitmask solid — 4 KiB ([1024] u32, 1 bit/voxel, derivado do BlockDefinition)
├ heights — 2 KiB ([1024] u16, índice z-contíguo x|z<<5, y do topo sólido; 0xFFFF = vazia) [VS-13]
└ ids — 64 KiB ([32768] u16, grid denso y-major, block ID direto, sem paleta)
Índice y-major: idx = y | z<<5 | x<<10 → coluna vertical = 64 B contíguos (1 linha de cache)

Estados: PENDING_READBACK → (timeline + memcpy + replay pending) → MATERIALIZED → (saiu da bolha) → EVICTED
```

*Figura 5 — Layout da ChunkPage e sua máquina de estados.*

**Como a página nasce:** o compute de geração escreve o grid denso como saída secundária; após o signal da timeline do lote, uma cópia assíncrona o traz para um ring de staging host-visible; na confirmação, um memcpy o instala numa página do pool e as edições que chegaram enquanto isso são reaplicadas do journal — a página só então abre para leitura. Latência típica de 1–3 frames; o export é condicionado à bolha de simulação, então chunks do horizonte nunca pagam o custo.

> **Nota de implementação (2026-11-03):** a versão final no código simplificou esse fluxo — o generate escreve **direto num ring host-visible de 64 slots × 64 KiB (4 MiB), binding 16** (a escrita do shader É o readback), sem `export_pool` device-local nem `vkCmdCopyBuffer`. Requer `storageBuffer16BitAccess`.

**Bolhas independentes:** a bolha de render (slots de VRAM derivados de `⌈|esfera(unload)| × 1,05⌉` — emenda VS-08 2026-11-06, era generation; raio de visão configurável) e a bolha de simulação (~500 chunks nos defaults, ~34 MiB de RAM) têm centros e raios próprios e nunca disputam recursos. A consulta é **tri-state**: `voxel_get` retorna o dado, ou «desconhecido» (página ausente ou em readback) — a política sobre o desconhecido (esperar, replanar, assumir ar ou sólido) é de cada consumidor, não do mirror, que apenas expõe o gancho `mirror_request` para puxar páginas sob demanda.

**Reconciliação:** a única divergência possível é a rejeição de edição pela GPU (chunk em overflow de paleta, somente-leitura). O mirror aplica otimisticamente; quando o ring de feedback do E1 reporta a rejeição (2 frames depois), a página é revertida por replay do journal sem aquela edição. Caminho raro, código simples.

**Decisões descartadas:** ler o device-local direto via Resizable BAR (latência de PCIe em queries de gameplay — inviável) e regenerar o mundo na CPU a partir da semente (exigiria determinismo bit-exato de ponto flutuante entre CPU e GPU — não existe).

## 9.1 Etapa 9: UI GPU-driven e HUD de estatísticas (VS-25, ADR-UI1) — novo na v3.0

A UI mora num pacote `src/ui/` desacoplado (não importa `engine` nem GLFW): a CPU só faz layout e input via `vendor:microui`, e cada primitiva vira um `UI_Element` de 64 bytes num SSBO em ring (uma fatia por frame in flight, offset dinâmico alinhado a `minStorageBufferOffsetAlignment`, 16384 elementos = 1 MiB por fatia). Um mesh shader expande 1 elemento em 1 quad (32 threads = 128 vértices / 64 triângulos) e toda a UI sai em **exatamente um** `vkCmdDrawMeshTasksEXT` por frame, num passe próprio após o composite do voxel e antes da transição para present (`LOAD` quando o mundo desenhou, `CLEAR` com `visible_count == 0`). O fragment lê o elemento por índice `nointerpolation`, aplica clip por semiplano (`x/y >= max` exclusivo), cantos arredondados por SDF, atlas ASCII do microui em `R8_UNORM` com `SampleLevel` e conversão sRGB→linear condicionada ao formato real do swapchain (`target_srgb` nos push constants de 16 B). Ordem de pintura = ordem no SSBO (o microui já entrega z-order); nenhum `vkCmdSetScissor` por widget. O adapter na engine (`src/engine/ui_hud.odin`) monta `Setup`/`Input`/`Render_Info`, alterna o modo UI por F1 (cursor livre/capturado, `want_capture_mouse/keyboard` bloqueiam câmera e edição), publica o HUD com as seis estatísticas (FPS/CPU por média móvel de 60 `deltaTime`, GPU por snapshot de `FrameTotal` sob `results_mutex`, chunks carregados via `published_loaded_count` escrito pela worker sob `frame_mutex`, renderizados via `visible_count`, bloco via `selected_block`) e envolve tudo com zones Tracy (`ui_begin`, `ui_hud_build`, `ui_end_translate`, `ui_render_record`, GPU `ui_pass`) e plots `ui_elements`/`ui_draw_calls`/`ui_overflow`. O timestamp VS-05 `FrameTotal` passa a incluir o passe da UI.

## 10. Registro de correções e recursos desta versão

| ID | Tipo | Descrição | Status |
|---|---|---|---|
| B1 | bug crítico | Ciclo de vida de slots: geração por slot anti-ABA, claim atômico, aposentadoria dual | Corrigido |
| B2 | bug alto | Faces entre chunks em dobro: neighbor_slots no VisibleChunk | Corrigido |
| B3 | bug alto | pack_chunk era stub: 4 fases + ranking popcount + paleta slot 0 = AR | Corrigido |
| B4 | bug médio | Worker submetia 1 chunk/submit: lotes de até 16 por vkQueueSubmit2 | Corrigido |
| B9 | bug alto | generate_voxels cobria só 8192/32768 voxels: numthreads(8,8,8), job = thread_id.z/32 | Corrigido |
| Caminho B | recurso | Templates de malha data-driven em SSBO + subdivisão de brick | Implementado |
| Culling de frustum | recurso | Planos Gribb-Hartmann na GPU no builder: early-out de chunk + por brick (VS-06/ADR-B11) | Implementado |
| VS-22 | recurso | Biomas procedurais data-driven no generate — config JSON (clima T/H contínuo, ecótono, domain warping, blocos de superfície/subsolo por bioma); spec VS-22/ADR-B12 (Opção A), config padrão de 5 biomas sem vegetação | Implementado (validação manual pendente) |
| VS-24 | recurso | Deferred G-buffer MRT + path tracing da GI em compute (rt_trace/rt_accumulate/rt_denoise + composite), descriptor set 1 e RtGlobals, temporal com reprojeção e invalidações E1/corte/resize; spec VS-24/ADR-PT1 | Implementado (validação manual pendente) |
| VS-29 | recurso | Mipmaps determinísticos na CPU (`texture_mips.odin`), seção `[textures]` no INI, sampler único configurável (mag NEAREST, minificação trilinear/anisotrópica opcional), `SampleGrad` no fragment, `SampleLevel` em `rt.slang` (`RtGlobals` 128 B) e paridade multi-nível com FNV-1a; spec VS-29/ADR-T6 | Implementado |
| VS-30 | otimização | Oclusão hierárquica por Hi-Z em duas fases (`voxel_hiz.odin`, `hiz.slang`, Set 2 com `HiZGlobals` 128 B e buffers `hiz_rejected_*`), pirâmide `R32_SFLOAT` (`MAX`, meia resolução), `depth_prepass` Fase 1/2 + G-buffer pass único sobre filas full/coarse/heavy, `[occlusion] hiz` + toggle F4 (fecha BLK-06); spec VS-30/ADR-HIZ1 | Implementado |
| VS-31 | recurso | Emissão unificada de luz por entidades (`Point`/`Spot`/`Directional`/`Aura`) em `assets/blocks.json` (`tocha` id 15 + `cristal` id 16), `chunk_emitter_masks` B1, World-Space Light Grid 3D, Set 3 ReSTIR DI + à-trous + fallback Top-K (`F3`), NEE em `rt_trace`, transparência/`CAST_SHADOWS` + `shadow_max_distance`, gating `legacy_block_light=false` (-244 MiB VRAM) e API `voxel_light_submit_entity` (`F6`); spec VS-31/ADR-L2 | Implementado |
| E1 | recurso | Edição de voxels bufferizada com flush no command buffer do frame | Implementado |
| C2 | recurso | Mirror CPU-side: ChunkPage denso u16 y-major + ring host-visible | Implementado |
| Eventos | recurso | Bus de eventos de input/comando com gravação JSONL e replay 1× (VS-07) | Implementado |
| E1 | correção | Flush do journal não era mais chamado (removido com os testes em 6897431) e `last_flush`/`force_next_flush` eram consumidos pelo ring write todo frame, matando o gating de 100 ms; restaurado via `edit_update` no loop | Corrigido |
| VS-10 | otimização | Chunks vazios virtuais: estado `EMPTY` sem slot, feedback do pack por binding 18, liberação imediata do slot na conclusão, edição materializa com retry | Implementado |
| B5 | backlog | Raio de geração > slots — **absorvida pela VS-08** (slots derivados da esfera de unload ×1,05 — emenda 2026-11-06) | Absorvida |
| B6 | bug médio | Plantas sem alpha-test; CULL_MODE_NONE — **VS-14** (Opção A da ADR-P1): cutout por discard condicional à flag `transparente` (`BlockDefinition.flags` bit 0, limiar 0.5), pipeline inalterada; bloco planta (id 4) no JSON com spawn por wang hash (x,z) 10% | Corrigido |
| B7 | backlog | PBR não amostrado (só Lambert + emissão) | Pendente |
| B8 | backlog | Overflow int32 em calculate_squared_distance | Pendente |

O índice consolidado dos itens futuros (bugs, não-escopos de specs e consequências de ADRs) é mantido em **docs/obsidian/tracking/backlog.md**.

Detalhes de implementação, estruturas de memória e contratos de carga estão no documento companheiro: **Manual Técnico do Motor de Voxels**.

## 12. Frame Graph Declarativo, Memory Aliasing e Async Compute (VS-32, ADR-RG1)

O pipeline de renderização por frame (~26 passes entre mundo, culling Hi-Z em duas fases, G-Buffer MRT, Light Grid/ReSTIR DI, Path Tracing GI, composite e UI) é declarado e compilado a cada frame pelo pacote desacoplado `src/framegraph/`:

- **DAG declarativo e Pass Culling (`builder.odin`, `compiler.odin`):** passes e recursos são registrados em `context.temp_allocator` com versionamento SSA (`v+1` por escrita) e ordenados por DFS pós-ordem reversa a partir de `swapchain` e passes `has_side_effects`. Recursos/passes inalcançáveis (como GI ou Hi-Z desligados) sofrem Pass Culling automático sem `vkDeviceWaitIdle`.
- **Barreiras `Synchronization2` e Dynamic Rendering (`barriers.odin`, `executor.odin`):** o compilador infere `VkBufferMemoryBarrier2`/`VkImageMemoryBarrier2` agrupadas por passe, elimina barreiras RAR redundantes sem troca de layout e gerencia `vkCmdBeginRendering`/`EndRendering`, `viewport`/`scissor` e `LOAD` vs `CLEAR` em passes gráficos declarativos.
- **Pool Transiente Único Compartilhado (`transient_pool.odin`):** os 18 alvos transientes intra-frame (`depth_buffer`, `gbuffer0..2`, `rt_radiance`, `rt_filtered_output`, `direct_radiance`, `direct_filtered`, 6× `hiz_rejected_*` e buffers do Light Grid) compartilham um pool único VMA (`.CAN_ALIAS`, `.DEVICE_LOCAL`) separado por `kind` e `is_depth`, mantendo os Descriptor Sets 1/2/3 estáveis entre toggles e re-empacotando apenas em resize/invalidação.
- **Async Compute Multi-Fila e Camada Vulkan 1.4 (`gpu_queues.odin`, `render_graph_bridge.odin`, `vulkan14.odin`):** quando há fila dedicada de compute e não há edições no frame (`--no-async-compute` desativa), os 5 passes de construção do Light Grid executam em `.Async_Compute` sobrepostos a `depth_prepass`/`gbuffer_mrt`, com split Pre-Join/Post-Join em `.Graphics` e sincronização via `asyncFrameTimelineSemaphore`. `bufferDeviceAddress` e `pushDescriptor` ficam expostos como opt-in em `vulkan14.odin` (e usados no downsample Hi-Z e buffers transientes).
- **Modularização dos Shaders Slang (`src/assets/shaders/lib/*.slang`):** `common.slang` atua como fachada (`__exported import`) para `lib/constants.slang`, `lib/gpu_types.slang`, `lib/bindings.slang`, `lib/voxel_grid.slang` e `lib/culling.slang`; `lighting.slang` exporta `lib/ray_intersection.slang` e `lib/entity_light_eval.slang`; e `entity_light.slang` consome `lib/restir_reservoir.slang`, preservando layouts ABI, bindings e entry points sem alterar os scripts de build.

## 11. Observabilidade (telemetria VS-05 + Tracy VS-15/VS-16)

Duas camadas independentes e complementares, ambas aditivas ao pipeline (nenhuma altera sincronização, ordem de submits ou comportamento):

- **VS-05 (base):** telemetria Vulkan/VMA em `src/engine/telemetry.odin` — labels `EXT_debug_utils` nas passagens das duas filas, timestamps GPU com query pools (leitura assíncrona nunca bloqueante), budgets de VRAM por heap (`VK_EXT_memory_budget`), série temporal CSV (500 ms) e snapshot JSON sob demanda (F9) em `bin/telemetry/`. Destino: arquivos; funciona com ou sem Tracy.
- **VS-15/VS-16 (Tracy, opt-in):** zones de CPU por fim de escopo, sub-zones nas etapas de update/worker/render/eventos (e no startup de texturas: `assets_texture_decode`, `assets_texture_mip_generate`, `assets_texture_mip_upload`), `FrameMark`, nomes de thread, `AppInfo`, plots e lock tracking de `queue_mutex`/`results_mutex`. `vox tracy` ativa `TRACY_ENABLE=true` e call stacks de profundidade 10; o default não depende da lib. Zonas nunca cruzam threads. O client usa lifetime manual: o profiler sobe após o init Vulkan e desce após o join do worker.
- **VS-16 (GPU):** `tracing_gpu.odin` anuncia contexto 0 para gráfica e 1 para compute. Query pools dedicadas de 4.096 timestamps por contexto alimentam `generate`, `pack`, `apply_edits`, `build_work_queue`, `finalize_work_queue`, `draw_mesh`, as passagens de Hi-Z Two-Phase (`hiz_build_p1`, `hiz_build_p2`, `build_work_queue_p2`, `lod_build_work_queue_p2`, `build_heavy_queue_p2`, `depth_prepass_p2`, com zonas CPU correspondentes `hiz_build_p1`/`hiz_build_p2`/`*_p2_record` e plot `hiz_valid`), sem compartilhar slots com a VS-05. Begin/end usam IDs distintos; emits seguem a fila serial com lock interno do `TracyVulkan.hpp`. Coleta usa disponibilidade nos waits existentes; apenas slots coletados são resetados/reutilizados e pressão omite zonas. Calibração inicial usa `timestampPeriod` e há re-sync a cada 60 coletas. Na VS-24 o mesmo contexto gráfico ganhou as zonas `rt_trace`, `rt_accumulate`, `rt_denoise` e `composite` (mesmo invariante de um `record_context` por command buffer por frame, inclusive sem E1/relight).

Interfaces de instrumentação: `src/engine/tracing.odin` (CPU, locks e lifetime) e `src/engine/tracing_gpu.odin` (GPU); com o define desligado toda a API compila para no-op e nenhuma pool de tracing é criada.

**Journal de estado (`state-journal`, só em debug):** as camadas acima medem tempo; o journal registra estado. Com `--journal`, cada thread entrega cópias do que possui (ECS na principal, chunks e estruturas na worker, água na worker de fluidos, buffers da GPU depois do fence do quadro) a um escritor em thread própria, que guarda apenas as diferenças em um arquivo por sujeito. Uma sequência global ordena os registros entre arquivos, e o leitor reaplica as diferenças para mostrar valor anterior, valor novo e o estado completo em qualquer tick. Guia: `docs/obsidian/journal-de-estado.md`.


## Sistema Geral de Multiblocos e Estruturas (VS-34 / ADR-MB1)

- **Desacoplamento físico × lógico:** os voxels de estruturas continuam sendo voxels comuns na grade GPU (`32³` Full e `8³` Coarse LOD), enquanto o estado lógico reside em `MultiblockRegistry` (`src/engine/voxel_multiblock.odin`) com `MultiblockHandle` geracional, `AabbI32`, `occupancy_bits: [dynamic]u64`, `local_blocks` e lookup reverso $O(1)$ `voxel_to_mb`.
- **Worldgen determinístico + Stamp Buffer GPU:** `src/vpack/worldgen_cpu.odin` espelha `worldgen.slang` na CPU; na worker thread, `multiblock_build_full_batch_stamps` e `multiblock_build_coarse_batch_stamps` preenchem os bindings SSBO `46..49` do Set 0 (`DESCRIPTOR_SET_BINDING_COUNT = 50`, `VoxelPushConstants = 104 B`). `voxel.slang::stamp_chunk_voxels` carimba estruturas entre `generate_voxels` e `pack_chunk` (inclusive em lotes `export_only` atualizando `mirror_export_ring`), e `lod.slang::lod_stamp_cells` carimba células opacas `4³→1` no anel Coarse LOD até `r = 24`.
- **Pub/Sub seletivo e segurança em divisas:** `request_voxel_edit` notifica `MultiblockRegistry::on_external_voxel_edit` (custo zero quando `event_mask == 0`). Eventos de ciclo de vida e voxel (`StructureSpawned`, `StructureUnloaded`, `StructureVoxelBroken`, `StructureVoxelReplaced`) são publicados via `WorldLifecycleEvent` no `DynamicMessageBus` do `EcsWorld` (sem loop legado de eventos/ticks na worker). Estruturas permanecem ativas enquanto `active_chunk_count >= 1`, mutações em chunks inativos ficam em `pending_chunk_mutations` até a ativação, e o unload completo (`active_chunk_count == 0`) limpa os registros (`TODO(BLK-22)`).

- **Áreas WFC (`kind: "wfc"`):** o solver vive em `crates/vox-vpack/src/wfc.rs` para ser compartilhado por Mod Studio e engine. As ferramentas Odin validam as regras e as copiam em JSON para a seção `46 = WFC_RULES` do `.vpack` v12 (`VPACK_SECTION_COUNT = 47`, header `1152 B`, leitura v2–v11 preservada); `voxel_assets.rs` monta o `WfcSolver` na carga e `MultiblockRegistry` gera cada área uma vez, mantendo até 48 áreas grandes em cache. A thread `vox-large-areas` (`voxel_large_areas.rs`) monta as áreas grandes; a worker pede, recebe e insere no registro. Uma coluna só gera chunks e vegetação quando as áreas que a alcançam estão prontas. `prepare_large_areas` cobre na worker o que faltar, como uma área já descartada do cache.

## Arquitetura ECS e Física Voxel (`bevy_ecs 0.20` + `rapier3d 0.36`)

- **Gameplay orientado a dados (`crates/vox-engine/src/ecs.rs`)**: `EcsWorld` coordena `fixed_schedule` (`1/60 s`, acumulador com clamp `0.25 s`, máx. 5 passos/frame) e `update_schedule` (`camera_look_system`, `player_movement_system`, `consume_collision_events_system`, `sync_camera_rig_system`, `extract_render_pose_system`).
- **Ponte `winit` → `EventBus` → ECS**: `winit` permanece produtor puro no `EventBus` (preservando `--record`, `--replay` e E2E); o ECS ingere teclas contínuas em `Res<InputState>`, deltas de mouse em `Messages<MouseDelta>` (com `.update()` explícito por frame) e ações pontuais via `Observers` (`JumpAction`, `MouseButtonAction`, `TeleportAction`, `LookAtAction`, `VoxelEditAction`, `CycleSelectedBlockAction`).
- **Física `rapier3d` + Colisores Voxel (`crates/vox-engine/src/physics_world.rs`)**:
  - `PhysicsWorld` encapsula `PhysicsPipeline`, `BroadPhaseBvh`, `NarrowPhase`, `RigidBodySet`, `ColliderSet`, `SoftBodySet`, `CCDSolver` e `ChannelEventCollector` → `Messages<GameCollisionEvent>`, com pipeline de 4 etapas (`spawn_physics_bodies_system`, `sync_ecs_to_physics_system`, `step_physics_world_system`, `sync_physics_to_ecs_system` usando `bypass_change_detection()`) e cleanup reativo via `On<Remove<PhysicsHandle>>`.
  - `VoxelColliderCache` extrai *surface voxels* via bitmask de `MirrorChunkPage.solid`, constrói colisores nativos `ColliderBuilder::voxels` por chunk fora da main thread (`VoxelColliderBuilderWorker`, prioridade `THREAD_PRIORITY_BELOW_NORMAL`, `sync_from_mirror_async` com aplicação orçada em `600 µs/frame` e fallback imediato no chunk do jogador, eliminando *ghost collisions* e picos de frame) e remove colisores no unload.
  - O jogador usa `KinematicCharacterController` (`autostep 1.05/0.25`, com nova tentativa a `0.1` quando o movimento é bloqueado, para não travar em emendas do piso sob vãos de 3 voxels, `snap_to_ground 0.5`, wall sliding, pulo de `1.5` voxels) com guarda `FrozenInUnknownChunk` (VS-19), convivendo de forma híbrida com o raycast 3D DDA tri-state sobre `MirrorManager` (`crates/vox-engine/src/physics.rs`) para mira, colocação e remoção de blocos.


## Observabilidade e Qualidade (Tracy GPU Zones, Perf Queries e Crash Dumps)

- **Tracy GPU Zones (`crates/vox-tracy/src/gpu.rs`, `telemetry.rs`)**: `TracyGpuContext` (`GpuContextType::Vulkan`) calibrado no startup e alimentado por `Telemetry::collect_graphics` em ordem monotônica de timestamps (`FrameTotal`, `ApplyEdits`, `BuildWorkQueue`, `FinalizeWorkQueue`, `MeshDraw`).
- **Telemetria estendida (`telemetry.rs`, `gpu_perf_counters.rs`)**: CSV e snapshot JSON incluem `empty_chunks_active`, `slots_saved_total` e resumo de `VK_KHR_performance_query` (`[telemetry] hardware_counters = false` opt-in).
- **Crash dumps GPU (`gpu_crash_dump.rs`)**: breadcrumbs `VK_NV_device_diagnostic_checkpoints` por passe no Frame Graph, sonda dinâmica de `GFSDK_Aftermath_Lib.x64.dll` e dump automático `gpu_crash_<timestamp>.json` em `ERROR_DEVICE_LOST`.
- **Qualidade**: isolamento total de input live durante `--replay` (`EventBus::is_replay_active()`), `--validate-surface-readback` em chunk com sólidos + ar e guarda `MIN_SAFE_TEXTURE_DIMENSION = 16` em `texture_mips.rs`/`voxel_assets.rs`.

## Níveis Gráficos e Escala Interna (`lighting-quality-levels`)

- **Configuração (`config.rs`)**: `RenderQualityProfile` reúne o que cada nível define. `apply_distance_limit` reduz só os valores efetivos; `requested_distances` guarda os do jogador e é o que volta ao `vox.ini`. `fit_to_memory_budget` roda depois de criar o dispositivo e antes de reservar os pools.
- **Escala interna**: `WorldFrameInput` separa `render_extent` de `swapchain_extent`. Com as duas iguais, o grafo não tem `scene_color` nem `upscale_scene`. Trocar a escala recria os recursos de tela por `recreate_render_resources`, o mesmo caminho do redimensionamento.
- **Memória**: o pool transiente, os alvos, o Hi-Z e os reservatórios usam alocação dedicada com prioridade alta, para o driver não os mover para fora da placa.
- **Espera pela GPU**: `GpuContext::wait_idle` trava as filas gráfica e de compute antes de `vkDeviceWaitIdle`, porque a worker envia trabalho em paralelo.
- **Exposição ao céu (`closed-space-lighting`)**: `VoxelSkyExposure` mantém na GPU um volume de 4 MiB em volta da câmera e escolhe a camada de cada quadro; o passe `sky_exposure_update` roda antes de quem lê (raios indiretos, composite e translúcidos). Cada bloco é recalculado do zero a partir dos vizinhos, sem lista de remoção. O buffer só existe com o recurso ativo.

## Mundos Salvos (`world-saves`, ADR-WS1)

- **Alterações do mundo**: `WorldEditStore` pertence à worker e recebe cada edição quando a GPU a confirma. A geração carimba essas edições antes das estruturas, no chunk full e na grade coarse, e por isso elas sobrevivem ao descarregamento mesmo sem mundo aberto.
- **Captura**: a main copia o estado do ECS, a worker responde com os blocos (incluindo edições na fila, preparadas e em voo) e a thread de líquidos responde com as páginas. A thread `world_save` junta as partes, codifica e grava, sem bloquear o quadro.
- **Gravação segura**: regiões novas recebem nomes novos e são sincronizadas; depois o manifesto anterior vira `world.previous.json` e o novo o substitui por renomeação. Uma interrupção em qualquer ponto deixa um dos dois manifestos legível.
- **Abertura**: o save é aberto e travado antes da GPU, e a semente substitui a dos biomas antes de `VoxelGpu`. Arquivo corrompido recua para a gravação anterior; versão futura, mundo já aberto ou falha de leitura recusam a abertura.
- **Regiões sob demanda (`world_save/residency.rs`, `world_save/catalog.rs`, `world_regions.rs`)**: a abertura confere todas as regiões, uma por vez, e não guarda nenhuma. A main decide pela posição da câmera quais ficam residentes; a thread `world_save_read` lê e decodifica, e o conteúdo é entregue ao ECS, à thread de líquidos e à worker, nessa ordem. A worker só gera chunks e páginas coarse em regiões abertas (`RegionGate`).
- **Saída de uma região**: a worker para de gerar nela e avisa quando não há mais chunk nem página coarse. A main então retira os dados das três donas, e a thread `world_save` os codifica. Sem mudança, são descartados; com mudança, ficam comprimidos na RAM até a próxima gravação. Voltar antes disso reabre a região ou lê esses bytes.
- **Gravação parcial**: só as regiões residentes e as que saíram com mudança são gravadas; as demais mantêm o arquivo. Uma alteração feita em região ausente é somada ao conteúdo do arquivo. Região que não pode ser lida continua fechada, com o arquivo intacto e aviso no menu, e a leitura é repetida a cada 5 s.
- **Escavações à distância**: ao gerar uma página coarse pelo worldgen, a worker envia uma máscara com os voxels alterados, e o shader ignora o terreno original neles.

## Launcher, Perfis e Configurações (`game-launcher`, ADR-GL1)

- **Processos**: `vox-launcher.exe` executa `vox-pack.exe` para montar, `vox.exe --check-content` para conferir, `vox.exe --config <perfil>/vox.ini --pack <perfil>/game.vpack [flags] [--save <mundo>]` para jogar e `vox-mod-studio.exe --new --library bin/mods` para criar mods.
- **Dependências entre crates**: `vox-launcher` → `vox-launcher-core` → `vox-vpack`; `vox-launcher` e `vox-engine` → `vox-config`; `vox-launcher` e `vox-mod-studio` → `vox-desktop-ui`. O launcher não depende da engine.
- **Inicialização (`launcher-launch-options`)**: a build do perfil escolhe `vox.exe` ou `vox-debug.exe`, também na conferência do pacote. As flags vêm de um catálogo em `launch.rs`, conferido por um teste contra `CliOptions` da engine; as que exigem a build de debug ou outra flag são guardadas, mas não enviadas.
- **Pasta dos mundos**: `WorldLocation` resolve a pasta do perfil ou a escolhida, para listar, criar, apagar, mover e abrir mundos. Mover renomeia ou, entre discos, copia, confere e só então apaga a origem; uma falha durante a cópia devolve os mundos já movidos.
- **Consumo medido (`launcher-measured-consumption`)**: `PerformanceRecorder` (`vox-engine`) resume os quadros e grava um `PerformanceLog` (`vox-config`); o launcher o lê em `MachineProfile`, que gera a `Calibration` usada por `estimate_resources` e `setting_cost`. O arquivo é o único contato entre os dois processos.
- **Falhas**: um pacote que não monta ou não passa na conferência mantém o anterior; o jogo sai com código diferente de `0` quando não inicia, e o launcher mostra o fim do `log.txt`.

## API de Consulta em Debug (`debug-web-api`)

- **Módulo (`crates/vox-engine/src/debug/`)**: compilado só com `debug_assertions`. A thread `debug_api` aceita conexões em `127.0.0.1` e nunca lê o estado do jogo.
- **`QueryMailbox`**: cada consulta é entregue à thread dona do dado e respondida por ela. `render_frame` responde sobre ECS, configuração e quadro; `worker_thread_process` responde sobre chunks, mirror, estruturas, fluidos e edições. Sem consulta pendente, o custo é uma leitura atômica por quadro e por volta da worker.
- **Encerramento**: `shutdown` fecha as caixas de consulta antes de parar as workers; quem esperava recebe `503`.

## Vegetação por Regras do Mod (`vegetation-rules`)

A vegetação é um detalhe aplicado depois do terreno. A GPU marca, em paralelo, quais espécies poderiam nascer em cada coluna: só ela conhece a altura e o bioma de geradores escritos em Slang pelo mod. A CPU recebe essas candidatas e decide as disputas, que dependem dos vizinhos.

- **Decisão local e determinística**: uma candidata perde apenas para uma vencedora de ordem maior (`priority`, depois sorteio por hash) que esteja perto demais. A consulta é recursiva e guarda as respostas; quando falta a área vizinha, ela é pedida à GPU e a decisão continua depois.
- **Dono**: `VegetationManager` vive na `voxel_worker`. A cada volta recolhe lotes prontos, resolve áreas da mais próxima para a mais distante em até 2 ms e envia novos pedidos, sem esperar a GPU.
- **Água**: a GPU não descarta colunas cobertas. A CPU aplica `water_depth` com `GeneratedWater`, que a thread `vox-hydrology` publica por região, e espera a água das regiões vizinhas assentar; é a mesma água que aparece na tela, sem cópia na GPU.
- **Um chunk depende de 3×3 áreas**, porque uma árvore ancorada ao lado o alcança. Ele recebe a vegetação inteira de uma vez, no stamp da geração ou pela fila de edições.
- **Mesmos blocos nos dois caminhos**: `MultiblockRegistry` compõe a vegetação com a mesma função no stamp e na aplicação tardia.
- **Mapa no Mod Studio**: `vegetation_preview.rs` calcula terreno, água e clima na CPU, em segundo plano e com cache por área, e passa as candidatas ao mesmo `VegetationField`. `VegetationRules::unmet_condition` é usada tanto para aceitar uma coluna quanto para explicar a recusa.

## Atmosfera por Bioma (`biome-tint`, `sky-clouds`, `ground-fog`, `ambient-particles`)

- `WorldAtmosphere` (`atmosphere.rs`) reúne mapa de biomas, nuvens, partículas e emissores, e entrega um `AtmosphereFrame` ao Frame Graph. A hora vem de `EcsWorld::current_sky_state`.
- A thread `vox-biome-map` calcula tiles do mapa com `BiomeLookup`; a thread principal copia no máximo 64 tiles por quadro. A janela é toroidal: ao andar, só os tiles novos são refeitos.
- Ordem no composite: terreno, neblina baixa, neblina de distância, nuvens e translúcidos (água e partículas), tonemap. A nuvem fica antes ou depois dos translúcidos conforme a câmera está acima ou abaixo da camada.
- `clouds.slang` roda só com as nuvens ligadas e `particles.slang` só com partículas ligadas; desligados, os buffers não são criados.

## Vento (`wind-simulation`)

- **Um valor regional por tick**: `WindState` (recurso do ECS) calcula o vento na posição do jogador em cada passo fixo e deriva dele o empurrão, a leitura dos mods e o envio à GPU. As nuvens usam `cloud_drift`, uma função analítica cuja derivada é o vento delas, e por isso mudam de direção sem salto.
- **Campo local relativo**: o campo guarda o vento como fração do vento livre, em 32 setores de direção. Mudar a força não recalcula nada. O recálculo ocorre quando muda o setor, a janela ou um bloco sólido dentro dela, no máximo 2 vezes por segundo.
- **Thread própria**: a thread principal copia as páginas de sólidos do mirror sob o lock de leitura já existente, até 8 por tick, e envia o pedido. A thread `vox-wind-field` calcula abrigo e correção de pressão e devolve um campo imutável. O campo novo entra 30 ticks depois do pedido, com mistura de 30 ticks. Em replay, a troca espera o resultado, para o tick ser sempre o mesmo.
- **GPU**: `voxel_wind.rs` envia os valores globais a cada quadro e o campo só quando ele muda. O endereço fica em `AtmosphereGlobals.wind_globals_address`.
- **Balanço**: só a posição projetada do vértice se desloca. A posição de mundo usada por textura, normal e iluminação continua a do bloco parado, e as sombras por raios também. As caixas de descarte ganham folga igual ao maior deslocamento.

## Som (`game-audio`, ADR-AU1)

- **Três ritmos**: a thread principal decide o que tocar (`GameAudio::update`, uma vez por quadro), os jobs `Simulation` calculam a acústica e decodificam trechos longos, e o callback do dispositivo só mistura. O callback não aloca nem usa trava: recebe comandos por uma fila de um produtor e um consumidor.
- **Pedidos, não chamadas**: quem causa um som grava um `AudioRequest` no recurso `AudioRequestQueue` do ECS. O sistema de som escolhe o recurso, une repetições e aplica limites.
- **Cópia do mundo**: `audio_acoustics.rs` copia páginas de sólidos do mirror, no máximo 4 por atualização, e refaz só as que mudaram. Há um cálculo em voo por vez, sempre com o pedido mais novo.
- **Eco único**: o recinto do ouvinte alimenta um só reverberador de 8 linhas. Cada fonte tem apenas ganho, filtro e posição próprios.
- **Queda do dispositivo**: a saída é reaberta com espera de 2 a 30 segundos entre tentativas. Ao fechar o jogo, a saída para antes dos bancos de som.

## Água em Todo o Mundo (`water-streaming`)

- **Dono**: jobs do `JobSystem` calculam rios, lagos e mar em blocos de 2048 × 2048 colunas, do mais próximo ao mais distante da câmera, e publicam retratos imutáveis com uma revisão. O relevo escavado e a água assentada correm em vagas separadas, e o relevo tem prioridade.
- **Blocos independentes**: rios e lagos terminam em margem na divisa, então um bloco nunca depende do vizinho.
- **GPU**: uma tabela circular de regiões aponta para os dados. A `voxel_worker` invalida a posição, espera a timeline gráfica e só então regrava.
- **Simulação**: a thread de fluidos só mexe em regiões assentadas. Água parada longe do jogador devolve a página densa quando elas ficam escassas, e plantas colocadas em água parada só registram o sólido, sem ocupar página.
- **Quedas entre patamares (`river-falls`)**: a trilha da água que transborda sai do mesmo cálculo da água assentada e viaja no mesmo retrato. Ela é desenho, não fluido, e cede a coluna à água simulada.

## Scripts WebAssembly em Mods (`wasm-mods`)
- `.vmod` inclui `WasmModule = 9` (`scripts/*.wasm`) e `ScriptSource = 10` (`scripts/*.c`/`.rs`); `.vpack` v3 adiciona a seção `WasmModules = 27` (header `792 B`).
- `crates/vox-engine/src/wasm_runtime.rs` (`"env"`) executa exclusivamente `mod_on_generate` via `wasmtime` (`51.0`) em sandbox com *fuel metering*, limite de memória (16 MiB) e despacho unificado `StructureHandler::Native | Wasm` no `MultiblockRegistry` para geração procedural determinística. Todo comportamento de runtime de estruturas e blocos roda em `crates/vox-engine/src/wasm_ecs_runtime.rs` (`"engine"`) via `Structure*Message` e `resolve_structure_id`.
- `tools/vox-mod-studio` inclui a aba `Scripts Wasm` com editor de código C/Rust (`gpui-kit` + Tree-sitter), compilação assíncrona para `.wasm` e vínculo direto a estruturas procedurais.

## Geração de Mundo Extensível via Slang (`worldgen-slang-mods`)

A engine separa o contrato de geração (`src/assets/shaders/worldgen_api.slang`, `worldgen_chunk.slang`, `worldgen_lod.slang`, `worldgen_probe.slang`) da implementação padrão, que reside no mod `core` (`mods/core/worldgen/{layered_biome,climate_pipeline}.slang`). No startup, `crates/vox-engine/src/slang_linker.rs` linka os módulos Slang do `.vpack` v4 via Link-Time Specialization (`ActiveWorldPipeline`, `HAS_DYNAMIC_BIOME_DISPATCH`) e `-conformance` (`IBiomeGenerator`), com um processo `slangc -O1` por ponto de entrada, em paralelo, valida com `rspirv-reflect` e cacheia o SPIR-V em `bin/cache/worldgen/worldgen_<hash>_<entrada>.spv`. A paridade de altura/bioma para spawn e estruturas é feita na GPU via `probe_worldgen_columns` (`binding 50`).


## Voxels Stateful e Agendamento Multi-Taxa (`stateful-voxels-ecs`)

- **Relógio 60 TPS e cadências (`tick_schedule.rs`)**: `SimulationClock` avança 1 tick a cada passo fixo de `1/60 s` no `fixed_schedule`; `FixedTickSet` (`EveryTick = 1`, `Fast = 3`, `Medium = 10`, `Slow = 30`, `VerySlow = 60`) e `on_tick_interval(period, phase)` permitem sistemas em múltiplas frequências sem perder ticks em catch-up.
- **Entidades esparsas (`stateful_voxel.rs`)**: apenas voxels com `BlockBehaviorDefinition` (seção `BlockBehaviors = 33` do `.vpack` V6) geram entidades no `bevy_ecs 0.20`, indexadas por `VoxelEntityIndex` via Observers e sincronizadas pela fila `WorldLifecycleEvent` da `voxel_worker`. No unload/reload de chunk, `DormantVoxelStore` aplica catch-up analítico via `LastSimulatedTick`.
- **Iluminação híbrida**: blocos com `BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER` são pulados na coleta estática (`entity_light.slang`) e submetidos dinamicamente pelo `EcsWorld` com intensidade/flicker modulados pelo combustível restante; ao zerar, o bloco é substituído por `depleted_block` (ex.: `core:tocha` → `core:tocha_apagada`).

## Sistema de Mobs: IA, Pipeline Visual GPU-Driven e Animação Híbrida (`mob-ai-core`, `mob-visual-pipeline`, `mob-hybrid-animation`)

- **Etapa 1 — Comportamental (`mob.rs`, `mob_nav.rs`, `mob_ai/`)**: `MirrorManager` compartilhado via `RwLock`, componentes ECS fixos no spawn (sem tags transitórias), `LocalNavWindow` tri-state, A\* 3D *time-sliced* e Utility AI com histerese (`Graze` usa reserva TTL) em `FixedTickSet::Fast` (20 Hz).
- **Etapa 2 — Visual & `.vpack` V8 (`bbmodel.rs`, `mob_baker.rs`, `mob_render.rs`, `mob_render.slang`)**: empacotamento de `BlockTags`, `MobSpecies`, `MobRigs` e `BlockbenchModels`, baking topológico em meshlets `64v/126t` (cache binário `cache/mobs/*.mbake` v3), culling GPU (`mob_cull`), rasterização no Thin G-Buffer (`GUIDE_BLOCK_ID_DYNAMIC_ENTITY = 4095u`) e *blob shadow* em `render.slang`.
- **Etapa 3 — Animação Híbrida, WASM ABI & Studio (`mob_anim.rs`, `vox-mod-abi`, `tools/vox-mod-studio/src/ui/mobs_tab.rs`)**: clipes TRS + *stop-motion* 3D multi-frame (`packed_frames[2]` em `mob_cull`), cross-fade `0.18 s`, camada procedural (*look-at* amortecido, *spring-damper* na cauda, *step-up IK*), `animation_map` por espécie, 4 componentes POD nativos expostos para mods WASM ECS, e listagem/reprodução de animações + texturas embutidas Blockbench 5.0 no `Vox Mod Studio`.

## Vida dos mobs e cavernas (`mob-biome-spawning`, `mob-lifecycle`, `mob-behavior-actions`, `mob-aquatic-locomotion`, `underground-life`)

- **Nascimento (`mob_spawning.rs`, `vox_vpack::mob_spawn_rules`)**: as regras `spawn` são compiladas por bioma ao abrir o pacote. Em `FixedTickSet::Slow`, o sistema sorteia lugares ao redor do jogador, consulta o bioma em `biome_lookup.rs` e escolhe a regra pelo peso. O limite é por espécie e área e conta também os mobs guardados em `DormantEntityStore`.
- **Montagem única**: jogo, tickers, save, reprodução e SDK criam mobs por `spawn_mob_with_commands`, com a causa registrada em `vox:mob_spawned`.
- **Ciclo de vida (`mob_lifecycle.rs`)**: crescimento em `Medium`, reprodução em `Slow` e morte no início de `Fast`. Quem causa dano registra causa e autor em `MobLifecycle`; a morte lê os dois e emite `vox:mob_died`.
- **IA (`mob_ai/`)**: `choice.rs` pontua as ações, `actions.rs` executa pela `ACTION_TABLE`, `needs.rs` atualiza sede, sono e companhia, e `travel.rs` leva o mob até um ponto por trechos. Uma ação nova entra na tabela e na pontuação. `mob_herd.rs` propaga o alerta entre companheiros com limite de saltos.
- **Água (`mob_aquatic.rs`)**: o nado reaproveita a navegação 3D do voo com outro critério de célula. Anfíbios trocam de modo pela parte do corpo submersa, e mobs terrestres boiam e procuram a margem.
- **Cavernas (`worldgen_api.slang`, `voxel_cave_life.rs`)**: `cave_carves` abre túneis no passe de voxels. Biomas subterrâneos ficam depois dos de superfície na lista, então a escolha por clima não os enxerga. A vegetação de caverna é decidida na `voxel_worker` a partir do mirror, por coluna e semente, e entra pela fila de edições.

## Suíte Padrão de Modding (`modding-standard-suite`, `.vpack` v10)

- **`.vpack` v10 (`VPACK_SECTION_COUNT = 44`, header `1096 B`, retrocompatível v2–v9)**: adiciona seções `40 = MOB_TAGS`, `41 = STRUCTURE_TAGS`, `42 = BLOCK_RULES` (regras *stateless* sem criar entidades ECS) e `43 = WORLD_TICKERS`.
- **Regras declarativas e guards síncronos (`world_conditions.rs`, `block_behaviors.rs`, `gameplay.rs`)**: avaliador `WorldCondition`, `placement_rules` síncrono no `GameplayManager`, `support_rules` reativo em `NeighborChangedMessage` (com cap `MAX_NEIGHBOR_CASCADE_DEPTH = 4`) e guards WASM síncronos `BeforeBlockPlace`/`BeforeBlockBreak` (`MAX_GUARD_FUEL_PER_CALL = 50_000`).
- **Índice espacial e `ChunkTicker` de 5 domínios (`spatial_index.rs`, `chunk_ticker.rs`, `growth_clock.rs`, `flora_tickers.rs`)**: `SpatialEntityGrid` em `FixedTickSet::EveryTick`; agendador amortizado (`MAX_TICKER_CHUNKS_PER_TICK = 32`, `MAX_RANDOM_TICK_EVENTS_PER_TICK = 256`) com máscaras densas de interesse O(1), PRNG determinístico, normalização MTTH e catch-up por chunk para `Voxel3D`, `Surface`, `Mob`, `Structure` e `Chunk`, servindo 13 tickers padrão nativos (`stage_transform`, `column_growth`, `block_spread` com cap de densidade, `leaf_decay` via `BudgetedBfsQueue`, `phase_change`, `sapling_growth`, `surface_accumulation`, `surface_flora_regen`, `structure_seed_dispersal`, `structure_ambient_spawn`, `mob_ambient_trigger`, `mob_environment_tick`, `chunk_mob_spawner`). Cada `ChunkTicker` dispara no próprio período (`period_elapsed_since_last_run`) e tem cursor próprio de rodízio. As regras em JSON não dependem dessas mensagens: `growth_clock.rs` indexa por chunk os blocos com regra, visita até 32 chunks por passo num raio de 6 e sorteia com `1 - exp(-tempo desde a última visita / mean_interval_seconds)`, até `MAX_GROWTH_FIRINGS_PER_RUN = 256`, de modo que o tempo médio bate com o pedido em qualquer área carregada; ao recarregar um chunk, o tempo ausente conta. Em `structures/` e `mobs/`, `random_tickers` aceita uma lista (item com `ticker`) ou um objeto (`id`), e `structure`/`mob_species` omitidos valem o próprio arquivo. `NativeTickerCatalog::tracks_structure` marca as estruturas que têm regra, ticker próprio de domínio `structure` ou a tag de um `min_spacing_tag`: elas emitem `StructureSpawned` e ganham entidade mesmo sem `components`, e essa entidade não grava estado no save.
- **Mobs modulares e locomoção aérea (`mob.rs`, `mob_perception.rs`, `mob_ai/`, `mob_nav.rs`, `mob_aerial.rs`)**: componentes `MobPerception`, `MobDiet`, `MobFear`, `MobGroundLocomotion` (com `avoid_block_tags` e clearance por `half_extents`), `MobAerialLocomotion` (AGL PID, whiskers 3D, A\* 3D esparso e *perching*, sem hack de gravidade) e `MobBrainOverride`, além de Context Steering 2D de 16 direções e módulo `vox_mod_sdk::nav`.
- **Blocos prontos (`voxel_explosion.rs`, `block_behaviors.rs`)**: explosões *ray-marched* Fibonacci sphere multi-tick (`MAX_EXPLOSION_EDITS_PER_TICK = 512`, `blast_resistance`, reação em cadeia, `ExplosiveFuse`, `world_detonate`), `FuelBurner` (catch-up via `LastSimulatedTick` e persistência em `DormantVoxelStore`) e `LightAnimator` (5 perfis: `Steady`, `Flicker`, `Pulse`, `Strobe`, `DayNight`).

## Subvoxels Dinâmicos `16³` (`dynamic-subvoxels`)

- **Arquitetura híbrida CPU/WASM → Pool GPU**: em vez de trocar funções procedurais em runtime na GPU, receitas compactas (`SubvoxelRecipe`, `32 B`) são avaliadas na CPU/WASM e materializadas em um pool compartilhado `16³` (`SubvoxelShapePool` em `crates/vox-engine/src/subvoxel_pool.rs`) com deduplicação, cache LRU e aposentadoria via `graphics_timeline`.
- **Renderização GPU-driven (`src/assets/shaders/subvoxel.slang`)**: `subvoxel_cull` executa frustum + Hi-Z sobre tight AABBs e particiona instâncias em `opaque_outside`, `opaque_inside` e `translucent`; o mesh shader expande até `16` tight AABBs por workgroup (`128v/192t`); o fragment executa DDA hierárquico `4³ → 16³` (`lib/subvoxel_dda.slang`) para opacos (`SV_DepthLessEqual`) e WBOIT front-to-back para `alpha4` (`1..14`). Uma tabela hash espacial GPU (`subvoxel_hash_build`) expõe os subvoxels às sombras e ao Wavefront PT sem alterar o custo de blocos comuns.
- **Colisão e interação**: `SubvoxelColliderCache` (`physics_world.rs`) aplica `none`, `bounding_box`, `tight_aabb` ou `exact` (`SharedShape::voxels(1/16)`), enquanto `subvoxel_raycast_cpu` (`physics.rs`) refina a mira no grid `16³` mantendo a quebra sempre integral via E1.

- **Conteúdo gerado do `core` (`tools/core_content/`)**: `generate.py` é a fonte dos JSON e das texturas novas de `mods/core/`; `check.py` confere as referências. Vilas, dungeons e castelos são áreas WFC sem eventos: a engine não cria instância para elas, por isso os moradores nascem por regra de solo (`trilha_batida`, piso de dungeon), e não por `vox:structure_ambient_spawn`. Nos castelos, cada divisa entre peças tem um rótulo próprio, o que fixa a planta e deixa a WFC escolher só as variações. `vox-pack` avisa ao passar de 3000 blocos.
- **Folhagem (`living-foliage`)**: a folha continua sendo `builtin:cube`, por isso física, RT e LOD coarse não mudam; o ramo é gerado no mesh shader, sem dado novo por chunk. Modelos de planta são malhas `.json` comuns que podem passar do bloco. `tools/core_content/foliage.py` liga cada bloco a modelo, textura e campo `foliage`.
- **Texturas animadas (`animated-textures`)**: a animação cabe nos bits livres de `albedo_faces`, sem buffer novo nem mudança no `.vpack`. `vox_vpack::texture_animation` é a fonte do formato, usada pelo `vox-pack` e pelo Mod Studio; `lib/texture_animation.slang` faz a mesma conta na GPU, e `tools/sim/texture_animation_sim.py` confere as constantes dos dois lados.
- **Terreno sob estruturas e caminhos**: `structure_terrain_fit.rs` calcula fundação, corte e espaço interno limpo no blueprint de cada célula; `structure_roads.rs` traça e carimba caminhos entre áreas `Large`. Ambos alimentam os mesmos carimbos full e coarse de `voxel_multiblock.rs`, antes da vegetação. Pendente: gerar os caminhos entre áreas vizinhas e publicar a ocupação de estruturas por snapshot.
- **Proveniência de blocos**: a worker é a dona de `BlockProvenanceStore` e publica `BlockProvenanceSnapshot` por `RwLock` para o ECS e para o WASM. O filtro de edições da natureza roda na worker antes de `stage_flush`, consulta `MultiblockRegistry::structure_at_voxel` e o `OvergrowsCatalog`, e informa o ECS por `VoxelEditRefused`. As marcas são salvas na seção 7 de cada região.

## Pool de Jobs CPU (`cpu-job-system`)

- **Pool próprio (`crates/vox-engine/src/job_system.rs`)**: `JobSystem` usa `std::thread` e `parking_lot::{Mutex, Condvar}` (sem novas dependências externas) com três filas estritas de prioridade (`Interactive`, `Simulation`, `Background`), teto dinâmico `background_worker_limit` (`set_background_worker_limit`, padrão `(worker_count / 2).max(1)`) para reservar workers a `Interactive`/`Simulation`, preempção cooperativa entre lotes de `parallel_map`/`parallel_for_each_mut`, agendamento atrasado (`submit_after`), retorno `bool`, threads nomeadas `vox-job-<n>` em prioridade `BELOW_NORMAL`, mínimo de 2 e teto padrão de 8 workers (`available_parallelism - 2`).
- **Escalonador universal (`crates/vox-engine/src/simulation_scheduler.rs`, `[scheduler]` em `vox.ini`)**: `SimulationScheduler` centraliza períodos (em ticks @ 60 Hz), fases escalonadas automaticamente (`0..7`) e orçamentos por passo de `WindField`, `Fluids`, `FluidAudit`, `BiomeMap`, `PhysicsColliders`, `Hydrology`, `LargeAreas` e `ChunkTickers`, com presets (`Performance`, `Equilibrado`, `Alta Fidelidade`) e reconfiguração ao vivo pela aba `Simulacao` da UI (`ui_hud.rs`).
- **Execução *fork-join* determinística**: `parallel_map` divide o trabalho em lotes, permite *work-helping* na thread chamadora (restringido à prioridade do lote ou superior para evitar deadlock em chamadas aninhadas), propaga pânicos de forma controlada e devolve `Vec<R>` na ordem exata de entrada.
- **Ciclo de vida e Tracy**: `EngineState::new` instancia um único `Arc<JobSystem>` compartilhado com `VoxelGpu`, `WorldAtmosphere`, `VoxelEngine` e `EcsWorld`. `VoxelEngine::stop_workers()` não desliga o pool (preservando `reconfigure_streaming_runtime()`); `voxapp.rs::shutdown_engine()` executa `job_system.shutdown()` após parar `EcsWorld`, `WorldAtmosphere` e `VoxelEngine`, e antes de `gpu.wait_idle()` / `vox_tracy::tracing_shutdown`.
- **Migração inicial (`voxel_fluid_worker.rs`)**: no bloco `fluid_pack_delta`, as páginas `FluidChunkStorage::Dense` sujas são empacotadas via `parallel_map(JobPriority::Simulation)` quando há ao menos `PACK_PARALLEL_THRESHOLD = 3` páginas (fallback sequencial abaixo disso). O commit em `bridge.gpu_deltas` e `snapshot_state.chunks` permanece na thread `vox-fluid-sim` na ordem original.
