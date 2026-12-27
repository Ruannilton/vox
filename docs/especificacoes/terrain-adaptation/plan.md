# terrain-adaptation — Plano

## 1. Objetivo

Casas, povoados e castelos assentam no relevo com fundação e terreno ajustado, e caminhos ligam lugares próximos.

Item `BLK-103` do backlog, seção `evolucao`. Atende a ENG-06 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Regra `terrain_fit` por estrutura: preencher embaixo, cortar em cima e suavizar a borda.
- Limpeza do espaço interno de estruturas estáticas, hoje ignorada.
- Caminhos entre estruturas grandes vizinhas, com ponte sobre água.
- Vegetação afastada de construções e caminhos.

### Não escopo

- Terraplanagem grande: acima do limite de corte ou aterro, a estrutura não nasce.
- Mudar o leito de rios e lagos.

## 3. Contratos e Arquitetura

### Situação atual

- `emit_static_voxels` (`voxel_multiblock.rs`) pula as células de ar, então uma casa estática em encosta fica com terra dentro. Só as áreas WFC têm `carve_air`.
- As peças `surface` do WFC aceitam 1 voxel de desnível, e o plano de `wfc-structures` deixou a deformação do terreno de fora.

### Proposta

- **Módulos**: `voxel_multiblock.rs`, `structure_wfc.rs`, `voxel_large_areas.rs`, `voxel_vegetation.rs`, novo `structure_terrain_fit.rs`, novo `structure_roads.rs`; `vox-vpack`, empacotadores, Mod Studio.
- **Formato**: `"terrain_fit": {"mode": "none" | "foundation" | "level", "max_fill": 6, "max_cut": 4, "margin": 3, "foundation_block": "…"}` e `"carve_air": true` em estruturas estáticas.
- **Onde acontece**: na CPU, dentro do Stamp Buffer. A altura do chão vem das mesmas funções usadas pelo WFC. Nenhum shader muda, e o LOD coarse recebe o mesmo resultado.
- **Caminhos**: áreas grandes de regiões `256 × 256` vizinhas declaram pontos de saída. Um A* sobre a altura do terreno, em passo de 4 blocos, escolhe a rota. O resultado depende só da semente e do par de regiões.

### Invariantes e limites

- A margem conta no alcance de ativação da estrutura, para que nenhum chunk receba meia fundação.
- Precedência: edição do jogador, estrutura, terreno ajustado, caminho, vegetação.
- Estrutura sem `terrain_fit` gera exatamente os mesmos voxels de hoje.

**Depende de**: nenhum outro item.

## 4. Fases

- **Fase 1 — Assentamento (`TAD-01`..`TAD-04`)**: simular o ajuste do relevo; ler `terrain_fit` e `carve_air`; aplicar em estruturas estáticas e procedurais; aplicar em áreas WFC.
- **Fase 2 — Caminhos (`TAD-05`..`TAD-06`)**: traçar e carimbar caminhos; afastar a vegetação.
- **Fase 3 — Autoria (`TAD-07`)**: mostrar o ajuste no Mod Studio.
- **Fase 4 — Fechamento (`TAD-08`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Nenhuma flutuação, aterro solto ou terra dentro em 100 casas e 100 povoados.
2. Povoados vizinhos têm um caminho andável do começo ao fim.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: `multiblock_stamp_build` com no máximo 10% a mais.
