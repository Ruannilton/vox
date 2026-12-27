# vegetation-teleport-cost — Plano

## 1. Objetivo

Reduzir o tempo que a `voxel_worker` gasta com vegetação e masmorras depois de um teleporte distante (`BLK-87`), sem mudar onde nada nasce.

## 2. Escopo

- Nomes de blocos, paleta e parâmetros de cada estrutura preparados uma vez, no registro, e não a cada árvore.
- Instâncias WASM de estruturas vindas de um pool.
- Áreas WFC grandes montadas em thread própria.
- Replay de medição com o teleporte acima do terreno.

### Não escopo

- Colisão do jogador preso em rocha (`BLK-94`).
- Física de mobs, journal, saves e passagem primária de render.

## 3. Contratos e Arquitetura

- `WasmStructureBindings` (`wasm_runtime.rs`): dados fixos de uma estrutura, compartilhados por `Arc` entre as chamadas. Cada chamada continua com instância nova.
- `create_engine` (`wasm_runtime.rs`): pool de 4 instâncias; sem o pool, aloca sob demanda.
- `LargeAreaStream` (`voxel_large_areas.rs`): thread `vox-large-areas`. A worker pede as áreas que faltam a uma coluna, recebe o resultado e é a única que o insere no registro.
- Chunk completo, chunk coarse e vegetação só começam em uma coluna quando as áreas que a alcançam estão prontas. Quando uma área termina, a varredura recomeça.
- Cada pedido leva um retrato das tiles de hidrologia, então o resultado não depende de quando a thread roda.
- Sem paridade de worldgen na CPU, as áreas continuam montadas na worker.

### Invariantes

- Regras 4, 5, 12 e 14 do `AGENTS.md`.
- Mesmas plantas, árvores e masmorras em qualquer ordem de carregamento.

## 4. Critérios de Aceite

1. Testes do `vox-engine` verdes, com 0 warnings.
2. Hash das edições de vegetação igual antes e depois em três regiões.
3. `0 VUIDs`, `untracked_frees = 0` e `vegetation_resolve` menor na captura Tracy.
