# save-region-streaming — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-r8u8pi`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: `SRS-07` (PC do Ruan)
- **Bloqueios e achados**:
  - Validado na nuvem: `vox-save` 27 testes; `vox-engine` 333 passam e 8 falham só por falta de `slangc` e `bin/game.vpack`.
  - Save sintético de 1.000 regiões (16 mil edições em cada): RAM do conteúdo de +143 MiB com tudo carregado para +1,4 MiB com uma região; abrir leva 0,52 s; gravar leva 8 ms.
  - Nome de bloco fora da paleta passou a ser tratado como arquivo corrompido: recua para a gravação anterior, em vez de recusar a abertura.

---

## Fase 1 — Disco

- [x] **SRS-01 — Abrir sem reter e gravar só mudanças**
  - **Escopo**: `vox-save/src/storage.rs`: `OpenedWorld` sem regiões, `SaveDirectory::read_region`, `SaveSession::commit` com mudanças por região.
  - **Validação**: `cargo test -p vox-save -q`.

## Fase 2 — Donas

- [x] **SRS-02 — Worker**
  - **Escopo**: `world_regions.rs` (portão de regiões), `world_edits.rs`, `voxel_multiblock.rs`, `voxel_worker.rs`, `voxel_lod.rs`.
  - **Validação**: `cargo test -p vox-engine region -q`.
- [x] **SRS-03 — Líquidos**
  - **Escopo**: `voxel_fluid_worker.rs`: `RestoreRegion`, `ExtractRegion` e bloqueio de escoamento para região ausente.
  - **Validação**: `cargo test -p vox-engine region -q`.
- [x] **SRS-04 — ECS**
  - **Escopo**: `stateful_voxel.rs`, `mob.rs`, `chunk_ticker.rs`, `world_save/ecs_state.rs`.
  - **Validação**: `cargo test -p vox-engine region -q`.

## Fase 3 — Controle

- [x] **SRS-05 — Ciclo das regiões**
  - **Escopo**: `world_save/catalog.rs`, `world_save/region_content.rs` e `world_save/residency.rs`.
  - **Validação**: `cargo test -p vox-engine world_save -q`.
- [x] **SRS-06 — Gravação parcial**
  - **Escopo**: `world_save/writer.rs`.
  - **Validação**: `cargo test -p vox-engine world_save -q`.

## Fase 4 — Fechamento

- [ ] **SRS-07 — Conferência no PC**
  - **Escopo**: mundo de teste grande; editar, afastar-se, voltar, salvar e reabrir; memória; Tracy; `--validation --full-teardown`.
  - **Validação**: critérios 3 e 4 do plano.
- [x] **SRS-08 — Documentação**
  - **Escopo**: `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md`, `manual-tecnico.md`.
  - **Validação**: revisão.
