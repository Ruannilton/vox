# streaming-hitch-and-vram — Plano

## 1. Objetivo

Terreno aparece antes depois de um teleporte, a geração de minérios deixa de segurar a GPU por mais de 5 ms por lote e o jogo usa menos VRAM, sem mudar o mundo gerado nem a imagem.

Base de comparação: `main` 0.1.265 (e0f0a5f), medida no PC do Ruan (RTX 3050 Laptop, 1600×900, Ultra, release com Tracy).

| Medida | `main` 0.1.265 |
|---|---|
| Último chunk completo após o 1º teleporte (replay de terra) | 7,8 s |
| `GenerateOres`, maior lote | 19,7 ms |
| Lotes de `GenerateOres` acima de 5 ms (replay de terra) | 5 |
| VRAM rastreada, `vox_profiling.ini` / `vox.ini` do Ruan | 1071 / 2048 MiB |

## 2. Escopo

- **Terreno antes da água**: a escavação dos rios e o assentamento da água passam a ter uma vaga cada no `JobSystem`. A água de um bloco não segura mais o terreno do seguinte.
- **Cópia do mirror em passe próprio**: os shaders de geração deixam de escrever em memória visível ao processador; um passe no fim do lote copia o chunk em ordem contígua.
- **Atalhos da geração de minérios e da decoração**: regras, âncoras e grupos que não podem produzir nada saem cedo.
- **VRAM**: remoção de `special_voxel_records` (ninguém lê) e teto nas filas de desenho e de rejeitados do Hi-Z, com medição do uso real.

### Não escopo

- Dividir lotes de geração pelo tempo de quadro (próximo passo se ainda houver lotes longos).
- Mudar raio de visão, qualidade ou qualquer opção do jogador.
- Otimizações de luz global, luz direta e fluidos.

## 3. Contratos e Arquitetura

### Hidrologia

- `voxel_hydrology_stream.rs`: `HydrologyStage { Carve, Settle }` com estado `in_flight` por estágio; `next_carve` e `next_settle` substituem `next_step`. `stop_and_wait` espera os dois estágios.
- Prioridade: `Simulation` para escavar bloco dentro de `window_reach`; `Background` para o resto. `build_carved_tiles_with_jobs` e `terrace_river_beds_with_jobs` recebem a prioridade.
- O descarte de blocos distantes usa a câmera atual, não a do início do passo.
- `voxel_large_areas.rs`: os planos de estruturas grandes, que também liberam chunks, usam `Simulation`.

### Mirror

- `voxel.slang`: entrypoint `export_mirror` (`numthreads(64,1,1)`, despacho 32 × tasks × 1). Cada grupo copia 1024 voxels contíguos de `temporary_dense_chunks` para `mirror_export_ring` na ordem `y | z << 5 | x << 10`.
- Ordem do lote: geração → decoração → minérios → carimbos → `export_mirror` e `pack_chunk`. Todo lote com ao menos uma task com `mirror_ring_slot >= 0` passa pelo passe.
- Sincronização: barreira compute→compute antes do passe (a mesma do empacotamento) e compute→host depois dele.

### Atalhos

- Regra de minério ignorada se `[altitude_min, altitude_max]` não cruza o chunk.
- Âncora ignorada se está a mais de `ORE_MAX_VEIN_REACH = 7` voxels do chunk em algum eixo.
- Grupo de `decorate_underground` termina se não tem voxel sólido abaixo da superfície.

### Filas

- `config.rs` e `constants.slang`: `WORK_ITEM_CAPACITY_LIMIT = 1 << 20` e `COARSE_WORK_ITEM_CAPACITY_LIMIT = 1 << 19`. Capacidade = `min(visíveis × itens por chunk, teto)`, igual em Rust e Slang.
- Rejeitados cheios não perdem geometria: o item segue na fase 1. Fila de desenho cheia perde geometria, então a engine lê o contador de cada quadro, mostra o pico no Tracy (`work_items_full`, `work_items_coarse`) e avisa no log na primeira vez que passar do teto.
- O teto só fica se o pico medido nas configurações usadas for no máximo metade dele.
- `provisioned_device_bytes` passa a somar os rejeitados do Hi-Z.

### Água parada

- A auditoria e a simulação leem a massa de um chunk de água não carregado em `dormant_store` ou, sem registro lá, na água gerada. Um vizinho lateral com diferença de até `FLUID_LATERAL_EQUILIBRIUM_THRESHOLD` não é carregado nem acorda a borda.
- Página descartada parada volta parada; só a que tinha blocos ativos, ou veio de um mundo salvo, acorda inteira.
- Edição que não muda a solidez conhecida do voxel não avisa a água.

### Invariantes

- Mundo gerado idêntico bit a bit (dense e mirror).
- Regras 4, 5, 7 e 8 do `AGENTS.md`.

## 4. Fases

- **Fase 1 — Terreno antes da água (`SHV-01`..`SHV-02`)**: gate nos testes de `voxel_hydrology_stream`.
- **Fase 2 — Geração sem cópia espalhada (`SHV-03`..`SHV-05`)**: gate no simulador e na compilação dos shaders.
- **Fase 3 — VRAM (`SHV-06`..`SHV-08`)**: gate nos testes de configuração e no pico medido.
- **Fase 4 — Fechamento (`SHV-09`..`SHV-11`)**: documentação, comparação no PC e correção da água parada.

## 5. Critérios de Aceite

1. CI verde no Windows e no Linux.
2. `tools/sim/mirror_export_sim.py` passa.
3. `0 VUIDs` (com `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0`.
4. Na comparação com a `main` 0.1.265, no mesmo PC e replay: carga depois do teleporte menor, nenhum quadro médio pior fora da variação entre repetições, VRAM menor e mesma imagem.
