---
id: ADR-MB1
titulo: Arquitetura geral de multiblocos e estruturas via Stamp Buffer e framework Pub/Sub em CPU
tipo: decisao
status: aceita
specs_afetadas: [VS-18, VS-22, VS-27, VS-31, VS-33, VS-34]
ultima_atualizacao: 2026-12-03
---

# ADR-MB1 — Arquitetura geral de multiblocos e estruturas via Stamp Buffer e framework Pub/Sub em CPU

## Contexto

Com a consolidação do pipeline de mundo na worker thread (`VS-18`), biomas procedurais data-driven (`VS-22`), LOD coarse `8³` até o horizonte `r = 24` (`VS-27`), iluminação unificada por emissores (`VS-31`) e pacotes modulares `.vmod`/`.vpack` (`VS-33`), a Vox Engine precisa suportar **estruturas e multiblocos** (monólitos estáticos, ruínas, árvores vivas, mecanismos e labirintos procedurais mutáveis) respeitando seis restrições fundamentais da arquitetura atual:

1. **Chunks puros e GPU-driven**: os buffers `32³` (VRAM + Mirror CPU `C2`) e coarse `8³` armazenam apenas `block_id`s puros; o pipeline de renderização e o `pack_chunk` não devem carregar metadados lógicos por voxel na GPU.
2. **Estruturas estáticas e procedurais em Odin**: algoritmos complexos (L-systems, grafos de labirinto, WFC) precisam rodar em CPU/Odin sem exigir código Slang dedicado por estrutura, enquanto estruturas estáticas precisam ser distribuíveis dentro de `.vmod`/`.vpack`.
3. **Zero sobrecarga no journal `E1` no worldgen e zero *pop-in* no Coarse LOD**: aplicar estruturas grandes via `E1` após a ativação dos chunks saturaria o ring de edições, deixaria estruturas ausentes no anel `coarse LOD` (`r = 14..24`) e faria chunks acima do terreno (ex.: copas de árvores ou topos de monólitos) serem classificados como `CHUNK_FLAG_EMPTY` (`VS-10`) no `pack_chunk`.
4. **Ciclo de vida multi-chunk assíncrono**: uma estrutura que cruza fronteiras de chunks pode ter apenas parte de seus chunks ativa no streaming (`active_chunk_count >= 1`). Scripts da estrutura devem continuar ativos e mutações direcionadas a chunks ainda inativos não podem ser perdidas.
5. **Paridade de altura da âncora**: a worker thread precisa conhecer exatamente `(height, biome_index)` em `(anchor_x, anchor_z)` antes do lote GPU tanto no streaming full quanto no coarse LOD.
6. **Custo zero para estruturas estáticas**: estruturas sem lógica dinâmica (`event_mask == 0`) não devem gerar custo de despacho nem alocar estado de eventos em runtime.

## Requisitos relacionados

- `REQ-MB-01`..`REQ-MB-10` da [[VS-34-sistema-multiblocos-estruturas|VS-34]].
- Specs afetadas: `VS-18` (worker e `StampChunkJob`), `VS-22` (paridade de `worldgen_column` e vínculo de estruturas em biomas), `VS-27` (`CoarseStampJob` no `lod.slang`), `VS-31` (emissão automática de luz herdada via `pack_chunk`), `VS-33` (`VPCK_VERSION :: 2` e `VmodEntryKind.STRUCTURE_JSON`), e `VS-34` (framework completo).

## Opções

### Opção A — Avaliar estruturas diretamente em `worldgen.slang` (shaders por estrutura)

Implementar os geradores de estruturas dentro dos compute shaders `worldgen.slang` e `lod.slang`.

- **Vantagens:** avaliação paralela na GPU sem transferência CPU→GPU por lote.
- **Desvantagens:** acopla algoritmos procedurais (árvores, grafos, regras de mod) a código Slang; não mantém estado lógico multi-chunk (`MultiblockRegistry`, `AabbI32`, `occupancy_bits`); não suporta scripts de reação a eventos (`ON_VOXEL_BROKEN`, `ON_TICK`) nem composição por `.vmod` sem compilar shaders por estrutura.

### Opção B — Gerar estruturas apenas via journal `E1` após ativação do chunk

Avaliar estruturas na CPU apenas quando cada chunk conclui geração e enfileirar todos os blocos no journal `E1`.

- **Vantagens:** dispensa novos buffers e kernels de carimbo no worldgen.
- **Desvantagens:** gera tráfego massivo no journal `E1` a cada chunk carregado; chunks que contêm apenas a parte aérea de uma estrutura já concluem o `pack_chunk` inicial como `EMPTY` (`VS-10`), obrigando materialização posterior; e estruturas desaparecem no horizonte `coarse LOD` (`r = 14..24`), causando *pop-in* severo na transição Coarse ↔ Full.

### Opção C (Escolhida) — Desacoplamento físico×lógico com Stamp Buffer unificado (Full + Coarse `8³`) e framework Pub/Sub em CPU

Adotar uma arquitetura em quatro pilares integrados ao streaming da worker thread:

1. **Desacoplamento físico × lógico:** os chunks `32³` e coarse `8³` mantêm apenas `block_id`s puros. O `MultiblockRegistry` (`src/engine/voxel_multiblock.odin`) gerencia `MultiblockHeader`s por `MultiblockHandle` geracional, `AabbI32` dinâmico, `occupancy_bits: []u64`, `local_blocks` e busca reversa $O(1)$ `voxel_to_mb: map[[3]i32]MultiblockHandle`.
2. **Stamp Buffer unificado (Full + Coarse `8³`) + `worldgen_cpu.odin`:** portar fielmente `FastNoiseLite` 2D (`f32`/`u32` com `FNL_FRACTAL_NONE`) e `worldgen_column_cpu` para `src/vpack/worldgen_cpu.odin`. A worker thread avalia células determinísticas `16×16` XZ (estruturas estáticas rotacionadas do `.vpack` v2 ou procedurais via `StructureHandler.on_generate`), cacheia `CellBlueprint`s e preenche os buffers host-visible de stamp respeitando exatamente a disciplina de ring dos lotes em voo (`batches_in_flight` e `COARSE_BATCHES_IN_FLIGHT`). Em `voxel.slang`, `stamp_chunk_voxels` roda entre `generate_voxels` e `pack_chunk` (e em lotes `export_only`), gravando em `temporary_dense_chunks` e `mirror_export_ring` sem tocar o `E1`. Em `lod.slang`, `lod_stamp_cells` carimba células opacas `4³→1` após `lod_generate`.
3. **Pub/Sub seletivo em `gameplay_update`:** `StructureHandler` (`on_generate`, `on_event`, `on_unload`) assina eventos via `event_mask` (`ON_SPAWN`, `ON_VOXEL_BROKEN`, `ON_VOXEL_REPLACED`, `ON_TICK`), garantindo custo zero de despacho quando `event_mask == 0`. Edições externas (`ve_request_voxel_edit`) atualizam o estado lógico e publicam eventos drenados em `gameplay_update`, com utilitário opt-in `multiblock_find_disconnected_bfs6`.
4. **Ativação *any-chunk*, `pending_chunk_mutations` e unload `TODO(BLK-22)`:** qualquer chunk ativo que intersecta a estrutura a mantém ativa (`active_chunk_count >= 1`). Mutações em chunks inativos ficam em `pending_chunk_mutations[chunk_coord]` e são aplicadas diretamente no `StampChunkJob` se o chunk gerar depois (ou drenadas para `E1` ao ativar). O unload ocorre quando `active_chunk_count == 0`, limpando `voxel_to_mb`, `CellBlueprint` e mutações órfãs com marcador `TODO(BLK-22)` para futura persistência em disco.

## Decisão

**Aceita a Opção C** (2026-12-03): adotar o desacoplamento físico×lógico com `MultiblockRegistry`, `worldgen_cpu.odin` (`f32`/`u32` paritário ao Slang), Stamp Buffer unificado (`stamp_chunk_voxels` no full e `lod_stamp_cells` no coarse `8³`) sob disciplina estrita de ring, barramento Pub/Sub em `gameplay_update`, ativação *any-chunk*, cache `pending_chunk_mutations` e unload limpo com marcador `TODO(BLK-22)`.

## Consequências

- **Positivas:**
  - Zero código Slang por estrutura: geradores procedurais e lógica dinâmica ficam 100% em Odin sobre `src/vpack/` e `src/engine/`.
  - Zero tráfego no journal `E1` durante o worldgen e herança automática de `pack_chunk`, emissão de luz `VS-31`, bricks heavy, Mirror `C2` e prevenção de falsos `CHUNK_FLAG_EMPTY`.
  - Visibilidade consistente no horizonte `coarse LOD` (`r = 14..24`) sem *pop-in*.
  - Estruturas estáticas sem assinatura de evento possuem sobrecarga nula no `gameplay_update`.
- **Custos / trade-offs:**
  - Necessidade de manter paridade bit-a-bit de altura/bioma entre `src/vpack/worldgen_cpu.odin` e `src/assets/shaders/worldgen.slang` (validada por simulação Python e testes unitários).
  - Extensão do formato binário para `VPCK_VERSION :: 2` (`VPACK_SECTION_COUNT :: 27`), `VmodEntryKind.STRUCTURE_JSON = 8`, `Set 0` com 4 novos bindings SSBO (`46..49`, `DESCRIPTOR_SET_BINDING_COUNT = 50`) e `PushConstants` de `92 B` para `96 B`.
  - Disciplina rigorosa de locks (`multiblock_mutex` / `queue_mutex`) e de anéis de GPU em voo.
- **Trabalho futuro registrado no backlog:**
  - `BLK-45`: Entidades Voxel Dinâmicas com queda livre e rotação 3D (consumindo sub-estruturas desconectadas via `multiblock_find_disconnected_bfs6`).
  - `BLK-46`: Ferramenta visual (GUI) de montagem de estruturas estáticas para `.vmod`.
  - `BLK-22`: Persistência de `MultiblockHeader` e `pending_chunk_mutations` no unload (`TODO(BLK-22)`).

## Histórico

- 2026-12-03 — Decisão registrada e aceita pelo mantenedor junto ao plano da `VS-34`.
