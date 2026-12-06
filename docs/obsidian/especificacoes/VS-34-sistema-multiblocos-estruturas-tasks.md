---
id: VS-34-TASKS
titulo: Tarefas — sistema geral de multiblocos e estruturas
tipo: tarefas
spec: VS-34
status: em-andamento
ultima_atualizacao: 2026-12-03
---

# VS-34 — Tarefas de implementação

Roteiro detalhado da [[VS-34-sistema-multiblocos-estruturas|VS-34]] (derivada da [[ADR-MB1-sistema-multiblocos-estruturas|ADR-MB1]], Opção C aceita em 2026-12-03). Todas as alterações de código devem cumprir integralmente as regras de `AGENTS.md`: zero comentários no código (exceto máscaras de bit), ordem `imports → constantes → structs → públicas → privadas`, `@(private)`/`@(private="file")`, nomes legíveis sem abreviações, ownership exclusivo de `active_chunks` na worker thread e paridade `tracing_vram_alloc`/`tracing_vram_free` (`untracked_frees = 0`).

## Progresso

- [x] **M1** — Governança Obsidian e Backlog (`MB-01`..`MB-03`)
- [ ] **M2** — Simulação Python, `src/vpack/` v2 e `worldgen_cpu.odin` (`MB-04`..`MB-09`)
- [ ] **M3** — Ferramentas CLI (`vox-mod`/`vox-pack`) e Exemplo `mods/core/` (`MB-10`..`MB-13`)
- [ ] **M4** — Shaders de Stamp Buffer GPU e Plumbing Vulkan (`MB-14`..`MB-18`)
- [ ] **M5** — Framework CPU `MultiblockRegistry`, Integração na Engine, Tracy e Testes (`MB-19`..`MB-22`)
- [ ] **E2E Track** — Suíte E2E Caixa-Opaca Tiers 1–4 (`MB-23`)
- [ ] **M6** — Validação Final, Tier 5 Adversário, Replay/Teardown, Captura Tracy vs `VS-33` e Sync de Docs (`MB-24`)

## Milestone M1 — Governança e Backlog

| ID | Etapa e alterações | Subagente / Depende de | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- | --- |
| **MB-01** | Criar `docs/obsidian/decisoes/ADR-MB1-sistema-multiblocos-estruturas.md` e atualizar `docs/obsidian/decisoes/00-indice.md` (42 decisões: 40 aceitas, 2 pendentes). | Worker M1 / — | REQ-MB-01 | Frontmatter válido, contagens exatas e wikilinks íntegros. |
| **MB-02** | Criar `docs/obsidian/especificacoes/VS-34-sistema-multiblocos-estruturas.md` e `docs/obsidian/especificacoes/VS-34-sistema-multiblocos-estruturas-tasks.md`. | Worker M1 / — | REQ-MB-01 | Todos os contratos, ACs `VS-34-AC-01`..`07` e milestones M1–M6 documentados. |
| **MB-03** | Sincronizar `docs/obsidian/tracking/status.md` (35 specs), `docs/obsidian/tracking/dependencias.md` (nós/arestas `VS33` e `VS34` + `ADR-A2`/`ADR-MB1`) e `docs/obsidian/tracking/backlog.md` (`BLK-45`, `BLK-46` e nota em `BLK-22`). | Worker M1 / — | REQ-MB-01 | `git diff --check docs/obsidian/` limpo; zero wikilinks quebrados. |

## Milestone M2 — Simulação Python, `src/vpack/` v2 e `worldgen_cpu.odin`

| ID | Etapa e alterações | Subagente / Depende de | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- | --- |
| **MB-04** | Criar `tools/sim/multiblock_sim.py` modelando paridade `worldgen_column` (10.000 colunas aleatórias), particionamento de `StampChunkJob`, agregação `4³→1` em `CoarseStampJob`, expansão dinâmica de `AABB`, `pending_chunk_mutations` e BFS 6-conectado sobre `occupancy_bits`. | Worker M2 / — | REQ-MB-03, REQ-MB-10; AC-01 | `python tools/sim/multiblock_sim.py` executa 100% dos casos com sucesso. |
| **MB-05** | Atualizar `src/vpack/types.odin`: constantes `STRUCTURE_*`, `StructureDefinition` (64 B), `BiomeStructureEntry` (16 B), `StampChunkJob` (16 B), `CoarseStampJob` (16 B), `BiomeDefinition.packed_structures` no offset 44 (48 B preservados) e `VPCK_VERSION :: 2`. | Worker M2 / — | REQ-MB-02 | `#assert(size_of(...))` passa em `odin check ./src/vpack`. |
| **MB-06** | Atualizar `src/vpack/vmod_format.odin` adicionando `VmodEntryKind.STRUCTURE_JSON = 8`. | Worker M2 / MB-05 | REQ-MB-02 | Roundtrip `.vmod` em `src/vpack/vpack_test.odin`. |
| **MB-07** | Atualizar `src/vpack/vpack_format.odin` para `VPACK_VERSION :: 2` e `VPACK_SECTION_COUNT :: 27` (seções `structure_definitions`, `structure_names`, `structure_handlers`, `structure_voxels`, `structure_palette_entries`, `structure_params`, `biome_structures`), encode/decode/destroy. | Worker M2 / MB-05, MB-06 | REQ-MB-02 | `odin test ./src/vpack` validando roundtrip v2 sem leaks. |
| **MB-08** | Criar `src/vpack/worldgen_cpu.odin` com port fiel em `f32`/`u32`/`i32` de `FastNoiseLite` 2D (`FNL_FRACTAL_NONE`), `worldgen_column_cpu`, `structure_cell_candidate` (`16×16` XZ) e rotação 90° de grades estáticas. | Worker M2 / MB-04, MB-05 | REQ-MB-03 | Testes de paridade e determinismo em `src/vpack/vpack_test.odin`. |
| **MB-09** | Estender `src/vpack/vpack_test.odin` cobrindo `VPCK` v2, `STRUCTURE_JSON`, `worldgen_column_cpu`, `structure_cell_candidate` e rotação 90°. | Worker M2 / MB-07, MB-08 | REQ-MB-02, REQ-MB-03; AC-02 | `odin test ./src/vpack` 100% verde. |

## Milestone M3 — Ferramentas CLI (`vox-mod` / `vox-pack`) e Exemplo `mods/core/`

| ID | Etapa e alterações | Subagente / Depende de | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- | --- |
| **MB-10** | Atualizar `tools/vox_mod/main.odin` para coletar `structures/*.json` como `VmodEntryKind.STRUCTURE_JSON` e validar campos obrigatórios (`name`, `kind`, geometria/parâmetros). | Worker M3 / M2 | REQ-MB-04 | Build e execução de `vox-mod` sobre `mods/core/`. |
| **MB-11** | Atualizar `tools/vox_pack/resolver.odin` para resolver `structures/*.json`, overrides explícitos, detecção fatal de colisões, qualificação de paleta/voxels e referências `biomes[*].structures`. | Worker M3 / M2, MB-10 | REQ-MB-04 | Testes CLI com colisão acidental e override válido. |
| **MB-12** | Atualizar `tools/vox_pack/builder.odin` para serializar estruturas estáticas (`layers_y` ou lista esparsa `voxels`) e procedurais, `biome_structures` e `BiomeDefinition.packed_structures` no `.vpack` v2. | Worker M3 / MB-11 | REQ-MB-04 | `vox-pack` gera `game.vpack` v2 íntegro. |
| **MB-13** | Criar `mods/core/structures/stone_monolith.json` (`core:pedra` + topo `core:cristal` luminoso) e vincular em `mods/core/biomes/planicies.json`; compilar `core.vmod` → `game.vpack` v2. | Worker M3 / MB-10..MB-12 | REQ-MB-04; AC-04 | `vox-mod` + `vox-pack` produzem `game.vpack` v2 contendo `core:stone_monolith`. |

## Milestone M4 — Shaders de Stamp Buffer GPU e Plumbing Vulkan

| ID | Etapa e alterações | Subagente / Depende de | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- | --- |
| **MB-14** | Atualizar `src/assets/shaders/lib/gpu_types.slang`, `lib/bindings.slang` e `lib/constants.slang`: adicionar `StampChunkJob`, `CoarseStampJob`, `PushConstants.stamp_job_count` (92→96 B), e bindings SSBO `46..49` (`stamp_jobs`, `stamp_edits`, `coarse_stamp_jobs`, `coarse_stamp_cells`; `DESCRIPTOR_SET_BINDING_COUNT` 46→50). | Worker M4 / M2 | REQ-MB-05 | Compilação Slang sem erros de layout/offset. |
| **MB-15** | Adicionar `[shader("compute")] [numthreads(64,1,1)] void stamp_chunk_voxels` em `src/assets/shaders/voxel.slang` atualizando `temporary_dense_chunks` (`x|z<<5|y<<10`) e `mirror_export_ring` (`y|z<<5|x<<10`) quando `mirror_ring_slot >= 0`. | Worker M4 / MB-14 | REQ-MB-05 | Compilação `voxel.slang` + simulação paritária. |
| **MB-16** | Adicionar `[shader("compute")] [numthreads(64,1,1)] void lod_stamp_cells` em `src/assets/shaders/lod.slang` gravando `coarse_occupancy_pool`, `coarse_material_pool` e `coarse_chunk_headers` (sem dupla contagem de `occupied_count` e limpando `CHUNK_FLAG_EMPTY`). | Worker M4 / MB-14 | REQ-MB-05 | Compilação `lod.slang` + simulação paritária. |
| **MB-17** | Compilar e validar todos os 10 shaders `.spv` com `slangc` + `spirv-val --target-env vulkan1.4`. | Worker M4 / MB-15, MB-16 | REQ-MB-05; AC-03 | `10/10` `.spv` aprovados em `spirv-val --target-env vulkan1.4`. |
| **MB-18** | Atualizar `src/engine/voxel_types.odin`, `engine_vukan.odin`, `voxel_gpu.odin`, `voxel_gpu_pipelines.odin`, `config.odin` e `voxel_assets.odin`: pipelines `stamp_pipeline` e `coarse_stamp_pipeline`, 4 buffers host-visible nos anéis `batches_in_flight` e `COARSE_BATCHES_IN_FLIGHT`, cálculo de orçamento e paridade `tracing_vram_alloc`/`tracing_vram_free`. | Worker M4 / MB-14, MB-17 | REQ-MB-06 | `odin check ./src` e `untracked_frees = 0`. |

## Milestone M5 — Framework CPU `MultiblockRegistry`, Integração na Engine e Testes

| ID | Etapa e alterações | Subagente / Depende de | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- | --- |
| **MB-19** | Criar `src/engine/voxel_multiblock.odin`: `MultiblockRegistry`, `MultiblockHeader` (`MultiblockHandle`, `AabbI32`, `occupancy_bits`, `local_blocks`, `voxel_to_mb`), `StructureHandler`, Pub/Sub seletivo, `CellBlueprint` cache, `multiblock_build_full_batch_stamps`, `multiblock_build_coarse_batch_stamps`, `multiblock_find_disconnected_bfs6`, `pending_chunk_mutations`, ativação *any-chunk* (`active_chunk_count >= 1`) e unload (`active_chunk_count == 0` com `TODO(BLK-22)`). | Worker M5 / M2, M3, M4 | REQ-MB-07, REQ-MB-08, REQ-MB-09 | `odin check ./src/engine` limpo e conforme `AGENTS.md`. |
| **MB-20** | Integrar hooks em `src/engine/voxel_worker.odin` (incluindo despacho de `stamp_chunk_voxels` em lotes `export_only` quando `stamp_job_count > 0`, liberando `queue_mutex` antes de `multiblock_build_full_batch_stamps`), `voxel_lod.odin` (`lod_stamp_cells`), `voxel_engine.odin`, `voxel_edit.odin`, `gameplay.odin` (`multiblock_gameplay_update`) e `src/main.odin`. | Worker M5 / MB-19 | REQ-MB-08, REQ-MB-09 | `odin build ./src/` e smoke Vulkan limpo. |
| **MB-21** | Adicionar instrumentação Tracy em `tracing.odin` / `telemetry.odin` / engine: CPU zones (`multiblock_build_stamps`, `multiblock_build_coarse_stamps`, `multiblock_chunk_activate`, `multiblock_gameplay_update`), GPU zones (`stamp_voxels`, `lod_stamp`), plots (`mb_active_instances`, `mb_tracked_voxels`, `mb_pending_chunk_mutations`) e `tracing_multiblock_lock`; auditar regras `AGENTS.md`. | Worker M5 / MB-19, MB-20 | REQ-MB-09, REQ-MB-10 | `odin build ./src -define:TRACY_ENABLE=true` limpo; zero comentários indevidos. |
| **MB-22** | Criar `src/engine/multiblock_test.odin`: geração procedural cruzando 4 chunks (2 via stamp agora + 2 depois), Pub/Sub seletivo (`event_mask == 0` vs assinante), mutação em chunk inativo com aplicação na ativação, `multiblock_find_disconnected_bfs6` e unload com `active_chunk_count == 0` sem memory leaks. | Worker M5 / MB-19, MB-20, MB-21 | REQ-MB-07..10; AC-02 | `odin test ./src/engine` e `odin test ./src/engine -define:TRACY_ENABLE=true` 100% verdes. |

## E2E Testing Track & Milestone M6 — Verificação Final, Tracy e Documentação

| ID | Etapa e alterações | Subagente / Depende de | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- | --- |
| **MB-23** | Construir suíte E2E caixa-opaca em `tests/e2e_vs34/` (Tiers 1–4: CLI `vox-mod`/`vox-pack`, `.vpack` v2, `spirv-val`, geração de monólitos no Coarse e Full, replay headless + edições), registrando `TEST_INFRA.md` e `TEST_READY.md`. | Track E2E / Executa após M3/M5 | REQ-MB-10; AC-05 | 100% Tiers 1–4 passando no build integrado. |
| **MB-24** | Executar Tier 5 adversário, replay `--exit-after-replay --full-teardown` (`0 VUIDs`, `0 warnings`, `untracked_frees = 0`), captura Tracy `bin/debug/<version>/tracy/VS-34_sistema_multiblocos_estruturas.tracy` com `run_perf_capture.ps1` + `extract_tracy_data.py` e relatório comparativo vs `VS-33`, sincronizar `docs/arquitetura.md`, `docs/manual-tecnico.md` e marcar `VS-34` como `concluida`/`verificada`. | Worker M6 / M1, M3, M4, M5, E2E | REQ-MB-10; AC-01..07 | Todos os 7 ACs verificados com evidência reproduzível e `git diff --check` limpo. |

## Mapa de Ondas (Execução Paralela de Subagentes)

```text
Onda 1 (Paralela): M1 (Governança Obsidian + Backlog) || M2 (sim + src/vpack/ + worldgen_cpu.odin) || E2E Track (Infra + Specs E2E)
Onda 2 (Paralela): M3 (vox-mod / vox-pack / core:stone_monolith) || M4 (Slang Stamp Shaders + spirv-val + Plumbing Vulkan)
Onda 3 (Sequencial): M5 (voxel_multiblock.odin + integração worker/lod/edit/gameplay + Tracy + multiblock_test.odin)
Onda 4 (Sequencial): M6 (Execução E2E Tiers 1–4 + Tier 5 Adversário + --full-teardown + Captura Tracy vs VS-33 + Sync Docs)
```
