# edited-chunk-to-empty — Plano

## 1. Objetivo

Permitir que chunks `Cached`/`Renderable` esvaziados por edições E1 até ficar 100% ar transitem automaticamente para o estado virtual `EMPTY` e liberem seu slot de VRAM com segurança B1/anti-ABA, garantindo que edições sólidas posteriores materializem um slot limpo (zero-worldgen) sem ressuscitar terreno minerado.

## 2. Escopo

- Sinalização `EDIT_RESULT_FLAG_CHUNK_EMPTY` em `edit_results[job.first_edit]` pelo shader `apply_voxel_edits`.
- Rastreamento de metadados de job (`SubmittedEditJobMeta`) e detecção de edições não resolvidas (`has_unresolved_edits_for`) em `EditManager`.
- Transição adiada e segura `Cached`/`Renderable` → `EMPTY` na `voxel_worker` via `pending_empty_transitions`, com aposentadoria pela `graphics_timeline` + guarda contra `source_full_slot` ativo no `CoarseLodManager`.
- Rematerialização limpa (`CHUNK_GEN_FLAG_CLEAR_EMPTY`) quando um chunk `EMPTY` recebe edição sólida, pulando stamping de estruturas.
- Atualização do `lod_generate` (`COARSE_SOURCE_EMPTY_SLOT`) para refletir chunks esvaziados no anel coarse LOD.
- Simulação Python em `tools/sim/edit_sim.py`, testes unitários Rust, validação `--full-teardown` e captura Tracy.

### Não escopo

- Persistência em disco de edições e estruturas após eviction do mirror (`BLK-22`).
- Atalho CPU pré-worldgen para chunks provavelmente vazios.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `src/assets/shaders/lib/constants.slang`, `src/assets/shaders/lib/gpu_types.slang`
  - `src/assets/shaders/edit.slang`, `src/assets/shaders/worldgen_chunk.slang`, `src/assets/shaders/worldgen_lod.slang`
  - `crates/vox-engine/src/voxel_types.rs`, `voxel_edit.rs`, `voxel_engine.rs`, `voxel_worker.rs`, `voxel_lod.rs`, `voxel_multiblock.rs`
  - `tools/sim/edit_sim.py`
- **Constantes e structs**:
  - `EDIT_RESULT_CODE_MASK = 0xFFFF`, `EDIT_RESULT_FLAG_CHUNK_EMPTY = 1 << 16`.
  - `CHUNK_GEN_FLAG_CLEAR_EMPTY = 1` no campo `generation_flags` de `ChunkGenerationJob` (32 B preservados).
  - `COARSE_SOURCE_EMPTY_SLOT = 0xFFFF_FFFE` em `CoarseGenerationJob.source_full_slot`.
  - `SubmittedEditJobMeta { coordinate, storage_slot_index, generation }`.
  - `EditChunkTarget::{ Ready { storage_slot_index, generation }, Empty, Unavailable }`.
- **Invariantes**:
  - `1 claim = 1 lote = 1 valor de timeline` (B1) + anti-ABA por `(coord, slot, generation)`.
  - Nunca liberar slot em voo; slot esvaziado só é aposentado em `retiring_slots` (`graphics_timeline + frames_in_flight`) após `coarse_lod.references_full_slot(slot)` ser falso.
  - Chunks com `CHUNK_FLAG_PALETTE_OVERFLOW` nunca emitem `EDIT_RESULT_FLAG_CHUNK_EMPTY`.
  - Edição ar-em-ar em chunk `EMPTY` é no-op e não materializa slot.

## 4. Fases

- **Fase 1 — Simulação e Shaders (`ECE-01`..`ECE-02`)**: estender `tools/sim/edit_sim.py`, atualizar shaders Slang e validar `.spv` com `spirv-val --target-env vulkan1.4`.
- **Fase 2 — Runtime CPU/Worker/LOD (`ECE-03`..`ECE-05`)**: atualizar `voxel_types.rs`, `voxel_edit.rs`, `voxel_engine.rs`, `voxel_worker.rs`, `voxel_lod.rs` e `voxel_multiblock.rs`.
- **Fase 3 — Testes e Validação (`ECE-06`..`ECE-07`)**: testes unitários Rust, `--full-teardown` (`0 VUIDs`, `untracked_frees = 0`), captura Tracy e atualização de documentação.

## 5. Critérios de Aceite

1. `python tools/sim/edit_sim.py` e `python tools/sim/lod_coarse_sim.py` passando.
2. Shaders recompilados com `-O3` e validados por `spirv-val --target-env vulkan1.4`.
3. Testes unitários Rust verdes com 0 warnings novos.
4. Replay `--full-teardown` com `0 VUIDs`, `untracked_frees ram=0 vram=0 vram_blocks=0` e `FINAL edits: applied=24 noop=0 rejected=0 deferred=0`.
5. Captura Tracy sem regressão de frame time e `BLK-10` removido do `backlog.md`.
