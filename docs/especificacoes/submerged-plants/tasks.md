# submerged-plants — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-zsvx2w`
- **Atualizado em**: 2026-12-26 20:35
- **Próximo passo**: entrega concluída; o formulário no Mod Studio continua em `BLK-83`
- **Bloqueios e achados**: no mundo padrão o fundo do oceano fica entre 50 e 80 blocos; a faixa de 3 a 20 é a encosta da costa. Boas áreas para olhar: perto de (-590, -340) e (-190, -200).
- **Conferido no PC (RTX 3050, `299a49f`)**: algas e corais nos três pontos do mar; 893 blocos de planta lidos pela API, todos com água; nenhuma planta de terra submersa em 588 colunas de costa. 0 VUIDs, `untracked_frees` 0 e saída 0 no `--full-teardown`. A água leva 2,7 a 2,9 s para assentar.
- **Medido no PC**: quadro médio de 4,35 / 3,99 ms (`main` 0.1.135: 4,45 / 4,36), p99 de 9,20 / 9,22 (10,85 / 9,90), p95 do teleporte distante de 5,96 / 5,27 (9,23 / 7,19), pico de RAM de 921 / 917 MiB (888 / 853). A segunda captura teve um quadro de 49,7 ms no carregamento inicial, sem causa investigada.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Regra

- [x] **SUB-01 — Ler `water_depth` e filtrar candidatas pela profundidade**
  - **Depende de**: —
  - **Escopo**: `crates/vox-vpack/src/vegetation.rs`, `tools/sim/vegetation_sim.py`.
  - **Validação**: `cargo test -p vox-vpack vegetation` e `python tools/sim/vegetation_sim.py`.

- [x] **SUB-02 — Avaliar colunas submersas no shader**
  - **Depende de**: `SUB-01`
  - **Escopo**: `src/assets/shaders/vegetation_candidates.slang`.
  - **Validação**: `spirv-val --target-env vulkan1.4`.

## Fase 2 — Mundo

- [x] **SUB-03 — Levar a água gerada à vegetação**
  - **Depende de**: `SUB-01`
  - **Escopo**: `voxel_fluid_worker.rs`, `voxel_water_settlement.rs`, `voxel_vegetation.rs`, `voxel_vegetation_gpu.rs`, `voxel_worker.rs`.
  - **Validação**: `cargo test -p vox-engine --lib`.

- [x] **SUB-04 — Criar algas e corais do `core`**
  - **Depende de**: `SUB-03`
  - **Escopo**: `mods/core/vegetation/`.
  - **Validação**: pacote gerado e contagem de plantas por profundidade no mundo padrão.

## Fase 3 — Fechamento

- [x] **SUB-05 — Consolidar a documentação**
  - **Depende de**: `SUB-04`
  - **Escopo**: guia do modder, `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md`, `manual-tecnico.md`.
  - **Validação**: revisão.

- [x] **SUB-06 — Medir e validar no PC**
  - **Depende de**: `SUB-04`
  - **Escopo**: jogo aberto, VUIDs, `--full-teardown` e captura Tracy.
  - **Validação**: `0 VUIDs`, `untracked_frees = 0` e comparação com a versão anterior.
