# fluid-visual-smoothness — Plano

## 1. Objetivo

Deixar a transferência de massa entre voxels de água gradual na tela e tornar a superfície da água reconhecível sobre qualquer bloco, inclusive neve.

## 2. Escopo

- Fluxo lateral líquido por par de células, com corrente proporcional à capacidade do destino.
- Queda livre dividida entre substeps.
- Substeps distribuídos no tempo, com publicação adaptada ao custo de empacotamento e à fila da GPU.
- Correção do alvo `reveal` no WBOIT da água e uso da `FluidDefinition` em cor e opacidade.

### Não escopo

- Ligar `EquilibriumPlanRunner::enqueue_seed` ao worker (hoje nenhum ponto da engine chama essa função).
- Interpolação temporal da superfície na GPU.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `crates/vox-engine/src/voxel_fluid.rs`, `crates/vox-engine/src/voxel_fluid_worker.rs`, `src/assets/shaders/fluid_render.slang`, `src/assets/shaders/fluid_particles.slang`, `mods/core/fluids/water.json`, `tools/sim/fluid_shading_sim.py`.
- **Estruturas, componentes e interfaces**: `net_lateral_flux`, `current_pull`, `FluidStepPacer`, `publish_interval`.
- **Invariantes e limites**: massa total exata; no máximo `FLUID_SUBSTEPS_PER_TICK` substeps por despertar, descartando atraso; com deltas pendentes na GPU a publicação volta ao intervalo do tick; `reveal` recebe a opacidade, porque o blend é `ZERO` / `ONE_MINUS_SRC_COLOR`.

## 4. Fases

- **Fase 1 — Simulação (`FVS-01`..`FVS-02`)**: solver e ritmo.
- **Fase 2 — Imagem (`FVS-03`)**: shader e simulador.
- **Fase 3 — Fechamento (`FVS-04`)**: jogo, Tracy e documentação.

## 5. Critérios de Aceite

1. Testes unitários de `vox-engine` verdes.
2. `python tools/sim/fluid_shading_sim.py` com contraste mínimo sobre neve e `spirv-val --target-env vulkan1.4` sem erros.
3. `0 VUIDs` e `untracked_frees = 0`.
4. Captura Tracy sem regressão de frame time.
