# distant-terrain-fixes — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-dmh5h0`
- **Atualizado em**: 2026-12-26 20:00
- **Próximo passo**: medir a 0.1.149 no PC (`DTF-05`) e integrar à `main`. A branch inclui a `main` 0.1.148 e `coarse-foliage` (`CFL-04` depende da mesma medição)
- **Bloqueios e achados**: conferido no PC em 0.1.145: frestas ausentes em (0, 260, 0) e poço de 16 blocos visível a 12 chunks, também depois de salvar e reabrir. A neblina sobre a água usava a distância do fundo; corrigida e conferida em 0.1.146, com 0 VUIDs e `untracked_frees` 0. A medição da 0.1.146 mostrou `lod_publish` em 2,54 ms contra 0,30 ms da `main`, porque as faces da borda eram refeitas em toda publicação; a 0.1.149 refaz só onde a lista visível muda. a nuvem não tem placa de vídeo. A causa das frestas foi deduzida do código e falta confirmar no jogo. As candidatas corrigidas: chunk full só `CACHED` com a histerese pedindo full; coarse escondido enquanto regenerava; coarse regenerado a partir de um slot full já reciclado, comum ao se teleportar logo depois de a vegetação marcar os chunks; e degraus sem face lateral na borda.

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

- [ ] **DTF-05 — Conferir no PC**
  - **Depende de**: `DTF-01`..`DTF-04`
  - **Escopo**: escavação vista de longe, ida e volta a (0, 260, 0), neblina e água no horizonte, `--validation` com `--full-teardown` e captura Tracy comparada com a `main`.
  - **Validação**: capturas de tela, 0 VUIDs, `untracked_frees = 0` e tempo de quadro.

- [x] **DTF-06 — Documentação**
  - **Depende de**: —
  - **Escopo**: `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: revisão do diff.
