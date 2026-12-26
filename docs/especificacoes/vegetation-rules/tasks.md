# vegetation-rules — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-aoo5sr`
- **Atualizado em**: 2026-12-26 15:13
- **Próximo passo**: entrega concluída; continua em `BLK-83` (editor no Mod Studio) e `BLK-87` (custo no teleporte)
- **Bloqueios e achados**: na placa simulada do Linux, só criar os pipelines leva cerca de 8 minutos; as conferências no jogo são feitas no PC. No Vulkan, o resto `%` de inteiro negativo é indefinido (`OpSRem`): em coordenadas negativas a GPU deslocava os grupos. Usar divisão com correção, como em `vegetation_floor_div`.
- **Medido no PC (RTX 3050, `ab2f009`)**: 0 VUIDs, `untracked_frees` 0 e saída 0 no `--full-teardown`. Quadro médio de 4,45 / 4,36 ms (`main`: 4,46 / 4,27), p99 de 10,85 / 9,90 (10,10 / 10,70), p95 do teleporte distante de 9,23 / 7,19 (5,17 / 4,97), RAM de 888 / 853 MiB (734 / 712), VRAM +2,2 MiB. Criar os pipelines: 17,8 s na primeira abertura, 1,6 s nas seguintes.
- **GPU contra CPU**: em 2.689 áreas, nenhuma candidata da GPU faltou na CPU, nas 29 espécies. O cálculo da CPU supõe água, clima e solo favoráveis e ignora colunas submersas, então ele marca mais que a GPU; esse excesso não foi conferido coluna a coluna.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Formato

- [x] **VEG-01 — Levar `vegetation/*.json` do mod ao `.vpack`**
  - **Depende de**: —
  - **Escopo**: `VmodEntryKind::VegetationJson`, `vox_mod`, `vox_pack` (registro, nomes qualificados, overrides, validação de referências), seção `VEGETATION_RULES` e versão 13 em `tools/vpack` e `crates/vox-vpack`.
  - **Validação**: `odin test tools/vpack`, `cargo test -p vox-vpack` e pacote gerado de `mods/core`.

- [x] **VEG-02 — Preservar as espécies no launcher e no Studio**
  - **Depende de**: `VEG-01`
  - **Escopo**: `vox-launcher-core/src/inspection.rs`, `tools/vox-mod-studio/src/{model,io}.rs`.
  - **Validação**: abrir e salvar um mod mantém `vegetation/` idêntica.

## Fase 2 — Escolha

- [x] **VEG-03 — Simular as duas fases em Python**
  - **Depende de**: —
  - **Escopo**: `tools/sim/vegetation_sim.py`.
  - **Validação**: `python tools/sim/vegetation_sim.py`.

- [x] **VEG-04 — Compilar regras e escolher vencedoras**
  - **Depende de**: `VEG-01`
  - **Escopo**: `crates/vox-vpack/src/vegetation.rs`.
  - **Validação**: testes de `spacing`, `avoid`, `near`, prioridade, empate e independência da ordem.

## Fase 3 — GPU

- [x] **VEG-05 — Marcar candidatas no shader**
  - **Depende de**: `VEG-03`, `VEG-04`
  - **Escopo**: `vegetation_candidates.slang`, `slang_linker.rs`, validador do Studio.
  - **Validação**: `spirv-val --target-env vulkan1.4` e reflexão.

- [x] **VEG-06 — Enviar e receber lotes de áreas**
  - **Depende de**: `VEG-05`
  - **Escopo**: `voxel_vegetation_gpu.rs`, buffers e semáforo de timeline.
  - **Validação**: comparação com as candidatas calculadas na CPU.

## Fase 4 — Mundo

- [x] **VEG-07 — Aplicar a vegetação nos chunks**
  - **Depende de**: `VEG-06`
  - **Escopo**: `voxel_vegetation.rs`, `voxel_worker.rs`, `voxel_edit.rs`, `voxel_multiblock.rs`.
  - **Validação**: testes de precedência, de recarga do chunk e de save sem edições de vegetação.

- [x] **VEG-08 — Levar as árvores ao LOD coarse**
  - **Depende de**: `VEG-07`
  - **Escopo**: `voxel_lod.rs`, `voxel_multiblock.rs`.
  - **Validação**: teste do carimbo coarse com as mesmas árvores do chunk completo.

- [x] **VEG-09 — Converter as plantas do `core`**
  - **Depende de**: `VEG-07`
  - **Escopo**: `mods/core/vegetation/`, `mods/core/biomes/`.
  - **Validação**: `vox --check-content`.

## Fase 5 — Fechamento

- [x] **VEG-10 — Consolidar a documentação**
  - **Depende de**: `VEG-09`
  - **Escopo**: `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md`, `manual-tecnico.md`, guia do modder.
  - **Validação**: revisão.

- [x] **VEG-11 — Medir e validar no PC**
  - **Depende de**: `VEG-09`
  - **Escopo**: jogo aberto, VUIDs, `--full-teardown` e captura Tracy.
  - **Validação**: `0 VUIDs`, `untracked_frees = 0` e comparação com a versão anterior.
