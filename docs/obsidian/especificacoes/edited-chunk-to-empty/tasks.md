# edited-chunk-to-empty — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Simulação e Shaders

- [x] **ECE-01 — Estender `tools/sim/edit_sim.py` com cenários de transição `EMPTY` e rematerialização**
  - **Depende de**: —
  - **Escopo**: adicionar `EDIT_RESULT_CODE_MASK`, `EDIT_RESULT_FLAG_CHUNK_EMPTY`, sinalização no `apply_voxel_edits` simulado e testes cobrindo último voxel → ar, chunk não-vazio, `PALETTE_OVERFLOW`, ar-em-ar no-op, materialização limpa e cancelamento por edição concorrente.
  - **Validação**: `python tools/sim/edit_sim.py`.

- [x] **ECE-02 — Atualizar shaders Slang (`constants`, `gpu_types`, `edit`, `worldgen_chunk`, `worldgen_lod`)**
  - **Depende de**: `ECE-01`
  - **Escopo**: adicionar constantes, `generation_flags` em `ChunkGenerationJob`, `EDIT_RESULT_FLAG_CHUNK_EMPTY` em `edit.slang`, fast-path `CHUNK_GEN_FLAG_CLEAR_EMPTY` em `worldgen_chunk.slang` e `COARSE_SOURCE_EMPTY_SLOT` em `worldgen_lod.slang`; sincronizar `bin/shaders/` e recompilar `.spv` com `-O3`.
  - **Validação**: `spirv-val --target-env vulkan1.4` nos `.spv` recompilados.

---

## Fase 2 — Runtime CPU, Worker e Coarse LOD

- [x] **ECE-03 — Atualizar `voxel_types.rs` e `voxel_edit.rs` com `SubmittedEditJobMeta` e `EditChunkTarget`**
  - **Depende de**: `ECE-02`
  - **Escopo**: adicionar constantes e `generation_flags` em `voxel_types.rs`; implementar `SubmittedEditJobMeta`, `EditChunkTarget`, `has_unresolved_edits_for`, `on_chunk_emptied` em `collect_feedback` e no-op ar-em-ar em `stage_flush`.
  - **Validação**: `cargo check -p vox-engine`.

- [x] **ECE-04 — Implementar `pending_empty_transitions` e materialização limpa em `voxel_engine.rs` e `voxel_worker.rs`**
  - **Depende de**: `ECE-03`
  - **Escopo**: adicionar `clear_empty`/`keep_slot_if_empty` em `GenerationTask`, `pending_empty_transitions` em `WorkerState`, aposentadoria segura via `retiring_slots` (`graphics_timeline + frames_in_flight`) e materialização limpa zero-worldgen para edições sólidas em chunks `EMPTY`.
  - **Validação**: `cargo check -p vox-engine`.

- [x] **ECE-05 — Integrar `COARSE_SOURCE_EMPTY_SLOT` e `references_full_slot` em `voxel_lod.rs` e `voxel_multiblock.rs`**
  - **Depende de**: `ECE-04`
  - **Escopo**: pular stamping em `build_full_batch_stamps` quando `task.clear_empty == true`; adicionar `CoarseLodManager::references_full_slot` e emitir `COARSE_SOURCE_EMPTY_SLOT` em `drain_dirty_retry` para chunks `Empty`.
  - **Validação**: `cargo check --bin vox --features tracy`.

---

## Fase 3 — Testes, Captura Tracy e Documentação

- [x] **ECE-06 — Adicionar testes unitários em `voxel_edit.rs` e `voxel_lod.rs` e rodar suíte**
  - **Depende de**: `ECE-05`
  - **Escopo**: testar detecção de `EDIT_RESULT_FLAG_CHUNK_EMPTY`, preservação dos códigos de resultado, ar-em-ar no-op vs. defer sólido, bloqueio por `has_unresolved_edits_for` e `references_full_slot`.
  - **Validação**: `cargo test -p vox-engine -- voxel_edit::tests voxel_lod::tests` e `cargo test -p vox-vpack -p vox-framegraph -p vox-ui -p vox-mod-abi -p vox-mod-sdk`.

- [ ] **ECE-07 — Validar replay `--full-teardown`, captura Tracy e atualizar docs**
  - **Depende de**: `ECE-06`
  - **Escopo**: compilar `vox.exe --features tracy`, rodar `--full-teardown` (`0 VUIDs`, `untracked_frees = 0`), rodar captura `edited_chunk_to_empty.tracy`, comparar com `mob_hybrid_animation.tracy` e atualizar `backlog.md`, `00-especificacao-raiz.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: todos os gates verdes e `BLK-10` fechado.
