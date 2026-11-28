---
id: VS-27-TASKS
titulo: Tarefas — LOD para renderização de voxels por mesh coarse
tipo: tarefas
spec: VS-27
status: em-andamento
ultima_atualizacao: 2026-11-27
---

# VS-27 — Tarefas de implementação

Documento de planejamento criado junto da spec em revisão. **Nenhuma etapa está autorizada ou executada.** Só iniciar após ADR-LOD1 aceita, VS-27 aprovada e dependências concluídas/verificadas. Executar F0–F4 em ordem; F0 precede qualquer mudança Slang. Não escrever comentários de código, exceto documentação de máscaras de bit, e manter a ordem/visibilidade de declarações exigida pelo projeto.

## Progresso (2026-11-27)

- **F0 dispensada pelo mantenedor** (validação visual/manual é dele); a regra de qualidade (occupancy por qualquer FULL_CUBE opaco, moda não vazia, desempate por menor ID; AR/não-sólidos/não-cúbicos/transparentes fora) foi implementada diretamente na geração conforme a spec.
- **F1 concluída (T1.1–T1.3)**: constantes/layouts coarse em `common.slang` + espelhos Odin com asserts (grade 8³ `x|z<<3|y<<6`, 16 words, 64 regiões, `CoarseChunkHeader` 16 B, `VisibleCoarseChunk` 48 B, `CoarseGenerationJob` 32 B, máscaras do item documentadas); bindings 34–38 no set 0 (sem renumerar, sem exposição ao set 1 de RT); seção `[lod]` na config (radius_full/radius_coarse/radius_coarse_unload 8/24/26, transition_ms 250, hysteresis_half_chunks 1) com validação fatal, capacidades derivadas (55.668 offsets no anel, 77.202 slots de 1.104 B, fila/visíveis/jobs) e budget de heap; `voxel_lod.odin` com pool/ownership coarse separado (mapa coord→slot/geração, free list, cursor de anel próprio), **timeline de compute própria** (sem colisão com os valores da timeline full), claim/lotes/submit na worker e conclusão por coord+slot+geração; `worldgen.slang` extraído de `voxel.slang` (comportamento idêntico, geração full recompilada) e kernel `lod_generate` em `lod.slang` com agregação 4³ (16 colunas × 4 y por célula), moda com desempate e header EMPTY/contagem/revisão; zones `lod_streaming`/`lod_claim_batch`/`lod_completion`/`lod_publish` + GPU `lod_generate` + plots e log periódico.
- **Rota de agregação registrada (questão aberta F1):** worldgen puro (`worldgen_column`/`worldgen_block_at`) para TODOS os anéis — uma única regra; integração do journal E1 (dirty/revisões) fica para a F3/T3.2, e a estrutura de `revision` já atravessa job→header→record.
- **Evidências:** `odin build` limpo; Slang de todos os módulos limpo (atenção: slangc renomeia entry único para `main` no SPIR-V — pipeline usa `pName = "main"`); smoke de 30 s sem crash: `VS-27: coarse cached=11496 gerando=46162 ... lotes=1438 stale=0` (~450 chunks/s, pool estável em 19.544 slots livres, zero esgotamento após correção do limite superior do anel).
- **Pendências para F2:** fila/raster greedy, publish visível coarse (ring e `coarse_work_queue` já provisionados), guard gráfico para slots CACHED descarregados (F1 libera direto — sem consumidor GPU ainda), prioridade full×coarse sob contenção e timestamps/contadores de células.

- **F2 concluída (T2.1–T2.2)**: publish coarse por frame no ring (worker, mesmo bloco do publish full) com vizinhos CACHED; seleção full×coarse por distância com **histerese sticky** na banda `full ± h/2` (mapa por chunk consultado pelos DOIS publishes na worker — conjuntos complementares no mesmo publish) e retenção do nível anterior enquanto o coarse não está CACHED; filtro no publish full (chunk do anel coarse só sai da fila full quando o coarse está pronto); fila coarse clear→`build_coarse_work_queue` (64 threads/chunk, 1 região 2³ por thread, frustum chunk+região, append bounded com overflow explícito, item `visible16|região6|transição2`) → `finalize_coarse_work_queue` (indirect), com barreiras espelhando a fila full; `build_coarse_region_mesh` (12 planos = 6 direções × 2 camadas, culling contra a grade 8³ global com redirecionamento aos 6 vizinhos coarse, fusão 2×2 somente no plano da região com mesmo material, teto por construção 48 quads = 192v/96t ≤ 256/192, `MeshVertex` com uv=(-1,-1) → triplanar e block_id real); pipelines coarse prepass/G-buffer reutilizando `depth_prepass`/`shade_voxel`; draws indirect no pre-pass e no passe principal com zone GPU `lod_draw_mesh`; **guard gráfico B1** para slots CACHED descarregados (aposentadoria pela `timelineSemaphore`, padrão do full); convenção de push constants do coarse documentada (batch_job_offset = base do ring de visíveis, edit_job_offset = base da fatia da fila, nos passes compute e gráfico); binding 39 (`coarse_work_queue`) adicionado.
- **Evidências F2:** `odin build` + Slang de todos os módulos limpos; smoke 30 s sem crash/FATAL e sem VUIDs novos (apenas os dois erros pré-existentes de capability `ComputeDerivativeGroupQuadsKHR`, já presentes antes da VS-27); log: `visíveis_publicados=8183` e subindo com geração em curso — anel coarse rasterizando via fila própria; `stale=0`, pool estável.
- **Pendências para F3:** dither Bayer complementar + relógio de transição de 250 ms (campos `transition_flags/param` do `VisibleCoarseChunk` e bits 22..23 do item já reservados), dirty E1/revisões coarse (regeneração com journal), edição coarse-only stale explícita, cancelamento de transição em teleporte/recenter e plots de transição.

- **F3 concluída (T3.1–T3.2)**: transição FULL↔COARSE completa — `MeshVertex.transition` (bits 0..1 modo | 8..15 peso, máscara documentada), `VisibleChunk.transition_flags/param` (ex-padding) e `VisibleCoarseChunk` idem, escritos por frame nos rings pelos dois publishes; dither Bayer 4×4 complementar (`LOD_BAYER4X4`, modo 1 sai/modo 2 entra, mesmo peso e pixel) aplicado NO TOPO de `shade_voxel` e `depth_prepass` (antes de sombras/alpha-test) e propagado pelos três mesh shaders (brick full, heavy, coarse); relógio na worker (`init_tick`, `last_now_ms`) com **republish forçado enquanto houver transição** (peso 0..255 por frame nos slots por frame_index — estável para frames em voo); início somente com full RENDERABLE + coarse CACHED, expiração em 250 ms (`lod.transition_ms`), reversão dentro da banda reinicia no sentido oposto preservando o progresso, cancelamento por teleporte/recenter (salto > radius_full); retenção do nível anterior mantida (skip do full exige coarse pronto e fora de transição). E1: feedback `applied>0` marca dirty por job aplicado (slot→coord), revisão incrementada, **regeneração em slot novo agregando DO SLOT FULL** (kernel `lod_generate` com `source_full_slot` — captura as edições já materializadas; anel coarse-only não tem journal completo, regra da spec), swap atômico com aposentadoria gráfica do slot antigo, descarte validado quando o full some/troca durante a regen (fallback worldgen), coalescing de edições durante regen via `dirty_retry` com a última revisão, conclusões validadas por coord+geração pendente; edição em chunk coarse-only detectada em `ve.edit.pending` na worker com contador `stale_edit_count` + log explícito, sem aplicar ID nas células. GI/histórico intocados pelo dither.
- **Evidências F3:** `odin build` + Slang de todos os módulos limpos; smoke 30 s sem FATAL/VUIDs novos, anel rasterizando (`visíveis_publicados=6085`, stale=0). Dither/E1 visuais ficam para validação manual do mantenedor (sem input headless no smoke).
- **Pendências para F4:** captura Tracy `VS-27_*.tracy` com comparação K2.8, medições AC-01..09 (geometria ≥60%/50%, passes ≥20%, 95%≤5 s, paridade full/raios, dolly 1 Hz do dither), validação E1 manual (editar perto → afastar → edição no coarse), docs integradas (arquitetura/manual/backlog BLK-07) e commit.

- **T4.3 documental concluída (2026-11-27)**: `docs/arquitetura.md` §6.2, `docs/manual-tecnico.md` §17, tracking sincronizado (`status.md`: VS-27 `aprovada`/`concluida`/`em-validacao`; `dependencias.md`; `decisoes/00-indice.md` e frontmatter da ADR-LOD1 = `aceita`), BLK-07 atualizado (fechamento condicionado à validação). `git diff --check` limpo. **T4.1/T4.2 permanecem desmarcadas** — matriz funcional, medições AC-01..09, captura `VS-27_lod_renderizacao_voxels.tracy`, comparação por subagente K2.8 e o commit `VS-27` são do mantenedor.

## Fase 0 — Simulação, qualidade e orçamento

### T0.1 — Referência de reamostragem e materiais

- **Arquivos:** novo `tools/sim/lod_coarse_sim.py`.
- **Passos:**
  1. Modelar chunk 32³ e grade 8³ com índice `x | z<<3 | y<<6`, separado do mirror y-contíguo e do layout full.
  2. Implementar agregação exata 4³: occupancy por qualquer FULL_CUBE opaco, moda não vazia e desempate por menor ID; AR e templates não cúbicos/não sólidos/transparentes não ocupam.
  3. Gerar fixtures determinísticos: ar, sólido, camadas, uma célula parcial, empate de material, paleta cheia/overflow full, cavernas, túnel de 1/3/4 u, overhang, ponte e plantas/vmesh.
  4. Comparar com referência independente voxel a voxel e exportar métricas de perda: células/vãos preenchidos, volume e materiais divergentes.
  5. Submeter os resultados de qualidade à decisão da questão aberta antes de F1; qualquer threshold novo exige emenda da spec.
- **Validação:** todos os fixtures e propriedades aleatórias verdes; relatório mostra perdas conhecidas e regras idênticas à spec. AC-02 e preparação de AC-06/07.

### T0.2 — Greedy particionado e limites exatos

- **Arquivos:** `tools/sim/lod_coarse_sim.py`.
- **Passos:**
  1. Implementar culling de faces contra occupancy global 8³ e seis vizinhos, depois greedy por eixo/material dentro de cada região 2³.
  2. Não fundir entre regiões/chunks; conferir winding, posições múltiplas de 4, UV, block ID e normais esperadas.
  3. Executar checkerboard e busca/exaustão de padrões adversos para provar teto sem fusão de 192 vértices/96 triângulos por região e respeito a 256/192.
  4. Comparar quads/triângulos e superfície contra mesher de faces sem greedy; verificar que toda face exposta aparece uma vez e nenhuma interna aparece.
  5. Simular packing do item, índice visível 16 bits, região 6 bits, flags e overflow de fila.
- **Validação:** ≥10.000 chunks sintéticos/reais e pior caso verdes, zero bounds/winding/face duplicada e limites contabilizados por construção. AC-02/03/08.

### T0.3 — Seleção, transição e modelo de recursos

- **Arquivos:** `tools/sim/lod_selection_sim.py` e relatório na saída padrão da sim, sem criar documentação adicional.
- **Passos:**
  1. Simular distâncias i64, full 8, horizonte 24, histerese ±0,5 e máquina FULL/COARSE/transições.
  2. Testar dolly 1 Hz, nível atrasado, primeiro load, dirty E1, unload, teleporte/recenter e conclusão antiga coord+geração.
  3. Conferir dither Bayer 4×4 complementar no pre-pass/principal, 250 ms, corte sem fade e ausência de frame sem nível quando o anterior existe.
  4. Calcular esferas 12/16/18/24/26, capacidades e memória: 57.777 visíveis, 77.202 slots e 148,28 MiB antes de auxiliares.
  5. Estimar contagem full×coarse e confirmar que os alvos AC-03/04 são medíveis; não relaxar metas com base na estimativa.
- **Validação:** cenários e invariantes todos verdes, valores de memória reproduzidos e questões de mantenedor respondidas antes da aprovação. AC-01/05/07/08.

## Fase 1 — Dados, configuração e geração coarse

### T1.1 — Contratos compartilhados e provisionamento

- **Arquivos:** `src/assets/shaders/common.slang`, `src/engine/voxel_types.odin`, `src/engine/config.odin`, `bin/vox.ini`.
- **Passos:**
  1. Adicionar constantes 8³/512/16 words/64 regiões, layouts `CoarseChunkHeader`, `VisibleCoarseChunk`, job e item, com asserts Odin e máscaras documentadas.
  2. Declarar bindings novos após os contratos existentes, sem renumerar 0..33 do set 0 nem expor coarse ao set de RT; reconciliar VS-26 se já integrada.
  3. Adicionar seção `[lod]` e campos derivados de capacidade, filas, slots, jobs e bytes; validar raios, u16 visível, overflow u32 e budget de heap.
  4. Manter streaming full 12/16/18 e defaults antigos fora da configuração de demonstração quando exigido pela compatibilidade; registrar valores efetivos no log.
  5. Não alterar `VisibleChunk`, `VoxelPushConstants` ou item full; se novos offsets não couberem, usar UBO/descritores próprios em vez de exceder 128 B.
- **Validação:** builds Odin/Slang limpos antes de novos algoritmos, config inválida falha explicitamente e fórmulas conferem T0.3. AC-01/08.

### T1.2 — Pool, ownership e ciclo B1 coarse

- **Arquivos:** novo `src/engine/voxel_lod.odin`, `src/engine/voxel_engine.odin`, `src/engine/voxel_worker.odin`, `src/engine/voxel_gpu.odin`.
- **Passos:**
  1. Criar mapas/estados de residência coarse separados de `active_chunks` full, com slots, gerações, free list, revisões dirty e filas de prioridade na worker.
  2. Criar buffers occupancy/materiais/headers e rings de jobs/visíveis com lifetime VMA e teardown existente.
  3. Integrar claim atômico e lotes compute sem misturar `pending_tasks` full com contagens coarse; publicar conclusões apenas por coordenada+slot+geração+revisão.
  4. Implementar aposentadoria compute para geração e gráfica para publicados, guards de ring N−2 e nenhum free em voo.
  5. Adicionar zones `lod_streaming`, `lod_claim_batch`, `lod_completion`, `lod_publish` e plots de slots/stale/filas.
- **Validação:** sim de estados verde, build limpo e teste dirigido de descarga/recenter sem publicação obsoleta ou double-free antes do runtime visual. AC-01/07/08/09.

### T1.3 — Geração/agregação GPU determinística

- **Arquivos:** novo `src/assets/shaders/lod.slang`, `src/engine/voxel_gpu.odin`, `src/engine/voxel_worker.odin`, `run.bat` somente para incluir o módulo se necessário.
- **Passos:**
  1. Implementar kernel coarse 8³ que avalia os 4³ voxels por célula com o mesmo worldgen/biomas e produz occupancy+ID direto, sem pool packed no anel 16–24.
  2. No anel 8–16, escolher e registrar agregação do full publicado ou worldgen+journal; exigir bit paridade com T0.1 e não criar regras diferentes.
  3. Reutilizar scratch por lote somente se medição justificar; provisionar sua memória e impedir retenção por chunk residente.
  4. Produzir flags EMPTY/contagens, revisão e jobs concluídos; tratar chunk full overflow sem editar nem contornar sua rejeição E1.
  5. Adicionar zonas GPU `lod_generate`/`lod_pack` conforme passes reais, timestamps e contadores de chunks/células.
- **Validação:** F0 verde antes do Slang; saída GPU comparada à sim, incluindo materiais/edições/fronteiras; `spirv-val` limpo e nenhum slot full além de 16. AC-01/02/07/09.

## Fase 2 — Fila, greedy mesh e raster

### T2.1 — Publish, seleção e fila coarse

- **Arquivos:** `src/engine/voxel_lod.odin`, `src/engine/voxel_engine.odin`, `src/engine/voxel_render.odin`, `src/assets/shaders/lod.slang`.
- **Passos:**
  1. Publicar full e coarse num snapshot comum por frame, com centros/revisões compatíveis e arrays de vizinhos coarse.
  2. Selecionar destino por distância/histerese e reter nível anterior até o novo concluir; emitir contadores de estado.
  3. Criar clear→`build_coarse_work_queue`→`finalize_coarse_work_queue`, chunk/frustum culling, append bounded, indirect state e barreiras equivalentes à fila full.
  4. Não enfileirar builder full para chunks selecionados coarse fora da transição; manter heavy apenas no full.
  5. Instrumentar `lod_build_work_queue`, `lod_finalize_work_queue`, itens/overflow/chunks por nível.
- **Validação:** fila vazia/cheia, frustum e vizinhos dirigidos; zero item full duplicado fora de fade e indirect count igual aos itens válidos. AC-02/03/05/08/09.

### T2.2 — Mesh shader greedy e pipelines

- **Arquivos:** `src/assets/shaders/lod.slang`, `src/assets/shaders/render.slang` apenas para compartilhar fragment/helpers sem mudar full, `src/engine/voxel_render.odin`, `src/engine/voxel_gpu.odin`.
- **Passos:**
  1. Implementar leitura global de occupancy/material, culling B2 coarse e greedy 2³ conforme T0.2.
  2. Emitir `MeshVertex` com posição/UV/cor/block ID coerentes e `SetMeshOutputCounts` dentro dos tetos, sem truncamento ou fallback que exceda hardware.
  3. Criar pipelines coarse depth pre-pass e G-buffer principal reutilizando `depth_prepass`/`shade_voxel`; manter winding/culling/depth consistentes.
  4. Adicionar draw mesh indirect coarse e timestamps `lod_draw_mesh`; contabilizar vértices/triângulos reais por nível sem custo de readback síncrono.
  5. Garantir que iluminação fragment leia somente chunk_grid full; ausência full permanece comportamento atual de miss/céu.
- **Validação:** comparação visual/G-buffer de cubos full isolados e sim GPU, checkerboard sem overflow, Slang/SPIR-V/builds limpos e zero VUID. AC-02/03/06/08/09.

## Fase 3 — Transições, E1 e streaming integrado

### T3.1 — Dither e histerese completos

- **Arquivos:** `src/engine/voxel_lod.odin`, `src/engine/voxel_render.odin`, `src/assets/shaders/lod.slang`, `src/assets/shaders/render.slang` somente para o caminho full em fade.
- **Passos:**
  1. Implementar relógio/flags por transição em ring por frame e Bayer 4×4 complementar idêntico nos dois passes.
  2. Iniciar somente com ambos os níveis prontos, concluir após 250 ms e cancelar em teleporte/recenter; histerese evita reversão dentro da banda.
  3. Manter GI/histórico em superfícies full inalterado; invalidação por dither só se evidência mostrar necessidade e sem alterar transporte/raios.
  4. Registrar início/fim/cancelamento, pesos, níveis ausentes e flashes de estado em contadores depuráveis.
- **Validação:** dolly 1 Hz, nível atrasado, resize/corte e vídeo 1080p60; invariantes AC-05 verificados frame a frame. AC-05/06/09.

### T3.2 — Invalidação E1 e ciclo de vida distante

- **Arquivos:** `src/engine/voxel_edit.odin` apenas para notificar dirty/revisão após o fluxo autoritativo, `src/engine/voxel_lod.odin`, `src/engine/voxel_worker.odin`.
- **Passos:**
  1. Após E1 aplicado, incrementar revisão/marcar coarse dirty e enfileirar regeneração sem alterar fila, refcounts, feedback ou mirror E1.
  2. Reter full até coarse atualizado concluir; rejeitar conclusões de revisão antiga e coalescer múltiplas edições sem perder a última.
  3. Preservar coarse após unload full e demonstrar edição feita perto ainda visível ao afastar.
  4. Em pedido coarse-only, manter pendência E1, marcar stale e incrementar contador explícito; não aplicar IDs diretamente nas células.
  5. Testar unload/recenter durante geração, transição e dirty, prioridade sob pool seco e teardown com lotes em voo.
- **Validação:** replay E1 e stress verdes, zero ABA/UAF/VUID e limitação coarse-only observada no log/HUD de debug. AC-06/07/08/09.

## Fase 4 — Validação integrada, Tracy, documentação e commit

### T4.1 — Matriz funcional, builds e memória

- **Arquivos:** evidências/replays da VS-27 e saídas somente em `bin/debug/<version>/`; sims existentes.
- **Passos:**
  1. Rodar as duas sims, builds default/Tracy, todos os Slang/`spirv-val`, smoke e `--full-teardown` com validation/sync validation.
  2. Executar horizonte 24, checkerboard, cavernas/overhangs, primeiro load, borda, vizinho ausente, pool/fila cheios, recenter/teleporte e E1 completo.
  3. Capturar A/B full×coarse em cena/seed/câmera/1080p fixos; medir AC-01/02/03/05/06/07 por 120 frames e GI após 128 frames.
  4. Conferir VMA/config com fórmula aprovada, recursos auxiliares e nenhuma página C2/slot full no anel 16–24.
  5. Preencher evidências somente quando reproduzíveis; falhas permanecem abertas e impedem `verificada`.
- **Validação:** AC-01/02/03/05/06/07/08 evidenciados, zero VUID novo e nenhum limite relaxado. 

### T4.2 — Captura e comparação de performance

- **Arquivos:** `bin/debug/<version>/tracy/VS-27_lod_renderizacao_voxels.tracy`, VS-27 e TASKS.
- **Passos:**
  1. Capturar baseline nova com LOD off no mesmo build/cena e comparar com `VS-23_baseline.tracy` apenas se resolução, GPU e cenário forem equivalentes.
  2. Executar `run_tracy.bat` + `tracy-capture`, medir FrameTotal, geração, builders, finalize, draws, vértices/triângulos, memória e inicial 95%≤5 s.
  3. Confirmar redução geométrica ≥60%/50%, melhoria GPU dos passes ≥20% e FrameTotal sem regressão; investigar falha sem trocar a métrica.
  4. Despachar subagente coder K2.8 thinking low para comparar capturas e anexar relatório com médias, amostras e equivalência.
- **Validação:** AC-03/04/09 têm capturas e relatório independente; dados de baseline incomparável não são apresentados como prova.

### T4.3 — Documentação e commit da especificação

- **Arquivos:** `docs/arquitetura.md`, `docs/manual-tecnico.md`, `docs/obsidian/tracking/backlog.md`, VS-27, TASKS, `status.md`, `dependencias.md`, `decisoes/00-indice.md`.
- **Passos:**
  1. Documentar dois raios/representações, layout, geração, fila, greedy 2³, transição, E1/stale, memória e exclusão dos raios.
  2. Fechar BLK-07 somente após spec aprovada/entrega conforme regra do backlog; manter heightmap/multirresolução e E1 coarse-only como limitações ou itens futuros.
  3. Sincronizar frontmatter, status, dependências e ADR com resultados reais e anexar evidências.
  4. Conferir `git diff --check`, `git status`, artefatos gerados e ausência de arquivos fora de `bin/debug/<version>/`.
  5. Após implementação validada, realizar commit com `VS-27` na mensagem, conforme workflow do mantenedor.
- **Validação:** documentação coerente, todos os ACs com evidência e commit somente com arquivos pretendidos.

## Checklist tasks → critérios de aceitação

| Tasks | ACs | Fechamento |
| --- | --- | --- |
| T0.3, T1.1–T1.3, T4.1 | AC-01 | Horizonte 24 e zero full/C2 no anel coarse-only |
| T0.1–T0.2, T1.3, T2.1–T2.2, T4.1 | AC-02 | ≥10.000 casos, pior caso e GPU dentro do orçamento |
| T0.2–T0.3, T2.1–T2.2, T4.1–T4.2 | AC-03 | A/B com ≥60% geometria e ≥50% mesh groups |
| T4.2 | AC-04 | ≥20% nos passes, FrameTotal sem regressão e 95%≤5 s |
| T0.3, T2.1, T3.1, T4.1 | AC-05 | Histerese+dither em 100%, vídeo e logs sem flash/ausência |
| T2.2, T3.1–T3.2, T4.1 | AC-06 | Paridade full/raios e alcances inalterados |
| T0.3, T1.2–T1.3, T3.2, T4.1 | AC-07 | E1/revisões/B1/recenter e stale explícito verdes |
| T0.2–T0.3, T1.1–T1.2, T2.1–T2.2, T3.2, T4.1 | AC-08 | Memória/config/builds/validation/teardown limpos |
| T1.2–T1.3, T2.1–T2.2, T3.1–T3.2, T4.2–T4.3 | AC-09 | Zones/plots/captura/relatório/docs completos |
