# coarse-foliage — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-wz12kd`
- **Atualizado em**: 2026-12-26 16:45
- **Próximo passo**: `CFL-04`, no PC
- **Bloqueios e achados**: o `spirv-val` do Ubuntu (2025.1) acusa `PrimitiveTriangleIndicesEXT-07054` em `lod` e `render` também na `main`; não vem desta mudança.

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

- [ ] **CFL-05 — Atualizar a documentação**
  - **Depende de**: `CFL-04`
  - **Escopo**: especificação raiz, backlog, arquitetura e manual técnico.
  - **Validação**: revisão do texto contra o código.
