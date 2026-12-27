# save-region-streaming — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-r8u8pi`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: `SRS-07` (PC do Ruan)
- **Bloqueios e achados**:
  - Validado na nuvem: `vox-save` 27 testes; `vox-engine` 341 testes, com `slangc` e `bin/game.vpack`.
  - Jogo aberto na nuvem com placa simulada e sem desenhar a imagem: editar 5 blocos, afastar 1.300 blocos, voltar, salvar e reabrir preservou tudo, e as regiões saíram da RAM. Com um save de 1.500 regiões, a RAM na origem ficou em 5.039 MiB, contra 4.944 MiB com um save de 7 regiões (variação da placa simulada). Uma região a 51 mil blocos carregou do disco com os blocos certos, e as outras 1.499 mantiveram o conteúdo.
  - Ainda sem conferir no jogo aberto: mobs e estruturas (só nos testes automáticos), Tracy e validação do Vulkan.
  - Achado fora desta feature (BLK-95): a 51 mil blocos da origem, 9 chunks ficaram em `generating`, porque as exportações do mirror passam na frente da geração em `voxel_worker.rs`. Acontece igual sem mundo salvo, na nuvem; falta conferir no PC.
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
  - **Escopo**: mobs e estruturas ao afastar-se e voltar; Tracy; `--validation --full-teardown`. O restante passou na nuvem.
  - **Validação**: critérios 3 e 4 do plano.
- [x] **SRS-08 — Documentação**
  - **Escopo**: `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md`, `manual-tecnico.md`.
  - **Validação**: revisão.
