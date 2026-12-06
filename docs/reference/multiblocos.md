Este relatório consolida a arquitetura definida para o sistema de **Multiblocos** da engine voxel em **Odin + Vulkan 1.4 + Slang**, projetada para suportar estruturas de tamanho variável (como árvores que crescem ou galhos que se partem) sem comprometer o pipeline de renderização *GPU-driven*.

---

## 1. Visão Geral e Separação de Responsabilidades

A premissa central da arquitetura é desacoplar o **armazenamento físico dos voxels** da **topologia lógica das estruturas**:

* **Chunks ($32^3$ na CPU e GPU):** Continuam armazenando apenas os IDs dos blocos em grade uniforme. Os shaders de *compute* e *mesh* permanecem agnósticos à existência de multiblocos, preservando *face culling* entre vizinhos, *bitmasks* de ocupação e *greedy meshing* sem *draw calls* extras.
* **Camada Lógica na CPU (`Multiblock_Registry`):** Gerencia metadados, estado de scripts, limites espaciais (`AABB_i32`) e conectividade interna das estruturas por meio de *handles* geracionais (`index` + `generation`).
* **Tabela Reversa Esparsa (`voxel_to_mb`):** Mapa hash (`map[World_Pos]Multiblock_Handle`) que garante busca em $O(1)$ quando um jogador ou evento interage com um voxel, sem poluir a paleta de blocos dos chunks nem gastar memória com terreno comum.
* **Bitmask de Ocupação Local (`occupancy_bits`):** Cada multibloco mantém um vetor compacto de `u64` representando apenas os voxels ativos dentro da sua própria `AABB_i32`. Isso permite executar algoritmos de conectividade inteiramente na cache L1 da CPU, sem consultar a memória dos chunks.

---

## 2. Dinâmica de Scripts e Integridade Estrutural

Cada instância de multibloco define um ponto de sustentação (`anchor: World_Pos`, como a base do tronco) e um estado interno (`script_state` e `next_tick`) para orientar comportamentos ao longo do tempo:

* **Crescimento Procedural:** O script calcula novas posições em coordenadas de mundo a partir de `anchor` e `bounds`, grava os blocos nos chunks correspondentes, expande a `AABB_i32` quando necessário e atualiza `occupancy_bits` e `voxel_to_mb`.
* **Detecção de Quebra (BFS 6-Conectado):** Ao destruir um voxel pertencente a um multibloco, o bit correspondente é limpo em `occupancy_bits` e uma busca em largura parte de `anchor`. Se a quantidade de voxels alcançados for menor que `voxel_count`, os bits não visitados identificam exatamente a sub-árvore desconectada.
* **Promoção para Entidade Dinâmica:** Voxels desconectados são removidos dos chunks (substituídos por `AIR`) e de `voxel_to_mb`, disparando *remesh* imediato. O conjunto destacado é convertido em uma **Entidade Voxel Dinâmica** (mini-grid rígido no sistema de física), permitindo queda livre e rotação fora da grade alinhada aos eixos até colidir com o solo (onde pode se desfazer ou re-voxelizar nos chunks).

---

## 3. Resolução de Edge Cases na Divisa entre Chunks

Estruturas que cruzam fronteiras de chunks ($X$, $Y$ ou $Z$) introduzem riscos de posse ambígua, falsos colapsos e falhas visuais nas bordas. A tabela abaixo resume as regras adotadas para mitigar cada cenário:

| Edge Case | Causa Técnica | Solução Arquitetural |
| --- | --- | --- |
| **Ownership ambíguo** | Um multibloco pode ocupar de 2 a 8 chunks simultaneamente. | O dono único é o `Multiblock_Registry` global (via `World_Pos`). Cada `Chunk` guarda apenas uma lista leve `intersecting_mbs` derivada de `[bounds.min >> 5 ..= bounds.max >> 5]`. |
| **Falso colapso estrutural** | Um galho que entra em um chunk ainda não carregado parece cortado. | **Trava de Fronteira Ativa:** Scripts e verificações de BFS só executam se **todos** os chunks no intervalo da `AABB_i32` do multibloco estiverem carregados. |
| **Dessincronização de remesh** | Crescimento ou queda altera múltiplos chunks no mesmo tick. | Agrupar mutações por `Chunk_Coord` e aplicar *dirty flags* em lote para que o *compute* e o *mesh shader* atualizem todos os chunks afetados juntos. |
| **Falha de culling na borda (`0` e `31`)** | Adicionar ou remover blocos na borda local altera a visibilidade da face adjacente. | Toda mutação em coordenada local `0` ou `31` em qualquer eixo marca também o chunk vizinho correspondente como *dirty*. |

---

## 4. Pipeline de Execução no Tick de Simulação

O processamento dos multiblocos deve ocorrer em quatro etapas sequenciais dentro do *tick* de simulação na CPU:

1. **Coleta de Mutações:** Eventos de destruição de blocos e ticks de crescimento consultam `voxel_to_mb` e enfileiram comandos `(World_Pos, New_Block_ID, Multiblock_Handle)`.
2. **Validação de Fronteira:** Para cada multibloco modificado, verifica-se a disponibilidade na memória de todos os chunks cobertos por `mb.bounds`; caso algum esteja ausente, a avaliação estrutural é adiada.
3. **Atualização Topológica:** Atualiza-se `occupancy_bits`. Em caso de remoção de blocos, roda-se o BFS a partir de `anchor` para isolar e destacar componentes desconectados para o módulo de física.
4. **Commit em Lote e Sincronização GPU:** As alterações finais de voxels são gravadas no *mirror* de colisão da CPU e na memória dos chunks, propagando as *dirty flags* (incluindo vizinhos de borda `0`/`31`) para a fila de upload Vulkan e reconstrução via shaders.

---

## 5. Roteiro Sugerido de Implementação

* **Fase 1 — Estruturas Base:** Implementar `Multiblock_Handle`, `Multiblock`, `Multiblock_Registry` e a tabela reversa `voxel_to_mb` com alocação orientada a dados.
* **Fase 2 — Bitmask e Conectividade:** Implementar o mapeamento de coordenadas locais para `occupancy_bits` (`[]u64`) e o algoritmo de BFS 6-conectado a partir de `anchor`.
* **Fase 3 — Integração com Chunks e Fronteiras:** Adicionar a lista `intersecting_mbs` nos chunks, a trava de fronteira ativa (`bounds >> 5`) e a propagação de *dirty flags* nas coordenadas `0` e `31`.
* **Fase 4 — Scripts e Física Dinâmica:** Conectar o agendamento de crescimento (`next_tick`) e a conversão de componentes desconectados em entidades rígidas no módulo de física.