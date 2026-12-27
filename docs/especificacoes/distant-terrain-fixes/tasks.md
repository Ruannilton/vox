# distant-terrain-fixes — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-dmh5h0`
- **Atualizado em**: 2026-12-26 23:00
- **Próximo passo**: nenhum, concluída
- **Bloqueios e achados**: conferido no PC na 0.1.149: sem frestas em (0, 260, 0), poço de 16 blocos visível a 12 chunks, neblina certa em terra e na água, 0 VUIDs e `untracked_frees` 0. Quadro médio de 4,44 ms contra 4,42 da `main` com a água nova; `lod_publish` em 0,32 contra 0,28 ms (p95 0,96 contra 0,72) e `Composite` em 0,64 contra 0,59 ms.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Implementação

- [x] **DTF-01 — Escavações no LOD coarse**
  - **Depende de**: —
  - **Escopo**: máscara de alterações por job e desvio em `lod_generate`.
  - **Validação**: `test_coarse_edit_mask_matches_loaded_chunk` em `tools/sim/lod_coarse_sim.py` e `edit_mask_marks_the_dense_voxel_bits`.

- [x] **DTF-02 — Coarse cobre o que o full não desenha**
  - **Depende de**: —
  - **Escopo**: `coarse_draw_transition`, `full_draw_transition` e `full_chunk_changed` em `voxel_lod.rs`.
  - **Validação**: `every_loaded_chunk_is_drawn_while_the_camera_moves` e testes vizinhos.

- [x] **DTF-03 — Slot full em leitura e faces da borda**
  - **Depende de**: `DTF-02`
  - **Escopo**: `RetiringSlot.release_coarse_value`, `regeneration_source` e `expose_faces_toward_full_chunks`; devolver os dois slots ao descarregar um coarse em geração.
  - **Validação**: `full_slot_waits_for_the_last_coarse_batch_that_reads_it`, `coarse_border_exposes_faces_toward_full_chunks_only` e `test_coarse_border_has_no_cracks`.

- [x] **DTF-04 — Neblina de distância**
  - **Depende de**: —
  - **Escopo**: `lib/distance_fog.slang`, composite e `shade_fluid`.
  - **Validação**: `distance_fog_ends_before_the_coarse_border` e shaders compilados.

## Fase 2 — Validação

- [x] **DTF-05 — Conferir no PC**
  - **Depende de**: `DTF-01`..`DTF-04`
  - **Escopo**: escavação vista de longe, ida e volta a (0, 260, 0), neblina e água no horizonte, `--validation` com `--full-teardown` e captura Tracy comparada com a `main`.
  - **Validação**: capturas de tela, 0 VUIDs, `untracked_frees = 0` e tempo de quadro.

- [x] **DTF-06 — Documentação**
  - **Depende de**: —
  - **Escopo**: `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: revisão do diff.
