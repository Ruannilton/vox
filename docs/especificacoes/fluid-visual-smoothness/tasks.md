# fluid-visual-smoothness — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-74q2li`
- **Atualizado em**: 2026-12-25 17:00
- **Próximo passo**: Ruan avaliar a velocidade da água; depois `FVS-05`
- **Bloqueios e achados**: a água se espalha mais devagar que antes (ver medidas em `FVS-01`); `EquilibriumPlanRunner::enqueue_seed` não é chamado por ninguém, então vasos comunicantes não nivelam em jogo.

---

## Fase 1 — Simulação

- [x] **FVS-01 — Suavizar fluxo lateral, corrente e queda**
  - **Depende de**: —
  - **Escopo**: `voxel_fluid.rs`: um único fluxo líquido por par (`net_lateral_flux`), corrente proporcional à capacidade livre do destino (`current_pull`) e queda livre com retenção de um terço por substep.
  - **Medidas** (harness fora do repositório; antes a cada 4 substeps, depois a cada 1): barragem, maior salto por atualização 0,79 para 0,46 de voxel e chegada de metade da água de 112 para 290 substeps; degrau 0,72 para 0,46; ralo de um voxel, saltos acima de 0,25 de 17237 para 4723.
  - **Validação**: `cargo test -p vox-engine --lib voxel_fluid`.

- [x] **FVS-02 — Distribuir substeps e publicação no tempo**
  - **Depende de**: `FVS-01`
  - **Escopo**: `voxel_fluid_worker.rs`: `FluidStepPacer` e `publish_interval`.
  - **Validação**: `cargo test -p vox-engine --lib voxel_fluid_worker`.

## Fase 2 — Imagem

- [x] **FVS-03 — Corrigir opacidade e cor da água**
  - **Depende de**: —
  - **Escopo**: `fluid_render.slang` grava a opacidade em `reveal`, e cor, absorção e opacidade vêm da `FluidDefinition`; saídas vazias gravam `0`; `alpha` de `water.json` em `0.86`.
  - **Validação**: `python tools/sim/fluid_shading_sim.py`; `slangc -O3` e `spirv-val --target-env vulkan1.4` em `fluid_render.spv` e `fluid_particles.spv`.

## Fase 3 — Fechamento

- [x] **FVS-04 — Conferir no jogo e comparar o custo com a `main`**
  - **Depende de**: `FVS-02`, `FVS-03`
  - **Escopo**: lago em bioma de neve em (-116, 140, -47) e poço de 7x7 aberto na margem, com o mesmo replay na `main` (6c1babe) e nesta branch.
  - **Resultado** (Tracy, perfil dev, 5681 quadros): quadro médio 5,89 ms nas duas; `fluid_sim_step` 1,24 para 1,55 ms por substep; publicações 365 para 1018, com intervalo mediano de 54,8 para 23,7 ms; `fluid_pack_delta` total 80 para 270 ms em 20 s; `untracked_frees = 0`.
  - **Validação**: replay com `--full-teardown` sem mensagem de validação e com `untracked_frees = 0`.

- [ ] **FVS-05 — Consolidar a documentação**
  - **Depende de**: `FVS-04`
  - **Escopo**: `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`, junto com `FLH-20`, porque esses documentos ainda não descrevem o sistema de fluidos.
  - **Validação**: revisão dos quatro documentos contra o código.
