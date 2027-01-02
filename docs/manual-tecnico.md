# Referência Técnica: Motor de Voxels

**Implementação em Rust (Edition 2024) e Slang sobre Vulkan 1.3** — workspace Cargo (`vox-vpack`, `vox-tracy`, `vox-framegraph`, `vox-ui`, `vox-engine`, `vox-app`) com `ash`, `vk-mem`, `winit`, `bevy_ecs`, `egui` e `tracy-client`; ferramentas de empacotamento em Odin (`tools/vpack`, `tools/vox_mod`, `tools/vox_pack`) e C++ (`tools/vox2vmesh`).

**Versão 3.1 — dezembro de 2026** · reflete o runtime Rust com as correções B1–B4, Caminho B, E1, C2, LOD coarse, Hi-Z, ReSTIR DI, RT/GI, Frame Graph e VS-34 (Multiblocos)

## 1. Estruturas de memória na GPU (bitmasking)

Para contornar o limite de VRAM e maximizar o cache L1, abandonamos ponteiros (SVDAG) em favor de matrizes densas de bits. Um chunk de 32³ possui 32.768 voxels e vive num slot fixo pré-alocado do pool — desde a VS-08 o pool é dimensionado em runtime (`resident_slots = ⌈|esfera(unload)| × 1,05⌉`, 4.378 com os defaults — emenda 2026-11-06, era `|esfera(generation)|`; antes: 4.096 fixos). A região de ocupação de cada slot tem **2.114 words** (antes 1.090 — a correção de performance da VS-14 adicionou 1.024 words de solidez):

```
┌ Ocupação dos bricks — 1024 words (1 word = 32 voxels, brick 4×2×4)     words [0..1024)
├ Coarse — 2 words                                                       words [1024..1026)
├ Subdivisão — 64 words (2 bits/brick)                                   words [1026..1090)
├ Solidez — 1024 words (1 bit/voxel; subset da ocupação)                  words [1090..2114)
├ Planos de material — até 8 × 1024 words (bitplane por nível da paleta; palette[0] = AR)
└ ChunkHeader — 2064 B (era 1040 B na v2.0)
    palette_size, plane_count, special_voxel_count, flags, palette[256], refcount[256] — novo no E1
```

*Figura 1 — Layout do slot: ocupação (bricks | coarse | subdivisão | solidez), planos e header — na v3.0 o ChunkHeader tem 2064 B, com o refcount[256] do E1.*

A máscara de ocupação agrupa voxels em bricks de 4×2×4 (32 voxels = 32 bits = 1 word). A máscara de solidez usa o mesmo bit index e exclui `NON_SOLID`; pack fase A e E1 a mantêm, permitindo culling de vizinhos e oclusão sem decodificar paleta/registry. A célula grossa agrupa 8³ voxels num único bit — se zero, o task shader ignora 512 voxels de uma vez. Os 2 bits de subdivisão por brick (Caminho B) dizem ao task shader em quantos mesh groups o brick deve ser fatiado (1, 2 ou 4), conforme o custo geométrico pior-caso computado pelo pack (Seção 3.2).

### 1.1 Decodificação do dicionário (data-driven)

O header do chunk contém uma paleta local. Para descobrir qual bloco existe num voxel, a GPU lê o mesmo bit através dos planos de material e remonta o índice da paleta:

```c
// Slang: extracao do ID do bloco a partir dos planos de bits
uint read_block_identifier(uint slot, ChunkHeader header, int3 coord) {
    uint brick_idx = brick_index_from_coordinate(coord / BRICK_SIZE);
    uint bit_idx   = bit_index_from_local_coordinate(coord % BRICK_SIZE);
    uint palette_index = 0;
    for (uint plane = 0; plane < header.plane_count; plane++) {
        uint plane_word = material_plane_pool[slot * MATERIAL_WORDS_PER_CHUNK
                            + plane * BRICKS_PER_CHUNK + brick_idx];
        palette_index |= ((plane_word >> bit_idx) & 1u) << plane;
    }
    return header.palette[min(palette_index, max(header.palette_size, 1u) - 1u)];
}
```

**Invariante (B3):** o slot 0 da paleta é sempre AR — voxels de ar não marcam presença nem bits de plano e decodificam para o índice 0. Sem isso, o mesh shader desenharia geometria no céu.

## 2. Máquina de estados e Chunk Manager (CPU, Rust)

O runtime Rust (`crates/vox-engine/src/voxel_worker.rs` e `voxel_engine.rs`) gerencia o estado lógico de milhares de chunks sobre slots fixos pré-alocados, evitando realocação. A histerese opera como antes: sair do raio de visão (8) mas permanecer no raio de geração (9) apenas rebaixa RENDERABLE → CACHED, economizando trabalho. Na VS-17 o agendamento é um cursor espiral persistente com orçamento de **6 ms por frame** e tick a cada **64 coordenadas**; geração e descarga compartilham as fatias, e a reancoragem enfileira descargas para não criar spike. `promote_visibility` foi fundido a `publish_visible`: uma passada decide CACHED⇄RENDERABLE e grava as entradas visíveis no ring. Na VS-18 essa passada pertence à worker e roda sob demanda (cruzamento, `world_revision` ou bump); a main consome o último publish compatível sem espera entre mudanças, com staleness máximo de dois frames. O slot contém `visible_count`, `published_camera_chunk` e `published_compute_value`. Intake E1 fica na main sob mutex; dedup/journal/staging/feedback ficam na worker. A worker possui arena temporária própria, essencial para não compartilhar o `temp_allocator` que a main limpa por frame. Desde a VS-08 os raios (visão 8, geração 9, descarga 10, simulação 5) e os lotes do worker (16 chunks/lote, 3 lotes em voo) vêm de `vox.ini` — ver §10. O chunk da câmera que a main envia à worker passa pelo `CameraChunkTracker` (`camera_chunk_tracker.rs`), com margem de 2 voxels: sem ela, uma câmera parada em coordenada múltipla de 32 alternava de chunk por arredondamento da interpolação (`lerp`), e cada troca descartava e reexportava páginas do mirror e reiniciava os cursores de streaming.

**Estado EMPTY — chunk vazio virtual (VS-10, ADR-V1):** chunk que conclui a geração com `CHUNK_FLAG_EMPTY` e sem edições pendentes não é promovido a CACHED: vira `EMPTY`, um registro no map **sem slot** (`storage_slot_index = SLOT_INDEX_INVALID`), custando só o índice na CPU. O slot volta ao pool no instante da conclusão do pack — o feedback vem do buffer host-visible `chunk_result_flags` (binding 18, `[resident_slots]u32`), escrito pela thread 0 do `pack_chunk` e lido pelo handler de conclusão após a timeline do lote (mesma ordenação e anti-ABA da promoção a CACHED). `EMPTY` nunca é publicado em `visible_chunks`, nunca despacha builder, e seus vizinhos o veem como `NEIGHBOR_SLOT_INVALID` (ar — sem mudança nos shaders de render). Unload além do raio de descarga apenas deleta o registro, sem aposentadoria. Edição com bloco sólido materializa o chunk (aloca slot + tarefa de geração + pendência do E1, com retry por update se o pool estiver seco); ar-em-ar é no-op. Contadores (ativos e slots economizados) são logados a cada 5 s.

### 2.1 Correção B1 — geração por slot, claim atômico e aposentadoria dual

O registro do chunk carrega a geração do slot no momento da alocação; a conclusão de um lote só promove GENERATING → CACHED se (coordenada, slot, geração) baterem exatamente — eliminando o problema ABA (mesmo slot, novo chunk). O descarregamento de um chunk em geração cobre três casos, sempre sob o mesmo mutex de fila:

```odin
// Odin: retire_generating_slot (resumo dos 3 caminhos)
// (a) ainda pendente -> cancela a tarefa e devolve o slot na hora
// (b) ja submetida  -> aposenta contra a TIMELINE DE COMPUTE do lote
//                      (a GPU ainda pode estar escrevendo no slot)
// (c) caminho defensivo -> nenhuma escrita pendente: devolve na hora
for batch in chunk_manager.submitted_batches {
    for task in batch.tasks[:batch.task_count] {
        if task_matches(task, coord, record) {
            append(&chunk_manager.retiring_compute_slots, RetiringComputeSlot{
                record.storage_slot_index, batch.compute_timeline_value })
            return
        }
    }
}
```

O claim é atômico: a worker publica o SubmittedBatch no mesmo trecho crítico (`queue_mutex`) em que retira a tarefa de `pending_tasks`. **Invariante:** toda tarefa está em exatamente um dos conjuntos {pendentes, submetidos} — nunca em ambos, nunca em nenhum.

## 3. A pipeline de geração (compute shaders)

A worker thread despacha lotes de até 16 chunks (B4) via `vkQueueSubmit2`. Cada lote gera um valor de timeline determinístico (número do lote), sinalizado ao final do lote.

### 3.1 Estágio 1: generate_voxels (scratchpad)

Um dispatch de dimensionalidade (4, 4, 4·N) acorda grupos de **8×8×8 threads**; cada thread escreve 1 voxel no scratch denso (131 KB por chunk, 1 uint por voxel). O scratch existe porque o ruído precisa ser avaliado antes da compressão — e será o alvo da futura otimização de fusão.

> **Correção B9 (2026-11-03):** o shader usava `numthreads(4,4,4)` com dispatch (4,4,4·N) — só 16×16×32 voxels por chunk eram escritos (8.192 de 32.768) e os chunks 8..N-1 do lote ficavam zerados. Corrigido para `numthreads(8,8,8)` com `job = thread_id.z / 32`.

> **Terreno data-driven (VS-22, 2026-11-12):** a composição do terreno deixou de ser hardcoded e passa a vir de `assets/biomes.json` (bindings 22–24: `BiomeDefinition[16]`, `BiomeNoiseLayer[64]`, `BiomeGlobals` — carregados uma vez no boot pelo `voxel_biomes.odin`, após o registry de blocos da VS-12, com validação fatal). Nas mesmas 64 threads de coluna (y-local 0), o pipeline por coluna é: posição (x,z) + offsetMundial → **domain warping** (dois FNL × `forcaDistorcao`, seeds derivadas da semente global) → **clima** (T, H por FNL de baixíssima frequência) → **classificação** (primário = menor distância euclidiana real no espaço (T,H), desempate por menor índice) → **blending normalizado multiclique** (todo bioma com `d_i − d_prim ≤ limiarTransicao` participa com peso bruto `s_i = smoothstep(limiar, 0, d_i − d_prim)`, primário = 1; altura = `Σ(s_i·h_i) / Σ(s_i)`; a pilha de ruído de um bioma só é avaliada quando `s_i > 0` — early-out por bioma; 2 biomas no centro do ecótono → 50/50, 3+ equidistantes → média ponderada contínua, sem degrau no vértice) → altura = `alturaBase + Σ camadas` (FNL por camada: tipo simplex/perlin/cellular, frequência, oitavas, sinal de adição/subtração) → **round half up + clamp [1, 32767]**. O índice do primário vai a um segundo groupshared `biome_gs[8][8]`; as threads de voxel derivam o `block_id` por faixa de y (superfície em `y == altura`, subsolo nos `profundidadeSubsuperficie` voxels abaixo, fundo embaixo, planta em `altura+1` se o bioma permite e a wang hash sorteia — VS-14) — **blocos seguem o primário; só a altura faz blending**. Altura final pós-blend alimenta o heightmap e o export (formatos inalterados). A lógica é espelhada em `tools/sim/biomes_sim.py` (float32 por operação vs oracle f64, ruído injetado).

### 3.2 Estágio 2: pack_chunk (compressão lock-free) — B3 completo

Um workgroup de 128 threads por chunk (cada thread processa exatamente 8 dos 1.024 bricks) executa as quatro fases da Figura 3 do documento de arquitetura. O coração é o **ranking por scan de prefixo popcount**: depois de marcar a presença de cada ID em 2.048 words compartilhadas, um scan de prefixo (16 words por thread + varredura serial das 128 parciais pela thread 0) dá a cada bloco seu rank na paleta em O(1):

```c
// Slang: rank da paleta sem busca linear
uint palette_rank_of_block(uint block_id) {
    uint word_index = block_id >> 5u;
    uint bit_index  = block_id & 31u;
    uint word = shared_block_presence[word_index];
    return shared_presence_prefix[word_index]
         + countbits(word & ((1u << bit_index) - 1u));
}
// Fase C: indice no plano = rank + 1 (slot 0 reservado ao AR);
// rank >= 255 -> special_voxel_count + flag CHUNK_FLAG_PALETTE_OVERFLOW
```

**Caminho B:** a Fase A também acumula, por parte de 8 voxels, o custo geométrico pior-caso (vértices e triângulos dos templates) e escolhe a menor subdivisão cujas partes cabem no orçamento do mesh shader — gravada como 2 bits por brick nas words [1026, 1090).

### 3.3 Export denso para o mirror (C2) — novo na v3.0

Quando o job de geração carrega a flag MIRROR (chunk dentro da bolha de simulação), o estágio 1 grava uma segunda saída: o ID de bloco de cada voxel como u16, no **layout y-major** do mirror. O pack não muda — o export é uma ramificação lateral do scratch.

> **Nota de implementação (2026-11-03):** a versão final no código simplificou o fluxo — a GPU escreve **direto no `mirror_export_ring` host-visible** (binding 16, 64 slots × 64 KiB = 4 MiB, host-visible + coherent), sem `export_pool` device-local nem `vkCmdCopyBuffer`. A escrita do shader É o readback. Requer a feature `storageBuffer16BitAccess` (formato `RWStructuredBuffer<uint16_t>`). Desde `streaming-hitch-and-vram`, os shaders de geração, decoração, minérios e carimbo só escrevem no scratch; a cópia fica no passe `export_mirror` (`voxel.slang`), no fim do lote, com 32 grupos por chunk e 1024 voxels contíguos por grupo. O passe é pulado quando nenhuma task do lote tem `mirror_ring_slot`.

## 4. Sincronização Vulkan 1.3 (timeline semaphores)

O coração do multithreading: em vez de fences, a CPU diz à GPU «atualize o valor X na linha do tempo quando terminar». Dois semáforos de timeline separam os domínios — **compute** (geração/packing, lotes do worker) e **gráfica** (frames em voo). A aposentadoria dual do B1 consome as duas: slots liberados de chunks em geração aguardam a timeline de compute; slots de chunks desenhados aguardam a timeline gráfica. A espera da timeline de compute no submit gráfico garante a visibilidade de memória da ocupação — incluindo a dos vizinhos (B2). **Novo na v3.0 (E1):** essa espera ganhou o estágio `COMPUTE_SHADER`, para que a edição leia chunks recém-promovidos a CACHED no mesmo frame.

## 5. A pipeline de renderização (task/mesh shaders)

Um único `vkCmdDrawMeshTasksEXT` processa o mundo inteiro. O payload do task shader tem 2.048 entradas (~8,2 KB — abaixo do limite de 16 KB), pois um brick pode gerar até 4 mesh groups (Caminho B).

### 5.1 Task shader — culling hierárquico + subdivisão

```c
// Slang: task shader (por brick selecionado)
uint subd_word   = occupancy_pool[occ_base + SUBDIVISION_WORD_BASE + (brick_index >> 4u)];
uint subdivision = (subd_word >> ((brick_index & 15u) * 2u)) & 3u;
uint parts       = 1u << subdivision; // 1, 2 ou 4 mesh groups
for (uint part = 0; part < parts; part++) {
    uint position;
    InterlockedAdd(shared_selected_brick_count, 1, position);
    if (position < TASK_PAYLOAD_BRICK_CAPACITY) {
        shared_payload.brick_indices[position] =
            brick_index | (part << 10u) | (subdivision << 12u);
    }
}
// ... DispatchMesh(min(count, CAPACIDADE), 1, 1, shared_payload);
```

### 5.2 Mesh shader — emissão genérica por template

O switch hardcoded (CUBO/PLANTA) desapareceu. Cada thread lê o bloco do voxel, resolve o template no dicionário, conta os triângulos que sobrevivem ao culling por tag e emite vértices copiados do pool global (com rotação yaw) somados à origem do voxel:

```c
// Slang: mesh shader (por voxel do grupo)
def   = global_block_registry[block_id];
tmpl  = mesh_templates[def.mesh_template_index];
if (tmpl.triangle_count > 0) {
    if (tmpl.flags & TEMPLATE_FLAG_HAS_FLUSH_FACES) {
        face_mask = compute_visible_face_mask(slot, voxel_coord,
                        payload.chunk_world_origin, cam, payload.neighbor_slots);
    }
    for (t in 0..tmpl.triangle_count)
        if (triangle_survives_culling(template_triangles[tmpl.triangle_offset + t],
                                      def.rotation, face_mask))
            t_cnt++;
    if (t_cnt > 0) v_cnt = tmpl.vertex_count; // voxel todo culpado: 0 vertices
}
// Prefix sum exclusivo (thread 0) -> SetMeshOutputCounts -> emissao
```

Voxels totalmente ocluídos (todos os triângulos culpados) emitem zero vértices — a economia do culling aparece no prefix sum e no SetMeshOutputCounts.

## 6. Caminho B — templates de malha (data-driven)

A tabela de templates é o equivalente geométrico do dicionário de blocos: quatro buffers device-local (bindings 10/11/12/19) — `mesh_templates` (metadados), `template_vertices` (float3 em [0,1]³, stride 16), `template_triangles` (u32 packed) e `template_uvs` (float2 por vértice, stride 8 — VS-11, paralelo e indexado como `template_vertices`).

**Triângulo packed em 32 bits:** 3 índices locais (8 bits cada) + tag de culling (8 bits): `v0 | v1<<8 | v2<<16 | face_culling<<24`.

```odin
// Odin: MeshTemplate (std430, 32 bytes) — espelha o Slang
MeshTemplate :: struct {
    vertex_offset, vertex_count:     u32, // no pool template_vertices
    triangle_offset, triangle_count: u32, // no pool template_triangles
    worst_case_tris:                 u32, // pre-computado no load (orcamento do pack)
    flags:                           u32, // bit 0: HAS_FLUSH_FACES
    uv_offset:                       u32, // no pool template_uvs (VS-11); 0xFFFFFFFF = sem UVs
    padding_1:                       u32,
}
```

### 6.1 Contrato de carga

- **Regra do voxel unitário:** todo voxel ocupa 1 unidade³; vértices do template devem estar em [0,1]³ (o empacotador rejeita o resto). A exceção é a sobra de folhagem: raio horizontal de até `0,88` a partir do centro e altura de `-0,25` a `1,4`. Objetos maiores são divididos em múltiplos voxels-parte no registro.
- **Regra das UVs (VS-11):** quando o template tem pool de UVs (`uv_offset != 0xFFFFFFFF`), todo vértice deve ter UV em [0,1]² — o load rejeita com o índice do template e do vértice (mesmo padrão da regra do voxel unitário). Template sem pool de UVs é válido: o mesh shader emite a sentinela `(-1,-1)` e o fragment usa o triplanar (fallback).
- **Limites por template:** até 32 vértices e 24 triângulos pior-caso. Com esses limites, a subdivisão ×4 (8 voxels/grupo) sempre cabe no orçamento: 8×32 = 256 vértices, 8×24 = 192 triângulos.
- **worst_case_tris** é pré-computado pela CPU: triângulos nunca culpados +, por eixo, max(tris na face+, tris na face−).
- **Tag de culling:** 0..5 = triângulo colado na face do voxel (culpado por vizinho sólido ou câmera atrás do plano); 7 = nunca culpado (interior, diagonais, plantas).
- **Rotação:** `BlockDefinition.rotation` (0..3) aplica yaw de 90° aos vértices e remapeia as tags de culling — orientações não consomem IDs nem templates.

**Built-ins:** índice 0 = vazio (AR, 0 vértices/0 triângulos), 1 = cubo (8 vértices, 12 triângulos, 2 por face), 2 = planta (dois quads cruzados, 4 triângulos com tag 7). O comportamento do cubo é bit a bit idêntico ao código hardcoded anterior (verificado por simulação). **Nota de integração (VS-14, fecha B6):** tags 7 exigem `CULL_MODE_NONE` no pipeline — mantido; a transparência da folhagem é **alpha-test cutout** no fragment (`BlockDefinition.flags` bit 0 = `transparente`: descarte de fragmentos com `albedo.a < 0.5` após a amostragem UV/triplanar), sem blending nem ordenação. O bloco `planta` (id 4) usa a mesh "planta" (duas quads em X, tags 7) + textura RGBA com recorte; o worldgen o spawna na coluna via wang hash `wang(wang(x) ^ z) % 1000 < 100` (10%) no voxel acima da grama. **Emenda 2026-11-07 (pós-validação):** a planta é **não-sólida** — `BlockDefinition.flags` bit 1 `NON_SOLID` (JSON `"solid": false`, separado de `transparent`): ocupa o voxel (renderiza a cruz em X, brick não perde itens) mas não suprime faces de vizinhos, não oclui bricks, não entra no bitmask `solid` do mirror nem move o heightmap (o export é o topo **sólido** = `altura`; colocar/remover planta acima da superfície é no-op para o heights). Contrato de carga: ids 1..4 obrigatórios (campos opcionais `transparent` e `solid` por bloco, bool — tipo errado é rejeitado no load e no validador offline).

**Carga data-driven (VS-12, ADR-A1):** desde a VS-12 os templates, o registry de blocos e o albedo vêm de `assets/blocks.json` (seções `meshes`/`textures`/`blocks`, referências por nome), carregado e validado antes de `CreateEngine` por `src/engine/voxel_assets.odin` e formatado bit a bit nos contratos acima (mesmas regras de validação, agora citando o nome do objeto). As texturas são PNGs de dimensão uniforme (máx. 256×256 nesta fatia), decodificadas com `core:image/png` e enviadas como `Texture2DArray` com uma camada por textura na ordem de definição — o caminho de amostragem (índice de camada + UV) não muda. Com o JSON ausente, o init usa os built-ins desta seção + paleta procedural (fallback com paridade verificada). Validação offline espelhada em `tools/sim/assets_check.py`.

## 7. E1 — edição de voxels bufferizada (novo na v3.0)

Toda edição, de qualquer origem, entra por `request_voxel_edit(world_voxel, block_id)`. Uma fila na CPU faz dedup «última escrita vence» por voxel (`map[[3]i32]int`) e o flush periódico (`EDIT_FLUSH_INTERVAL_MS = 100`; 0 = todo frame; `force_next_flush` para latência mínima) agrupa as edições por chunk e despacha um compute **no command buffer do frame, antes do render pass**, com barreira COMPUTE → TASK|MESH.

### 7.1 Estruturas e ring

```odin
// Odin: lote de edicao por chunk (16B) e edicao packed (u32)
EditChunkJob :: struct { slot, first_edit, count, pad: u32 }
// edicao packed: bits [0..15) = voxel_index (15b, y-major local) | bits [16..32) = block_id

// Ring host-visible de 2 frames (mesmo padrao do visible_chunks):
// binding 13: jobs    8 KiB  (512 EditChunkJob)
// binding 14: edits   32 KiB (8192 edicoes u32)
// binding 15: results 32 KiB (feedback: applied / noop / rejected)
// PushConstants = 92 B (VS-08: + visible_chunk_capacity)
```

Só chunks CACHED/RENDERABLE entram no lote — o flush nunca disputa slot com a geração (preserva o B1). Pedidos sobre chunks GENERATING/ausentes ficam num mapa de pendentes por chunk e reintegram quando o chunk conclui. **Tetos:** 4.096 edições/flush, 256 chunks/flush, 1.024 edições/chunk/flush; o excedente espera o próximo flush.

### 7.2 O shader apply_voxel_edits

Um workgroup de 128 threads por chunk. O coração é a manutenção da **paleta dinâmica** — o ChunkHeader cresceu de 1040 B para 2064 B com o vetor `refcount[256]` (u8 por entrada; o pack conta as referências na Fase C; o slot 0 conta os não-sólidos):

- **Bloco novo no chunk:** aloca um slot de paleta livre por CAS em `refcount == 0` (o slot 0 nunca é reciclado — invariante do B3); se o `plane_count` cresce, os planos novos são zerados antes do primeiro uso; `plane_count` nunca encolhe até uma re-geração.
- **Última remoção de um tipo:** refcount chega a zero e o slot entra num hash de tombstones (512 buckets) para reciclagem preguiçosa.
- **Manutenção estrutural no mesmo passe:** flag EMPTY recalculada (obrigatório limpar — o task shader dá early-out em EMPTY) e os 2 bits de subdivisão (Caminho B) dos bricks sujos são recomputados a partir dos planos.
- **Chunks com `CHUNK_FLAG_PALETTE_OVERFLOW` são somente-leitura:** a edição é rejeitada com código próprio no ring de resultados (lido pela CPU 2 frames depois).

**Validação:** simulação Python bit-a-bit do shader (11 cenários × 7 invariantes: decode==verdade, refcount==recontagem, paleta sem duplicatas, ocupação, coarse, EMPTY, subdivisão==recálculo, crescimento de planos 1→3, reciclagem de slot, paleta cheia rejeita, overflow rejeita, subdivisão ×4→×0, AR ressuscitado 0→1) e da CPU (conversão mundo→chunk com negativos, dedup, pendências, tetos).

## 8. C2 — mirror CPU-side (novo na v3.0)

Infraestrutura genérica de acesso ao mundo pela CPU: um mirror do grid lógico em RAM, otimizado para a consulta «que bloco há em (x,y,z)?». Não replica o formato packed da GPU — é uma segunda materialização da mesma verdade (worldgen + journal de edições do E1), em formato de consulta. Consumidores futuros: física, IA, ferramentas, serialização de save.

### 8.1 ChunkPage — a unidade de armazenamento

```odin
// Odin: pagina do mirror — 32^3 voxels, 1:1 com o slot da GPU
CHUNK :: 32
MirrorState :: enum u8 { PENDING_READBACK, MATERIALIZED, EVICTED }

ChunkPage :: struct {
    coord:    [3]i32,                     // coordenada do chunk
    edit_seq: u32,                        // versao do journal aplicada (paritaria com a GPU)
    state:    MirrorState,
    pending:  [dynamic]Edit,              // edicoes retidas ate a materializacao
    // -- header alinhado a 64B; planos de dados abaixo --
    solid: [CHUNK*CHUNK*CHUNK/32]u32,     // 4 KiB — derivado de BlockDefinition.is_solid
    heights: [CHUNK*CHUNK]u16,             // 2 KiB — VS-13: y do topo sólido da coluna (z-contíguo x|z<<5); 0xFFFF = vazia
    ids:   [CHUNK*CHUNK*CHUNK]u16,        // 64 KiB — grid denso, block ID direto, SEM paleta
}
// total ~70,1 KiB (VS-13; era ~68,1 KiB); pool de paginas de tamanho fixo (O(1), sem fragmentacao,
// ponteiros estaveis p/ leitores concorrentes)
```

Duas decisões de formato: **denso u16, sem paleta** — a CPU jamais mantém uma paleta paralela (a divergência paleta-GPU × paleta-CPU deixa de existir; inclusive chunks em overflow de paleta, somente-leitura na GPU, são editáveis no mirror, com reconciliação pelo feedback do E1); e **indexação y-major** — `idx = y | z<<5 | x<<10` — de modo que a coluna vertical é contígua (64 B = 1 linha de cache). Desde a **VS-13 (2026-11-07)** a página ganhou o **heightmap da coluna**: 1.024 u16 (2 KiB, índice **z-contíguo `x | z<<5`** — deliberadamente diferente do índice y-major do grid, pois é uma matriz 2D de colunas), guardando o y do sólido mais alto de cada coluna (`0xFFFF` = coluna vazia). O journal do E1 o mantém (colocar sólido acima do topo sobe; remover o bloco do topo rescanza a coluna — 32 leituras do bitmask; demais casos inalterados) e a consulta `mirror_height_get(chunk, x, z)` responde em O(1) — a operação «altura do chão» deixa de ser um scan vertical.

**Geração (VS-13 + VS-22):** o `generate_voxels` calcula a altura de cada coluna uma única vez por workgroup — as threads com y-local 0 (64/workgroup) avaliam o terreno (até a VS-13: dois ruídos fixos, `32 + h1 + h2`; desde a VS-22: pipeline data-driven de biomas — clima (T,H), classificação e blending — ver §3.1) e gravam num `groupshared uint16[8][8]`; após barrier os 512 threads leem a altura da sua coluna e derivam o `block_id` por faixa de y — saída determinística (equivalência bit a bit na VS-13; bit a bit por construção na VS-22, REQ-BIO-04). Avaliações de ruído de terreno por chunk ficam na casa das 8.192 por coluna (as 4 fatias-y de um mesmo (x,z) recalculam a mesma coluna, pois o groupshared é por workgroup e o dispatch/thread mapping ficaram inalterados). As mesmas threads de coluna exportam o topo sólido de cada coluna no ring paralelo do heightmap (binding 20).

### 8.2 Caminho de leitura

```odin
// Odin: resolucao mundo -> pagina (hash map aberto [3]i32 -> ^ChunkPage)
VoxelSample :: struct { id: u16, solid: bool }
VoxelResult :: union { VoxelSample } // nil = desconhecido

voxel_get :: proc "contextless" (w: ^World, pos: [3]i32) -> VoxelResult {
    page := mirror_lookup(w, pos >> 5)
    if page == nil || page.state != .MATERIALIZED do return nil // unknown
    l   := pos & 31
    idx := (u32(l.x)*32 + u32(l.z))*32 + u32(l.y)
    return VoxelSample{ page.ids[idx], bitmask_test(page.solid[:], idx) }
}
```

A API é **tri-state**: dado presente ou «desconhecido» (página ausente / em readback). A política sobre o desconhecido é do consumidor; o mirror apenas expõe `mirror_request(chunk)` para puxar páginas sob demanda. Custo da query de ponto: ~30–40 ciclos de hash + 1–2 loads.

### 8.3 Caminho de escrita (journal dual-apply)

```odin
// Odin: mesma sequencia ordenada que o flush E1 envia a GPU
journal_apply_cpu :: proc (w: ^World, chunk: [3]i32, edits: []Edit) {
    page := mirror_lookup(w, chunk)
    if page == nil do return // fora da bolha: so a GPU recebe
    if page.state == .PENDING_READBACK { append(&page.pending, ..edits); return }
    for e in edits {
        idx := local_index_y_major(e.voxel)
        page.ids[idx] = e.block_id
        bitmask_write(page.solid[:], idx, block_defs[e.block_id].is_solid)
    }
    page.edit_seq += 1 // GPU incrementa o mesmo contador no flush
}
```

Como dedup e ordenação acontecem uma única vez, antes dos dois consumidores, GPU e RAM executam exatamente a mesma sequência — **convergência por construção**. Em build de debug, um hash periódico do denso contra um re-export da GPU com o mesmo `edit_seq` detecta qualquer divergência na hora.

### 8.4 Readback: do compute à página

```
generate_voxels (GPU)                saída secundária: grid denso u16 y-major + heightmap da coluna (só se o job tem mirror_ring_slot)
        ▼
ring host-visible — 64 slots × 64 KiB = 4 MiB (binding 16)   ← a escrita do shader É o readback
ring de heightmap — 64 slots × 2 KiB (binding 20, VS-13)     ← paralelo, mesmo índice de slot
        ▼ (handler de conclusão: WaitSemaphores(0) como acquire host)
ChunkPage (RAM)                      memcpy (+ heights) → MATERIALIZED → replay do pending → aberta p/ consultas (voxel_get / mirror_height_get)
```

*Figura 3 — Fluxo de readback do C2 (versão implementada em 2026-11-03). Latência típica: 1–3 frames; banda: 64 KiB/chunk (irrisório em PCIe); export condicionado à bolha de simulação.*

O export (Seção 3.3) é condicionado à bolha de simulação — chunks fora dela não pagam nem a escrita densa nem a banda de PCIe. Na materialização, as edições retidas em `pending` são reaplicadas antes de a página abrir para leitura — a mesma semântica de pendências que o E1 já usa para chunks em geração.

**Retry e descarte (implementado):** ring cheio ou tarefa já reivindicada → `mirror_service_retries` (todo frame) acopla slot a tarefa pendente ou agenda tarefa `export_only` (fila separada `pending_export_tasks`; worker: até `chunks_per_batch` por lote, alternando com a geração quando as duas filas têm tarefas, **SEM pack** — repackar apagaria edições do packed). A evicção da bolha (`mirror_update_bubble`) tira da fila os exports de páginas esquecidas (`discard_unwanted_exports`) e nunca esquece os 26 vizinhos do chunk da câmera, que a física pode pedir mesmo com `simulation = 1`; exports **EM VOO** são liberados só pelo handler de conclusão — anti-ABA por coord+geração, mesma disciplina do B1 (**nunca liberar slot de ring em voo**).

**Reconciliação de rejeições:** o mirror aplica otimisticamente; se o ring de resultados do E1 reportar a edição como rejeitada (chunk somente-leitura), a página reverte por replay do journal sem aquela edição. **Decisões descartadas:** leitura direta do device-local via Resizable BAR (latência de PCIe no hot path) e dual-execution do worldgen na CPU (exigiria determinismo bit-exato de float entre CPU e GPU).

## 9. Orçamentos e invariantes (resumo)

| Item | Valor |
|---|---|
| Slots de chunk | derivados: `resident_slots = ⌈|esfera(unload)| × 1,05⌉` (4.378 nos defaults — emenda 2026-11-06: retenção até unload + transitório B1) |
| Voxels por chunk | 32³ = 32.768 |
| Brick | 4×2×4 = 32 voxels = 1 word |
| Coarse cell | 8³ voxels = 1 bit (descarte de 512 voxels) |
| Occupancy words por chunk | 2.114 (1024 ocupação + 2 coarse + 64 subdivisão + 1024 solidez) |
| ChunkHeader | 2.064 B (com refcount[256]) |
| Paleta | 8 planos × 256 entradas; **slot 0 = AR**; overflow → flag + `special_voxel_count` |
| Task payload | 2.048 entradas ≈ 8,2 KB (< 16 KB) |
| Orçamento mesh shader | 256 vértices / 192 triângulos por grupo — garantido por subdivisão |
| Lote do worker | até `chunks_per_batch` chunks (16) por vkQueueSubmit2 (1 claim = 1 lote = 1 timeline) |
| Flush de edição | 100 ms; tetos 4.096 edições / 256 chunks / 1.024 por chunk |
| ChunkPage (mirror) | ~70,1 KiB (VS-13; era ~68,1), y-major + heightmap 2 KiB z-contíguo, pool derivado: `mirror_pages = ⌈max(|esfera(simulation)|, 27) × 1,5⌉` (773 nos defaults, ~53 MiB) |
| Ring de mirror | `mirror_ring_slots = max(64, 2^⌈lg scratch⌉)` slots × 64 KiB host-visible (binding 16); ring de heightmap paralelo × 2 KiB (binding 20, VS-13) |
| PushConstants | 92 B (com edit_job_offset e visible_chunk_capacity — VS-08) |
| BlockDefinition | 48 B std430 |
| VisibleChunk | 48 B (com neighbor_slots[6]) |

**Pendentes (backlog):** B7 (amostragem PBR real), B8 (distância em i64); B6 fechado pela VS-14 (alpha-test cutout + spawn determinístico; blending/translucidez real, alpha-to-coverage e probabilidade configurável seguem como BLK-29..31); fila de prioridade em heap, Hi-Z/oclusão, LOD, transparência, fusão generate+pack (scratch de 131 KB ida e volta), planos alocados adaptativamente por plane_count, camera-relative rendering, fallback clássico para GPUs sem VK_EXT_mesh_shader, persistência do journal em disco (mundo sobreviver ao unload) e camadas derivadas do mirror (navegação, física) quando houver necessidade.

## 10. Configuração e provisionamento runtime (VS-08)

Os parâmetros de streaming/compute deixaram de ser constantes de compilação. `src/engine/config.odin` carrega `vox.ini` (seções `[streaming]`, `[compute]`, `[sync]`, `[lod]`, `[lighting]`, `[textures]` e `[occlusion]`; `--config <caminho>` sobrescreve o caminho; arquivo ausente → defaults + warning) **antes** de `CreateEngine` — erros de coerência/formato/parse encerram a inicialização com mensagem explicativa, sem criar a janela. Na seção `[textures]` (VS-29), as chaves `mipmaps` (`true|false`, padrão `true`), `filter` (`trilinear|nearest_mip_linear|nearest`, padrão `trilinear`), `anisotropy` (`1..16`, padrão `8`), `lod_bias` (`-2.0..2.0`, padrão `0.0`) e `max_mip_levels` (`0..9`, padrão `0`) governam a cadeia de mips e o sampler único; na seção `[occlusion]` (VS-30), `hiz` (`true|false`, padrão `true`) habilita a oclusão hierárquica por Hi-Z em duas fases. `config_device_bytes_required` soma a cadeia de mipmaps do albedo (`texture_mip_chain_level_count` e `texture_mip_chain_total_bytes`) e os recursos do Hi-Z (`hiz_bytes`: pirâmide `R32_SFLOAT` em meia resolução + mips e os 6 buffers de rejeitados `full`/`coarse`/`heavy` × `frames_in_flight`). `[streaming] shadow_distance` (chunks, default 4 = 128 u) limita o alcance das sombras: a validação exige `1 ≤ shadow_distance ≤ vision` e o valor convertido (`× 32`) alimenta `LightGlobals.params.x`, o `t_max` dos shadow rays do sol, das luzes dinâmicas e do bounce da GI (corte duro, sem penumbra). As capacidades são sempre **derivadas**: `visible_capacity = |esfera(vision)|` (visíveis publicados por frame e capacidade da fila de trabalho), `resident_slots = ⌈|esfera(unload)| × 1,05⌉` (emenda 2026-11-06, era `|esfera(generation)|` — o conjunto vivo inclui CACHED até unload + transitório de aposentadoria B1; margem de 5% para o transitório, arredondamento `(n×105+99)/100` em u64), `scratch_chunks = batches_in_flight × chunks_per_batch`, `mirror_pages = ⌈|esfera(simulation)| × 1,5⌉`, `mirror_ring_slots = max(64, próxima potência de 2 ≥ scratch_chunks)`. Após o VMA, a soma dos bytes device é confrontada com o budget da heap device-local (VS-05) × 0,9 antes de qualquer buffer do motor ser criado (REQ-CFG-04). O shader conhece a capacidade de visíveis pelo push constant `visible_chunk_capacity` (92 B). As filas de desenho e de rejeitados do Hi-Z param de crescer em `WORK_ITEM_CAPACITY_LIMIT = 2²⁰` itens (full) e `COARSE_WORK_ITEM_CAPACITY_LIMIT = 2¹⁹` (coarse), iguais em `config.rs` e `constants.slang`. Rejeitado que não cabe segue na fase 1; `voxel_queue_usage.rs` lê os contadores de cada quadro, mostra `work_items_full`, `work_items_coarse` e `work_items_heavy` no Tracy e avisa no log se uma fila de desenho passar do teto. O backlog B5 (raio de geração > slots) está absorvido: a bolha de geração cabe nos slots (esfera de unload × 1,05) por construção.

## 10. Bus de eventos de input, gravação e replay (VS-07, novo na v3.0)

Todo input (teclado/mouse/fechamento) e todo comando (`TeleportTo`, `LookAt`, `AddBlock`, `RemoveBlock`, `Wait`, `ToggleTelemetry`, `TelemetrySnapshot`) é um evento tipado no módulo `src/engine/events.odin`. Callbacks GLFW são produtores puros (`proc "c"`, sem contexto/alocação) que empurram numa fila anel de 4.096; o loop drena uma vez por frame (após `PollEvents`, antes de `Update`): grava em JSONL (`bin/events/`, flush por linha) e despacha aos handlers por tipo. O conjunto de teclas pressionadas é derivado de `KeyPress`/`KeyRelease` (sem `glfw.GetKey`); `KeyPress{duration}` agenda o release em `t + duration`.

| Item | Valor |
|---|---|
| Fila | 4.096 eventos (anel); overflow descarta com contador + warning único |
| Timestamp | `t = glfw.GetTime() − t0` (t0 no fim da init); dreno compartilha o `t` |
| Replay | `--replay <jsonl>` (fatal pré-janela se inválido), cursor ordenado por `t`, `Wait` hold-until, skips contados, `--exit-after-replay` |
| Flags | `--record <caminho>` / `--no-record` (default grava em `bin/events/`); `--full-teardown` força teardown Vulkan completo; `--validation` ativa a `VK_LAYER_KHRONOS_validation` (desligada por padrão) |
| Validação | `tools/sim/events_check.py` — schema por tipo, `t` monotônico, exit 0/1 |

## 11. Tracy profiler (CPU zones) — VS-15

Profiling de CPU **opt-in por define de compilação**, via bindings Odin do [oskarnp/odin-tracy](https://github.com/oskarnp/odin-tracy) (v0.14.1) vendored em `vendor/tracy/` com a `tracy.lib` x64. A telemetria VS-05 (CSV/JSON/labels GPU) continua sendo a base, inalterada — Tracy é aditivo.

| Item | Valor |
|---|---|
| Define | `TRACY_ENABLE` (`#config`, default `false`); `vox run` desligado, `vox tracy` ligado |
| Wrapper | `src/engine/tracing.odin` (CPU/lifetime/locks) + `src/engine/tracing_gpu.odin` (GPU); desligado, toda a API é no-op inline e `TracingIsConnected()` é `false` |
| Link | `bindings.odin` vendored faz `foreign import tracy "tracy.lib"` **só com `TRACY_ENABLE=true`** (desligado usa `system:kernel32`) — o build default não depende da lib |
| Rebuild da lib | `tools\build_tracy_client.bat` (clone `--recurse-submodules` do odin-tracy, client C++ com `-MD` — o `-MT` do upstream colide com o CRT do VMA — e `-DTRACY_MANUAL_LIFETIME -DTRACY_DELAYED_INIT`: o startup do profiler é manual, depois do init Vulkan — ver BLK-37 no backlog) |
| Zones (main) | `frame`, `events_drain`, `engine_update`, `frame_wait`, `render_record`, `present`; sub-zones `service_completions`, `streaming_slice`, `mirror_service`, `publish_visible`, `edit_flush`, `apply_edits_record`, `builder_record`, `finalize_record`, `mesh_draw_record`, `barriers_record`, `drain`, `replay_cursor` |
| Zones (worker) | `worker_iteration`, `claim_batch`, `build_jobs`, `wait_batch_slot`, `submit_batch`; mundo `service_completions`, `streaming_slice`, `mirror_service`, `publish_world` e E1 |
| GPU zones | Contexto 0 (`graphics`): `apply_edits`, `build_work_queue`, `finalize_work_queue`, `draw_mesh`; contexto 1 (`compute`): `generate`, `pack` |
| Call stacks | `vox tracy` passa `-define:TRACY_CALLSTACK=10`; cada zone CPU captura até 10 frames (custo adicional de stack walking e transmissão) |
| Locks | `queue_mutex` e `results_mutex`, anunciados no startup e instrumentados por `tracing_mutex_lock/unlock` |
| Extras | `FrameMark` por frame; threads `main`/`voxel_worker`; `AppInfo` com a config efetiva; plots `visible_chunks`, `work_items`, `empty_chunks` (só quando conectado) |

### Instrumentação contínua (2026-11-27) — cobertura GPU, plots de espera e memória

**Cobertura GPU completa:** todo `CmdDispatch`/`CmdDraw` do projeto tem zone GPU + label — inclusive `build_heavy_queue`/`finalize_heavy_queue` e as passagens Two-Phase Hi-Z (`VS-30`). Inventário: gráfica `apply_edits`, `light_relight` (zone única seed+15 propagates — a versão por dispatch, `light.seed`/`light.propagate` ×15, pressionava o query pool e sumia após ~2 s), `build_work_queue`, `finalize_work_queue`, `build_heavy_queue`, `finalize_heavy_queue`, `depth_prepass`, `hiz_build_p1`, `build_work_queue_p2`, `lod_build_work_queue_p2`, `build_heavy_queue_p2`, `depth_prepass_p2`, `hiz_build_p2`, `draw_mesh`, `lod_build_work_queue`, `lod_finalize_work_queue`, `lod_draw_mesh`, `rt_trace`, `rt_accumulate`, `rt_denoise`, `composite`; compute `generate`, `pack`, `lod_generate`. A política VS-16 de omissão sob pressão de query pool é mantida.

**Plots de explicabilidade do `wait_timeline` (main, guardados por `TracingIsConnected`):** `wait_timeline_us` (duração real da espera do slot de frame), `in_flight_frames` (timeline gráfica submetida − completada), `hiz_valid` (`1` quando Hi-Z ativo e histórico válido, `0` caso contrário), `vram_total_mb`, `vram_block_mb`, `vram_device_local_mb`, `vram_blocks`, `vram_allocations` (`vma.CalculateStatistics` 1×/frame — chamada lenta, só com profiler conectado). Na worker (seção do `queue_mutex`): `full_pending_tasks`, `full_export_pending`, `full_batches_in_flight`, `full_queue_depth` (lotes submetidos − concluídos) e `ram_mirror_pages_live`. No manager coarse: `lod_queue_depth`, `lod_transitions_active`, `lod_stale_edits` (além dos plots VS-27 existentes).

**Memory profiling (BLK-34 atendido parcialmente):** helpers `tracing_memory_alloc`/`tracing_memory_free` em `tracing.odin` pareiam `AllocN`/`Free` com o lifetime manual do profiler (BLK-37): alocações anteriores ao `TracingStartup` são descartadas pelo client, então o free correspondente é suprimido por flag `traced` no recurso — sem isso o capture reporta "Memory free event without a matching allocation". Rastreados: **todos os buffers VMA** (`GpuBuffer.traced`, nome por recurso `vram/<nome>` — occupancy_pool, work_queue, coarse_*, sparse_*, etc.; default `vram/buffer`), **imagens RT** (`vram/rt_gbuffer0..2`, `vram/rt_radiance`, `vram/rt_history_a/b`, `vram/rt_filtered_output`), depth (`vram/depth_buffer`), texturas (`vram/albedo_palette`, `vram/pbr_dummy`) e **RAM estrutural**: pool de páginas do mirror (`ram/mirror_pool`, ~35 MiB) e texturas decodificadas (`ram/texture_pixels` — alocada antes do Startup, portanto não aparece na sessão; limitação registrada). Resize do RT free+alloc pareado. Swapchain não é VMA — não rastreada. Anexar o capture a um processo já em execução pode reportar um free órfão de fronteira (alloc pré-conexão evictado do ring do client) — benigno, some quando a captura começa junto com o app.

### Relight com orçamento e prioridade por distância (VS-23, ajuste 2026-11-27)

O relight (seed + 15 passes de propagação) roda na fila gráfica. Causa raiz do stall de streaming investigada em 2026-11-27: o dirty set de luz ficava pinado no teto de 1024 jobs todo frame; os 16 dispatches de até 1024×512 threads saturavam a GPU, preemptavam a fila de compute e inflavam o `generate` de ~0,7 ms para 50+ ms. Mitigação aprovada pelo mantenedor:

- **Prioridade por distância:** `light_build_jobs` processa os dirty mais próximos da câmera primeiro (seleção linear por `distance²` em chunk; a expansão 27× por dirty permanece atômica — um dirty só sai do set quando sua vizinhança coube no orçamento).
- **Orçamento por frame:** `[lighting] max_jobs_per_frame` (default **128**, válido 1..1024; `MAX_LIGHT_JOBS_PER_FLUSH` segue como teto de segurança do ring). Dirtys não selecionados persistem no set e convergem nos frames seguintes ou quando a câmera se aproxima; `publish_required` é forçado enquanto houver backlog, então a convergência não depende de movimento de câmera. A matemática seed/propagate e os 15 passes por job não mudam — o orçamento é por JOB, nunca por passe.
- **Observabilidade:** plots `light_jobs_pending` (backlog — crescimento sustentado indica saturação) e `light_jobs_selected` (jobs do frame); zone GPU única `light_relight` cobrindo seed+propagates.

### Como ler um stall de `wait_timeline`

1. `wait_timeline_us` alto + `in_flight_frames` no teto (= `frames_in_flight`) → a GPU é o gargalo; veja a timeline GPU da fila gráfica.
2. Na fila **compute**, compare `generate`/`pack`/`lod_generate`: `generate` dominante com `full_queue_depth`/`lod_queue_depth` altos → worldgen saturado, a main espera o publish (`frame_wait`); é o caso conhecido da geração bimodal (VS-23).
3. `full_pending_tasks`/`lod_pending_tasks` crescentes com `full_batches_in_flight` no teto (`batches_in_flight`) → throughput de geração insuficiente; considere reduzir `chunks_per_batch` para granularidade de pico.
4. GPU gráfica dominada por `draw_mesh`/`rt_trace` → custo de raster/GI, não de streaming; correlacione com `visible_chunks`/`lod_chunks_cached`.
5. Pico isolado de `wait_timeline_us` junto de `apply_edits`/`light_relight` longos → flush E1/relight no frame. Se `light_relight` aparece TODO frame com duração alta e `light_jobs_pending` pinado, o backlog de relight está saturando a GPU (caso da mitigação VS-23 2026-11-27): confira `light_jobs_selected` (≤ `lighting.max_jobs_per_frame`) e a convergência de `light_jobs_pending`.
6. Memória: `vram_device_local_mb` perto do budget (log de config) explica lentidão de alocação; `ram_mirror_pages_live` no teto indica pressão da bolha de simulação.

### Como rodar com a UI Tracy (AC-02, manual)

1. O pacote da UI Tracy (**v0.14.1**) já fica em `tools\tracy\` (`tracy-profiler.exe` + utilitários; não versionado, `*.exe` ignorado pelo git). Se precisar reobter: release oficial em https://github.com/wolfpld/tracy/releases/tag/v0.14.1.
2. Execute `vox tracy` na raiz do repo (abre a UI, compila o que mudou com a feature `tracy` e roda `vox.exe`).
3. Na UI Tracy, clique em **Connect** (ou aguarde o app aparecer no listen). O profiler sobe logo após o init Vulkan (`TRACY_MANUAL_LIFETIME`), então a janela do app pode aparecer alguns segundos antes da conexão ser possível.
4. Confira: frames no marcador `FrameMark`; sub-zones CPU e call stacks; locks `queue_mutex`/`results_mutex`; timeline GPU com `generate`/`pack` no compute e as quatro passagens na gráfica; plots atualizando por frame.

Sem a UI aberta o client roda desconectado com custo mínimo e o log mostra `Tracy IsConnected()=false`; os plots são pulados (`TracingIsConnected()` guarda a coleta). Memory profiling de buffers/imagens VMA e RAM estrutural foi adicionado na instrumentação contínua (seção acima); o restante de BLK-34 (heap geral) permanece no backlog.

`src/engine/tracing_gpu.odin` mantém uma query pool dedicada por fila, com ring de 4.096 timestamps. Cada zona consome dois IDs distintos (begin/end); coleta gráfica ocorre após `WaitTimelineSemaphore` e compute após a espera do lote. Apenas faixas coletadas são resetadas; pressão no ring omite zonas com warning único, sem overflow. Calibração inicial usa timestamp GPU + `GpuNewContext(period=timestampPeriod)`; re-sync ocorre a cada 60 coletas sem sobrescrever sync pendente. Os emits seguem `TracyVulkan.hpp` e usam a fila serial com lock interno. As pools da telemetria VS-05 são independentes e permanecem inalteradas.

**Captura sem UI:** `tools\tracy\tracy-capture.exe -o sessao.tracy` conecta headless ao app e grava o trace. Com o patch local em `tools/tracy/checkpoint-capture/`, também aceita `-i <segundos>` (checkpoint cumulativo periódico com substituição atômica) e `-P <pid>` (encerra limpo se o processo morrer antes de conectar). Pelo jogo, use `--tracy-headless` (`vox tracy --headless`), opcionalmente com `--tracy-save-interval <1..3600>`, `--tracy-dir <pasta>` ou `--tracy-output <caminho>`. Para listar cada zona GPU: `tools\tracy\tracy-csvexport.exe -g -u sessao.tracy > gpu.csv`. Salve capturas e exports de análise em `bin/debug/<VERSION_STRING>/tracy/`.

## 13. Física de gameplay — solver CPU sobre o mirror (VS-19, ADR-F1)

Física autoritativa roda **na thread principal**, sobre as APIs mutexadas do mirror C2 (VS-18: a worker continua única dona das mutações). `src/engine/physics.odin` é o módulo único; o algoritmo é espelhado bit a bit por `tools/sim/physics_sim.py` (42 checks).

### 13.1 Tabela física data-driven (REQ-PHY-01)

`PhysicsDefinition` (flags + fricção + restituição, por id de bloco) é exclusivamente CPU-side, carregada do objeto opcional `physics` por bloco em `assets/blocks.json` (`blocking`, `hittable`, `friction` ≥ 0, `restitution` em [0,1]; flags desconhecidas e tipos inválidos são fatais citando o bloco). Defaults: `blocking` = solidez do tipo, `hittable` = true, fricção 0.6, restituição 0. Ar (id 0) nunca bloqueia nem é atingível; a planta (4) é não-bloqueante e atingível. Fallback built-in (`physics_init_builtin`) tem paridade semântica. `BlockDefinition`/std430 de 48 B não mudou e nenhuma propriedade física vai ao shader.

### 13.2 Tempo, corpos e sweep (REQ-PHY-02/03/04)

- Passo fixo `PHYSICS_FIXED_DT` = 1/60 s por acumulador; teto de `PHYSICS_MAX_STEPS_PER_FRAME` = 5 passos/frame (dt de frame clampado em 0.25 s); o excesso é **descartado e contado** (`dropped_steps`) — nunca espiral de morte. Mesmo estado + mesma sequência de inputs ⇒ mesmo resultado (replay best-effort no modelo VS-07).
- Corpo = AABB alinhada à grade (`position` = canto mínimo). O deslocamento do passo resolve **X→Y→Z** em subpassos de ≤ 0,4 voxel (anti-tunneling), com clamp exato na fronteira do voxel: contato zera o componente (restituição da `PhysicsDefinition` quando > 0), preservando os demais — sliding. O bitmask `solid` filtra candidatos; `ids` + tabela resolvem a semântica.
- `grounded` é recalculado por contato real a cada passo (probe de apoio com eps; nada persiste após perder o apoio). Fricção: damping horizontal = `1 - friction·10·dt` ao apoiar (regra determinística documentada). Step-up: só após bloqueio horizontal, com TODA a AABB livre na altura +1 e apoio bloqueante no destino; limite de 1 voxel.

### 13.3 Fast-path de chão (REQ-PHY-05)

`physics_ground_probe` responde o apoio via `ChunkPage.heights` em O(1)/coluna quando: colunas cobertas pela AABB todas conhecidas, topo ≠ 0xFFFF, mesmo chunk no plano XZ e corpo inteiramente acima do topo mais alto. 0xFFFF, travessia de chunk, corpo abaixo do topo (interior/caverna), página ausente ou deslocamento vertical caem no sweep completo — o fast-path nunca elimina testes de teto/paredes e nunca contradiz o sweep (prova de equivalência na sim).

### 13.4 Mundo desconhecido (REQ-PHY-06)

Página ausente/em readback **nunca é interpretada como ar**: o passo inteiro é revertido (sem deslocamento parcial), o corpo congela (`frozen`) e a coordenada entra no map coalescido `pending_requests`, drenado pela worker em `mirror_update_bubble` (`physics_drain_requests` → `mirror_request_page`). Ao materializar, o movimento retoma em passos futuros. O raycast retorna `.UNKNOWN` com a coordenada que bloqueou a consulta.

### 13.5 Raycast DDA tri-state (REQ-PHY-08/09)

`physics_raycast` = Amanatides & Woo sobre coordenadas inteiras do mirror, com distância máxima obrigatória (> 0) e rejeição de direção nula (`.MISS` sem percorrer). A célula da origem é testada primeiro (hit com dist 0 e normal nula quando a origem está dentro de um bloco atingível). O hit decide pela tabela `HITTABLE` sobre `ids` — plantas não-sólidas são atingíveis e vêm antes de um sólido atrás. Resultado: `.HIT` (voxel/id/distância/normal da face) / `.MISS` (só ao esgotar a distância) / `.UNKNOWN` (página ausente antes do limite). Nenhum bitmask `hittable` existe.

### 13.6 Heightmap medido e integração do jogador (REQ-PHY-07/10)

`ChunkPage.heights` (1.024 colunas, índice `x|z<<5`, 0xFFFF = vazia) é **derivado do bitmask `solid` na materialização** (topo sólido real — arcos/flutuantes corretos); o journal E1 mantém as colunas incrementalmente. O ring `mirror_heightmap_ring` (binding 20) continua escrito pelo generate como **reserva futura**, mas o materialize o ignora (emenda do mantenedor, 2026-11-08).

O jogador é um corpo AABB (0,6 × 1,8 × 0,6) criado na main; `update_camera_movement` impõe a velocidade horizontal a partir do input (WASD relativo ao yaw) e `physics_tick` avança os passos na main — a câmera segue o corpo (olhos a 1,62). `TeleportTo` move o corpo junto; se o destino fica dentro da rocha, o corpo sobe até o primeiro vão em que cabe; clique esquerdo dispara o raycast de seleção. Hooks públicos: `physics_body_create/remove/get`, `physics_tick`, `physics_raycast`.

### 13.7 Instrumentação Tracy

Zones: `physics_tick`, `physics_body_step`, `physics_ground_probe` (com subzone `physics_fastpath_scan`), `physics_freeze`, `physics_raycast`. Plots por frame: `physics_steps`, `physics_bodies`, `physics_contacts`, `physics_voxel_queries` (consultas do tick, delta — substituiu o cumulativo `physics_voxels`).

**Thread dedicada de física (ETAPA 2, 2026-11-28):** a física roda em thread própria (`physics`, 60 Hz com clock e accumulator próprios — sleep longo até ~3 ms do alvo e spin com yield no trecho final; catch-up de até 5 steps por wake). A main NÃO chama mais `physics_tick`. Modelo de dados: a thread detém `PhysicsBody`; a main interage por **comandos** (`SET_VELOCITY_XZ` do input de movimento, `SET_POSITION` de teleporte, `JUMP` — aplicados no início do tick, com revalidação de grounded/frozen na thread) e lê **snapshots** publicados por step (`PhysicsBodySnapshot{position, previous_position, velocity, size, grounded, frozen, last_step_tick}`), tudo sob `command_mutex` (create/remove de corpos idem). A câmera interpola entre `previous_position` e `position` pelo tempo real desde o último step (alpha = t/16,7 ms saturado em 1) — suavidade acima de 60 Hz sem tocar a simulação; teleporte atualiza os dois lados do snapshot (sem interpolação do lugar antigo). O gate do pulo na main usa o snapshot (defasagem ≤ 1 step) e a thread revalida ao aplicar. Ordem de locks: `command_mutex` → `mirror.mutex` na thread de física; a main pega cada um isolado (comandos/snapshot ou voxel_get/raycast); a worker idem (ETAPA 1) — sem inversão. Shutdown: `stop_requested` + join em `physics_destroy` (teardown completo validado com `--full-teardown`). Tracy: a thread aparece como `physics` com `physics_tick`/`physics_body_step`/plots próprios; a main não tem mais zones de física.

**Modelo de locks da física (otimização 2026-11-27, ETAPA 1):** a causa raiz do `physics_tick` de 8,7 ms era contenção — cada consulta de voxel travava o `mirror.mutex` por voxel enquanto a worker o segurava durante todo o `worker_service_frame`. Agora: (1) o tick trava o `mirror.mutex` UMA vez (variantes `voxel_get_locked`/`mirror_height_get_locked` sem lock interno) e usa cache de página por chunk (`physics_page_for`) — sem hash de map por voxel; (2) a worker não segura mais o mutex no frame inteiro: os pontos que tocam `pages` se auto-travam (`mirror_update_bubble`, `mirror_service_retries`, `mirror_materialize_from_ring`, `mirror_forget_chunk`, `mirror_request_page`, `mirror_journal_apply`, `mirror_reconcile_rejection`, bloco de materialize-empty do E1 e `physics_drain_requests`), com variantes `_locked` privadas para composição; publish/streaming/light rodam fora do mutex (não tocam páginas). Ordem de locks preservada (mirror→queue na worker; edit→mirror no flush; a main nunca segura queue/edit junto com mirror); (3) redundâncias: o segundo ground probe só roda com movimento vertical no step (andar para fora de um platô desgrounda no step seguinte, via gravidade — 1/60 s de atraso aceito), e o `block_id` do contato do sweep é reutilizado (struct `PhysicsContact`); (4) corpo congelado pula o step enquanto nenhuma página materializou (`stats_materialized_total` vs snapshot por corpo). Medição na cena de streaming: `physics_tick` média 36,8 µs (era 8,7 ms). A ETAPA 2 (thread dedicada de física) permanece futura. Hook F7 (debug): `debug_validate_run` (packed×denso) + `debug_heights_parity` (heights × bitmask em todas as páginas) — atenção: esses debugs usam `vkDeviceWaitIdle` com a worker ativa e emitem THREADING warnings conhecidos (padrão pré-existente VS-04/VS-12); não usar em smokes de contagem de VUIDs.

## 14. Gameplay — seleção, construção e pulo (VS-20, ADR-G2)

Interação de gameplay sobre a física da VS-19; módulo único `src/engine/gameplay.odin`, regras espelhadas por `tools/sim/render_sim.py`.

### 14.1 Mira central e realce (REQ-GPL-01/02/03)

Uma vez por frame — após `physics_tick` + `player_sync_camera` — `gameplay_update_target` executa o DDA central (origem `camera.position`, direção `camera.direction`, alcance 12 u) e publica o resultado no UBO `TargetHighlight` (binding 21, **16 B**: `target_voxel` i32×3 + `target_valid` u32, `#assert` espelhado Odin↔Slang). O UBO é `VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC` com 2 slots (stride alinhado a `minUniformBufferOffsetAlignment`) — o offset do slot do frame é passado no `vkCmdBindDescriptorSets` gráfico, sem corrida CPU/GPU e sem `UPDATE_AFTER_BIND`. Hit → flag 1; miss/unknown → flag 0 (o fragment é bit a bit o caminho anterior). No fragment, `all(int3(floor(world_position)) == target_voxel)` com flag 1 clareia o albedo final pelo **fator constante 1.4** (alpha-test e shading já aplicados). Teleporte limpa o snapshot até o próximo DDA.

### 14.2 Construção e remoção (REQ-GPL-04/05)

Clique esquerdo (`press`) coloca **pedra id 3** em `hit.voxel + hit.normal`; direito substitui o voxel atingido por ar (id 0). Ambos consomem o snapshot do frame (o mesmo exibido pelo realce) e solicitam via `ve_request_voxel_edit` (E1 — dedup, feedback e ownership da worker inalterados). Guardas de no-op: miss/unknown, normal zero (origem dentro do voxel), normal não unitária, destino desconhecido/bloqueante e pedra intersectando a AABB do jogador. Release não edita; uma ação por press.

### 14.3 Pulo (REQ-GPL-06)

`KeyPress` SPACE com corpo grounded e não congelado define **uma única vez** `velocity.y = sqrt(2·|g|·1,5) = sqrt(72) ≈ 8,485 u/s` (altura balística 1,5 voxel com g=24; integrador semi-implícito atinge ≈1,43). O solver integra gravidade/teto; auto-repeat é dedupado na main (`space_pressed` — GLFW repete KeyPress sem release); press no ar/congelado é contado como rejeitado.

### 14.4 Instrumentação Tracy

Zones: `gameplay_target_update`, `gameplay_place_block`, `gameplay_remove_block`, `gameplay_jump`. Contadores (structs + plots em `GameplayManager`): hit/miss/unknown da mira, edições solicitadas, no-ops das guardas, pulos aceitos/rejeitados. O custo do fragment alterado é avaliável nas GPU zones de render existentes (VS-16) — nenhum contexto Tracy novo.

## 15. Texturas — nearest, flip Y, stb_image e multi-face (VS-21, ADR-T5)

### 15.1 Decode e orientação (REQ-TEX-01/02)

Decoder `vendor:stb/image` (`load_from_memory` com `desired_channels = 4` — RGB/RGBA e demais formatos suportados pelo stb normalizam a RGBA8; `image_free` em todos os caminhos). Após decode, `flip_rows` inverte as linhas (stride `w·4`, troca `y ↔ height−1−y`) antes de montar `texture_pixels` — a causa raiz registrada era que nem o decoder antigo nem o upload invertiam linhas. A orientação corrigida é provada pelo `debug_texture_parity` (readback da paleta ao final do init, device ocioso: `albedo readback == texture_pixels`, flip incluído). Zone Tracy `assets_texture_decode` cobre decode/flip/montagem, com contagem de texturas/bytes no log.

### 15.2 Sampler único (REQ-TEX-03; emendado pela VS-29)

Na VS-21, o sampler único (caminhos asset e built-in) operava com `magFilter`/`minFilter`/`mipmapMode` = `NEAREST`, `REPEAT` e `maxLod = 0` (1 nível). A partir da VS-29/ADR-T6, a magnificação permanece `NEAREST` e o endereçamento `REPEAT`, enquanto minificação, mipmaps e anisotropia são configurados em `create_block_texture_sampler` pela seção `[textures]` (§15.4); com `mipmaps=false`, o comportamento é idêntico à VS-21. Serve albedo e dummy PBR (`1×1`, `1` nível).

### 15.3 Multi-face (REQ-TEX-04..07)

`texture` no `blocks.json` aceita **string** (todas as faces iguais — o loader normaliza para o objeto de 6 faces; internamente só existe a representação de objeto) ou **objeto completo** `{"top","bottom","front","back","left","right"}` (front=+Z, back=−Z, right=+X, left=−X); incompleto/extra/tipo errado/refs ausentes são fatais citando o bloco (loader e `assets_check.py` compartilham a semântica). `BlockDefinition` cresceu 48→**80 B** (revisão de alinhamento de `emission_color` @ 48 sobre os 72 B iniciais) com `albedo_faces[6]` em ordem `FACE_NORMALS` (+X,−X,+Y,−Y,+Z,−Z) (`#assert` espelhado Odin↔Slang). O fragment seleciona a camada pelo **eixo dominante da normal mundial** (maior |componente|, empate determinístico Y→X→Z, sinal escolhe ±) — a face segue +Y mundial mesmo em bloco rotacionado — e a camada alimenta UV e triplanar. Grama id 1 usa `top: grama` + demais `terra`; planta segue string (6 faces iguais); fallback built-in reproduz a mesma combinação.

### 15.4 Mipmaps e filtragem de minificação (VS-29, ADR-T6)

- **Cadeia CPU (`src/engine/texture_mips.odin`):** `texture_mip_chain_generate` (zone Tracy `assets_texture_mip_generate`) produz um buffer contíguo **nível-major** (nível → camadas → linhas) de `L = floor(log2(max(w,h))) + 1` níveis (limitado por `[textures] max_mip_levels` quando `> 0`, cap `TEXTURE_MIP_LEVELS_CAP = 9`). Usa box filter `REPEAT` com pesos proporcionais em dimensões ímpares (aritmética inteira determinística no espaço UNORM armazenado). Camadas opacas mantêm `a = 255`; camadas com `a < 255` usam RGB ponderado por alfa e busca binária Q8 (`find_alpha_scale_q8`, limiar `128`) para preservar a cobertura do alpha-test das plantas. O mesmo gerador atende `upload_asset_textures` (JSON) e `upload_palette_textures` (built-in); `texture_mip_chain_destroy` libera no teardown.
- **Upload, sampler e paridade (`src/engine/voxel_gpu.odin`):** `gpu_image_2d_array_create` e `gpu_image_2d_array_view_create` recebem `mip_levels` (dummy PBR permanece `1` nível); `upload_to_device_image` (zone `assets_texture_mip_upload`) copia 1 `vk.BufferImageCopy` por nível e aplica barriers com `levelCount = mip_levels`. `voxel_gpu.albedo_mip_levels` guarda `chain.level_count`. `create_block_texture_sampler` unifica os dois `vk.CreateSampler`: `magFilter = .NEAREST` fixo; `minFilter`/`mipmapMode` conforme `Texture_Filter_Mode` (`trilinear`, `nearest_mip_linear`, `nearest`); `maxLod = mip_levels - 1`; `mipLodBias` com clamp em `app.device_max_sampler_lod_bias`; e anisotropia opcional quando `app.device_sampler_anisotropy_supported` (`samplerAnisotropy` habilitada em `engine_vukan.odin` sem entrar em `collect_missing_features`, clamp em `app.device_max_sampler_anisotropy`, fallback `1` com warning). `debug_texture_parity` valida byte a byte todos os níveis (JSON e built-in) e loga o hash FNV-1a (`texture_mip_fnv1a_64`) por nível.
- **Shaders (`render.slang` e `rt.slang`):** em `shade_voxel` e `depth_prepass`, `compute_albedo_gradients` (`ddx/ddy` de `uv` e `world_position` em `AlbedoGradients`) e `face_normal_from_derivatives` rodam no topo em fluxo uniforme **antes** de `lod_transition_discard` e branches; `fetch_albedo` e `sample_triplanar_albedo` executam `SampleGrad` (0 `Sample` implícito). Em `rt.slang`, `rt_sample_triplanar_albedo` executa `SampleLevel` no último nível (`float(rt_globals.albedo_mip_level)` = `albedo_mip_levels - 1`, `0` com `mipmaps=false`), eliminando `ComputeDerivativeGroupQuadsKHR` de `rt.spv`.

## 16. Deferred G-buffer e iluminação global por path tracing (VS-24, ADR-PT1)

A saída do fragment deixou de ser a cor final: o pass principal escreve um **G-buffer MRT** de três targets e a iluminação é montada num **composite** fullscreen na swapchain. A GI de um rebatimento (céu, sol e emissivos) é calculada por **path tracing software em compute** sobre a hierarquia de ocupação da VS-23, com jitter temporal, acumulação temporal e denoise antes do composite. Spec: VS-24; ADR-PT1.

### 16.0 Níveis gráficos (`lighting-quality-levels`)

| Nível | Iluminação | `render_scale` | `shadow_distance` | `vision_limit` | 720p | 1080p |
|---|---|---|---|---|---|---|
| Unlit | sem luz | 75 | 4 | 10 | 0,7 ms | 0,9 ms |
| Low | sem sombras, `grid_direct` | 100 | 4 | 10 | 1,1 ms | 1,6 ms |
| Medium | sombra do sol, `grid_direct` | 100 | 4 | 12 | 1,7 ms | 2,8 ms |
| High | sombras completas, `restir_di` | 100 | 6 | 0 | 3,1 ms | 5,8 ms |
| HighGi | High + `surface_cache` | 100 | 6 | 0 | 4,0 ms | 7,7 ms |
| Ultra | High + `wavefront_pt` | 100 | 6 | 0 | 6,0 ms | 12,2 ms |

Tempo de GPU por quadro em RTX 3050 Laptop, visão 16, cena ao ar livre. Ultra com `render_scale = 75`: 3,8 e 7,4 ms. Ultra com `gi_quality = reduced`: 4,9 e 9,7 ms, com uma mancha suave em ambientes fechados, um pouco mais forte que em `full`. A exposição ao céu custa em média 0,13 ms nos níveis com luz.

| Chave | Valores | Padrão | Efeito |
|---|---|---|---|
| `[lighting] render_scale` | 50 a 100 | 100 | Resolução interna do mundo, em % da janela; troca em jogo |
| `[lighting] gi_quality` | `full`, `reduced` | `full` | Qualidade do path tracing; troca em jogo |
| `[streaming] vision_limit` | 0 ou 4 a 25 | 0 | Teto das distâncias efetivas; vale na próxima abertura |
| `[streaming] auto_fit_memory` | `true`, `false` | `true` | Reduz a distância quando a memória da placa não comporta a configuração |

Primeira abertura, por memória device-local disponível: placa dedicada usa Unlit abaixo de 1,5 GiB, Low abaixo de 2,5, Medium abaixo de 3, High abaixo de 7, HighGi abaixo de 11 e Ultra a partir daí; placa integrada usa Unlit abaixo de 1,5 GiB e Low a partir daí.

### 16.1 G-buffer MRT e céu

| Target | Formato | Conteúdo |
|---|---|---|
| G-buffer 0 | `R32G32B32A32_SFLOAT` | posição mundo RGB + `block_id` em A |
| G-buffer 1 | `R16G16B16A16_SFLOAT` | normal mundo RGB + metallic em A |
| G-buffer 2 | `R8G8B8A8_UNORM` | albedo RGB + roughness em A |

Alpha-test, UVs, fallback triplanar, `template_colors`, normais por derivadas, depth pre-pass e comparação `LESS_OR_EQUAL` são preservados; metallic/roughness vêm de `base_metallic`/`base_roughness` (textura PBR real fica para a evolução B7). O céu é marcado por `block_id == 0` no G-buffer 0 (slot AR nunca é renderizado nem reciclado) — o composite o pinta com a cor de clear da baseline. Highlight da mira aplicado no composite por `floor(world_position)`.

### 16.2 Set 1 (Push Descriptors) e `RtGlobals`

O **Set 1** (`framePushDescriptorSetLayout`, `VK_DESCRIPTOR_SET_LAYOUT_CREATE_PUSH_DESCRIPTOR_BIT`, 14 bindings `0..13`) expõe: `0` = `depth_image` (`SAMPLED_IMAGE`, `D32_SFLOAT`), `1` = `guide_normal_block_image` (`SAMPLED_IMAGE`, `R32_UINT`), `2` = `albedo_roughness_image` (`SAMPLED_IMAGE`, `R8G8B8A8_UNORM`), `3` = `radiance_image` (meia largura `B10G11R11_UFLOAT_PACK32`), `4`/`5` = `rt_denoise_scratch` (`B10G11R11_UFLOAT_PACK32`), `6` = `filtered_output_image` (`B10G11R11_UFLOAT_PACK32`), `7` = `rt_globals` (`UNIFORM_BUFFER`), `8` = `hiz_pyramid_sampled`, `9` = `hiz_globals`, `10`/`11` = `direct_radiance`/`direct_filtered` (`B10G11R11_UFLOAT_PACK32`), `12` = `prev_depth_image` (`SAMPLED_IMAGE`) e `13` = `prev_guide_normal_block_image` (`SAMPLED_IMAGE`). `RtGlobals` (**384 B**, alinhado a `512 B` no ring UBO) carrega VP anterior, `viewport_and_flags` (bit 0 GI, bits 1..2 debug view, bit 3 `history_valid`, bit 4 `history_index`), `gi_parameters`, `previous_camera_position`, `albedo_mip_level`, 8 endereços BDA de `entity_light`, `inv_view_projection_matrix` (@192), `prev_inv_view_projection_matrix` (@256) e os 7 endereços BDA das filas Wavefront e reservatórios ReSTIR GI (`wf_ray_queue`, `wf_hit_queue`, `wf_shadow_queue`, `wf_counters`, `gi_reservoirs_a`, `gi_reservoirs_b`, `gi_reservoirs_temp`).

### 16.3 Passes Wavefront PT, ReSTIR GI, Surface Cache GI e Denoise (`wavefront_pt.slang` + `surface_cache.slang` + `rt.slang`)

Quando `gi_mode = surface_cache` (`GiMode::SurfaceCacheGi`), `LightGlobals.counts.z` ativa `RENDER_FLAG_GI_SURFACE_CACHE` (bit 11) e opcionalmente `RENDER_FLAG_SC_FILTER_NEAREST` (bit 12), enquanto `RtGlobals.surface_cache_globals_address` (offset 120) aponta via BDA para `SurfaceCacheGlobals` (`hash_table`, `tile_headers`, `luxel_pool_4x4`, `filtered_4x4`, `luxel_pool_1x1`, `filtered_1x1`, `freelist_4x4`, `freelist_1x1`, `active_tiles`, `counters`, `ray_target`, `ray_radiance` e até 32 `dirty_spheres`). Os passes `sc_clear_counters` → `sc_mark_visible` → `sc_build_schedule` → `sc_wf_raygen` → `sc_wf_finalize_ray` → `sc_wf_intersect` → `sc_wf_finalize_hit` → `sc_wf_hit_shade` → [`sc_wf_finalize_shadow` → `sc_wf_shadow_traverse`] → `sc_luxel_integrate` → `sc_denoise_coplanar` executam com orçamento fixo configurado em `[lighting]`: `gi_mode=surface_cache`, `surface_cache_filter=bilinear|nearest`, `surface_cache_ray_budget=32768..524288`.

1. `wf_clear_counters` → `wf_raygen` (checkerboard 1/2 res, `WavePrefixCountBits` + `InterlockedAdd`) → `wf_finalize_ray_queue` → `wf_intersect` (`vkCmdDispatchIndirect`, DDA hierárquico cubos/sparse/heavy) → `wf_finalize_hit_queue` → `wf_hit_shade` (`vkCmdDispatchIndirect`, albedo mip reduzido + emissão + MIS estocástico Sol/NEE) → `wf_finalize_shadow_queue` → `wf_shadow_traverse` (`vkCmdDispatchIndirect`, visibilidade booleana somando em `radiance_image`).
2. `gi_restir_temporal` (1/2 res: reprojeção via `prev_depth` + `prev_guide_normal_block`, Jacobian geométrico limitado a `2.0`, `M <= 12` e `age <= 24` em `full`, `M <= 24` e `age <= 96` em `reduced`, gravando em `gi_reservoirs_temp` aliased com `wf_hit_queue`; com deslocamento de até 0,25 pixel, o vizinho de onde vem o histórico alterna de lado a cada quadro, para o erro de arredondamento longe da origem não embaralhar o histórico) → `gi_restir_spatial` (1/2 res: 3 vizinhos espaciais, gravando em `curr_gi_reservoirs` e enfileirando em `wf_shadow_queue` só os pixels cujo vizinho venceu) → `wf_finalize_spatial_queue` → `gi_spatial_visibility` (dispatch indireto com um `trace_occluded` por item; se bloqueado, restaura o reservatório de `gi_reservoirs_temp`; ausente em `reduced`).
3. `rt_denoise_0/1/2` (`rt.slang`, 5 taps em cruz guiado por `depth` + `guide_normal_block`; `rt_denoise_0`, de `curr_gi_reservoirs`, e `rt_denoise_1` filtram só os pixels traçados, em meia largura, com passos 2 e 4; `rt_denoise_2` reconstrói a resolução cheia, com passo 2 nos pixels traçados e 1 nos demais).
4. `composite` — triângulo fullscreen na swapchain: `shade_surface` reconstruindo `world_position` a partir de `depth` + `indirect_radiance × albedo`.

Barreiras `vkCmdPipelineBarrier2` e aliasing de blocos VMA transientes gerenciados automaticamente pelo `vox-framegraph` (`compile_vulkan`, `0 VUIDs` incluindo `SYNCHRONIZATION_VALIDATION`, `untracked_frees = 0`).

Um raio que acerta um bloco com `emitter_def_index != 0` não soma a emissão dele quando a grade de luzes está ativa, porque a mesma luz já entra pela amostragem direta. As direções dos raios do Surface Cache e do modo `reduced` seguem uma sequência R2 deslocada por luxel ou pixel. A tocha do jogador (F6) reduz o histórico do Surface Cache num raio de 14 voxels só quando liga, desliga ou anda 0,5 voxel; parado, a luz estabiliza. Uma face fora da tela só é recalculada quando um raio a acerta: se ela está parada há 16 a 31 quadros (o valor varia por face), o raio a reativa por três quadros e limita o histórico a 4 amostras, dentro do mesmo teto de 4096 atualizações por quadro das faces novas. Assim a luz de uma tocha apagada some também das faces atrás da câmera (`tools/sim/surface_cache_stale_sim.py`).

### 16.3.1 Exposição ao céu (`sky_exposure.slang`, `closed-space-lighting`)

Ativa com luz e `ao = voxel_corner`, sinalizada por `RENDER_FLAG_SKY_EXPOSURE` (bit 13 de `LightGlobals.counts.z`) e lida por `RtGlobals.sky_exposure_address` (offset do antigo `fluid_reserved`).

- **Volume**: 256×128×256 voxels em volta da câmera, 4 bits por voxel (4 MiB), endereço toroidal em blocos de 8³. O nível 15 desce pelo ar sem perda; nas outras direções perde 1 por voxel. Voxel opaco vale 0.
- **Passe `sky_exposure_update` (zona `SkyExposure`)**: recalcula uma camada de 8 voxels por quadro, de cima para baixo, com volta completa em 16 quadros. Após 16 voltas sem mudança no mundo ou na janela, passa a uma camada a cada 8 quadros.
- **Uso**: multiplica a luz ambiente, o reflexo do céu, o sol sem sombra traçada e o céu dos raios indiretos que terminam sem acertar nada. Vale também para a superfície da água, que onde o céu não chega recebe a luz da grade com sombra traçada (cerca de 0,4 ms na RTX 3050 com água de caverna em destaque na tela). Os últimos 16 voxels da janela fazem a transição para exposição total.

### 16.4 Invalidações e controles

Histórico GI zerado por edição E1 (`edit_job_count > 0`), corte de câmera (`dist² > RT_CAMERA_CUT_DISTANCE_SQUARED`) e resize. **F10** liga/desliga GI; **F12** cicla o debug do composite.

### 16.5 Instrumentação

Zonas GPU Tracy granulares: `WfRayGen`, `WfIntersect`, `WfHitShade`, `WfShadowTraverse`, `GiRestirTemporal`, `GiRestirSpatial`, `GiSpatialVisibility`, `RtDenoise` e `Composite` (dentro do pool de 128 queries). Capturas comparativas em `bin/debug/<version>/tracy/wpt_phase1_720p.tracy` e `wpt_phase2_720p.tracy`.

## 17. LOD do raster por mesh coarse (VS-27, ADR-LOD1)

### 17.1 Configuração `[lod]`

| Chave | Default | Regra |
|---|---|---|
| `radius_full` | 8 | `1 ≤ radius_full < streaming.vision` — até aqui o raster é full |
| `radius_coarse` | 24 | `streaming.generation ≤ radius_coarse ≤ 25` (visible_index coarse tem 16 bits) |
| `radius_coarse_unload` | 26 | `> radius_coarse` (histerese estrita); define o pool: `⌈esfera(unload)×1,05⌉` slots de 1.104 B |
| `transition_ms` | 250 | duração do dither FULL↔COARSE (0..1000; 0 = troca seca) |
| `hysteresis_half_chunks` | 1 | banda sticky em MEIOS chunks (1..4 = 0,5..2,0) |

Capacidades derivadas (log de config efetiva): `coarse_visible_capacity = esfera(radius_coarse)` (55.668 no anel com defaults 8/24), `coarse_resident_slots = ⌈esfera(radius_coarse_unload)×1,05⌉` (77.202), fila = `8 + visíveis×64` words por frame em voo, ring de visíveis = `frames × visíveis × 48 B`. Tudo entra em `config_device_bytes_required` e na validação de heap com margem de 10% (REQ-CFG-04); violações de regra são erro fatal antes da janela.

### 17.2 Pipeline e recursos

Bindings 34–39 do set 0 (jobs, occupancy, materiais u16, headers, ring de visíveis, fila). Geração `lod_generate` (compute, timeline de semaphore própria do coarse, lotes/`chunks_per_batch` compartilhados na worker); fila `build_coarse_work_queue`/`finalize_coarse_work_queue` e mesh `build_coarse_region_mesh` no `lod.slang`, com fragment full compartilhado. Convenção de push constants do coarse: `batch_job_offset` = base do ring de visíveis (entradas), `edit_job_offset` = base da fatia da fila do frame (words), nos passes compute e gráfico. Greedy por região 2³ com teto por construção (48 quads = 192v/96t ≤ 256/192); posições múltiplas de 4 u, `uv=(-1,-1)` (triplanar), `block_id` real.

Blocos recortados (`TRANSPARENT`, sólidos, sem `TRANSLUCENT`, `FULL_CUBE`) ocupam a célula a partir de `COARSE_CUTOUT_MIN_VOXELS = 6` voxels. A regra é a mesma em `lod_block_coverage` (GPU) e `coarse_coverage` (CPU). O bit `19` de `MeshVertex.transition` marca a malha coarse e desliga o descarte por alfa em `shade_voxel`, porque a face do terreno atrás da célula já foi removida. Na palavra de `coarse_stamp_cells`, o bit `9` faz o stamp escrever só em célula vazia; as folhas o usam para não trocar o material do terreno.

### 17.3 Transição, E1 e fallback

Transição: máquina na worker (`coarse_lod_update_transitions` antes dos dois publishes); início só com full RENDERABLE + coarse CACHED; peso 0..255 recomputado por frame (republish forçado durante a janela) e gravado nos rings por `frame_index`; Bayer 4×4 complementar idêntico no pre-pass e no principal; reversão na banda reinicia o sentido oposto mantendo o progresso; teleporte/recenter (salto > `radius_full`) cancela todas. E1: feedback `applied>0` marca dirty por job; regen em **slot novo** agregando do slot full (edições materializadas), swap atômico + aposentadoria gráfica; a origem é escolhida no envio do lote: slot full, vazio ou, se o full já foi descarregado, worldgen com a máscara de alterações (`COARSE_EDIT_MASK_WORDS_PER_JOB = 1.024` palavras por job, no fim do binding `49`); o slot full lido só é liberado depois do lote (`RetiringSlot.release_coarse_value`); edição coarse-only fica pendente no E1 com contador/log stale, sem escrita direta nas células.

### 17.4 Instrumentação e debug

Zones CPU: `lod_streaming`, `lod_claim_batch`, `lod_completion`, `lod_publish`, `lod_wait_batch_slot`, `lod_barriers_record`/`lod_builder_record`/`lod_finalize_record`/`lod_draw_record`. Zones GPU: `lod_generate` (contexto compute) e `lod_build_work_queue`/`lod_finalize_work_queue`/`lod_draw_mesh` (contexto gráfico). Plots: `lod_chunks_cached`, `lod_chunks_generating`, `lod_pending_tasks`, `lod_slots_free`, `lod_stale_completions`. Log periódico (5 s): `VS-27: coarse cached=… gerando=… pendentes=… slots_livres=… lotes=… stale=… visíveis_publicados=…`. Fallbacks observáveis: chunk sem coarse pronto continua full (retenção); vizinho coarse ausente = ar (faces temporárias na borda, somem quando o vizinho conclui); pool seco loga warning e adia o horizonte distante; overflow de fila é explícito (word de overflow), sem clamp silencioso. Em debug: alternar `lod.radius_coarse` para 16 reduz o horizonte sem recompilar; `lod.transition_ms=0` isola a seleção seca do dither.

## 18. Oclusão hierárquica por Hi-Z em duas fases (VS-30, ADR-HIZ1)

Para evitar enviar para os mesh shaders geometria oculta atrás de montanhas e paredes sem introduzir pop-in de 1 frame em rotações rápidas ou edições E1, os três pipelines de raster (`full`, `coarse` e `heavy`) executam **Two-Phase Occlusion Culling** usando uma pirâmide Hi-Z em `R32_SFLOAT` (`MAX`, Standard-Z `LESS`, clear `1.0`).

### 18.1 Push Descriptors Hi-Z, `HiZGlobals` (160 B) e Buffers `hiz_rejected_*` 1×

`app.hizPushDescriptorSetLayout` / `app.hizPipelineLayout` (`src/engine/engine_vukan.odin`) são dedicados ao `hiz.slang` standalone (3 Push Descriptors: `0` = `depth_buffer_sampled`, `1` = `hiz_src_mip`, `2` = `hiz_dst_mip`; push constants de **16 B** `HiZPushConstants`). Nos shaders de culling/raster (`render.slang`, `lod.slang`, `heavy.slang`), `hiz_pyramid_sampled` (binding `9`) e `hiz_globals` (binding `11`) são enviados via Set 1 Push Descriptors, enquanto os 6 buffers transientes `hiz_rejected_*` são alocados em **1×** (slot único por frame, offset `0`, economizando **32,14 MiB** de VRAM transiente) e acessados via **BDA (`uint*`)** a partir de `HiZGlobals` (**160 B**, `#assert(size_of(HiZGlobals) == 160)`): `prev_view_projection` (@0), `hiz_dims` (@64), `full_dims` (@80) e os 6 endereços `uint64_t` `rejected_*_address` (@96..136).

### 18.2 Pirâmide `R32_SFLOAT` e teste conservador (`hiz.slang` / `common.slang`)

- **Dimensões:** `pyramid_width = max(1, (width + 1) / 2)`, `pyramid_height = max(1, (height + 1) / 2)`, cadeia completa até `1×1` (`<= 16` mips).
- **Construção (`src/assets/shaders/hiz.slang`, `numthreads(8, 8, 1)`):** `hiz_build_mip0` lê `depth_buffer_sampled` e grava o `max` no mip 0 (`hiz_dst_mip`); `hiz_downsample` reduz par `(hiz_src_mip, hiz_dst_mip)` via Push Descriptors (bindings 1 e 2) e `HiZPushConstants` (16 B). Quando a dimensão fonte é ímpar, a pegada amplia conservadoramente para `3×3` (`start = base - 1`) para não descartar texels de borda.
- **Teste AABB (`aabb_occluded_by_hiz` em `common.slang`):** projeta os 8 cantos do AABB; se qualquer canto tiver `clip.w <= 0` ou `clip.z <= 0`, retorna `false` (conservador). Calcula UV clampado em `[0, 1]²`, `minimum_depth`, seleciona `mip_level = clamp(ceil(log2(max(rect_w, rect_h))), 0, mip_count - 1)` (elevando `+1` se o footprint ainda exceder 2×2 texels) e lê `hiz_maximum_depth` via `SampleLevel` com sampler `MAX` (ou fallback determinístico 4× `Load` quando `!app.device_sampler_filter_minmax_supported`). O AABB só é ocluído se `minimum_depth > hiz_maximum_depth`.

### 18.3 Orquestração Two-Phase, `[occlusion]` e controles

1. **Fase 1 (`voxel_render_prepare` + `draw_mesh_p1`):** os builders P1 (`build_work_queue`, `build_coarse_work_queue`, `build_heavy_queue`) aplicam frustum + B2 + `aabb_occluded_by_hiz(..., prev_view_projection)`. Sobreviventes populam `[0 .. phase1_count)`; rejeitados pelo Hi-Z vão para `hiz_rejected_*` (com fallback conservador na Fase 1 em caso de overflow dos buffers de rejeitados). **`draw_mesh_p1`** (`CLEAR` 1.0 → `STORE`, `depthWriteEnable = true`, `CompareOp::LESS`) rasteriza e sombreia `[0 .. phase1_count)` diretamente nos 3 attachments do G-buffer MRT (`shade_voxel`), sem `depth_prepass` separado.
2. **Pirâmide P1 (`hiz_build_p1`):** transição do `depthBuffer` para `SHADER_READ_ONLY_OPTIMAL` e geração completa da pirâmide do frame N.
3. **Fase 2 (`voxel_render_record` + `draw_mesh_p2`):** barreiras nos buffers de rejeitados/filas → dispatches indiretos (`*_p2_chunks`, `*_p2_bricks`/`*_p2_regions`/`*_p2_items`, `finalize_*_p2` escrevendo `HIZ_P2_INDIRECT_X_WORD` = word 5) contra o Hi-Z do frame N (`view_projection_matrix` atual) → transição do `depthBuffer` para `DEPTH_ATTACHMENT_OPTIMAL` → **`draw_mesh_p2`** (`LOAD` → `STORE`, pipelines com specialization constant `MESH_PASS_PHASE = 1` lendo a partir de `phase1_count` via `HIZ_P2_INDIRECT_X_WORD`, `depthWriteEnable = true`, `CompareOp::LESS`, escrevendo diretamente no G-buffer MRT).
4. **Pirâmide P2 + Pós-processamento:** `hiz_build_p2` constrói a pirâmide completa do frame N (para o frame N+1); G-buffer0/1 operam em ping-pong `[2]` expostos como `prev_gbuffer0_image`/`prev_gbuffer1_image` (Set 1 Push Descriptors bindings 12 e 13) para reprojeção temporal em `rt_accumulate` (1/2 res checkerboard em `rt_trace`) e `light_direct_initial_temporal` (ReSTIR DI com early-out `active_count == 0` e filtro à-trous 5-tap em cruz). Ao final do frame, `previous_view_projection = vp`, `previous_camera_position = camera_position` e `hiz_valid = config.occlusion_hiz`.

- **Configuração `[occlusion]`:** chave `hiz=true|false` (default `true`; valor inválido ou chave desconhecida em `[occlusion]` é fatal pré-janela). A tecla **F4** alterna `config.occlusion_hiz` em runtime para testes A/B.
- **Invalidação e teardown:** `hiz_valid` inicia `false` no frame 0, é zerado em `voxel_hiz_resize()` (chamado em `recreate_swapchain()`), em saltos de câmera (`dist² > RT_CAMERA_CUT_DISTANCE_SQUARED`) e quando `occlusion.hiz == false` ou `visible_count == 0 && coarse_visible_count == 0`. Alocações VMA da pirâmide e do ping-pong G-buffer0/1 usam `tracing_vram_alloc`/`tracing_vram_free`.
- **Instrumentação Tracy:** zones GPU granulares por pass (`TELEMETRY_TAG_*` `0..27` com `timestamp_begin` em `BOTTOM_OF_PIPE` e `pending_gpu_spans` pré-alocado) cobrindo `draw_mesh_p1`, `hiz_build_p1`, `build_*_p2`, `draw_mesh_p2`, `hiz_build_p2`, `light_*`, `direct_*`, `rt_*`, `composite` e `ui`; plot `hiz_valid`.

## 19. Emissão unificada de luz por entidades e luzes de área / Aura (VS-31, ADR-L2)

### 19.1 Schema data-driven (`assets/blocks.json`) e contratos Odin↔Slang

- **`assets/blocks.json` (`src/engine/voxel_assets.odin`, `tools/sim/assets_check.py`):** aceita a coleção opcional `"emitters"` e, por bloco, `"emission": [r,g,b]`, `"cast_shadows": bool` (`BLOCK_DEFINITION_FLAG_CAST_SHADOWS` bit 2) e `"light": "<nome>" | { ... }` com `type = point|spot|directional|aura`, `color`, `intensity`, `range`, `offset`, `direction`, `inner_angle`, `outer_angle`, `source_radius`, `softness`, `half_width`, `half_height`, `extents`, `aura_shape = box|ellipsoid`, `cast_shadows`, `local_rotation`, `flicker`/`flicker_hz`/`pulse`/`pulse_hz`. Blocos demonstrativos configurados: `tocha` (`id: 15`, Point + flicker) e `cristal` (`id: 16`, Aura box, `transparent: true`, `cast_shadows: false`).
- **`BlockDefinition` (80 B):** `emitter_def_index` @40 (`0` = não emissor; `1..255` em `light_emitter_definitions` Set 0 binding 40).
- **`LightEmitterDefinition` (80 B, `#assert`):** `color`, `intensity`, `local_offset`, `range`, `direction`, `type_and_flags`, `shape_params`, `anim_params`.
- **`LightInstance` (64 B, `#assert`):** `position`, `range`, `color_intensity`, `packed_meta` (`bits 0..3` tipo | `bits 4..11` flags | `bits 12..31` `stable_id`), `param_vec`, `param_scalar`, `emitter_voxel`, `packed_extra`. API CPU: `voxel_light_submit_entity(LightInstance)` (usada pela tocha dinâmica `F6` e futuros mobs/NPCs).
- **`LightGlobals` (192 B, `#assert`):** inclui `params.x = shadow_max_distance`, `params.w = time_seconds`, `counts = {dynamic_entity_count, debug_mode, entity_light_flags, max_light_instances}`, `entity_grid_origin_cell`, `entity_grid_dims`, `viewport_and_frame` e `distance_fog = {inicio, fim}` da neblina, em unidades do mundo.

### 19.2 Descoberta B1, World-Space Light Grid 3D e `light_id_table`

- **`chunk_emitter_masks` (Set 0 binding 41, `33 × uint32/slot` = 132 B/slot):** palavras `0..31` guardam os 1.024 bits por brick e palavra `32` guarda o sumário de 32 bits. Atualizado diretamente em `pack_chunk` (`voxel.slang`) e no loop `dirty_bricks` de `apply_voxel_edits` (`edit.slang`), sem pass extra.
- **Coleta e coalescência (`src/assets/shaders/entity_light.slang`):** `light_collect_dynamic` copia `dynamic_entity_lights` (`MAX_DYNAMIC_ENTITY_LIGHTS = 1024`) para `light_instances[]`; `light_collect_chunks` (`19×11×19` workgroups de 32 threads) descarta chunks fora de `chunk_grid`, `EMPTY` ou com `sumário == 0` em 1 leitura, aplica flicker/pulso em GPU e coalesce `>= 2` blocos `Aura` idênticos no mesmo brick em 1 instância box (`intensity × sqrt(N)`), respeitando `max_light_instances` com contador de overflow explícito.
- **Light Grid 3D (`64×32×64` células de `8×8×8 u`):** `light_grid_count` preenche contagens por célula e insere `(stable_id, idx + 1)` na tabela hash aberta `light_id_table` (`65.536` slots); `light_grid_allocate` reserva até `MAX_LIGHTS_PER_GRID_CELL = 256` por célula (`<= 1.048.576` índices); `light_grid_scatter` compacta os índices.

### 19.3 Recursos via BDA / Push Descriptors, Solver ReSTIR DI, Visibilidade e NEE

Todos os buffers de `entity_light` (`light_state`, `light_instances`, `dynamic_entity_lights`, `light_id_table`, `light_grid_headers`, `light_grid_indices`, `di_reservoirs_a`, `di_reservoirs_b`) são endereçados via **BDA (`uint64_t` em `RtGlobals`)**, enquanto `direct_radiance_image` (binding `7`) e `direct_filtered_image` (binding `8`) são enviados por **Push Descriptors no Set 1**.

- **Solver direto:** quando `[lighting] direct_restir=true` (**F3**), `light_direct_initial_temporal` executa RIS na célula (varredura exata se `<= 8` luzes; `8` amostras caso contrário) + reuso temporal validado via `previous_view_projection_matrix` e `lookup_light_instance_by_stable_id` (zero ghosting em luzes móveis e remoção em 1 frame após E1); `light_direct_spatial` (3 vizinhos num raio de 10 px, somente leitura do reservatório atual) traça 1 shadow ray final só quando a visibilidade daquela luz ainda não foi testada no pixel no mesmo quadro (bits 30 e 31 de `packed_sample`); os passes espacial e à-trous pulam blocos de 8×8 sem luz por perto (`di_tile_activity`); `light_direct_atrous_1..3` (passos `1/2/4` guiados por normal e plano tangente) produzem `direct_filtered_image`. Quando `direct_restir=false`, `light_direct_initial_temporal` avalia o fallback determinístico Top-8 (Top-4 com sombra) diretamente em `direct_filtered_image`.
- **Visibilidade e GI NEE:** `trace_occluded_emitter` (`lighting.slang`) e `trace_ray` (`rt.slang`) checam `block_occludes_light` (`!TRANSPARENT || CAST_SHADOWS`), ignoram `ignore_emitter_voxel` e aplicam `shadow_distance_fade` (`shadow_max_distance` incluído em `desired_full_vision`, coarse `VS-27` sem raios). `rt_trace` amostra 1 luz da célula no hit secundário (NEE).
- **Configuração `[lighting]` e controles:** `direct_restir=true`, `legacy_block_light=false` (omite `light_pool`/`light_jobs` e economiza ~244 MiB VRAM) e `max_light_instances=16384` (`64..65536`). Teclas: **F3** alterna ReSTIR DI; **F5** cicla modos debug `0..4` (`4` isola luz direta de entidades/Aura); **F6** alterna a tocha dinâmica da câmera. Zones Tracy GPU/CPU: `light_collect_emitters`, `light_grid_build`, `light_direct_restir`, `light_direct_denoise` + plots `light_active_instances`, `light_dynamic_entities`, `light_instances_overflow`, `light_grid_nonempty_cells`.

## 20. Frame Graph Declarativo e Gerenciamento de Filas (VS-32, ADR-RG1)

- **Crate `crates/vox-framegraph/`:** `types.rs`, `builder.rs`, `compiler.rs`, `barriers.rs`, `executor.rs`, `transient_pool.rs`, `reflect.rs` (validação SPIR-V via `rspirv-reflect`, zero dependência de `vox-engine` ou `winit`), reutilizado entre frames via `FrameGraph::reset_for_frame` com nomes `Cow<'static, str>` e scratch buffers no `TransientResourcePool`.
- **Gerenciador de Filas (`crates/vox-engine/src/vulkan/queues.rs`):** `GpuQueueManager` com `parking_lot::Mutex` dedicado por fila (`graphics`, `compute`, `transfer`).
- **Ponte da Engine (`crates/vox-engine/src/render_graph_bridge/`):** dividida em `mod.rs` e `commands.rs`, orquestra todos os passes de mundo, culling two-phase, Hi-Z, iluminação/ReSTIR DI, RT/GI, composição e overlay `egui` (`crates/vox-ui/`), preservando os timestamps `VS-05` do `telemetry_*.csv`.
- **Qualidade e Lints Rust (`rust-code-quality`):** `[workspace.lints]` no `Cargo.toml` raiz (`unreachable_pub`, `unsafe_op_in_unsafe_fn`, `clippy::all`), herdado pelos 13 crates de `crates/`, com `rustfmt.toml` (`newline_style = "Native"`), `clippy.toml` e validações de `cargo fmt --check` e `cargo clippy --workspace --all-targets` no CI.
- **Vulkan 1.3 Nativo (`Push Descriptors` + `BDA`):** `VK_KHR_buffer_device_address` e `vkCmdPushDescriptorSet` alimentam Set 1 e `hizPipelineLayout`.

## 12. Versionamento e saídas de debug

**Build (`vox`, `tools/vox_cli/`):** cada etapa guarda em `bin/.build/state.json` o comando, a identidade da ferramenta e o hash das entradas e saídas; só recompila quando algo disso muda. As dependências dos shaders vêm do `-depfile` do `slangc`. Os crates de biblioteca ficam na versão fixa `0.1.0`, para que um commit recompile apenas o `vox-app`. Para forçar tudo exceto o Cargo, apague `bin/.build/`.

**CI (`.github/workflows/ci.yml`):** em cada PR (abertura e commits novos) e em cada push na `main`, que também aquece o cache do Cargo, um runner Windows do GitHub instala `slangc` e Odin nas versões fixadas no topo do arquivo, o Vulkan SDK (pelo `spirv-val`), o OpenGL por software da Mesa e o alvo `wasm32-unknown-unknown` e roda `vox build`, `cargo build --workspace`, `vox test --no-fail-fast` e os testes do comando `vox`. O runner não tem GPU: conferência de VUIDs, captura Tracy e o jogo aberto continuam no PC.

`crates/vox-app/VERSION` (`0.1.N`) é a fonte única da versão do motor (lida em tempo de compilação por `crates/vox-app/build.rs` via `env!("VOX_ENGINE_VERSION")`). O hook `tools/git-hooks/pre-commit`, ativado localmente por `git config core.hooksPath tools/git-hooks`, lê a versão atual nesse arquivo, incrementa `N` e o adiciona ao commit sem alterar `Cargo.toml`/`Cargo.lock` nem executar `cargo doc`.

Com cwd em `bin/`, `debug_paths::DebugPaths::init` cria `debug/<VERSION>/` e suas subpastas (`log.txt`, `telemetry/`, `events/`, `tracy/`).

**Saída (BLK-39):** fast-exit é o padrão (`std::process::exit(0)` após `vox_tracy::tracing_shutdown()`), evitando bloqueios de `vkDestroyDevice` no driver NVIDIA. `--full-teardown` executa teardown completo em ordem reversa (`VoxelEngine`, `RenderTargets`, `VoxelRt`, `EntityLight`, `VoxelHiZ`, `VoxelGpu`, `UiSystem`, `Swapchain`, `GpuContext`) e valida `tracing_memory_on_shutdown: untracked_frees ram=0 vram=0 vram_blocks=0` e `Vulkan instance destroyed successfully`.


## Contratos VS-34 — Sistema Geral de Multiblocos e Estruturas (ADR-MB1)

- **`.vmod` / `.vpack` v2 (`tools/vpack/` em Odin + `crates/vox-vpack/` em Rust):** `VPCK_VERSION = 2`, `VPACK_SECTION_COUNT = 27`, `VmodEntryKind::STRUCTURE_JSON = 8`. Structs: `StructureDefinition` (64 B), `BiomeStructureEntry` (16 B), `StampChunkJob` (16 B), `CoarseStampJob` (16 B), `BiomeDefinition.packed_structures` (offset 44, 48 B preservados).
- **Bindings GPU (Set 0, `DESCRIPTOR_SET_BINDING_COUNT = 50`):** `46 = stamp_jobs`, `47 = stamp_edits`, `48 = coarse_stamp_jobs`, `49 = coarse_stamp_cells`. `VoxelPushConstants` = **104 B** (`stamp_job_count: u32`, `geometry_address: u64`).
- **Pipelines:** `stamp_pipeline` (`voxel.spv:stamp_chunk_voxels`, entre `generate_voxels` e `pack_chunk`, inclusive em `export_only`) e `coarse_stamp_pipeline` (`lod.spv:lod_stamp_cells`, após `lod_generate` para chunks coarse-only).
- **Framework CPU (`crates/vox-engine/src/voxel_multiblock.rs`):** `MultiblockRegistry`, `MultiblockHeader`, `StructureHandler` (exclusivamente geração via `on_generate`), `spawn`, `set_voxel`, `remove_voxel`, `find_disconnected_bfs6`, `pending_chunk_mutations`, emissão de `WorldLifecycleEvent::Structure*` para o `EcsWorld` (`DynamicMessageBus`) e plots Tracy `mb_active_instances`, `mb_tracked_voxels`, `mb_pending_chunk_mutations`.

- **Áreas WFC (`.vpack` v12):** `STRUCTURE_KIND_WFC = 2`, `VpackWfcRules { structure_name, json_source }`, `WfcRules`, `WfcSolver::solve(seed, ground)`, `solve_on_flat_ground(seed, level)` e `assemble_wfc_voxels`. Limites: `4096` posições, `256` variantes (peça × rotação), `64` tentativas e `128 × 64 × 128` voxels. `WfcTerrain` (`free`, `buried`, `surface`) limita cada peça pela altura do chão, já com os leitos de rio (`MultiblockAssetsView::set_hydrology_tiles`) e amostrada a cada 2 voxels, com margem de 1 voxel em volta da peça. `buried` mantém ao menos 1 voxel de cobertura e `surface` recusa colunas alagadas. Sem espaço na altura da âncora, a engine tenta deslocar a área até a altura de uma peça. Uma semente sem solução descarta a instância com aviso no log.

## 21. Integração ECS (`bevy_ecs`) e Física Voxel (`rapier3d`)

- **Módulos**: `crates/vox-engine/src/ecs.rs`, `crates/vox-engine/src/physics_world.rs`, `crates/vox-engine/src/physics_math.rs` e `crates/vox-engine/src/physics.rs` (`BlockPhysicsTables` + `physics_raycast_with_mirror` 3D DDA).
- **Ordem do Frame (`RedrawRequested`)**: `ingest_event_bus` → `VoxelColliderCache::sync_from_mirror_async` (construção em `VoxelColliderBuilderWorker`, apply `600 µs/frame`) → `fixed_schedule` (player `KinematicCharacterController` + `mob_utility_ai` round-robin `1500 µs/tick` + 4 etapas Rapier3D) → `update_schedule` (câmera, movimento, `GameCollisionEvent`, interpolação `PreviousTransform`→`Transform` com `render_alpha`) → `Messages<T>::update()` → extração para o Frame Graph Vulkan.
- **Instrumentação Tracy**: zonas `ecs_ingest_events`, `ecs_fixed_step`, `rapier_sync_chunks`, `rapier_step`, `ecs_update`, `ecs_extract_render` e plots `rapier_chunk_colliders`, `rapier_rebuild_us`, `rapier_bodies`.
- **Benchmark verificado (`ecs_rapier3d_final.tracy`, release)**: 4406 frames (160.4 FPS mediano), `mean = 6.675 ms`, `median = 6.235 ms`, `p95 = 10.081 ms`, `p99 = 17.415 ms`, `rapier_sync_chunks = 0.049 ms` (mediana de rebuild `14 µs`), `ecs_fixed_step = 0.102 ms`, `rapier_step = 0.022 ms`, `0 VUIDs`, `untracked_frees = 0`.


## 22. Observabilidade e Qualidade (Tracy GPU Zones, Perf Queries e Crash Dumps)

- **Tracy GPU Zones (`observabilidade_final.tracy`, release)**: `18.332` zonas GPU coletadas (`FrameTotal`, `MeshDraw`, `BuildWorkQueue`, `FinalizeWorkQueue`, `ApplyEdits`), **166.7 FPS mediano**, `mean = 6.408 ms`, `p95 = 9.325 ms`, `p99 = 16.732 ms`, `0.00% > 33.33 ms`, `0 VUIDs`, `untracked_frees = 0`.
- **Flags e configs**: `--validate-surface-readback` (CLI) e `[telemetry] hardware_counters = false` (`vox.ini`).

### Journal de estado (`state-journal`)

- **Crate `vox-journal`**: `JournalWriter::submit(sujeito, origem, tick, mudança)` pode ser chamado de qualquer thread; atribui `sequence` e `micros` sob o lock da fila. Fila de 256 MiB: cheia, quem chama espera. Arrays são comparados por hash em blocos de 64 bytes; escalares, bit a bit. Escrita a cada 250 ms ou 32 MiB, em um arquivo por tipo de sujeito, com CRC32 por registro; ao encerrar, `separate_subjects` grava um arquivo por sujeito. Zonas Tracy: `journal_submit_wait` (espera por espaço na fila), `journal_encode`, `journal_create_file`, `journal_flush` e `journal_separate`.
- **Pontos de captura**: `ecs.rs` (fim do passo fixo), `voxel_worker.rs` (uma vez por tick novo), `voxel_fluid_worker.rs` (volta com chunks alterados), `voxapp.rs` (VRAM). Todos sob `#[cfg(debug_assertions)]`; sem `--journal`, o custo é a leitura de um `OnceLock`.
- **VRAM**: todo `GpuBuffer` de residência padrão com uso de storage, uniform ou indirect entra no registro ao ser criado e recebe `TRANSFER_SRC`. No fim do command buffer: barreira `ALL_COMMANDS/MEMORY_WRITE → COPY/TRANSFER_READ`, `vkCmdCopyBuffer` e barreira `COPY/TRANSFER_WRITE → HOST/HOST_READ`. Leitura depois do fence do mesmo quadro. `name_buffers!` dá o nome do campo ao buffer e, quando há slots, o tamanho de cada um.
- **Formato e conversor**: `docs/especificacoes/state-journal/plan.md` e `docs/obsidian/journal-de-estado.md`.

## Scripts WebAssembly (`.wasm`) e SDKs
- **SDK C**: `sdk/c/vox_mod_sdk.h` (`clang --target=wasm32-unknown-unknown -nostdlib -Wl,--no-entry -Wl,--export-dynamic -Wl,--allow-undefined -O2`).
- **SDK Rust**: `sdk/rust/vox_mod_sdk.rs` (`rustc --edition 2021 --target wasm32-unknown-unknown --crate-type cdylib -C opt-level=2`).
- **ABI `"env"` (geração procedural)**: exports `"memory"` (obrigatório) e `mod_on_generate` (opcional); imports `host_palette_block`, `host_block_id`, `host_param`, `host_emit_voxel`, `host_emit_voxels_batch` (`EmittedVoxel` 16 B), `host_log`.
- **ABI `"engine"` (runtime ECS de estruturas e blocos)**: `vox-mod-abi`, `vox-mod-sdk` e `sdk/c/vox_ecs_sdk.h` expõem `vox:structure_spawned`, `vox:structure_unloaded` (`StructureLifecycleMessage` 32 B), `vox:structure_voxel_broken`, `vox:structure_voxel_replaced` (`StructureVoxelEventMessage` 48 B) e `resolve_structure_id` (`voxel::resolve_structure`). Referência: `mods/core/ecs/cacto.rs`.
- **Vox Mod Studio**: aba `Scripts Wasm` permite criar, editar (C/Rust com syntax highlighting), compilar para `.wasm`, inspecionar exports e vincular a estruturas procedurais exportáveis em `.vmod`.

## Worldgen Customizável em Slang (`.vpack` v4)

- **Estrutura de um mod de worldgen**: coloque arquivos `.slang` em `mods/<id>/worldgen/` importando `worldgen_api` e implementando `IBiomeGenerator` e/ou `IWorldPipeline`.
- **Manifesto (`mod.json`)**: campos opcionais `worldgen.pipeline` e `worldgen.default_biome_generator` (ordem de carga no `vox-pack` define prioridade).
- **Biomas (`biomes/*.json`)**: campos opcionais `generator` (`"mod:StructName"`) e `custom_params` (array numérico `f32` exposto via BDA em `BiomeDefinition.custom_params_address`).
- **Compilação**: um `slangc -O1` por ponto de entrada (`worldgen_columns_2d`, `generate_voxels`, `lod_generate`, `probe_worldgen_columns`), em paralelo (`VOX_SHADER_DEBUG=1` usa `-g2 -O0`).
- **Cache**: `bin/cache/worldgen/worldgen_<hash>_<ponto de entrada>.spv`; só o que falta é compilado, e o conjunto é invalidado automaticamente quando mudam shaders base, módulos Slang dos mods ou versão do `slangc`.


## Voxels Stateful (`stateful-voxels-ecs`, `.vpack` V6)

- **Formato `.vpack` V6 (`BlockBehaviors = 33`)**: `BlockBehaviorDefinition` (32 bytes, 1:1 com `block_count`) armazena `flags` (`FUEL_CONSUMER`, `MODULATE_LIGHT`), `fuel_capacity`, `fuel_burn_rate_per_tick`, `depleted_block_id`, `tick_period`, `min_light_scale` e `low_fuel_threshold`, compilado a partir do bloco `"fuel"` nos JSONs de bloco do `.vmod` e editável no `vox-mod-studio`.
- **Simulação e iluminação**: `fuel_consumption_system` roda em `FixedTickSet::Slow` (a cada 30 ticks) calculando `(clock.tick - last_simulated_tick) * burn_rate_per_tick`; `collect_active_voxel_lights` prioriza até `MAX_DYNAMIC_ENTITY_LIGHTS` luzes por distância até a câmera com `stable_id` determinístico na faixa `2..2047` (disjunto da lanterna do jogador `1` e dos emissores estáticos `>= 2048`).

## 23. Mobs e Animação Híbrida (`.vpack` V8, `mob_baker` v3, `mob_anim`)

- **Seções `.vpack` V8 (`VPCK_VERSION = 8`, 39 seções, header `996 B`)**: `BlockTags = 35`, `MobSpecies = 36`, `MobRigs = 37`, `BlockbenchModels = 38`.
- **Parser Blockbench 5.0 (`crates/vox-vpack/src/bbmodel.rs`)**: leitura de `groups[]` (`name`, `origin`, `rotation`), fallback `name` → `model_identifier`, decode Base64 de `textures[].source`, normalização de UVs por face (`east`/`west`/`up`/`down`/`south`/`north`) e avaliador compartilhado `evaluate_clip_pose`.
- **Cache `mob_baker` v3 (`MOB_BAKER_CACHE_VERSION = 3`)**: serializa e restaura `bone_names`, `clips` (`bone_tracks` + `stop_motion_tracks`) e tabela multi-frame `part_frames` (`flags = 1` para header de slot, `flags = 0` para frames individuais).
- **Shader `mob_render.slang`**: `mob_cull` desempacota 8 índices de frame de 8 bits de `inst.packed_frames_0`/`packed_frames_1` para despachar apenas o frame stop-motion ativo por slot.
- **Runtime `mob_anim.rs` & WASM ABI**: `mob_animation_controller_system` (`FixedTickSet::EveryTick`, zona `mob_anim_control`) mapeia `MobAnimationIntent` via `MobSpeciesSpec::anim_{idle,walk,graze,flee}` com cross-fade `0.18 s`; componentes POD registrados em `wasm_ecs_runtime.rs`: `vox:mob_species_id`, `vox:mob_vitals`, `vox:mob_brain_state`, `vox:mob_animation_intent`.
- **Benchmark verificado (`mob_hybrid_animation.tracy`, dev+tracy, validation off)**: `7599` frames (`327.0 FPS` mediano), `mean = 3.858 ms`, `median = 3.059 ms`, `p95 = 6.919 ms`, `p99 = 9.223 ms`, `>16.67ms = 0.07%`, `>33.33ms = 0.03%`; replay `--full-teardown` validado com `0 VUIDs` e `untracked_frees ram=0 vram=0 vram_blocks=0`.

## 24. Suíte Padrão de Modding (`.vpack` v10, `ChunkTicker`, Mobs Modulares)

- **Seções `.vpack` v10 (`VPCK_VERSION = 10`, `VPACK_SECTION_COUNT = 44`, header `1096 B`)**: `40 = MOB_TAGS`, `41 = STRUCTURE_TAGS`, `42 = BLOCK_RULES` (*stateless*, sem `BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY`) e `43 = WORLD_TICKERS`. Retrocompatível com v2–v9.
- **Tempo de crescimento (`growth_clock.rs`)**: `mean_interval_seconds` é o tempo médio por bloco, coluna de superfície, estrutura ou mob, e por regra em `vox:chunk_mob_spawner`. `0` dispara a cada visita ao chunk (até cerca de 1,5 s com a área de raio 6 completa). O índice de cada chunk é refeito quando `generation` ou `edit_seq` da página do mirror muda, no máximo 8 por passo.
- **Tickers de estrutura e mob**: Em `structures/` e `mobs/`, `random_tickers` aceita uma lista (item com `ticker`) ou um objeto (`id`), e `structure`/`mob_species` omitidos valem o próprio arquivo. `NativeTickerCatalog::tracks_structure` marca as estruturas que têm regra, ticker próprio de domínio `structure` ou a tag de um `min_spacing_tag`: elas emitem `StructureSpawned` e ganham entidade mesmo sem `components`, e essa entidade não grava estado no save.
- **Compatibilidade JSON Odin → Rust**: `tools/vox_pack/builder.odin` serializa números via `core:encoding/json` como `f64`; `world_conditions.rs` e `flora_tickers.rs` usam helpers `json_as_i64`/`json_as_u64`.
- **Orçamentos e limites**: `MAX_TICKER_CHUNKS_PER_TICK = 32`, `MAX_RANDOM_TICK_EVENTS_PER_TICK = 256`, `MAX_BFS_EXPANSIONS_PER_TICK = 512`, `MAX_EXPLOSION_EDITS_PER_TICK = 512`, `MAX_NEIGHBOR_CASCADE_DEPTH = 4`, `MAX_GUARD_FUEL_PER_CALL = 50_000`.
- **Captura Tracy verificada (`modding_standard_suite.tracy`, dev+tracy, validation ON)**: `5170` frames (`178.8 FPS` mediano), `mean = 5.698 ms`, `median = 5.592 ms`, `p95 = 8.364 ms`, `p99 = 11.486 ms`, `>16.67ms = 0.15%`, `>33.33ms = 0.08%`; `ecs_fixed_tick` inclusive `0.7465 ms`; nenhum dos novos sistemas entrou no Top 15 CPU; `--full-teardown` validado com `0 VUIDs` e `untracked_frees ram=0 vram=0 vram_blocks=0`.

## Vida dos mobs (`mob-biome-spawning`, `mob-lifecycle`, `mob-behavior-actions`, `mob-aquatic-locomotion`)

- **Regras `spawn`**: campos, padrões e limites em [estrutura-mod-vmod.md](sdk/estrutura-mod-vmod.md). O empacotador e `MobSpawnRules::compile` recusam campo desconhecido, bioma ou bloco inexistente e faixa invertida.
- **Lugar do nascimento**: entre `24` e `96` blocos do jogador, até `6` tentativas por passo a 2 Hz. Na camada `cave` vale o bioma da caverna e, sem um, o da superfície; o chão precisa de `8` blocos de teto e fica a até `160` de profundidade.
- **Mod Studio**: seção `Nascimento` da aba `Mobs` (`mob_spawn_model.rs`, `ui/mob_spawn_form.rs`, `ui/app_shell_mob_spawn.rs`). A edição troca só a lista `spawn`; o resto do JSON fica como está, e um arquivo que não pode ser lido nunca é regravado. A validação roda também o compilador de regras da engine.
- **Ações**: `0` idle, `1` wander, `2` graze, `3` flee, `4` go_to, `5` chase, `6` attack, `7` follow, `8` sleep, `9` drink, `10` shelter.
- **Limiares da escolha**: caça com fome a partir de `0,35`; bebe com sede a partir de `0,4`; dorme na faixa de horário da espécie ou com sono a partir de `0,95`; foge com medo a partir de `0,35`.
- **Componentes novos**: `vox:mob_lifecycle` (`64 B`), `vox:mob_predation` (`64 B`), `vox:mob_herd` (`48 B`), `vox:mob_needs` (`48 B`), `vox:mob_home` (`24 B`) e `vox:mob_aquatic_locomotion` (`48 B`).
- **Morte**: `health` em zero toca o clipe `death` por até `1,5 s` e remove a entidade. Causas: `1` script, `2` explosão, `3` bloco perigoso, `4` predador, `5` idade, `6` fora d'água.
- **Mensagens**: `vox:mob_spawned`, `vox:mob_spawn_refused`, `vox:mob_grew_up`, `vox:mob_died`, `vox:mob_attacked` e `vox:mob_alerted`.
- **SDK**: `commands.spawn_mob(espécie, posição, rotação, idade)` e `spawn_adult_mob` em Rust; `VOX_CMD_SPAWN_MOB` com `VoxSpawnMobParams` em C. O simulador do Mod Studio ainda não trata esse comando.
- **Medição (Tracy)**: `mob_spawning`, `mob_death`, `mob_growth`, `mob_reproduction`, `mob_utility_ai`, `mob_attack_resolution`, `mob_herd_alert`, `mob_aquatic_locomotion` e `mob_shore_seek`.
- **Simulações** (`tools/sim/`): `mob_spawning_sim.py`, `mob_population_sim.py`, `mob_predation_sim.py`, `ecosystem_sim.py` e `mob_aquatic_sim.py`.

---

## Cavernas (`underground-life`)

- **Formato**: túneis onde dois ruídos 3D ficam perto de zero, até `160` blocos abaixo do chão e a partir da altura `4`. O teto tem `8` blocos, menos nas entradas. Colunas perto da água ou a até `3` blocos acima do mar não são cavadas.
- **Biomas**: `"underground": true` e `depth` de `0` a `160`. Ficam no fim da lista, e `num_biomas` conta só os de superfície.
- **Vegetação**: `layer` com `cave_floor`, `cave_ceiling` ou `cave_wall`. `voxel_cave_life.rs` gasta até `1 ms` por atualização e só planta com pelo menos `5` blocos de cobertura.
- **Limites**: o LOD coarse não mostra as entradas. Mundos salvos antes ganham cavernas nas áreas sem edição.
- **Medição (Tracy)**: `cave_vegetation`. **Simulação**: `python tools/sim/caves_sim.py`.

---

## 25. Launcher (`game-launcher`)

- **Uso**: `vox launcher` compila tudo e abre a janela; `vox run` continua abrindo o jogo direto com `bin/vox.ini`.
- **Build e flags**: na aba `Inicialização` do perfil. `Padrão` abre `bin/vox.exe` e `Debug` abre `bin/vox-debug.exe` (sempre compilado em dev com a feature `tracy`); `vox launcher` publica os dois, e `vox launcher --release` publica a `Padrão` otimizada. A flag `--tracy` (somente na build `Debug`) ativa o cliente Tracy e abre `tracy-profiler.exe` automaticamente se ele estiver presente em `bin/` ou `tools/tracy/` — exceto quando `--tracy-headless` estiver ligado, caso em que o próprio jogo inicia `tracy-capture.exe` sem janela com `--tracy-save-interval` (padrão 30 s) e `--tracy-dir` opcionais. A aba mostra o comando que será executado.
- **Flag nova**: um `FlagDescriptor` em `crates/vox-launcher-core/src/launch.rs`. A tela não precisa de código novo.
- **Pasta dos mundos**: na aba `Mundos`, `Alterar…` escolhe outra pasta para o perfil e pergunta se os mundos atuais vão junto. Só subpastas com `world.json` ou `world.previous.json` são listadas ou movidas. Excluir o perfil não apaga mundos de uma pasta escolhida.
- **Arquivos do perfil**: `profile.json` (nome, mods e ordem, build, flags e pasta dos mundos, `format_version = 1`), `vox.ini`, `game.vpack`, `game.idmap.json` e `build.json` (impressão digital da última montagem).
- **Configuração nova**: adicionar a chave em `crates/vox-config/src/config.rs` e um `SettingDescriptor` em `catalog.rs`, ou incluí-la na lista de chaves internas. A tela não precisa de código novo.
- **Custo de uma opção**: medir com Tracy e registrar em `crates/vox-config/cost_table.json`. Sem registro, a tela mostra `Sem medição`. A tabela descreve a máquina de referência; as medições do jogador a corrigem. A memória de vídeo é calculada pela mesma função da engine e comparada com a placa do jogador.
- **Medições do jogador (`launcher-measured-consumption`)**: o launcher abre o jogo com `--measure-performance bin/measurements/<vox|vox-debug>.json`. O jogo grava a mediana do tempo de GPU (`FrameTotal`) e da thread principal, sem as esperas, para cada combinação de configurações usada por pelo menos 20 s: 10 s de aquecimento e 10 s medidos, com a janela em foco e os menus fechados. Não mede com `--replay`, `--validation`, `--no-async-compute` ou journal. Para voltar à máquina de referência, apagar o arquivo.
- **Conferência de conteúdo**: `vox.exe --check-content --config <vox.ini> --pack <arquivo.vpack>` preenche os caches de Slang e WASM usados na abertura do jogo.

## 26. API de consulta em debug (`debug-web-api`)

Guia de uso com todos os campos: [api-de-debug.md](obsidian/api-de-debug.md).

- **Uso**: com o jogo aberto em build de debug (`vox run`), abrir `http://127.0.0.1:8690/` no navegador ou usar `curl`; a raiz lista rotas e parâmetros. `--debug-api-port <porta>` troca a porta e `--no-debug-api` desliga. A build de release não contém a API.

| Pergunta | Rota |
| --- | --- |
| Quantos chunks há em cada estado | `/api/chunks?limit=0` |
| Quais chunks estão em geração | `/api/chunks?state=generating` |
| Qual bloco está em (x, y, z) | `/api/block?x=10&y=64&z=-3` |
| Quantas árvores estão instanciadas | `/api/structures?handler=procedural_tree&limit=0` |
| Em qual chunk o jogador está | `/api/player` |
| Quantos mobs de cada espécie | `/api/mobs?limit=0` |
| Qual é a configuração em uso | `/api/config` |
| Slots, filas, mirror e edições | `/api/world` |
| Versão, tick, tempos e memória | `/api/status` |

- **Listas**: `limit` (padrão 100, máximo 1000) e `offset`; `total` e as contagens respeitam os filtros e ignoram o `limit`.
- **Bloco fora da CPU**: `/api/block` responde `available: false` com `reason` `chunk_not_loaded`, `chunk_generating` ou `not_in_mirror`. `load=true` traz o chunk para o mirror e espera até 2 s, mantendo a página por 3 s mesmo fora do raio de simulação (`MirrorPins`); sem ele a consulta não altera o jogo.
- **Jogador**: `chunk` usa a posição da câmera; `body_chunk`, a base do corpo.
- **Árvores**: contam só as de chunks em detalhe completo. As vistas apenas no LOD coarse não têm instância. `created_total` soma todas as estruturas criadas desde a abertura, inclusive as recriadas ao voltar a uma área.
- **Erros**: `400` parâmetro inválido, `403` `Host` externo, `404` rota ou jogador ausente, `405` método diferente de `GET`, `503` jogo sem resposta em 2 s ou encerrando. O corpo é sempre `{"error": "..."}`.
- **Nova rota**: um item em `ROUTES` (`debug/api/routes.rs`) e uma variante em `MainQuery` ou `WorldQuery`, conforme a thread dona do dado.

---

## 27. Mundos salvos (`world-saves`)

- **Uso**: na aba `Mundos` do perfil, criar um mundo com nome e semente opcional e apertar `Jogar`. Direto no jogo: `vox.exe --save <pasta do mundo>`.
- **Quando grava**: ao sair, pelo botão `Salvar mundo` do menu e a cada `[save] autosave_minutes`. Se a gravação falhar na saída, o jogo termina com código diferente de `0`.
- **Apagar**: mundos e perfis vão para a Lixeira do Windows. Um mundo aberto não pode ser apagado.
- **Mods**: o launcher avisa quando um mod do mundo sumiu ou mudou. O conteúdo ausente fica guardado e volta com o mod.
- **IDs de blocos**: `vox-pack --previous-idmap` mantém os IDs entre montagens e reserva os de blocos ausentes.
- **Memória**: só as regiões perto do jogador ficam na RAM. Com `autosave_minutes = 0`, as regiões alteradas e deixadas para trás ficam comprimidas na RAM até `Salvar mundo` ou a saída.
- **Região ilegível**: o menu avisa, o arquivo é mantido e aquela área não aparece até a leitura funcionar.
- **Medição (Tracy)**: `save_capture_ecs`, `save_capture_world`, `save_capture_fluids`, `save_encode`, `save_write`, `save_load`, `save_region_read`, `save_region_restore`, `save_region_extract`, `save_region_detach`, e os gráficos `save_regions_resident`, `save_regions_detached`, `save_bytes_written`, `world_edits_chunks` e `world_edits_voxels`.

---

## 28. Vegetação por regras (`vegetation-rules`)

- **Arquivos**: um por espécie em `mods/<mod>/vegetation/`. Campos e exemplos em [estrutura-mod-vmod.md](sdk/estrutura-mod-vmod.md).
- **`.vpack` v13**: seção `47 = VEGETATION_RULES`, com o JSON de cada espécie e os biomas já trocados por índices.
- **GPU**: `vegetation_candidates.slang` recebe o endereço dos pedidos, das regras e do resultado por `VegetationGlobals` (binding `51`, `64 B`); cada regra é um `VegetationSiteRule` de `80 B`. Saída de `12 KB` por área, `64` áreas por lote, `3` lotes em voo.
- **Pipeline**: compilado na thread `vegetation_pipeline`, sem atrasar a abertura; as plantas aparecem quando ele fica pronto. O resultado vai para `cache/pipelines.vkcache`, o cache de todos os pipelines da engine, que evita recompilar na próxima abertura mesmo quando o cache do driver está cheio. Apagar o arquivo é seguro.
- **Limites**: `64` espécies por bioma, raio e `spacing` até `32`, `group.distance` até `512`, altura do bloco até `8`.
- **Água**: a distância usa os dados hidrológicos, com precisão de cerca de 2 blocos e alcance de 32.
- **Profundidade (`water_depth`)**: a CPU filtra as candidatas ao receber a área (`restrict_to_water`), com o nível de `GeneratedWater` coluna a coluna. Nenhuma área é pedida antes de a água da região em volta assentar (`water_settlement`). Planta não sólida colocada em chunk pronto não acorda a simulação de fluidos.
- **Editor**: aba `Vegetação` do Mod Studio (`vegetation_model.rs`, `vegetation_rules.rs`, `vegetation_preview.rs`). Uma faixa nova do formato entra em `VEGETATION_RANGE_FIELDS`; formulário, gravação e validação saem dessa tabela. Com `VOX_VEGETATION_MAPS=<pasta>`, o teste `every_core_species_grows_somewhere_in_its_map` grava o mapa de cada espécie em PNG.
- **Simulação**: `python tools/sim/vegetation_sim.py` compara a decisão local com a escolha gulosa do mundo inteiro.
- **Medição (Tracy)**: `vegetation_update`, `vegetation_resolve`, `vegetation_submit`, `vegetation_collect`, `vegetation_apply`, `vegetation_compose`, `vegetation_stage` e `vegetation_pipeline_create`. As masmorras aparecem em `large_area_build`, na thread `vox-large-areas`.

---

## Água gerada em todo o mundo (`water-streaming`)

- **Blocos hidrológicos**: o mundo é dividido em blocos fixos de 4×4 regiões (2048×2048 colunas), calculados por jobs do `JobSystem` (`voxel_hydrology_stream.rs`). O bloco `(0, 0)` cobre as regiões `-2..=1`. O resultado depende só da coordenada do bloco e da seed, nunca da ordem em que o jogador explora.
- **Ordem do trabalho**: o bloco mais próximo da câmera vem primeiro; o terreno (rios e lagos escavados) e a água assentada têm uma vaga cada, então a água de um bloco não segura o terreno do seguinte. O terreno dentro da janela visível usa a prioridade `Simulation`; o resto usa `Background`. Blocos distantes são descartados pela posição atual da câmera. Medido no container de 4 núcleos: cerca de 0,6 s para o terreno e de 4 a 5 s para a água.
- **Emenda entre blocos**: a borda de cada bloco (4 colunas de largura) não é escavada, então rios e lagos terminam em margem natural a cada 2048 colunas, em `x` ou `z` igual a `-1024 + 2048 × n`. Colunas da borda abaixo do nível do mar contam como oceano dos dois lados.
- **Janela na GPU**: `RegionTileTable` (`voxel_hydrology_window.rs`) guarda as regiões ao redor da câmera em uma grade toroidal. `hydrology_window_side` (`vox-config`) calcula o lado a partir dos raios; com a configuração padrão são 7×7 regiões, 6,1 MiB de hidrologia e 24,5 MiB de água assentada, contados no orçamento de VRAM.
- **Espera pelo terreno**: chunks full, coarse e vegetação só são gerados quando as regiões até 576 colunas em volta estão prontas. Uma posição da grade só muda de região depois que nenhum lote ou quadro em voo a lê.
- **Simulação**: comandos de fluido em regiões ainda sem água assentada esperam na ordem em que chegaram. Regiões distantes saem da memória quando não têm mais chunks simulados; a água igual à gerada é descartada e só a alterada é guardada.
- **Memória RAM**: cerca de 18 MB por bloco, com no máximo 9 blocos na configuração padrão.
- **Mundos já salvos**: além de 1024 colunas da origem, o terreno passa a ter rios e lagos. As edições salvas continuam nas mesmas posições.
- **Lagos grandes**: o nivelamento trabalha por colunas e aceita corpos de até 1.048.576 células, desde que ocupem no máximo metade das páginas de fluido.
- **IDs de fluidos**: `core:water` é sempre o ID 1. Os demais ficam no `game.idmap.json` com o prefixo `fluid/`, e IDs de fluidos ausentes ficam reservados.
- **Medição (Tracy)**: `hydrology_carve_block`, `water_settlement`, `hydrology_window_update`, `fluid_follow_hydrology` e `settled_water_upload`.
- **Queda d'água entre patamares (`river-falls`)**: `find_river_falls` percorre só colunas do canal, a partir da soleira de cada patamar cheio, descendo ou seguindo no nível. Colunas da trilha contam como água rasa para as plantas (`falling_water_depth`), e a vegetação de caverna também as evita (`falling_water_cells`). Acima de 4096 blocos no raio de desenho, os mais distantes não aparecem; o maior uso visto foi 2894. Medido na RTX 3050 a 1600×900: cerca de 0,4 ms de GPU perto de uma queda de 20 blocos, sem diferença clara na vista ampla, e 0,19 s por região no cálculo, fora da thread principal. Zonas: `river_falls` e `river_falls_upload`; gráfico `river_fall_blocks`.

---

## Pipeline de geometria (`compute-geometry-pipeline`)

- **Opção**: `[graphics] geometry_pipeline = auto | mesh_shader | compute`, no launcher em Imagem. Vale na próxima abertura do jogo.
- **`auto`**: mesh shader quando a placa oferece; senão, compute. Uma escolha que a placa não atende abre no outro modo, com aviso no log.
- **Testes**: `--geometry-pipeline <valor>` sobrescreve a opção só naquela execução; em capturas, `vox perf -GeometryPipeline <valor>`.
- **Modo em uso**: log de abertura e campo `geometry_pipeline` de `/api/status`.
- **Placa mínima**: Vulkan 1.3 e 4 GB de VRAM. Sem Vulkan 1.3 ou sem um recurso obrigatório, o jogo explica o que falta numa janela e fecha; com menos memória, só avisa.
- **Launcher**: consulta a placa em segundo plano e desabilita o que ela não oferece, com o requisito que falta.
- **Custo**: o modo compute usa até 44 MiB a mais de VRAM (32 quando a iluminação indireta está ligada, porque a memória temporária é reaproveitada). Na RTX 3050 ele foi mais rápido que o mesh shader: 3 a 5% na configuração de captura e 15% na predefinição `Leve`.
- **Medição (Tracy)**: passes `Expand*` (montagem) e `Draw*` (desenho); resumo em `geometry` do `metrics.json`.

---

## Atmosfera por bioma, nuvens, neblina e partículas (`biome-tint`, `sky-clouds`, `ground-fog`, `ambient-particles`)

- **Bioma** (`biomes/<nome>.json`, campo `atmosphere`): `grass`, `foliage`, `water` e `sky` são multiplicadores RGB de `0` a `2` (`1` = sem mudança). `fog` tem `color`, `density`, `base` (altura do topo da camada densa) e `height` (queda acima dela).
- **Bloco** (campo `biome_tint`): escolhe se o bloco usa o tom de grama ou de folhagem do bioma e em quais faces. A textura precisa estar em tom neutro para o resultado sair na cor certa.
- **Efeito** (`particles/<nome>.json`): `texture`, `lifetime`, `velocity`, `spread`, `gravity`, `wind`, `sway`, `size`, `color`, `opacity` e `glow`. Até 255 efeitos por pacote e 60 s de vida.
- **Emissor** (campo `particles` em biomas, blocos e mobs, até 8 por recurso): biomas usam `density`; blocos e mobs usam `rate`, `offset` e `area`. `time_of_day { from, to }` limita a hora e pode atravessar a meia-noite.
- **SDK**: `particles_emit` cria partículas por código, até 256 por módulo em cada tick. O excesso é recusado sem suspender o módulo.
- **Configuração**: `[graphics] clouds = off | simple | full`, `ground_fog = off | on`, `particles = off | low | full`; `[world] cloud_height`, `cloud_thickness`, `cloud_coverage` e `cloud_speed`.
- **Medição (Tracy)**: `atmosphere_prepare`, `biome_map_build` e `biome_map_upload` na CPU; `CloudLayer` e os passes de partículas na GPU.
- **Simulações**: `biome_map_sim.py`, `clouds_sim.py`, `fog_sim.py` e `particles_sim.py`, em `tools/sim/`.

---

## Vento (`wind-simulation`)

- **Bioma** (`atmosphere.wind`): `strength` de `0` a `3` (padrão `1`) multiplica a força e `gustiness` de `0` a `1` (padrão `0.35`) define o tamanho das rajadas. O Mod Studio edita os dois junto da neblina.
- **Bloco** (campo `wind`): `{ "style": "blade" | "leaves" | "hanging" | "none", "strength": 0..1 }`. `blade` prende a base e move o topo; `leaves` e `hanging` movem o bloco inteiro. Sem o campo, o estilo vem das tags: `leaves` vira `leaves`; `vine` vira `hanging`; `crop`, `edible_grass`, `flower`, `sapling`, `shrub` e `sprout` viram `blade`, exceto em cubos. Um bloco com estilo diferente de `none` deixa o vento passar.
- **Fonte** (`vox:wind_source`): `direction`, `range`, `radius`, `strength` e `flags` (`1` = desligada, `2` = atravessa blocos). Com direção zero, sopra para todos os lados. Até 64 ativas.
- **Resistência** (`vox:wind_resistance`): de `0` a `1`; com `1`, o mob não é empurrado.
- **SDK**: `wind_at(posição)` devolve a velocidade no lugar e a do vento livre. `vox:wind_changed` avisa quando a direção ou a força muda de faixa.
- **Configuração**: `[world] wind_push = on | off`.
- **Medição (Tracy)**: `wind_tick` na thread principal e as zonas de `wind_field.rs` na thread `vox-wind-field`.
- **Simulação**: `python tools/sim/wind_sim.py` confere constantes, rajada e limite do balanço; `vox test wind` confere abrigo, portas, fontes e empurrão.

---

## Som (`game-audio`)

- **Autoria**: guia em [sons-do-mod](obsidian/sons-do-mod.md). Eventos, sons gerados, materiais, zonas e gravações `.ogg` ficam em `sounds/`.
- **Configuração** (`[audio]` em `vox.ini`, aba "Som" do menu e launcher): `master`, `ambience`, `effects`, `mobs`, `music` e `ui` de `0` a `100`; `quality = off | occlusion | full`.
- **Limites**: 64 vozes, 24 sons novos por quadro, 8 do mesmo som por quadro e 1.024 pedidos na fila. Gravação acima de 10 s é lida aos poucos.
- **Mods**: 32 pedidos por módulo em cada tick e 8 por região de 16 blocos.
- **Mod Studio**: aba `Áudio` e seções de áudio em `Blocos`, `Biomas`, `Mobs` e `Estruturas` (`audio_model.rs`, `audio_preview.rs`, `ui/audio_*.rs`). Um campo numérico novo do formato entra em `AUDIO_NUMBERS` (`audio_fields.rs`); formulário, limites e gravação saem dessa tabela.
- **Consulta**: `/api/audio` na build de debug.
- **Medição (Tracy)**: `audio_update`, `audio_zones`, `audio_actors`, `audio_ambience_probe`, `audio_play`, `audio_acoustics_request`, `audio_acoustics_solve`, `audio_diffraction`, `audio_decode` e `audio_stream_feed`; gráficos `audio_voices` e `audio_callback_load`.
- **Sons do `core`**: `python tools/core_content/sounds.py` recria os JSON, e `python tools/core_content/check.py` confere referências, cobertura e créditos.

## 29. Subvoxels dinâmicos `16³` (`dynamic-subvoxels`)

- **Dados e layout (`subvoxel_grid.rs`)**: `SubvoxelSlotGpu` (`10.768 B`, x-contíguo `x | (z<<4) | (y<<8)`) com `SubvoxelGridHeader` (`16 B`: `coarse_mask [u32; 2]` `4³`, tight sub-AABB e flags), `occupancy[128]` (1 bit), `color_rgb565` (16 bits sRGB decodificado para linear no shader; `color_rgb565_packed[2048]` no Slang para portabilidade BDA) e `alpha4[512]` (4 bits).
- **Configuração `[subvoxels]` (`crates/vox-config`)**: `max_shapes = 4096`, `max_instances = 32768`, `render_radius = 6`, `exact_collider_rebuild_budget = 4`, contabilizados em `provisioned_device_bytes`.
- **Flags `.vpack` / conteúdo**: `"subvoxel": true` e `"physics.collision_shape": "none" | "bounding_box" | "tight_aabb" | "exact"` em `blocks/*.json` (bloco piloto `mods/core/blocks/planta_filamento.json`), com round-trip preservado em `tools/vox-mod-studio/src/model.rs`.
- **ABI WASM e persistência**: `COMPONENT_SUBVOXEL_RECIPE = "vox:subvoxel_recipe"` (`AbiSubvoxelRecipe`, `32 B`, align `8`) registrado em `wasm_ecs_runtime.rs` e preservado no `DormantVoxelStore` (`stateful_voxel.rs`).
- **Frame Graph e telemetria**: passes `subvoxel_cull`, `subvoxel_hash_build`, `draw_subvoxels_opaque` (outside + inside) e `draw_subvoxels_translucent` (WBOIT sem depth attachment, clipando contra `depth_buffer`), zonas CPU `subvoxel_pool_sync`/`subvoxel_collider_sync` e tags GPU `82..89` (`SubvoxelCull`, `SubvoxelDrawOpaque`, `SubvoxelDrawTranslucent`, `SubvoxelHashBuild`).
- **Validação e benchmark (`0.1.148`)**:
  - `.\vox test --tracy subvoxel`: `14/14` aprovados.
  - Replay `e2e_replay_s6_full_teardown.jsonl --validation --full-teardown`: `REPLAY_EXIT=0`, `0 VUIDs`, `0` warnings, `Vulkan instance destroyed successfully`, `tracing_memory_on_shutdown: untracked_frees ram=0 vram=0 vram_blocks=0`.
  - Captura Tracy (`bin/debug/0.1.148/tracy/dynamic_subvoxels.tracy`, `dev+tracy`, validation off, `3409` frames, `95.683` zonas GPU): `fps_med = 147.1`, `median = 6.799 ms`, `mean = 8.546 ms`, `p95 = 17.869 ms`, `p99 = 21.643 ms`; overhead CPU inativo: `subvoxel_pool_sync` média `0.678 µs`, `subvoxel_collider_sync` média `2.297 µs`. (Baseline `after_water_optmization.tracy`: `fps_med = 141.5`, `median = 7.066 ms`, `mean = 7.442 ms`, `p95 = 10.923 ms`).

### Terreno sob estruturas e proteção de construções

- **Verificado**: `python tools/sim/terrain_fit_sim.py`, `python tools/sim/vegetation_sim.py` e `python tools/sim/edit_sim.py` (`161 passaram, 0 falharam`); `.\vox test terrain_fit`, `structure_wfc`, `structure_roads`, `voxel_vegetation`, `block_provenance` (`4/4`, incluindo 100 mil blocos em menos de 1 MiB e 8 horas de floresta), `wasm_voxel_get_provenance`, `round_trip` e `wfc_terrain_fit`.
- **Não executado**: `.\vox build`, `.\vox build --tracy`, replay com `--validation --full-teardown` e captura Tracy. Nenhum número de desempenho foi medido.
- **Pendências**: lista completa em `00-especificacao-raiz.md`, seção "Terreno sob estruturas e proteção de construções", e em `docs/tracking/backlog.md` (`BLK-103`, `BLK-110`).
- **Vox Mod Studio**: campos numéricos de `terrain_fit` e `roads` ficam em `struct_fit_inputs`, ligados a `set_terrain_fit_number`, com limites de `vox_vpack::terrain_fit`.

## Folhagem cheia (`living-foliage`)

- **Campo `foliage`** dos blocos: `tufts`, `scatter` e `soft_light`, nos bits `10`, `11` e `12` de `BlockDefinition.flags`. Exemplos em [estrutura-mod-vmod.md](sdk/estrutura-mod-vmod.md).
- **Tufos** (`lib/foliage.slang`): no caminho rápido do cubo, cada face visível emite mais um quad, maior que o bloco, com giro, inclinação e distância próprios por posição. A face do cubo usa só o miolo da textura, escurecido.
- **Orçamento**: uma folha com tufos custa até `24` vértices e `12` triângulos. `block_worst_case_triangles` conta o dobro para ela em `voxel.slang` e `edit.slang`, o que escolhe a subdivisão certa do brick.
- **Culling**: a caixa de chunks e de bricks com algum bloco não opaco cresce `0,7` bloco (`FOLIAGE_OVERHANG`).
- **Distância**: o tufo encolhe entre `56` e `80` blocos e depois deixa de ser emitido. O LOD coarse não muda.
- **Simulação**: `python tools/sim/foliage_sim.py` confere orçamento e sobra, lendo as constantes do shader.

## Texturas animadas (`animated-textures`)

- **Campo**: `"texture": { "sheet": "fogo", "columns": 4, "rows": 2, "frame_ms": 110 }`, no bloco todo ou em uma face. Campos e limites em [estrutura-mod-vmod.md](sdk/estrutura-mod-vmod.md).
- **Bits de `albedo_faces`**: camada base `0..11`, quadros menos um `12..17`, duração em `10 ms` `18..28`, vai e volta `29`, mistura `30`. Quem só precisa da camada usa `BlockDefinition::face_texture_layer`.
- **Memória**: cada quadro é uma camada com mipmaps. Uma folha usada por vários blocos entra uma vez no pacote.
- **Simulação**: `python tools/sim/texture_animation_sim.py` confere bits, ordem dos quadros e ritmo depois de horas de jogo.

## Conteúdo do mod `core`

- Gerar: `python tools/core_content/generate.py`. Conferir: `python tools/core_content/check.py`.
- Script das árvores: `rustc --edition 2021 --target wasm32-unknown-unknown --crate-type cdylib -C opt-level=2 mods/core/scripts/procedural_tree.rs -o mods/core/scripts/procedural_tree.wasm`.
- Guia: `docs/obsidian/conteudo-do-core.md`. Paleta e origem das texturas: `docs/obsidian/texturas-do-core.md`.

---

## 30. Pool de Jobs CPU (`cpu-job-system`)

- **API (`crates/vox-engine/src/job_system.rs`)**:
  - `JobPriority`: `Interactive`, `Simulation` e `Background`.
  - `JobSystem`: `new(worker_count)`, `default_for_machine()`, `with_max_workers(max_worker_count)`, `worker_count()`, `background_worker_limit()`, `set_background_worker_limit(limit)`, `submit(priority, job) -> bool`, `submit_after(delay, priority, job) -> bool`, `parallel_map(priority, items, minimum_batch_size, map_item)`, `parallel_for_each_mut(priority, items, minimum_batch_size, process_item)` e `shutdown()` (também chamado em `Drop`).
  - `SimulationScheduler` (`simulation_scheduler.rs`) e `[scheduler]` (`vox.ini` / aba `Simulacao` em `Configuracoes`): presets `performance`, `balanced` (padrão) e `high_fidelity`, ajuste ao vivo de `background_workers`, intervalos em ticks (@ 60 Hz) e orçamentos por passo, com salvamento em `vox.ini` via `save_render_features`.
- **Migração de empacotamento de fluidos (`voxel_fluid_worker.rs`)**:
  - Constantes `PACK_PARALLEL_THRESHOLD = 3` e `PACK_PARALLEL_MIN_BATCH = 1`.
  - Cada página densa é empacotada por `pack_single_fluid_page` (zone Tracy `job_pack_fluid_page`) chamando `pack_fluid_page_y_to_x`; o resultado volta ordenado para commit na thread `vox-fluid-sim`.
- **Medição (Tracy)**: threads nomeadas `vox-job-<n>`, zones `job_dispatch`, `job_worker_execute`, `job_pack_fluid_page` e `fluid_pack_delta`.
- **Testes unitários**: `job_system::tests` (ordem de prioridade, `parallel_map`, lotes vazios/pequenos, execução concorrente, propagação de pânico, `parallel_map` aninhado e `shutdown` idempotente) e `voxel_fluid_worker::tests::parallel_fluid_page_packing_matches_sequential_output` (paridade bit-exata para `0`, `2`, `3` e `6` páginas).
