# coarse-lod-pool-recycling — Plano

## 1. Objetivo

Eliminar o esgotamento do pool de slots coarse LOD (`pool de slots coarse esgotado; slots_livres=0`) garantindo histerese real entre geração e descarga, estado virtual `CoarseChunkState::Empty` (zero slot VRAM para chunks 100% ar) e recenter unload-first com `slots_starved` persistente.

## 2. Escopo

- Limitar geração coarse em `CoarseLodManager::streaming_advance` a `lod_radius_coarse` (mantendo `[lod_radius_coarse, lod_radius_coarse_unload]` como banda de histerese real).
- Adicionar `CoarseChunkState::Empty` com feedback GPU em `coarse_generation_jobs[job_index].result_flags` (zero novos buffers/bindings), limpo por `lod_stamp_cells` via `CoarseStampJob.batch_job_index`.
- Reordenar recenter para enfileirar descargas antes de alocar novos slots e tornar `slots_starved` *sticky* entre fatias do cursor.
- Atualizar simulador Python `tools/sim/lod_coarse_sim.py`, testes unitários em `voxel_lod.rs` e telemetria de log.

### Não escopo

- Alterar o orçamento de malha `192v/96t` do mesh shader coarse.
- Fog de distância no horizonte coarse (`BLK-47`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `src/assets/shaders/lib/bindings.slang`, `src/assets/shaders/lib/gpu_types.slang`
  - `src/assets/shaders/worldgen_lod.slang`, `src/assets/shaders/lod.slang`
  - `crates/vox-engine/src/voxel_gpu.rs`, `voxel_engine.rs`, `voxel_multiblock.rs`, `voxel_lod.rs`
  - `tools/sim/lod_coarse_sim.py`
- **Layout**:
  - Binding 34 (`coarse_generation_jobs`): `RWStructuredBuffer<CoarseGenerationJob>`, alocado com `create_host_random` + `invalidate_coarse_generation_jobs()`.
  - `CoarseGenerationJob` (32 B preservados): `reserved` → `result_flags` (Slang).
  - `CoarseStampJob` (16 B preservados): `_padding` → `batch_job_index` (Slang).
- **Invariantes**:
  - Nunca liberar slot em voo; slots `Cached` aposentam via `retiring_graphics_slots`, slots `Empty` usam `SLOT_INDEX_INVALID` e nunca sofrem unlink/retirement.

## 4. Fases

- **Fase 1 — Simulação e Shaders (`CLR-01`..`CLR-02`)**: estender `lod_coarse_sim.py`, atualizar shaders e validar `bin/lod.spv`.
- **Fase 2 — Runtime Rust (`CLR-03`..`CLR-04`)**: `create_host_random` + invalidação, `CoarseStampJob.batch_job_index`, `CoarseChunkState::Empty`, cap `lod_radius_coarse`, recenter unload-first e `slots_starved` sticky.
- **Fase 3 — Testes e Validação (`CLR-05`..`CLR-06`)**: testes unitários, replay `--full-teardown` (`0` warnings de esgotamento, `0 VUIDs`, `untracked_frees = 0`) e docs.

## 5. Critérios de Aceite

1. `python tools/sim/lod_coarse_sim.py` e `cargo test -p vox-engine -- voxel_lod::tests` passando.
2. `spirv-val --target-env vulkan1.4 bin\lod.spv` e `rspirv-reflect` verdes.
3. Replay `--full-teardown` sem nenhuma ocorrência de `pool de slots coarse esgotado`, `0 VUIDs`, `untracked_frees = 0`.
4. `BLK-51` removido de `docs/obsidian/tracking/backlog.md` e documentação raiz atualizada.
