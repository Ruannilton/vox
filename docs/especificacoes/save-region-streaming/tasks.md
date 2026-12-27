# save-region-streaming — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-r8u8pi`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: `SRS-01`
- **Bloqueios e achados**: —

---

## Fase 1 — Disco

- [ ] **SRS-01 — Abrir sem reter e gravar só mudanças**
  - **Escopo**: `vox-save/src/storage.rs`: `OpenedWorld` sem regiões, `RegionStore::read`, `SaveSession::commit` com mudanças por região.
  - **Validação**: `cargo test -p vox-save -q`.

## Fase 2 — Donas

- [ ] **SRS-02 — Worker**
  - **Escopo**: `world_regions.rs` (portão de regiões), `world_edits.rs`, `voxel_multiblock.rs`, `voxel_worker.rs`, `voxel_lod.rs`.
  - **Validação**: `cargo test -p vox-engine region -q`.
- [ ] **SRS-03 — Líquidos**
  - **Escopo**: `voxel_fluid_worker.rs`: `RestoreRegion`, `ExtractRegion` e bloqueio de escoamento para região ausente.
  - **Validação**: `cargo test -p vox-engine region -q`.
- [ ] **SRS-04 — ECS**
  - **Escopo**: `stateful_voxel.rs`, `mob.rs`, `chunk_ticker.rs`, `world_save/ecs_state.rs`.
  - **Validação**: `cargo test -p vox-engine region -q`.

## Fase 3 — Controle

- [ ] **SRS-05 — Ciclo das regiões**
  - **Escopo**: `world_save/catalog.rs` e `world_save/residency.rs`.
  - **Validação**: `cargo test -p vox-engine world_save -q`.
- [ ] **SRS-06 — Gravação parcial**
  - **Escopo**: `world_save/writer.rs`.
  - **Validação**: `cargo test -p vox-engine world_save -q`.

## Fase 4 — Fechamento

- [ ] **SRS-07 — Conferência no PC**
  - **Escopo**: mundo de teste grande; editar, afastar-se, voltar, salvar e reabrir; memória; Tracy; `--validation --full-teardown`.
  - **Validação**: critérios 3 e 4 do plano.
- [ ] **SRS-08 — Documentação**
  - **Escopo**: `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md`, `manual-tecnico.md`.
  - **Validação**: revisão.
