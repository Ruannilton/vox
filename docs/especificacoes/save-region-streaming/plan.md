# save-region-streaming — Plano

## 1. Objetivo

Um mundo salvo grande abre e roda com a mesma memória de um pequeno: só ficam na RAM as regiões do save perto do jogador. Item do backlog "Save lido do disco sob demanda".

## 2. Escopo

- Ler cada região (16³ chunks) quando o jogador se aproxima e soltá-la quando ele se afasta.
- Gravar sem precisar das regiões que não estão na RAM: elas continuam no manifesto pelo arquivo já existente.
- Guardar comprimida, até a próxima gravação, a região alterada que saiu da RAM.

### Não escopo

- Mudar o formato em disco. Manifesto e regiões continuam na versão 1, legíveis pela versão anterior do jogo.
- Regravar sozinho as regiões soltas. Com `autosave_minutes = 0`, elas ocupam RAM, comprimidas, até o jogador salvar.

## 3. Contratos e Arquitetura

### Donos

| Parte | Dona | Ao carregar | Ao soltar |
| --- | --- | --- | --- |
| Alterações de blocos e estruturas criadas | `voxel_worker` | `RegionCommand::Restore` | `RegionCommand::Extract` |
| Blocos com componentes, estruturas, mobs e ticks | main (ECS) | direto nos registros dormentes | `extract_region_records` |
| Líquidos e sólidos alterados | `vox-fluid-sim` | `FluidCommand::RestoreRegion` | `FluidCommand::ExtractRegion` |
| Conteúdo de mods ausentes e seções desconhecidas | `RegionCatalog` | thread `world_save_read` | thread `world_save` |

### Ciclo de uma região

```
ausente -> lendo -> residente -> fechando -> soltando -> ausente
                        ^            |
                        +- reaberta -+
```

1. **Lendo**: a main pede à thread `world_save_read` as regiões a até `load_radius` chunks da câmera, das mais próximas para as mais distantes. Região sem arquivo entra vazia, sem passar pela thread.
2. **Residente**: a main entrega o conteúdo ao ECS, aos líquidos e à worker, nessa ordem. A worker só gera um chunk completo se todas as regiões a até `MAX_WFC_EXTENT_XZ` dele estiverem residentes, porque uma estrutura pode cruzar a divisa. O LOD coarse exige só a região do próprio chunk.
3. **Fechando**: além de `release_radius`, a worker para de gerar na região e avisa quando nenhum chunk dela estiver ativo.
4. **Soltando**: a main retira a parte do ECS e pede as outras duas. A thread `world_save` codifica a região; se for igual ao arquivo, descarta, e se for diferente guarda os bytes comprimidos em `RegionCatalog::detached`.

`load_radius` = maior entre `lod_radius_coarse_unload` e `full_radius_unload` + alcance de estrutura, mais 1. `release_radius` = `load_radius` + 8. A distância é da câmera à caixa da região.

### Gravação

- Todos os pedidos às donas (restaurar, extrair, capturar) saem da main e são atendidos em ordem. Por isso uma gravação vê cada região inteira ou não a vê.
- A gravação leva a lista de regiões residentes. As residentes são recodificadas; as guardadas em `detached` são escritas como estão; as demais mantêm a referência do manifesto.
- Dado capturado fora das residentes (edição pendente longe do jogador, estrutura criada por mod) é unido ao conteúdo já gravado da região, lido na hora.
- Mob vivo em região ausente faz a região ser lida antes da gravação, para não duplicar.

### Falhas

- A abertura continua lendo e conferindo todas as regiões, uma por vez, sem guardá-las. Região ou manifesto inválido recua para a gravação anterior, como hoje. Bloco fora da paleta passa a contar como região inválida.
- Região que falha depois da abertura não é gerada nem regravada: aquele trecho fica vazio, o menu avisa e a leitura é repetida a cada 5 s.

### Invariantes

- Sem `--save`, a worker e os líquidos não têm portão de regiões e nada muda.
- A regra 12 é mantida: só a worker altera `WorldEditStore`.
- Zones Tracy: `save_region_read`, `save_region_restore`, `save_region_extract`, `save_region_detach`; plots `save_regions_resident` e `save_regions_detached`.

## 4. Fases

- **Fase 1 — Disco (`SRS-01`)**: abrir sem reter regiões, ler uma região, gravar só mudanças.
- **Fase 2 — Donas (`SRS-02`..`SRS-04`)**: restaurar e extrair por região na worker, nos líquidos e no ECS.
- **Fase 3 — Controle (`SRS-05`..`SRS-06`)**: ciclo das regiões e gravação parcial.
- **Fase 4 — Fechamento (`SRS-07`..`SRS-08`)**: memória, PC e documentação.

## 5. Critérios de Aceite

1. A memória com um save 10 vezes maior não cresce além do tamanho das referências do manifesto.
2. Um mundo gravado pela versão anterior abre com o mesmo conteúdo.
3. Editar, afastar-se, voltar, salvar e reabrir preserva blocos, componentes, estruturas, mobs e água.
4. `0 VUIDs`, `untracked_frees = 0` e tempo de quadro sem regressão.
