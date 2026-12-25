# water-resting-state — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-74q2li`
- **Atualizado em**: 2026-12-25 17:50
- **Próximo passo**: `WRS-06`, junto com `FVS-05` e `FLH-20`
- **Bloqueios e achados**:
  - Rios em encosta viram sequências de poças, porque a água gerada não tinha apoio; resolvido em `river-terraces`.
  - Não existe água além de 1024 blocos da origem (`BLK-61`).
  - Corpos com mais de 32.768 células, como o lago de (-116, 140, -47), nivelam só pela simulação célula a célula (`BLK-62`).
  - Uma de várias execuções com `--full-teardown` terminou com `untracked_frees ram=1`; a causa provável é a corrida em `realloc` de `vox-tracy/src/memory.rs`, que já existia (`BLK-63`).

---

## Fase 1 — Nivelamento

- [x] **WRS-01 — Ligar o plano de vasos comunicantes ao jogo**
  - **Depende de**: —
  - **Escopo**: `voxel_fluid_equilibrium.rs`, `voxel_fluid.rs` e `voxel_fluid_worker.rs`: bricks que adormecem viram sementes, o plano move no máximo 48 unidades por célula e por substep, e recusas seguidas aumentam o intervalo entre buscas.
  - **Validação**: `cargo test -p vox-engine --lib voxel_fluid`.

## Fase 2 — Água gerada em repouso

- [x] **WRS-02 — Calcular o repouso da água gerada**
  - **Depende de**: —
  - **Escopo**: `voxel_water_settlement.rs`, executado no início da thread `vox-fluid-sim`.
  - **Medidas** (mundo de 2048x2048): colunas com água sem apoio ou mar faltando de 59.393 para 0; 2,2 s no perfil dev, fora da thread principal.
  - **Validação**: `cargo test -p vox-engine --lib voxel_water_settlement`; `python tools/sim/water_settlement_sim.py`.

- [x] **WRS-03 — Simular a partir do repouso e fora da bolha**
  - **Depende de**: `WRS-02`
  - **Escopo**: hidratação e leitura usam `GeneratedWater`; sólidos vêm do mirror, das edições lembradas ou do terreno gerado; chunks que saem da bolha seguem ativos até adormecer.
  - **Validação**: replay com poço ligado ao lago, jogador a 5 chunks de distância durante 20 s e retorno: 11 chunks simulados, massa constante em 7.126.299 e poço cheio na volta.

- [x] **WRS-04 — Desenhar a água gerada a partir do repouso**
  - **Depende de**: `WRS-02`
  - **Escopo**: `fluid_render.slang`, `voxel_fluid_gpu.rs` e `render_graph_bridge.rs`: quads planos por célula, 2.704 grupos finos ao redor da câmera e um grupo por coluna no resto da grade.
  - **Validação**: `python tools/sim/water_settlement_sim.py`; `slangc -O3` e `spirv-val --target-env vulkan1.4` em `fluid_render.spv`.

## Fase 3 — Fechamento

- [x] **WRS-05 — Conferir no jogo e comparar o custo**
  - **Depende de**: `WRS-01`, `WRS-03`, `WRS-04`
  - **Resultado** (Tracy, perfil dev, mesmo replay): quadro mediano na vista do mar de 12,1 para 12,4 ms; `DrawFluid` médio de 0,24 para 0,38 ms.
  - **Validação**: replays no lago (-116, 140, -47), no litoral e nos rios de (976, -48) e (-560, -976).

- [ ] **WRS-06 — Consolidar a documentação**
  - **Depende de**: `WRS-05`
  - **Escopo**: `00-especificacao-raiz.md`, `arquitetura.md` e `manual-tecnico.md`, que ainda não descrevem o sistema de fluidos.
  - **Validação**: revisão dos documentos contra o código.
