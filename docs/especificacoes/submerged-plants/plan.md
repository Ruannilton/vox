# submerged-plants — Plano

## 1. Objetivo

Espécies de vegetação podem nascer debaixo d'água, em uma faixa de profundidade escolhida no arquivo do mod. Algas e corais aparecem no fundo do oceano.

## 2. Escopo

- Campo `water_depth` em `vegetation/*.json`.
- Profundidade medida pela água que existe de fato no mundo gerado (`GeneratedWater`), coluna a coluna.
- Pilha de blocos cortada na superfície da água.
- Algas e corais em `mods/core`.

### Não escopo

- Formulário no Mod Studio (`BLK-83`).
- Água além de 1024 blocos da origem (`BLK-61`).
- Crescimento de plantas aquáticas durante o jogo.

## 3. Contratos e Arquitetura

### Campo `water_depth`

`{min, max, emerge}`, em blocos de água acima do chão.

| Caso | Onde nasce |
| --- | --- |
| campo ausente | só em terra seca |
| `min` omitido | vale 1: só submersa |
| `min: 0` | terra seca e água até `max` |
| `max` omitido | sem limite |

`emerge` (padrão `false`, só com `block`) deixa a pilha passar da superfície.

### Onde a profundidade é avaliada

- A GPU deixa de descartar colunas cobertas: `vegetation_candidates` avalia as outras condições em toda coluna, com `water_distance` 0 sob a água.
- A CPU remove as candidatas fora da faixa quando recebe a área, antes de guardá-la no `VegetationField`. O nível vem de `GeneratedWater`, a mesma fonte que desenha e simula a água; a altura do chão vem da GPU, então geradores próprios funcionam.
- `VegetationColumn.water_blocks` guarda os blocos cheios de água, usados para cortar a pilha.
- Nenhuma área é pedida antes de a água do mundo assentar. `FluidBridge` entrega `GeneratedWater` uma única vez à `voxel_worker`. Com fluidos desligados, o mundo é tratado como seco.

### Invariantes

- `.vpack`, `VegetationSiteRule` (80 B) e a saída da GPU não mudam. Pacotes anteriores continuam iguais.
- O resultado depende só da água gerada, não da simulada: é igual em qualquer ordem de carregamento e em mundos salvos.
- Planta não sólida colocada em chunk pronto não acorda a simulação de fluidos.
- Regras 4, 5, 8 e 12 do `AGENTS.md`.

## 4. Fases

- **Fase 1 — Regra (`SUB-01`..`SUB-02`)**: formato e filtro na CPU, shader.
- **Fase 2 — Mundo (`SUB-03`..`SUB-04`)**: água gerada na worker e conteúdo do `core`.
- **Fase 3 — Fechamento (`SUB-05`..`SUB-06`)**: documentação e validação no PC.

## 5. Critérios de Aceite

1. Testes dos crates alterados verdes, com 0 warnings.
2. `spirv-val --target-env vulkan1.4` aprova `vegetation_candidates`.
3. No jogo aberto, algas e corais no fundo do oceano e nenhuma planta de terra submersa.
4. `0 VUIDs`, `untracked_frees = 0` e captura Tracy sem regressão de quadro.
