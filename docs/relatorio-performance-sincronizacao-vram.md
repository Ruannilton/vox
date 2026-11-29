# Relatório de Performance — Sincronização, GPU e Memória (RAM/VRAM)

- **Data:** 2026-11-29
- **Trace analisado:** `my_trace.tracy` (1.116 frames, 22,36 s, 26.652 zones GPU, 58 plots incluindo RAM/VRAM da VS-28)
- **Configuração ativa (`bin/vox.ini`):** `vision=16`, `generation=22`, `unload=24`, `simulation=3`, `chunks_per_batch=32`, `batches_in_flight=1`, `frames_in_flight=2`, `max_jobs_per_frame=32`, `radius_full=8`, `radius_coarse=24`, `radius_coarse_unload=26`

---

## 1. Resumo de Frame Pacing

| Janela / Fase | Frames | Mediana | Média | P95 | P99 | Máx | >16,67 ms | >33,33 ms |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Global** | 1.116 | **18,53 ms** | **20,03 ms** | 37,15 ms | 44,57 ms | **67,69 ms** | 56,2% | 12,2% |
| `warmup_streaming` (0–5 s) | 463 | 10,64 ms | 10,80 ms | 19,64 ms | 23,95 ms | 42,58 ms | 13,2% | 0,2% |
| `look_around` (5–10 s) | 245 | 19,91 ms | 20,46 ms | 33,08 ms | 36,49 ms | 40,38 ms | 71,4% | 4,9% |
| `walk_sprint` (10–16,5 s) | 221 | 28,75 ms | 29,34 ms | 39,50 ms | 49,21 ms | 54,17 ms | 96,8% | 25,8% |
| `block_edits` (16,5–22 s) | 177 | 31,15 ms | 31,24 ms | 41,96 ms | 57,87 ms | **67,69 ms** | 94,4% | 35,0% |
| `distant_teleport` (22 s+) | 10 | 32,45 ms | 32,81 ms | 34,27 ms | 34,43 ms | 34,47 ms | 100,0% | 40,0% |

O frame começa em ~10 ms e degrada progressivamente para **~31 ms (~32 FPS)** com picos de **50–68 ms** (`CV = 54,2%`).

---

## 2. Diagnóstico de Memória (RAM e VRAM) — Achado Crítico

| Métrica (Tracy Plot) | Valor Medido | Leitura |
| :--- | ---: | :--- |
| `RAM/odin_heap` (`RAM/odin_alloc_count`) | **41,0 MB** p50 / **47,0 MB** max (404 allocs) | **Saudável.** Não há leak nem pressão no heap Odin. |
| `RAM/process_private` | **7,93 GB** p50 / **7,95 GB** max | **Anômalo** (~7,9 GB acima do heap Odin). |
| `RAM/process_working_set` | **4,84 GB** p50 / **4,92 GB** max | Pressão pesada de memória de processo. |
| `VRAM/vma_allocations` (`vma_blocks`) | **7,35 GB** (56 allocs) / **7,44 GB** (15 blocos) | Alocação estática gigante no startup. |
| `VRAM/device_local_used` vs `device_local_budget` | **7,39 GB** vs **3,20 GB** | **2,31× acima do orçamento real da GPU (+4,19 GB de spill).** |

### Origem exata dos 7,35 GB de VRAM (e por que a validação não bloqueou)

Com o `vox.ini` atual (`vision=16`, `generation=22`, **`unload=24`** → **60.666 slots FULL**; `radius_coarse_unload=26` → **77.202 slots COARSE**):

| Buffer (`src/engine/voxel_gpu.odin`) | Custo por slot | Tamanho total (`unload=24`) |
| :--- | ---: | ---: |
| `vram/light_pool` (L377–381) | 64,0 KiB | **3.791,6 MiB (3,98 GB — 54% da VRAM)** |
| `vram/material_plane_pool` (L223–227) | 32,0 KiB | **1.895,8 MiB (1,99 GB)** |
| `vram/occupancy_pool` (L218–222) | 12,4 KiB | **733,6 MiB (0,77 GB)** |
| `vram/work_queue` (2 frames × `vision=16`) | — | 133,4 MiB |
| `vram/special_voxel_records` (L233–239) | 2,0 KiB | 118,5 MiB |
| `vram/coarse_pools` (`coarse_unload=26`) | **1,08 KiB** | **81,3 MiB** *(102× menor por slot que FULL)* |
| `vram/chunk_headers` + `coarse_work_queue` + demais | ~0,5 KiB | ~60 MiB |

**Dois bugs em `src/engine/config.odin` permitiram esse estouro silencioso:**

1. **`config_validate_machine` (`src/engine/config.odin:110-116`):** soma `budgets[heap_index].budget` para cada `memoryType` que possui `.DEVICE_LOCAL` em vez de deduplicar por `heapIndex`. Como o driver expõe 2–3 memory types apontando para o mesmo heap 0, o budget aparente fica **2–3× inflado**.
2. **`config_device_bytes_required` (`src/engine/config.odin:156-200`):** **omite totalmente `vram/light_pool`** (3,98 GB — mais da metade do consumo real).

**Efeito direto:** os >4,1 GB que não cabem na VRAM física são paginados pelo WDDM na RAM do sistema (explicando os **7,95 GB de `RAM/process_private`**), e cada acesso aleatório de `mesh_prepass`, `mesh_draw`, `light_propagate` e `rt_trace` sobre pools residentes fora da VRAM sofre penalidade de barramento PCIe.

---

## 3. Gargalos de Performance (Ranqueados por Impacto Real)

### Gargalo #1 — GPU Graphics (`wait_timeline` = 61,9% da main; ~25–35 ms/frame em regime)

- `wait_timeline`: **14.582 ms** totais (`p50 = 11,8 ms`, `p90 = 27,8 ms`, `p99 = 36,2 ms`, `max = 50,5 ms`).
- `gfx_wait_compute_pending` foi **0 em 100% dos frames** (a fila graphics nunca espera compute novo).
- Breakdown real dos passes GPU nos **1.096 frames** (início `<5 s` vs regime `>15 s`):

| Pass GPU | Média global | Em regime (>15 s) | P90 | P99 | Máx |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `mesh_prepass` (`depth_prepass`) | 5,68 ms | **10,09 ms** | 10,66 ms | 12,60 ms | 15,52 ms |
| `mesh_draw` (`draw_mesh`) | 5,66 ms | **9,97 ms** | 10,49 ms | 12,44 ms | 14,23 ms |
| `light_relight` (`propagate` + `seed`) | 3,15 ms | **3,59 ms** | **7,60 ms** | **13,33 ms** | **28,64 ms** |
| `build_work_queue` | 1,83 ms | **3,18 ms** | 3,42 ms | 4,16 ms | 4,58 ms |
| `rt_trace` | 2,41 ms | 1,90 ms | 3,57 ms | 4,20 ms | 4,52 ms |
| `composite` + `rt_denoise` + `rt_accumulate` | 0,95 ms | 0,84 ms | — | — | — |
| `lod_draw_mesh` / `coarse_mesh_prepass` | **0,001 ms** | *(cnt = 9 e 7)* | — | — | — |

**Três pontos críticos revelados pelos dados GPU:**

1. **`mesh_prepass` + `mesh_draw` consomem ~20 ms/frame juntos** em regime (além de `3,18 ms` em `build_work_queue`), agravados pelo spill de 4,19 GB de VRAM.
2. **`light_propagate` chega a 28,09 ms** (`light_relight` P99 = `13,33 ms`, max `28,64 ms`) **mesmo com apenas 27 jobs por frame** — reflexo direto dos 15 passes seriais com barreiras lendo/escrevendo em um `light_pool` de 3,98 GB sob spill de VRAM.
3. **O LOD coarse praticamente não está substituindo o raster FULL:** `lod_draw_mesh` só registrou tempo em **9 de 1.096 frames**. Como `coarse_lod_claim_and_submit` usa `pop()` (LIFO), ele gera primeiro os chunks do raio externo (`r=24`), deixando o anel `8..16` sem coarse pronto (`coarse_pending_tasks = 54.482`, `coarse_oldest_task_ms = 22,3 s`). Sem coarse pronto no anel `8..16`, `visible_chunks` FULL cresce até **7.001 chunks** em vez de ficar limitado a `radius_full=8` (~2.109 chunks).

### Gargalo #2 — Contenção em `frame_mutex` por `publish_world` (16,4% da main; causa dos picos de 50–68 ms)

- Na worker, `publish_world` (`src/engine/voxel_worker.odin:269`) segura `frame_mutex` por **`16,11 ms` avg / `51,50 ms` max** (**6,91 s** totais):
  - `publish_coarse` (`src/engine/voxel_lod.odin:667`): **`10,48 ms` avg / `27,87 ms` max** (`4,50 s` totais) — varre todo `coarse_lod.records` com 6 lookups de hash map por chunk.
  - `publish_full` (`src/engine/voxel_worker.odin:273`): **`4,10 ms` avg / `16,93 ms` max** (`1,76 s` totais).
  - `publish_light`: apenas `0,29 ms` avg.
- Na main, esse bloqueio soma **3,66 s (16,4% do tempo total de frame)** em 3 pontos:
  - `engine_update` (`voxel_engine_request_frame` travado em `frame_mutex`): `2.203 ms`, **`max = 40,78 ms`**.
  - `wait_published_lock`: `915 ms`, **`max = 28,65 ms`**.
  - `wait_published_cond`: `544 ms`, **`max = 32,95 ms`** (mesmo com timeout de 2 ms, a re-aquisição do mutex trava atrás de `publish_world`).
- Nos **10 piores frames** (45,8–67,7 ms), **6** são a soma direta `wait_timeline + stall de frame_mutex` (ex.: Frame #983 = `29,30 ms wait_timeline + 32,95 ms wait_published_cond = 67,69 ms`).
- **Amplificador:** como `max_jobs_per_frame=32` só drena 1 dirty por publish, `light_jobs_pending` fica em **5.648–14.171**, mantendo `len(ve.light_dirty) > 0` sempre verdadeiro e disparando `publish_world` (16–51 ms) em **toda iteração da worker**.

### Gargalo #3 — Worker Thread CPU-bound (GPU compute está ociosa)

- `wait_compute_timeline_delta = 0` (595/595) e `wait_coarse_timeline_delta = 0` (428/428) — a GPU compute termina lotes em **~1,55 ms** (`generate 0,78 ms + pack 0,77 ms`) e `lod_generate` em **0,47 ms**, ficando ociosa enquanto a CPU da worker consome **~38 ms por ciclo**:
  - `publish_world`: `16,11 ms` avg (`6,91 s`)
  - `claim_batch` (scan linear `O(32 × 45.000)` em `src/engine/voxel_worker.odin:64`): **`9,72 ms` avg / `23,80 ms` max (`5,80 s`)**
  - `streaming_slice`: `5,39 ms` avg (`4,23 s`)
  - `lod_streaming`: `4,03 ms` avg (`1,73 s`)
  - `coarse_lod_report` (zone `lod_publish` L182 — varrendo 54k tasks para telemetria): `2,70 ms` avg (`1,16 s`)
  - `mirror_service`: `1,41 ms` avg (`1,10 s`)
- Além disso, `worker_publish_skipped_gfx_behind = 1` em **45% (355/785)** das iterações, retornando antes de chamar `coarse_lod_worker_service`.

### Gargalo #4 — `events_drain` síncrono na main (5,2% da main)

- `events_drain` / `drain` (`src/engine/events.odin:227`): **`1.223 ms` totais**, `avg = 1,10 ms`, **`max = 19,19 ms`** devido à escrita/flush síncrono por evento na thread principal.

### O que NÃO é gargalo neste cenário

- **Heap Odin (`RAM/odin_heap`):** 41–47 MB, estável.
- **Física / Mirror / E1:** `physics_raycast` = `96 ms` (0,41% da main, com apenas 1 pico isolado de `13,19 ms`), `physics_tick` = irrelevante na Thread 2, `edit_flush` = desprezível, `apply_edits` GPU = `0,023 ms`.

---

## 4. Plano de Correção Proposto

### Etapa 1 — Estancar o Estouro de VRAM (Maior retorno imediato em FPS, RAM privada e `light_propagate`)

1. **Corrigir `config_validate_machine` (`src/engine/config.odin:110-116`):** deduplicar `heapIndex` antes de somar `budgets[heap_index].budget` (ex.: bitmask de heaps já contados).
2. **Corrigir `config_device_bytes_required` (`src/engine/config.odin:156-200`):** incluir `vram/light_pool` (`resident_slots × 64 KiB`), buffers de RT/G-buffer e demais pools device-local para o cálculo refletir os `7,39 GB` reais.
3. **Desacoplar o raio de slots FULL do horizonte COARSE (redução estrutural de VRAM):**
   - Hoje `radius_full=8` (apenas ~2.215 slots FULL), mas `vox.ini` exige `vision=16, generation=22, unload=24` (**60.666 slots FULL = 6,85 GiB**).
   - **Curto prazo (imediato):** ajustar `vox.ini` / `vox_profiling.ini` para caber com folga dentro dos **3,20 GB** de budget (ex.: `vision=10..12`, `generation=11..13`, `unload=12..14` → ~7.500–12.000 slots FULL = **0,8–1,3 GiB**, mantendo `radius_coarse=24` que custa apenas **81 MiB**).
   - **Estrutural (se quiser `vision` maior com `radius_full=8`):** permitir que `radius_coarse` cubra além de `streaming.unload` (alocando slots FULL apenas até `radius_full + histerese`, e não alocando `light_pool` de 64 KiB para chunks que só serão renderizados em coarse).
   - **Avaliação secundária de `light_pool`:** verificar se `light_pool` precisa de `u16`/voxel (64 KiB/chunk) para todos os slots até `unload` ou apenas para os slots dentro do grid de luz ativo / raio de sombra (`shadow_distance`), ou compactação para 1 byte/voxel se os canais couberem.

### Etapa 2 — Zerar Stalls da Main Thread (`frame_mutex` + `events_drain`)

1. **Snapshot imutável com lease no publish (sem `frame_mutex` atravessando o render):**
   - Substituir o lock mantido de `voxel_engine_wait_published` até `vkQueueSubmit2` por slots de descritor de snapshot com lease atômico e `voxel_engine_request_frame` lock-free (elimina os picos de **28–41 ms** em `engine_update`, `wait_published_lock` e `wait_published_cond`).
   - Remover o `cond_wait_with_timeout` bloqueante no caminho normal (renderizar o último snapshot válido e apenas sinalizar `publish_bump`).
2. **Desacoplar `light_dirty` do rebuild de visíveis (`publish_full` / `publish_coarse`):**
   - `len(ve.light_dirty) > 0` não deve forçar reconstrução de `visible_chunks` nem `coarse_visible_chunks` quando câmera/revisão/transições não mudaram — apenas preencher o ring de `light_jobs` (`0,29 ms` em vez de `16–51 ms`).
3. **Bufferizar `events_drain` (`src/engine/events.odin`):**
   - Eliminar flush síncrono por evento na main (escrever em buffer em memória com flush periódico/no shutdown) — remove **5,2% da main** e picos de **19 ms**.

### Etapa 3 — Destravar a Worker Thread e Ativar o Ganho Real do LOD Coarse

1. **Corrigir LIFO (`pop`) do coarse (`src/engine/voxel_lod.odin:394`):**
   - Consumir `coarse_lod.pending_tasks` por **menor distância primeiro (FIFO / buckets)** para que o anel `8..16` fique pronto rapidamente e retire chunks do pipeline FULL (`visible_chunks` cai de ~7.000 para ~2.100, derrubando `mesh_prepass`, `mesh_draw` e `build_work_queue` em ~3×).
2. **Não abortar `coarse_lod_worker_service` quando graphics está atrás:**
   - Remover o `return` antecipado em `src/engine/voxel_worker.odin:244-250` para que pular o publish não pule também o serviço de LOD coarse (hoje pulado em 45% das iterações).
3. **Eliminar gargalos CPU `O(N)` da worker:**
   - `claim_batch` (`9,72 ms/lote`): substituir a varredura linear de 45k tarefas por buckets de distância ou min-heap.
   - `publish_coarse` (`10,48 ms`) e `publish_full` (`4,10 ms`): manter lista/cache incremental de chunks visíveis + vizinhos (evitar varrer 60k entradas e fazer 6 lookups de hash map por chunk a cada publish).
   - `coarse_lod_report` (`2,70 ms`) e `oldest_task_ms` em `claim_batch`: manter contador incremental de `cached` e consultar apenas a cabeça/amostra da fila (em vez de varrer 50k elementos para telemetria).

### Etapa 4 — Otimização GPU pós-VRAM (validar em nova captura após Etapas 1–3)

Somente **depois** de eliminar o spill de 4,19 GB de VRAM e fazer o LOD coarse assumir o anel externo, rodar uma nova captura Tracy para medir o custo real em VRAM residente de:

- `mesh_prepass` vs `mesh_draw` (avaliar se o prepass continua se pagando ou se o culling/overdraw permite simplificá-lo);
- `light_propagate` (verificar se os picos de 28 ms desaparecem sem spill de `light_pool` ou se os 15 passes precisam de otimização/redução de barreiras);
- `rt_trace` (`2,4 ms`).

### Etapa 5 — Baixa prioridade (apenas após Etapas 1–4)

- Leitura única de snapshot de física por frame na main + lock único por raycast no mirror (elimina o pico raro de `13 ms` em `physics_raycast` sem reescrever o solver).
- MPSC completo da física, RCU no mirror e cota próxima/distante de relight ficam para quando houver múltiplos corpos/NPCs ou `max_jobs_per_frame` mais alto.
