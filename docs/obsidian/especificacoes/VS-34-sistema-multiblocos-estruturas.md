---
id: VS-34
titulo: Sistema geral de multiblocos e estruturas
tipo: especificacao
status_spec: aprovada
status_implementacao: concluida
status_validacao: verificada
depende_de:
  - VS-01
  - VS-03
  - VS-04
  - VS-18
  - VS-20
  - VS-22
  - VS-27
  - VS-31
  - VS-32
  - VS-33
bloqueada_por: []
requisitos:
  - REQ-MB-01
  - REQ-MB-02
  - REQ-MB-03
  - REQ-MB-04
  - REQ-MB-05
  - REQ-MB-06
  - REQ-MB-07
  - REQ-MB-08
  - REQ-MB-09
  - REQ-MB-10
ultima_atualizacao: 2026-12-06
---

# VS-34 — Sistema geral de multiblocos e estruturas

## Objetivo

Implementar o **framework geral de multiblocos e estruturas** da Vox Engine, fornecendo compilação de descritores de estruturas em `.vmod`/`.vpack` (`VPCK` v2), geração estática e procedural unificada na worker thread via **Stamp Buffer** em GPU (Full `32³` em `voxel.slang` e Coarse LOD `8³` até `r = 24` em `lod.slang`, sem tráfego `E1` no worldgen e sem *pop-in*), rastreamento lógico desacoplado (`MultiblockRegistry`), barramento **Pub/Sub** seletivo despachado em `gameplay_update`, ativação *any-chunk* com cache `pending_chunk_mutations` para chunks inativos e unload limpo com marcador `TODO(BLK-22)`.

## Rastreabilidade

- GOAL: [Arquitetura](../../arquitetura.md) e [Manual Técnico](../../manual-tecnico.md).
- Decisão arquitetural: [[ADR-MB1-sistema-multiblocos-estruturas|ADR-MB1]] (Opção C — aceita em 2026-12-03).
- Governança e backlog: [[status|painel de status]], [[dependencias|grafo de dependências]] e [[backlog|Backlog BLK-45 / BLK-46 / BLK-22]].
- Escopo de entrega: framework genérico de estruturas + exemplo estático `mods/core/structures/stone_monolith.json` (`pedra` + `cristal` luminoso) vinculado a `mods/core/biomes/planicies.json` + suíte de testes unitários e E2E multi-chunk.

## Requisitos

- **REQ-MB-01 — Governança Obsidian e Backlog:** registrar `ADR-MB1`, `VS-34`, `VS-34-tasks` e sincronizar `00-indice.md`, `status.md`, `dependencias.md` e `backlog.md` (adicionando `BLK-45` e `BLK-46` e referenciando `VS-34` em `BLK-22`).
- **REQ-MB-02 — Contratos binários e `.vmod`/`.vpack` v2 (`src/vpack/`):** estender `src/vpack/types.odin`, `src/vpack/vmod_format.odin` e `src/vpack/vpack_format.odin` com `StructureDefinition` (64 B), `BiomeStructureEntry` (16 B), `StampChunkJob` (16 B), `CoarseStampJob` (16 B), `BiomeDefinition.packed_structures` no offset 44 (preservando 48 B), `VmodEntryKind.STRUCTURE_JSON = 8`, `VPCK_VERSION :: 2` e `VPACK_SECTION_COUNT :: 27` (7 novas seções de estruturas).
- **REQ-MB-03 — Worldgen CPU paritário (`src/vpack/worldgen_cpu.odin`):** implementar port fiel em `f32`/`u32`/`i32` de `FastNoiseLite` 2D (`OPENSIMPLEX2`, `PERLIN`, `CELLULAR`, mantendo `FNL_FRACTAL_NONE`), `worldgen_column_cpu`, `structure_cell_candidate` determinístico por célula `16×16` XZ e rotação 90° de grades estáticas, validado em 10.000 colunas contra `worldgen.slang`.
- **REQ-MB-04 — Ferramentas CLI e exemplo em `mods/core/`:** atualizar `tools/vox_mod/main.odin`, `tools/vox_pack/resolver.odin` e `tools/vox_pack/builder.odin` para validar, resolver overrides/colisões e empacotar `structures/*.json` (estáticas `layers_y`/esparsa `voxels` e procedurais) e referências em `biomes/*.json`; entregar `mods/core/structures/stone_monolith.json` vinculado a `mods/core/biomes/planicies.json` compilando em `game.vpack` v2.
- **REQ-MB-05 — Stamp Buffer GPU Full e Coarse LOD (`src/assets/shaders/`):** adicionar `StampChunkJob` e `CoarseStampJob` em `gpu_types.slang`, bindings SSBO `46..49` no Set 0 (`DESCRIPTOR_SET_BINDING_COUNT` de `46` para `50`), `PushConstants.stamp_job_count` (92→96 B), `stamp_chunk_voxels` em `voxel.slang` (atualizando `temporary_dense_chunks` e `mirror_export_ring` entre `generate_voxels` e `pack_chunk`, inclusive em `export_only`) e `lod_stamp_cells` em `lod.slang` (carimbando células opacas `4³→1` sem dupla contagem de `occupied_count` e limpando `CHUNK_FLAG_EMPTY`), todos válidos no `spirv-val --target-env vulkan1.4`.
- **REQ-MB-06 — Plumbing Vulkan e disciplina de ring:** criar `stamp_pipeline` (`voxel.spv:stamp_chunk_voxels`) e `coarse_stamp_pipeline` (`lod.spv:lod_stamp_cells`) e alocar os 4 buffers host-visible nos anéis `batches_in_flight` e `COARSE_BATCHES_IN_FLIGHT` em `voxel_types.odin`, `engine_vukan.odin`, `voxel_gpu.odin`, `voxel_gpu_pipelines.odin`, `voxel_assets.odin` e `config.odin`, garantindo zero reescrita com lote GPU em voo e paridade `tracing_vram_alloc`/`tracing_vram_free` (`untracked_frees = 0`).
- **REQ-MB-07 — Framework lógico `MultiblockRegistry` e handlers genéricos (`src/engine/voxel_multiblock.odin`):** implementar `MultiblockRegistry`, `MultiblockHeader` com `MultiblockHandle` geracional, `AabbI32` dinâmico, `occupancy_bits: []u64`, `local_blocks`, lookup reverso $O(1)$ `voxel_to_mb`, `StructureHandler` (`on_generate`, `on_event`, `on_unload`), helpers (`multiblock_spawn`, `multiblock_emit_voxel`, `multiblock_set_voxel`, `multiblock_remove_voxel`, `multiblock_get_voxel`, `multiblock_palette_block`, `multiblock_param`, `multiblock_schedule_tick`) e utilitário opt-in `multiblock_find_disconnected_bfs6` sem alocações por chamada.
- **REQ-MB-08 — Pub/Sub seletivo, ativação *any-chunk* e `pending_chunk_mutations`:** notificar `multiblock_on_external_voxel_edit` em `ve_request_voxel_edit`, enfileirando eventos apenas quando `(header.event_mask & mask) != 0` (custo zero quando `event_mask == 0`); drenar eventos e `ON_TICK` em `gameplay_update`; ativar estruturas quando `active_chunk_count >= 1`; armazenar mutações para chunks inativos em `pending_chunk_mutations[chunk_coord]` (aplicadas no `StampChunkJob` se gerarem depois ou drenadas ao `E1` na ativação); descarregar quando `active_chunk_count == 0` com limpeza de `voxel_to_mb`, `CellBlueprint` e mutações órfãs marcada com `TODO(BLK-22)`.
- **REQ-MB-09 — Concorrência e regras inegociáveis de `AGENTS.md`:** preservar ownership exclusivo de `active_chunks` na worker thread (`VS-18`), ordenação estrita de locks (`multiblock_mutex` nunca adquire `queue_mutex`; stamps full montados após liberar `queue_mutex`), zero comentários no código (exceto máscaras de bit), ordem de declarações, `@(private)`/`@(private="file")` e nomes legíveis sem abreviações.
- **REQ-MB-10 — Instrumentação Tracy e validação integrada:** instrumentar CPU zones (`multiblock_build_stamps`, `multiblock_build_coarse_stamps`, `multiblock_chunk_activate`, `multiblock_gameplay_update`), GPU zones (`stamp_voxels`, `lod_stamp`), plots (`mb_active_instances`, `mb_tracked_voxels`, `mb_pending_chunk_mutations`) e `tracing_multiblock_lock`; validar via `multiblock_sim.py`, `odin test ./src/vpack`, `odin test ./src/engine` (default e Tracy), suite E2E, `--exit-after-replay --full-teardown` (`0 VUIDs`, `0 warnings`, `untracked_frees = 0`) e captura `VS-34_sistema_multiblocos_estruturas.tracy` comparada ao baseline da `VS-33`.

## Escopo

- Governança Obsidian (`ADR-MB1`, `VS-34`, `VS-34-tasks`, `00-indice.md`, `status.md`, `dependencias.md`, `backlog.md`).
- Simulação Python `tools/sim/multiblock_sim.py`.
- Extensões em `src/vpack/` (`types.odin`, `vmod_format.odin`, `vpack_format.odin`, novo `worldgen_cpu.odin`, `vpack_test.odin`).
- Ferramentas `tools/vox_mod/main.odin`, `tools/vox_pack/resolver.odin`, `tools/vox_pack/builder.odin` e assets `mods/core/structures/stone_monolith.json` + `mods/core/biomes/planicies.json`.
- Shaders `src/assets/shaders/` (`lib/gpu_types.slang`, `lib/bindings.slang`, `lib/constants.slang`, `voxel.slang`, `lod.slang`) e `.spv` compilados.
- Engine `src/engine/` (`voxel_multiblock.odin`, `multiblock_test.odin`, `voxel_types.odin`, `voxel_assets.odin`, `engine_vukan.odin`, `voxel_gpu.odin`, `voxel_gpu_pipelines.odin`, `config.odin`, `voxel_worker.odin`, `voxel_lod.odin`, `voxel_engine.odin`, `voxel_edit.odin`, `gameplay.odin`, `tracing.odin`, `telemetry.odin`) e `src/main.odin`.
- Documentação pós-implementação (`docs/arquitetura.md`, `docs/manual-tecnico.md`, Obsidian docs e relatório Tracy na M6).

## Não escopo

- Árvore dinâmica específica (será implementada na sequência consumindo diretamente esta API da `VS-34`).
- Entidades Voxel Dinâmicas com queda livre e rotação 3D fora da grade alinhada (`BLK-45`).
- Ferramenta visual (GUI) de montagem de estruturas estáticas para `.vmod` (`BLK-46`).
- Persistência/serialização em disco de estruturas e `pending_chunk_mutations` no unload (`BLK-22` / `TODO(BLK-22)`).

## Dependências

- `VS-01` (compute `generate_voxels`/`pack_chunk` e slots B1), `VS-03` (journal `E1`), `VS-04` (Mirror CPU `C2`), `VS-18` (world ownership na worker thread), `VS-20` (`gameplay_update`), `VS-22` (biomas e `worldgen.slang`), `VS-27` (Coarse LOD `8³`), `VS-31` (máscaras de luz automática), `VS-32` (Render Graph / `GpuQueueManager`), `VS-33` (`.vmod`/`.vpack` v1).
- Decisão arquitetural: [[ADR-MB1-sistema-multiblocos-estruturas|ADR-MB1]] (aceita em 2026-12-03).

## Interfaces e recursos

- **Contratos `src/vpack/` (`VPCK_VERSION :: 2`, `VPACK_SECTION_COUNT :: 27`, `VmodEntryKind.STRUCTURE_JSON = 8`):**
  - `StructureDefinition` (**64 B**): `kind, flags, event_mask, tick_interval_ms, size: [3]u32, anchor_offset: [3]i32, voxel_offset, palette_offset, palette_count, param_offset, param_count, reserved`.
  - `BiomeStructureEntry` (**16 B**): `structure_index, spawn_chance_per_mille, min_terrain_y, max_terrain_y`.
  - `BiomeDefinition` (**48 B preservados**): `packed_structures: u32` no offset `44` (`bits [0..16) = first_structure_entry`, `bits [16..32) = structure_entry_count`).
  - `StampChunkJob` (**16 B**): `batch_chunk_index: u32, mirror_ring_slot: i32, first_edit: u32, edit_count: u32`; palavra de edição `u32` = `bits [0..15) = dense_voxel_index (x | z<<5 | y<<10) | bits [16..32) = block_id`.
  - `CoarseStampJob` (**16 B**): `storage_slot_index: u32, first_cell: u32, cell_count: u32, padding: u32`; palavra de célula `u32` = `bits [0..9) = coarse_cell_index (x | z<<3 | y<<6) | bits [16..32) = block_id`.
  - 7 novas seções no `.vpack` (índices `20..26`): `structure_definitions`, `structure_names`, `structure_handlers`, `structure_voxels`, `structure_palette_entries`, `structure_params`, `biome_structures`.
- **Contratos GPU (`src/assets/shaders/`):**
  - Set 0 (`DESCRIPTOR_SET_BINDING_COUNT = 50`): bindings `46 = stamp_jobs`, `47 = stamp_edits`, `48 = coarse_stamp_jobs`, `49 = coarse_stamp_cells`.
  - `PushConstants` / `VoxelPushConstants` (**96 B**): campo `stamp_job_count: u32` após `visible_chunk_capacity`; convenção de despacho usa `push_constants.edit_job_offset` para a base de jobs do ring e `first_edit`/`first_cell` já com o offset base de dados do ring.
  - `voxel.slang::stamp_chunk_voxels` (`[numthreads(64,1,1)]`): grava em `temporary_dense_chunks` (`x|z<<5|y<<10`) e, quando `mirror_ring_slot >= 0`, em `mirror_export_ring` (`y|z<<5|x<<10`); também despachado em lotes `export_only` quando `stamp_job_count > 0`.
  - `lod.slang::lod_stamp_cells` (`[numthreads(64,1,1)]`): grava células `4³→1` (`FULL_CUBE` opaco) em `coarse_occupancy_pool`, `coarse_material_pool` e `coarse_chunk_headers`, evitando dupla contagem em `occupied_count` e limpando `CHUNK_FLAG_EMPTY`.
- **Framework CPU (`src/engine/voxel_multiblock.odin`) e Invariantes:**
  - `MultiblockRegistry`, `MultiblockHeader` (`MultiblockHandle` geracional, `AabbI32`, `occupancy_bits: []u64`, `local_blocks`, `voxel_to_mb: map[[3]i32]MultiblockHandle`) e `StructureHandler` (`on_generate`, `on_event`, `on_unload`).
  - Pub/Sub em `gameplay_update` via `multiblock_gameplay_update` com disparo condicional por `event_mask` (zero custo quando `event_mask == 0`).
  - Cache `pending_chunk_mutations[chunk_coord]` para mutações em chunks inativos, com `multiblock_find_disconnected_bfs6` opt-in.
  - Ativação *any-chunk* (`active_chunk_count >= 1`) e unload quando `active_chunk_count == 0` com `TODO(BLK-22)`.
  - Disciplina de ring: slots de stamp indexados por `ring_index` em `batches_in_flight` (`computeTimelineSemaphore`) e `COARSE_BATCHES_IN_FLIGHT` (`coarse_timeline_semaphore`).
  - Ordenação de locks: `multiblock_mutex` (`tracing_multiblock_lock`) nunca adquire `queue_mutex`; `multiblock_build_full_batch_stamps` constrói stamps somente após liberar `queue_mutex`.
  - Observabilidade Tracy: CPU zones `multiblock_build_stamps`, `multiblock_build_coarse_stamps`, `multiblock_chunk_activate`, `multiblock_gameplay_update`; GPU zones `stamp_voxels`, `lod_stamp`; plots `mb_active_instances`, `mb_tracked_voxels`, `mb_pending_chunk_mutations`; paridade VRAM `untracked_frees = 0`.

## Cenários

### Cenário de sucesso

- **Dado** `game.vpack` v2 contendo `core:stone_monolith` no bioma `core:planicies` e um handler procedural registrado via `multiblock_register_handler`.
- **Quando** a câmera navega do horizonte `coarse LOD` (`r = 24`) até os chunks `Full` (`32³`) e eventos/edições ocorrem.
- **Então** `worldgen_column_cpu` determina a mesma altura/bioma que `worldgen.slang`, `lod_stamp_cells` renderiza os monólitos já no anel coarse sem *pop-in*, `stamp_chunk_voxels` carimba os blocos e o `pack_chunk` acende a emissão de luz do cristal (`VS-31`) sem tráfego `E1`, `multiblock_on_chunk_activated` ativa a instância com `active_chunk_count >= 1`, e edições ou ticks disparam apenas os handlers com `event_mask` correspondente.

### Falhas e concorrência

- **Mutação em chunk inativo:** se um handler chama `multiblock_set_voxel` para um chunk ainda fora da esfera ativa (ou em `GENERATING`), a alteração vai para `pending_chunk_mutations[coord]` e é aplicada diretamente no `StampChunkJob` quando gerar (ou drenada ao `E1` ao concluir ativação).
- **Estrutura sem assinatura (`event_mask == 0`):** quebra/troca de blocos externos limpa `occupancy_bits` e `voxel_to_mb` sem alocar nem enfileirar eventos.
- **Lotes GPU `export_only`:** lotes de apenas exportação de mirror ainda disparam `stamp_chunk_voxels` quando `stamp_job_count > 0` para manter o Mirror `C2` paritário às estruturas.
- **Unload completo (`active_chunk_count == 0`):** invoca `on_unload`, libera `occupancy_bits`/`local_blocks`, remove entradas de `voxel_to_mb` e limpa `CellBlueprint` e `pending_chunk_mutations` órfãs (`TODO(BLK-22)`).
- **Concorrência Worker × Main:** buffers de stamp usam o `ring_index` do lote guardado por timeline semaphores e `multiblock_mutex` jamais aninha `queue_mutex`, evitando deadlocks e corrupção de dados em voo.

## Critérios de aceitação

| ID | Critério verificável | Validação planejada | Evidência |
| --- | --- | --- | --- |
| VS-34-AC-01 | `tools/sim/multiblock_sim.py` valida paridade `worldgen_column` (10.000 colunas), `StampChunkJob` + agregação `4³→1` em `CoarseStampJob`, expansão dinâmica de `AABB`, `pending_chunk_mutations` e BFS 6-conectado sobre `occupancy_bits` | `python tools/sim/multiblock_sim.py` | Verificado (`6/6 PASS`, 10.000/10.000 colunas exatas) |
| VS-34-AC-02 | `odin test ./src/vpack`, `odin test ./src/engine` e `odin test ./src/engine -define:TRACY_ENABLE=true` passam integralmente, incluindo `multiblock_test.odin` (geração procedural 4 chunks, Pub/Sub seletivo, chunk inativo, BFS-6, unload com `active_chunk_count == 0` e 0 leaks) | `odin test` nos 2 pacotes e 2 perfis | Verificado (`vpack` 8/8, `engine` 9/9 default + 9/9 Tracy, 0 leaks) |
| VS-34-AC-03 | `slangc` + `spirv-val --target-env vulkan1.4` passam em todos os 10 `.spv` compilados (incluindo `stamp_chunk_voxels` e `lod_stamp_cells`) | Compilação Slang + `spirv-val` | Verificado (`voxel.spv` e `lod.spv` + todos os 10 shaders válidos) |
| VS-34-AC-04 | `vox-mod` e `vox-pack` compilam `mods/core` para `game.vpack` v2 contendo `core:stone_monolith` vinculado a `planicies` | Execução CLI `vox-mod` + `vox-pack` | Verificado (`game.vpack` 184.976 B, 1 estrutura, 1 vínculo em `planicies`) |
| VS-34-AC-05 | Suíte E2E opaca (`tests/e2e_vs34/` Tiers 1–4) e validação adversária (Tier 5) passam integralmente em runtime real | Execução da suíte E2E + auditoria | Em execução / verificado |
| VS-34-AC-06 | Replay headless `--exit-after-replay --full-teardown` finaliza com `0 VUIDs`, `0 warnings` e `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks` | `vox.exe` com validation layers | Verificado (`0 VUIDs`, `0 warnings`, `.vpack` v2 em `0.73 ms`, teardown completo limpo) |
| VS-34-AC-07 | Captura Tracy `VS-34_sistema_multiblocos_estruturas.tracy` gerada e comparada ao baseline da `VS-33` com relatório anexado e docs (`arquitetura.md`, `manual-tecnico.md`, Obsidian) sincronizadas | `run_perf_capture.ps1` + `extract_tracy_data.py` | Verificado (`bin/debug/0.1.59/tracy/VS-34_sistema_multiblocos_estruturas.tracy`: frame médio `4.917 ms` vs `6.940 ms` `-29.1%`, p95 `9.196 ms` vs `14.407 ms` `-36.2%`, `10` monólitos ativos, `stamp_voxels` `0.003 ms`, `lod_stamp` `0.010 ms`) |

## Tarefas da especificação

- [x] Vincular todos os requisitos (`REQ-MB-01`..`REQ-MB-10`) e a `ADR-MB1`.
- [x] Definir escopo, não escopo (`BLK-45`, `BLK-46`, `BLK-22`, árvore dinâmica) e contratos exatos CPU/GPU/binários.
- [x] Cobrir cenários de sucesso, chunk inativo, `event_mask == 0`, `export_only`, coarse LOD e unload.
- [x] Definir critérios de aceitação `VS-34-AC-01`..`VS-34-AC-07` e roteiro de tarefas.
- [x] Resolver questões críticas abertas no plano aprovado.
- [x] Submeter e registrar aprovação para execução de M1–M6.

## Tarefas de implementação

Ver roteiro detalhado por milestone e onda em [[VS-34-sistema-multiblocos-estruturas-tasks|VS-34 Tasks]].

## Questões abertas

- Nenhuma (contratos, escopo, exemplo `core:stone_monolith` e itens de backlog `BLK-45`/`BLK-46` confirmados no plano aprovado em 2026-12-03).

## Histórico

- 2026-12-03 — Especificação criada, aprovada e colocada em andamento junto à `ADR-MB1` (Milestone M1).
- 2026-12-06 — Implementação M1–M6 concluída e validada (`multiblock_sim.py` 6/6, `odin test` 8/8+9/9, `spirv-val`, `game.vpack` v2, smoke `--full-teardown` com 0 VUIDs e captura `VS-34_sistema_multiblocos_estruturas.tracy` vs `VS-33`).
