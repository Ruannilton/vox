# coarse-foliage — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-wz12kd`
- **Atualizado em**: 2026-12-26 20:10
- **Próximo passo**: `CFL-04` no PC, quando o Ruan liberar a máquina. Não integrar antes disso.
- **Falta no PC**: duas capturas Tracy da versão nova comparadas com a `main`; execução com `--validation --full-teardown` (VUIDs, sincronização, `untracked_frees`, código de saída); `spirv-val` do SDK (`C:\VulkanSDK\1.4.363.0\Bin`).
- **Conferido no PC (`fce8192` contra a `main` `cd01299`, 0.1.140)**: em imagens paradas, as copas aparecem até o horizonte na planície, nos pinheiros e na vista de cima, sem buraco novo no terreno. Pinheiros distantes perdem parte do formato de cone, as copas ficam mais quadradas e, a cerca de 8 chunks, algumas árvores aparecem metade detalhadas e metade em blocos. A transição em movimento não foi avaliada.
- **Base medida (`main` 0.1.140, duas capturas)**: quadro médio 3,90 / 3,95 ms, p99 8,92 / 8,91, p95 do teleporte distante 4,97 / 5,01, `LodWorkQueue` 0,141 ms, `multiblock_stamp_build_coarse` 0,586 / 0,605 ms em média, VRAM 882 MiB.
- **Medido na nuvem (CPU)**: montar uma árvore custa 0,27 a 0,41 ms (`main`: 0,23 a 0,27) e um lote de 64 chunks 1,4 a 2,3 ms (`main`: 1,0 a 1,4), com 9.419 células em vez de 6.486. A máquina oscila; o peso no jogo depende da captura.
- **Arquivos no PC**: `D:\Dev\projects\vox-copas-resultados` (`antes\`, `depois\`, `vistas.jsonl`, `shots.ps1`). Capturas da `main` em `D:\Dev\projects\vox-submersas\bin\debug\0.1.140\tracy\main_0140_a.tracy` e `main_0140_b.tracy`. A pasta `vox-submersas` ficou em `fce8192`, já compilada; o commit original dela é `299a49f`.
- **Bloqueios e achados**: o `spirv-val` do Ubuntu (2025.1) acusa `PrimitiveTriangleIndicesEXT-07054` em `lod` e `render` também na `main`; não vem desta mudança. As frestas de `BLK-86` aparecem nos mesmos lugares antes e depois.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Implementação

- [x] **CFL-01 — Estender a simulação coarse**
  - **Depende de**: —
  - **Escopo**: cobertura `Opaque`/`Cutout`, limiar, stamp que preserva célula ocupada e orçamento da região em `tools/sim/lod_coarse_sim.py`.
  - **Validação**: `python tools/sim/lod_coarse_sim.py`.

- [x] **CFL-02 — Agregar e desenhar blocos recortados nos shaders**
  - **Depende de**: `CFL-01`
  - **Escopo**: `worldgen_lod.slang`, `lod.slang`, `render.slang`, `lib/constants.slang`.
  - **Validação**: `slangc` e `spirv-val --target-env vulkan1.4`.

- [x] **CFL-03 — Contar voxels por célula nos stamps da CPU**
  - **Depende de**: `CFL-01`
  - **Escopo**: `voxel_multiblock.rs`: estruturas, vegetação e edições.
  - **Validação**: `cargo test -p vox-engine --lib -q`.

## Fase 2 — Conferência

- [ ] **CFL-04 — Conferir no jogo**
  - **Depende de**: `CFL-02`, `CFL-03`
  - **Escopo**: imagens antes e depois, `--validation`, `--full-teardown` e captura Tracy no PC.
  - **Validação**: critérios 3 a 5 do plano.

- [x] **CFL-05 — Atualizar a documentação**
  - **Depende de**: `CFL-03`
  - **Escopo**: especificação raiz, backlog, arquitetura e manual técnico.
  - **Validação**: revisão do texto contra o código.
