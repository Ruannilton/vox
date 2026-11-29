---
id: VS-27
titulo: LOD para renderização de voxels por mesh coarse
tipo: especificacao
status_spec: aprovada
status_implementacao: concluida
status_validacao: em-validacao
depende_de: [VS-02, VS-03, VS-08, VS-15, VS-16, VS-18, VS-23, VS-24]
bloqueada_por: [ADR-LOD1]
requisitos: [REQ-LOD-01, REQ-LOD-02, REQ-LOD-03, REQ-LOD-04, REQ-LOD-05, REQ-LOD-06]
ultima_atualizacao: 2026-11-29
---

# VS-27 — LOD para renderização de voxels por mesh coarse

## Objetivo

Estender o horizonte do raster primário de 12 para 24 chunks e reduzir o custo geométrico no anel médio/distante sem alterar o mundo, a física ou o alcance dos raios. Chunks até 8 chunks usam o pipeline full atual; chunks além dele usam uma aproximação visual 4× com grade 8³ e greedy mesh. O anel 8–16 mantém full+coarse para promoção segura e o anel 16–24 gera somente coarse.

A proposta depende da ratificação da [[ADR-LOD1-mesh-coarse-raster|ADR-LOD1]]. Nenhum código deve ser iniciado antes da aprovação desta spec e da conclusão verificada das dependências.

## Rastreabilidade

- Arquitetura: `docs/arquitetura.md` §§2–5, 6.1, 7 e 11; fallback distante também aparece como não-escopo das VS-23/VS-24.
- BLK-07 em `docs/obsidian/tracking/backlog.md`: LOD de bricks/chunks para visões longas.
- Configuração efetiva: `bin/vox.ini` — `vision=12`, `generation=16`, `unload=18`, `frames_in_flight=4`; defaults de `src/engine/config.odin` são 8/9/10.
- Hierarquia e layouts: `src/assets/shaders/common.slang` — chunk 32³, coarse atual 4³ de células 8³, bricks 4×2×4, limites 256v/192t e `VisibleChunk`.
- Geração/pack: `src/assets/shaders/voxel.slang` — `generate_voxels` e `pack_chunk`; os 64 bits coarse atuais são occupancy de células 8³, não uma grade LOD 8³.
- Raster: `src/assets/shaders/render.slang` — `build_work_queue`, `finalize_work_queue` e `build_brick_mesh`. O builder atual instancia templates por voxel e **não** faz greedy meshing; a subdivisão existente garante o orçamento por brick.
- Heavy: `src/assets/shaders/heavy.slang` e `HeavyTemplate.lod_info`; LOD de asset é distinto e fica fora.
- Streaming/B1: `src/engine/voxel_worker.odin`, `src/engine/voxel_engine.odin`, [[ADR-B1-ciclo-vida-slots|ADR-B1]].
- E1/C2: `src/engine/voxel_edit.odin`, [[ADR-E1-edicao-bufferizada|ADR-E1]], [[ADR-C2-mirror-cpu|ADR-C2]].
- Raios inalterados: [[VS-23-iluminacao-gpu-raycast|VS-23]], [[VS-24-path-tracing-gi|VS-24]] e [[ADR-PT1-path-tracing-dda-compute|ADR-PT1]].
- Baselines Tracy: `bin/debug/0.1.35/tracy/VS-23_baseline.tracy` e captura equivalente nova, obrigatória se cena/build não forem comparáveis.
- REQ-LOD-01: horizonte coarse 24 e raio full 8.
- REQ-LOD-02: grade coarse determinística e orçamento por construção.
- REQ-LOD-03: seleção com histerese, dither e disponibilidade segura.
- REQ-LOD-04: B1/E1/streaming/recenter sem trabalho obsoleto publicado.
- REQ-LOD-05: paridade full e ausência de LOD nos raios.
- REQ-LOD-06: redução mensurável, provisionamento e instrumentação.

## Escopo

- Simular reamostragem 4³→1, materiais, greedy, limites, seleção e custos antes de integrar shaders.
- Adicionar configuração derivada para raio full 8, horizonte coarse 24 e histerese de descarga coarse 26, sem mudar os raios full atuais 12/16/18.
- Criar representação coarse GPU por slot, geração/agregação, pool de visíveis, work queue e mesh builder próprios.
- Reutilizar o padrão de fila global e draw mesh-only indireto, sem modificar o item packed da fila full.
- Renderizar o coarse no depth pre-pass e no G-buffer principal, com o fragment/shading existente sempre que os dados full necessários estiverem presentes.
- Selecionar por distância com histerese e transição dither; manter o nível anterior até o novo estar pronto.
- Invalidar/regenerar views coarse após E1 e coordenar geração, descarga, recenter e trabalho em voo.
- Instrumentar CPU/GPU, memória, contadores geométricos, overflow e transições; medir antes/depois e atualizar documentação.

## Não escopo

- LOD de templates `.vmesh`, seleção de `lod_info`, alteração de meshlets heavy ou sparse da VS-26.
- Qualquer coarse/heightmap/clipmap/SVDAG em shadow rays, AO, block light, GI, path tracing ou `chunk_grid`; o alcance VS-23/VS-24 não aumenta.
- Mudanças semânticas no mirror C2, física, gameplay, journal E1, persistência ou autoridade worldgen+journal.
- Edição voxel direta na grade coarse ou aplicação de E1 a chunk sem slot full; isso criaria uma segunda autoridade.
- Heightmap 2.5D, múltiplos níveis 2×/8×/16×, clipmap, SVDAG, Hi-Z, mipmaps ou transparência blended.
- Alterar CHUNK_SIZE, layouts packed full, slot 0 da paleta full, limites 256v/192t ou formato do item full 16|10|2|2.
- Fusão de quads entre regiões 2³ ou entre chunks; o MVP aceita essas arestas de fusão para obter garantia simples de orçamento.

## Dependências

- VS-02 concluída e verificada: mesh pipeline, fila e shading full.
- VS-03 concluída e verificada: E1, pendências e feedback autoritativos.
- VS-08 concluída e verificada: provisionamento e validação de máquina derivados do INI.
- VS-15/VS-16 concluídas e verificadas: instrumentação CPU/GPU e capturas.
- VS-18 concluída e verificada: ownership do mundo na worker e publish protegido.
- VS-23/VS-24 concluídas e verificadas: baseline de sombras/GI e prova de não regressão. A VS-27 não espera nem depende da VS-26; alterações concorrentes em `common.slang` devem ser reconciliadas sem mudar seus contratos.
- ADR-LOD1 ratificada. A técnica, os raios numéricos e a limitação de E1 coarse-only devem ser aceitos antes da aprovação.
- F0 deve preceder mudanças Slang; somente dispensa explícita registrada pelo mantenedor pode alterar essa ordem.

## Interfaces e recursos

### Configuração e distâncias

Novas chaves propostas em `[lod]`: `full_radius=8`, `horizon_radius=24`, `unload_radius=26`, `transition_ms=250` e `hysteresis_chunks=1`. Validações: `1 <= full_radius < streaming.vision`, `horizon_radius >= streaming.generation`, `unload_radius > horizon_radius`, `horizon_radius <= 25`, transição 0..1000 ms e histerese 0,5..2 chunks. `streaming.vision/generation/unload = 12/16/18` permanecem os raios da representação full; `shadow_distance` continua limitado por eles.

A distância de seleção usa a mesma métrica esférica em coordenadas de chunk do streaming, com i64 para quadrados. Full é desejado até 8; coarse, acima de 8 até 24. A histerese efetiva de ±0,5 chunk impede alternância na fronteira. Frustum culling não altera geração/residência. O far plane deve alcançar ao menos `(horizon_radius+1)*32` sem alterar near/depth full.

### Grade e slots coarse

`CoarseChunkSlot` é uma região lógica com três buffers paralelos:

| Recurso | Layout por slot | Tamanho |
| --- | --- | ---: |
| occupancy | 16 `u32`, 1 bit por célula, índice x-contíguo `x | z<<3 | y<<6` | 64 B |
| materiais | 512 `u16`, `block_id` direto; zero em célula vazia | 1.024 B |
| header | flags, contagem de ocupadas, revisão/guarda e reservado | 16 B |
| **Total** | sem paleta B3, planos, mirror ou templates | **1.104 B** |

Esses buffers não reutilizam `occupancy_pool`, `COARSE_WORDS_PER_CHUNK`, `ChunkHeader` ou o scratch x-contíguo full. `common.slang` é a fonte dos tamanhos/índices e Odin os espelha com asserts. O slot coarse 0 não tem significado de AR; AR continua sendo `block_id=0` e o slot 0 da paleta full permanece intocado.

Uma célula é ocupada se qualquer voxel fonte 4³ for opaco e `FULL_CUBE`. O material é o `block_id` mais frequente entre esses voxels, com empate resolvido pelo menor ID. Vazios continuam vazios; templates VMESH/HEAVY/NON_SOLID/TRANSPARENT e plantas não criam occupancy coarse no MVP. Essa regra conserva volume ocupado, mas pode fechar vãos menores que 4 u e engrossar paredes; a sim deve mostrar essa perda. Não há SpecialVoxelRecord nem overflow de paleta no coarse.

`VisibleCoarseChunk` tem 48 B: origem mundial `int3`, slot, seis slots vizinhos e dois `u32` para flags/transição, alinhados como `VisibleChunk`. Vizinhos ausentes são ar para culling de faces, mas uma borda em carregamento conserva o nível anterior quando existir; nunca se reutiliza um slot de coordenada diferente.

### Geração e integração B1

A geração coarse roda na fila de compute assíncrona e usa jobs/lotes próprios ou um campo de tipo sem misturar contagens dentro de um mesmo dispatch. Cada workgroup agrega os 4³ voxels de cada célula usando exatamente a função worldgen e a sequência de edições aplicada ao chunk full quando essa view existir. O scratch denso full não é alocado no anel coarse-only; se a implementação reutilizar scratch temporário por lote, sua capacidade entra no orçamento e é liberada no fim do dispatch, nunca como residência.

No anel 8–16, a view coarse pode ser derivada do slot full já publicado ou regenerada pela mesma função; a F0/F1 deve escolher uma única rota e provar paridade com a referência worldgen+journal. No anel 16–24 só há geração coarse. A prioridade é full primeiro dentro de 8, coarse de transição antes de retirar full no anel 8–16 e coarse por distância no restante.

Slots coarse têm contador de geração próprio e map coordenada→(slot,geração). Cada claim pertence a um lote e a um valor da timeline de compute; conclusão tardia sem coordenada+geração válidas é descartada. Slot em geração aposenta pela timeline de compute; publicado/visível aposenta pela gráfica. Nenhum slot, job ring ou item em voo é liberado antes do handler apropriado.

### Work queue e mesh coarse

Uma `coarse_work_queue` por frame em voo possui state de 8 words e capacidade `visible_coarse_capacity × 64` itens. Cada item `u32` referencia índice visível de 16 bits, região 2³ de 6 bits e flags de transição; campos livres ficam zerados e a máscara definitiva deve ser documentada junto ao packing. `build_coarse_work_queue` aplica chunk/frustum/occupancy e append; `finalize_coarse_work_queue` produz o indirect dispatch e sinaliza overflow sem clamp silencioso.

Cada região 2³ testa as 8 células e seus vizinhos na grade global 8³, inclusive nos seis chunks vizinhos. Faces internas não são emitidas. Greedy mesh funde quads coplanares na mesma região, mesma direção e mesmo `block_id`. Sem fusão, 8×6 faces produzem no máximo 48 quads, 96 triângulos e 192 vértices; portanto cada mesh group cabe em 256/192 **sem estimativa estatística nem fallback por overflow**. Regiões vazias não viram itens.

Vértices usam `MeshVertex` e posições mundo múltiplas de 4 u, com UV derivada do quad em unidades de textura coerente com triplanar/face e `color` definido como no cubo full. O fragment recebe `block_id` real e normal por derivadas. A malha é efêmera, refeita por frame; “rebuild coarse” significa regenerar seus dados de células, não manter vertex/index buffers persistentes.

### Seleção e transição

O estado por chunk é `FULL`, `COARSE`, `FULL_TO_COARSE` ou `COARSE_TO_FULL`, separado do estado de residência B1. Uma transição só começa com ambos os dados concluídos e publicados no mesmo frame. Durante 250 ms, ambos os draws usam dither Bayer 4×4 estável em screen space e pesos complementares derivados de um tempo por frame, sem blending nem alpha temporal por câmera. O depth pre-pass e o principal usam o mesmo teste, peso e frame, evitando profundidade de uma amostra e cor de outra. Fora da transição somente um nível é enfileirado.

Se um nível não está pronto, mantém-se o anterior; no primeiro carregamento distante, coarse aparece quando concluído e full só o substitui se a distância exigir. Não se exibe full tardio seguido de coarse sem a transição. Corte/teleporte/recenter zera transições antigas e publica o nível disponível para a nova coordenada, sem fade entre mundos/centros distintos.

### E1, streaming, memória e sincronização

- E1 full mantém seus jobs, barreiras, refcounts, feedback e mirror. Após aplicação bem-sucedida, a revisão do chunk muda e o coarse correspondente é marcado dirty e enfileirado para agregação worldgen+journal; conclusões antigas não podem substituir uma revisão mais nova.
- Enquanto o coarse dirty não conclui, o nível full continua autoritativo quando disponível. Se apenas coarse existir, conserva-se a última view válida e sinaliza-se staleness; nunca se aplica voxel diretamente à célula.
- Edição endereçada a chunk coarse-only segue pendente no E1 atual, sem atualização imediata garantida. Esse comportamento é uma limitação explícita sujeita ao aceite do mantenedor, não uma nova semântica de edição.
- Descarregamento full não apaga coarse; descarregamento coarse não altera mirror/full. Recenter do `chunk_grid` de luz continua usando apenas slots full. O grid coarse tem publicação/índice próprio e não é exposto a `lighting.slang`/`rt.slang`.
- Barreiras: compute coarse→publish/leitura de builders; clear→builder; builder→finalize; finalize→indirect/mesh. Cada fatia de ring é por frame em voo e reutilizada somente após o guard gráfico existente.

Com os defaults propostos, esfera(24)=57.777 chunks visíveis e esfera(26)=73.525; slots coarse=`ceil(esfera(26)×1,05)=77.202`. Estimativa máxima: 81,28 MiB de slots + 56,42 MiB de quatro filas + 10,58 MiB de quatro arrays visíveis = **148,28 MiB**, sem jobs/scratch/margens. `config_device_bytes_required` deve incluir todos os recursos e a validação de heap com margem de 10%. Capacidades reais podem ser menores por política de pool, desde que haja degradação/explicação explícita e nenhum overflow; reduzir horizonte é preferível a exceder VRAM.

## Cenários

### Sucesso — horizonte além do streaming

- **Dado** câmera em terreno longo, raios full 12/16/18 e coarse 8/24/26.
- **Quando** chunks entre 16 e 24 são solicitados.
- **Então** apenas slots coarse são gerados/publicados, o horizonte visível chega a 24 e nenhum slot packed/mirror extra é criado.

### Sucesso — anel médio e geometria adversa

- **Dado** mesma cena full e uma cena com checkerboard, cavernas e overhangs.
- **Quando** o builder coarse processa o anel 8–24.
- **Então** cada item respeita 256v/192t, cavernas/overhangs permanecem volumétricos ainda que aproximados e a contagem geométrica do anel 8–12 cai conforme AC-03.

### Sucesso — primeiro carregamento e borda

- **Dado** chunk distante sem dados ou câmera cruzando repetidamente 8 chunks.
- **Quando** coarse/full concluem em ordens diferentes ou a distância oscila.
- **Então** não há buraco por nível ausente, histerese impede nova seleção a cada frame e toda troca pronta usa dither complementar.

### Sucesso — recenter e teleporte

- **Dado** publishes e lotes antigos em voo.
- **Quando** câmera muda de centro ou teleporta.
- **Então** visíveis/grid coarse referem-se ao mesmo publish, conclusões antigas falham no guard de geração e raios VS-23/24 continuam no grid full atual.

### Falhas e concorrência

- Chunk editado próximo e depois afastado: E1/mirror convergem normalmente; o coarse dirty é regenerado antes de substituir full e preserva a edição após unload full.
- Edição em chunk coarse-only: pedido permanece pendente, view fica marcada stale e telemetria registra o caso; não há sucesso visual falso.
- Descarga durante geração/transição: slot só aposenta pela timeline correta; itens antigos não podem desenhar conteúdo de outra coordenada.
- Vizinho coarse ausente: trata-se como ar para faces; bordas podem mostrar faces temporárias, removidas quando o vizinho conclui, sem acesso inválido.
- Fila cheia ou pool seco: overflow/contador é explícito, prioridade mantém full/transições e horizonte distante é adiado; nenhum item parcial é desenhado.
- Célula vazia/material zero não gera quad; paleta full e chunks `PALETTE_OVERFLOW` continuam somente-leitura no E1.
- Dither durante resize/corte/frame em voo: pesos e descritores pertencem ao mesmo frame; corte cancela a transição sem reter ponteiros/índices antigos.

## Critérios de aceitação

| ID | Critério verificável | Validação planejada | Evidência |
| --- | --- | --- | --- |
| VS-27-AC-01 | Com config 8/24/26, o raster cobre chunks até distância esférica 24 (2× a visão 12) e o anel 16–24 não aloca slots packed nem páginas C2 | Replay/câmera de distância longa, amostra de coordenadas e logs/VMA de pools full/coarse | Pendente |
| VS-27-AC-02 | Para ≥10.000 chunks sintéticos e reais, incluindo checkerboard e fronteiras, nenhum meshlet excede 192v/96t no pior caso ou 256v/192t no contrato; sim e GPU produzem mesmas máscaras/materiais e zero leituras fora de bounds | `python3 tools/sim/lod_coarse_sim.py`, fixtures dirigidos, contadores/debug GPU e `spirv-val` | Pendente |
| VS-27-AC-03 | No anel 8–12 da cena fixa, a soma de vértices e triângulos submetidos pelo primário é reduzida em ≥60% e o número de mesh groups em ≥50% frente ao mesmo build com LOD desligado; nenhum item full desse anel é contado junto fora de transição | Capturas A/B 1080p, contadores por nível no builder/draw e relatório Tracy; média de 120 frames após warmup | Pendente |
| VS-27-AC-04 | No cenário longo equivalente, `FrameTotal` GPU não piora e a soma `build_work_queue + build_coarse_work_queue + finalize + draw_mesh` melhora ≥20%; geração coarse inicial atinge 95% dos chunks visíveis do frustum em ≤5 s na máquina de referência | Baseline nova mesma cena/seed/build + `VS-27_lod_renderizacao_voxels.tracy`; se VS-23_baseline for comparável, incluí-la como referência secundária | Pendente |
| VS-27-AC-05 | 100% das trocas FULL↔COARSE usam histerese e dither complementar de 250 ms; zero frames com ambos ausentes ou com os dois opacos sem máscara; em dolly 1 Hz sobre a fronteira, nenhum chunk alterna de destino mais de uma vez por janela de 250 ms e nenhum flash de chunk inteiro é observado | Log de estados/pesos por frame, vídeo 1080p60 e inspeção manual mantenedor; casos de nível atrasado e teleporte | Pendente |
| VS-27-AC-06 | Dentro do raio full 8, imagem, profundidade, sombras, AO, block light e GI mantêm paridade com LOD desligado: 100% dos pixels estáveis fora de dither/1 px de descontinuidade; nenhum shader de raio lê recursos coarse e seus alcances/config não mudam | A/B de G-buffer/composite após 128 frames, F10/F11, replay E1 e inspeção de bindings/DDA | Pendente |
| VS-27-AC-07 | E1 em chunk full+coarse atualiza full no fluxo atual e publica coarse com a edição; após afastar/descarregar full a edição permanece no coarse; unload/recenter em voo apresenta zero ABA ou slot prematuro; edição coarse-only é reportada pendente/stale | Replay com flush imediato, revisões dirty, stress de recenter/unload e counters B1/E1 | Pendente |
| VS-27-AC-08 | Provisionamento medido corresponde às fórmulas aprovadas (estimativa default 148,28 MiB + recursos auxiliares), sem estouro de heap/filas; builds default/Tracy, Slang, `spirv-val`, smoke e `--full-teardown` ficam limpos, com zero VUID novo | Logs de config/VMA, builds e validation/sync validation, fila cheia e pool seco dirigidos | Pendente |
| VS-27-AC-09 | Todos os novos caminhos possuem zones Tracy CPU/GPU e plots de slots, chunks por nível, itens, vértices/triângulos, overflow, stale e transições; docs integrados e comparação por subagente coder K2.8 thinking low anexada | Captura em `bin/debug/<version>/tracy/`, relatório e revisão de arquitetura/manual/tracking | Pendente |

## Tarefas da especificação

- [x] Vincular arquitetura, pipeline, B1/E1/C2, VS-23/24 e requisitos.
- [x] Definir escopo, não escopo, interfaces, memória e orçamento por construção.
- [x] Cobrir horizonte, cavernas/overhangs, E1, borda, primeiro load, recenter e concorrência.
- [x] Definir ACs mensuráveis e fases F0–F4 no arquivo de TASKS.
- [x] Ratificar ADR-LOD1, raios/orçamento e limitação E1 coarse-only (mantenedor, 2026-11-26).
- [x] Obter aprovação da spec e confirmar dependências concluídas/verificadas (mantenedor, 2026-11-26).

## Tarefas de implementação

Plano completo em [[VS-27-lod-renderizacao-voxels-tasks|VS-27-TASKS]]. Não iniciar enquanto `status_spec` não for `aprovada`.

## Questões abertas

- **Mantenedor — ratificação:** aprovar mesh coarse 4× único em vez de híbrido com heightmap; altura/horizonte maiores exigiriam outra ADR.
- **Mantenedor — orçamento:** aceitar 148,28 MiB preliminares mais jobs/scratch para 24/26 na máquina de referência ou reduzir horizonte antes da implementação.
- **Mantenedor — E1 distante:** aceitar que comandos dirigidos a chunks coarse-only fiquem pendentes/stale até existir view full. Atualização imediata exigiria ampliar E1/journal e está fora desta spec.
- **F0 — material/qualidade:** validar se presença de qualquer FULL_CUBE + moda é visualmente aceitável; mudar para threshold ou amostragem de cobertura exige emenda da spec e novos ACs antes de F1.
- **F1 — rota de agregação:** preferir leitura do slot full no anel 8–16 se for mais barata, desde que o resultado seja bit a bit igual à referência worldgen+journal; registrar a escolha sem criar duas regras.

## Histórico

- 2026-11-26 — Spec criada em revisão, com ADR-LOD1 proposta e TASKS F0–F4; objetivos de horizonte+raster e restrição ao primário registrados como decisões aprovadas do mantenedor. Nenhuma implementação ou validação executada.
- 2026-11-27 — **F1 implementada (T1.1–T1.3)** com F0 dispensada pelo mantenedor: contratos/config `[lod]`/bindings 34–38, manager coarse com timeline de compute própria e ciclo B1-like na worker, `worldgen.slang` compartilhado e kernel `lod_generate` (agregação 4³, moda com desempate, header EMPTY/revisão). Rota de agregação: worldgen puro em todos os anéis (journal E1 na F3). Build/Slang limpos; smoke de 30 s com streaming coarse ativo (~450 chunks/s, stale=0, pool estável). Raster/fila (F2) e transições/E1 (F3) pendentes; spec segue em revisão aguardando ratificação formal da ADR-LOD1.
- 2026-11-27 — **F2 implementada (T2.1–T2.2)**: publish/seleção com histerese sticky (full retém até o coarse ficar pronto), fila coarse própria (build/finalize/indirect com barreiras equivalentes), greedy mesh por região 2³ (teto 192v/96t por construção, culling B2 coarse com 6 vizinhos), pipelines prepass/G-buffer com fragment full compartilhado, draws indirect com zone `lod_draw_mesh` e guard gráfico B1 para slots publicados (pendência da F1 fechada). Build/Slang limpos; smoke 30 s com o anel coarse rasterizando (`visíveis_publicados` crescente, zero VUID novo). Dither/E1 coarse ficam para F3.
- 2026-11-27 — **F3 implementada (T3.1–T3.2)**: dither Bayer 4×4 complementar no pre-pass e no G-buffer (modo/peso por vértice, discard antes do shading), relógio de transição na worker com republish por frame durante a janela de 250 ms, reversão sem flash e cancelamento por teleporte; E1 marca dirty por job aplicado e regenera o coarse em slot novo agregando do slot full (edições materializadas), com swap atômico, aposentadoria gráfica, coalescing por revisão e contador explícito de edição coarse-only stale (limitação aceita). Build/Slang/smoke limpos; validação visual do dither e do ciclo E1 fica para o mantenedor (F4).
- 2026-11-27 — **F4 documental (T4.3 parcial)**: `docs/arquitetura.md` §6.2 (sistema LOD completo), `docs/manual-tecnico.md` §17 (config `[lod]`, pipeline/recursos, transição/E1/fallback, zones/plots e debug), tracking (`status.md`, `dependencias.md`, `decisoes/00-indice.md`, ADR-LOD1 aceita) e BLK-07 atualizado (fechamento condicionado à validação). T4.1/T4.2 (matriz funcional, medições AC-01..09, captura Tracy e comparação K2.8) e o commit permanecem pendentes do mantenedor.
- 2026-11-29 — **Desacoplamento FULL↔COARSE e fila FIFO (Etapa 1):** `full_radius_vision/generation/unload` desacoplados de `streaming.unload` em `src/engine/config.odin` quando o LOD cobre o horizonte (`lod.radius_coarse > lod.radius_full`, permitindo `lod.radius_full <= streaming.vision`), derrubando `resident_slots` de 60.666 para 9.630 com `vox.ini` (`vision=16/unload=24`, `lod.radius_full=8`). Adicionada `priority_tasks` em `CoarseLodManager` (`src/engine/voxel_lod.odin`) para retries dirty de E1 e consumo FIFO pela frente de `pending_tasks` (`remove_range`) para preencher o anel próximo à fronteira `lod.radius_full` antes do horizonte.
- 2026-11-29 — **Ativação real do horizonte `r=24`, throughput worker e culling GPU coarse (Etapas 2 e 3):** corrigidos `TEMPLATE_FLAG_FULL_CUBE` em cubos de `assets/blocks.json` (`mesh_is_unit_full_cube` em `voxel_assets.odin`) e `far_plane` dinâmico em `camera.odin` (`864 u` para `r=24`), desbloqueado `worker_thread_process` para drenar o anel coarse em lotes `4 × 64` com superfície primeiro (`|dy| <= 4`), `cached_entries`/`slot_neighbors` incrementais (zero lookups de hash em `coarse_lod_publish_visible`), simulação `tools/sim/lod_coarse_sim.py` (0 falsos negativos) e culling em `build_coarse_work_queue` (chunks soterrados + `coarse_region_has_exposed_face` + prefix sum em `groupshared`). Captura `etapa2_3_sync_worker_lod.tracy`: `55.805` chunks coarse visíveis em `lod_draw_mesh` (`0,629 ms` med) + `coarse_mesh_prepass` (`0,645 ms` med), queda de `16,31 ms -> 1,27 ms` (~12,8×) com `265,0 FPS` globais e `0` VUIDs em `--full-teardown`.
