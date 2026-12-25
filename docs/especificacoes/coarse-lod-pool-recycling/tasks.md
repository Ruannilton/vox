# coarse-lod-pool-recycling — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Simulação e Shaders

- [x] **CLR-01 — Estender `tools/sim/lod_coarse_sim.py` com testes de `EMPTY` e recenter**
  - **Depende de**: —
  - **Escopo**: adicionar `test_coarse_empty_flag_and_stamp_override` e `test_coarse_streaming_cap_and_sticky_starvation`.
  - **Validação**: `python tools/sim/lod_coarse_sim.py`.

- [x] **CLR-02 — Atualizar shaders Slang (`bindings`, `gpu_types`, `worldgen_lod`, `lod`)**
  - **Depende de**: `CLR-01`
  - **Escopo**: binding 34 `RWStructuredBuffer`, `result_flags` em `CoarseGenerationJob`, `batch_job_index` em `CoarseStampJob`, escrita em `worldgen_lod.slang` e limpeza em `lod_stamp_cells`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin\lod.spv`.

---

## Fase 2 — Runtime Rust

- [x] **CLR-03 — Atualizar `voxel_gpu.rs`, `voxel_engine.rs` e `voxel_multiblock.rs`**
  - **Depende de**: `CLR-02`
  - **Escopo**: `coarse_generation_jobs` com `create_host_random`, `invalidate_coarse_generation_jobs` em `WorkerGpuHandles` e preenchimento de `CoarseStampJob.padding` com `(job_base + task_index) as u32`.
  - **Validação**: `cargo check -p vox-engine`.

- [x] **CLR-04 — Implementar `CoarseChunkState::Empty`, cap `lod_radius_coarse` e recenter unload-first em `voxel_lod.rs`**
  - **Depende de**: `CLR-03`
  - **Escopo**: `CoarseChunkState::Empty`, leitura de `result_flags`, reciclagem imediata de slots vazios, banda de histerese real, recenter unload-first, `slots_starved` sticky e log atualizado.
  - **Validação**: `cargo check -p vox-engine`.

---

## Fase 3 — Testes, Replay e Documentação

- [x] **CLR-05 — Adicionar testes unitários em `voxel_lod.rs`**
  - **Depende de**: `CLR-04`
  - **Escopo**: testar `ready` para `Cached`/`Empty`, cap de geração vs. histerese e unload seguro de `Empty`.
  - **Validação**: `cargo test -p vox-engine -- voxel_lod::tests`.

- [x] **CLR-06 — Validar replay `--full-teardown` e atualizar documentação**
  - **Depende de**: `CLR-05`
  - **Escopo**: compilar `vox.exe --features tracy`, confirmar `0` warnings `pool de slots coarse esgotado`, `0 VUIDs`, `untracked_frees = 0`, remover `BLK-51` de `backlog.md` e atualizar `00-especificacao-raiz.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: todos os gates verdes.
