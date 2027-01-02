# bounded-scenarios — Plano

## 1. Objetivo

Um mod entrega um cenário fechado, como o mapa de um castelo, e o jogo carrega só ele: sem terreno gerado em volta e com limites definidos. Serve para mini games, mapas prontos e cenas repetíveis de teste de desempenho.

Item `BLK-135` do backlog. A escolha entre mundo finito e streaming com barreira está em [ADR-W2](../../decisoes/ADR-W2-cenarios-finitos-na-worker.md).

## 2. Escopo

- **Cenário no mod**: `scenarios/<nome>.json` com limites, regras e pontos de início, mais um arquivo `.vscn` opcional com os blocos e seres.
- **Mundo finito**: só existem os chunks da caixa do cenário. Nada é gerado fora nem dentro dela.
- **Residência**: se o cenário cabe na memória, fica carregado por inteiro e para de trabalhar; se não cabe, usa o streaming atual dentro da caixa.
- **Criação**: montar com blocos e estruturas do mod no JSON, construir no jogo e exportar, ou recortar uma área de um mundo gerado.
- **Mini games**: pontos e zonas com nome, aviso de cenário pronto, reinício e movimento do jogador pelo SDK.
- **Testes de desempenho**: `--scenario` com `--replay` e `--bench`, e início da medição só com tudo carregado.
- **Launcher**: escolher um cenário ao criar um mundo.

### Não escopo

Vai para o backlog se for pedido depois:

- Trocar de cenário com o jogo aberto, ou portal entre mundos.
- Caixa limitada sobre terreno gerado ao vivo. O recorte atende ao mesmo uso, com o terreno já pronto.
- Importar `.vox` do MagicaVoxel como cenário e editar blocos do cenário no Mod Studio.
- Multijogador, placar, itens e vida do jogador. Placar e regras ficam nos scripts e telas do mod; itens e vida dependem de `inventory-items` e `player-vitals`.

## 3. Contratos e Arquitetura

### Situação atual

| Ponto | Hoje | Efeito em um cenário |
| --- | --- | --- |
| `streaming_cursor_advance` e `CoarseLodManager` | Pedem todo chunk dentro de um raio em volta da câmera | É aqui que entra o limite da caixa |
| `CHUNK_GEN_FLAG_CLEAR_EMPTY` | Faz os shaders de geração devolverem ar | Já dá um chunk sem terreno, sem shader novo |
| `stamp_chunk_voxels` | Escreve até `32³` blocos por chunk, na geração | Já aceita o conteúdo inteiro de um chunk |
| `build_full_batch_stamps` | Pula os blocos quando `clear_empty` é verdadeiro | Precisa separar "sem terreno" de "esvaziado por edição" |
| `build_coarse_batch_stamps` | Pula quando a origem não é o terreno gerado | O terreno distante de um cenário sairia vazio |
| `WorldEditStore` | Um `HashMap<u16, u16>` por chunk | Um chunk cheio ocupa uns 320 KiB; o cenário precisa de armazenamento próprio, compacto |
| Consulta ao mirror fora do que carregou | Responde "desconhecido" e pede o chunk | Fora da caixa o pedido nunca seria atendido; a resposta precisa ser conhecida |
| `spawn_player` | Coluna `(0, 0)` na altura do terreno | Precisa do ponto de início do cenário |

### Arquivos do mod

```
mods/meu_mod/scenarios/castelo.json
mods/meu_mod/scenarios/castelo.vscn   opcional
```

```json
{
  "name": "castelo",
  "title": "Castelo",
  "bounds": { "min": [-128, 0, -128], "max": [127, 127, 127] },
  "content": "castelo.vscn",
  "fill": [{ "min": [-128, 0, -128], "max": [127, 3, 127], "block": "core:pedra" }],
  "structures": [{ "structure": "meu_mod:torre", "position": [0, 4, 0], "rotation": 90 }],
  "biome": "core:prado_florido",
  "environment": { "time_of_day": 0.5, "freeze_time": true },
  "rules": { "edit_blocks": false, "natural_mobs": false, "walls": true },
  "start": "patio",
  "markers": { "patio": { "position": [0.5, 4, 20.5], "yaw": 180 } },
  "zones": { "chegada": { "min": [-4, 4, -60], "max": [4, 10, -52] } }
}
```

- `bounds` usa blocos, inclui os dois extremos e é alinhado a chunks de 32. Limite: 64 × 16 × 64 chunks (2048 × 512 × 2048 blocos).
- Obrigatórios: `name`, `bounds`, `start` e ao menos um entre `content`, `fill` e `structures`. Em caso de sobreposição vale `structures`, depois `content`, depois `fill`.
- `structures` aceita estruturas `static` e `wfc` do mod, com `seed` opcional. Estruturas WFC usam o piso do cenário, sem consultar relevo.
- Campo desconhecido, bloco inexistente, marcador fora da caixa ou arquivo ausente é erro no empacotamento e em `--check-content`.

### Conteúdo `.vscn`

- Um arquivo único com os mesmos dados de um mundo salvo: paletas de nomes e regiões de `16³` chunks de `vox-save`, com mobs, componentes, estruturas e líquidos nas seções que já existem.
- Seção nova `SECTION_BASE_CHUNKS`: por chunk, um bloco único ou paleta local com índices de 1, 2, 4, 8 ou 16 bits. Chunk só de ar não é gravado.
- Blocos são identificados por nome, nunca por ID do `.vpack`.
- O empacotador leva o arquivo como dados, sem interpretá-lo. A engine confere versão, tamanho e soma de verificação.
- `.vmod` e `.vpack` ganham as entradas `ScenarioJson` e `ScenarioContent`. Usar a próxima versão e as próximas seções livres na `main` ao implementar.

### Módulos

| Módulo | Papel |
| --- | --- |
| `vox-vpack/src/scenario.rs` (novo) | Ler e validar o JSON |
| `vox-save/src/scenario.rs` (novo) | Ler e gravar `.vscn`; seção `BASE_CHUNKS` |
| `vox-engine/src/world_scenario.rs` (novo) | `ScenarioWorld`: caixa, regras, marcadores e conteúdo base por chunk |
| `vox-config` | Capacidades calculadas pela caixa |
| `voxel_worker.rs`, `voxel_lod.rs`, `voxel_multiblock.rs` | Limite, chunks sem terreno e conteúdo base |
| `voxel_mirror.rs`, `physics*.rs`, `voxel_edit.rs` | Resposta e edição fora da caixa |
| `voxel_fluid*.rs`, `biome_lookup.rs`, `mob_spawning.rs` | Água, bioma e mobs sem terreno gerado |
| `world_save/`, `vox-launcher-core`, `vox-launcher` | Mundos criados a partir de um cenário |
| `vox-mod-abi`, `vox-mod-sdk`, `sdk/c` | Funções e mensagens para mini games |

```rust
pub(crate) enum WorldSource {
    Generated,
    Scenario(Arc<ScenarioWorld>),
}

pub(crate) enum GenerationSource {
    Terrain,
    ScenarioContent,
    ClearedByEdits,
}
```

- `WorldSource` é escolhido na abertura e entra em `VoxelEngine::start`. Com `Generated`, o comportamento é o de hoje.
- `GenerationSource` substitui `GenerationTask.clear_empty`. `ScenarioContent` usa `CHUNK_GEN_FLAG_CLEAR_EMPTY` e recebe os blocos pelo carimbo; `ClearedByEdits` mantém o comportamento atual.

### Carga e residência

1. O cenário é lido e conferido antes de criar os buffers da GPU.
2. Chunks sem conteúdo entram direto como `EMPTY`, sem slot e sem trabalho na GPU.
3. Os demais passam pelo lote de geração com a flag de vazio: carimbo, `pack_chunk` e `export_mirror`. Os passes de relevo, decoração e minérios não são despachados.
4. Ordem dos blocos: alterações salvas, depois o conteúdo base. A primeira escrita prevalece, como hoje.

| Modo | Quando | Comportamento |
| --- | --- | --- |
| Inteiro | Caixa de até 32 × 8 × 32 chunks e pool dentro do orçamento de VRAM | Tudo no detalhe máximo; nada é descarregado; sem terreno distante |
| Por distância | Os demais casos | Raios do jogador, recortados pela caixa, com terreno distante |

- A caixa do modo inteiro é menor que o limite porque a grade de luz, de 64 × 16 × 64 chunks, acompanha a câmera: assim ela cobre o cenário a partir de qualquer ponto.
- Pool no modo inteiro: chunks com conteúdo + 25% + 256, até o total da caixa. A folga recebe construções em chunks vazios. O maior caso, 32 × 8 × 32 todo ocupado, pede 372 MiB.
- O modo por distância não pode usar mais slots que a caixa tem de chunks.

### Limites e regras

- **Fora da caixa**: o mirror responde ar sem pedir chunk. `walls` põe uma parede invisível nas quatro laterais e no topo para jogador e mobs.
- **Queda**: abaixo da caixa, o jogador volta a `start` e mobs são removidos.
- **Edição**: posição fora da caixa é recusada para todos. `edit_blocks: false` recusa só o jogador; mods continuam podendo alterar.
- **Água**: sem nível do mar, hidrologia, rios ou quedas geradas. As faces da caixa contam como sólidas para os líquidos.
- **Bioma**: o do cenário em toda a caixa. Quem usava a altura do terreno gerado passa a usar o mirror.
- **Desligados**: vegetação gerada, estruturas de bioma, áreas grandes, estradas e vida de cavernas. `natural_mobs` decide o nascimento natural.
- **Luz**: fora da caixa é céu em todas as direções, inclusive por baixo. O autor fecha o fundo se não quiser luz ali.

### Mundos criados a partir de um cenário

- Sem `--save`, `--scenario <mod:nome>` abre o cenário limpo e não grava nada. Aceita `--replay`.
- Com mundo salvo, o manifesto guarda `scenario: { id, payload_crc32 }` e só as diferenças são gravadas, como em `ADR-WS1`. Esses mundos usam `format_version = 2`, para uma versão antiga do jogo recusá-los em vez de gerar terreno; os demais continuam em 1.
- Mobs, líquidos e componentes do cenário entram uma vez por região. O manifesto guarda as regiões já iniciadas: sem isso, um mob derrotado voltaria ao recarregar.
- Cenário ausente impede a abertura, sem alterar arquivos. Cenário com outra soma abre com aviso, e as alterações continuam nas mesmas posições.

### API para mods

| Nome | Tipo | O que faz |
| --- | --- | --- |
| `vox:scenario_ready` | mensagem | Cenário carregado, com o hash do nome |
| `vox:scenario_reset` | mensagem | Cenário voltou ao estado inicial |
| `vox:scenario_zone_entered`, `vox:scenario_zone_exited` | mensagens | Jogador ou mob cruzou uma zona |
| `scenario_marker` | função | Posição e direção de um marcador |
| `scenario_reset` | função | Descarta alterações e recoloca seres e líquidos |
| `player_teleport` | função | Move o jogador para um ponto da caixa |

- O reinício refaz só os chunks alterados e acontece na worker, dona do mundo (regra 12).
- Chamadas fora de um cenário retornam erro, sem efeito. `player_teleport` também vale no mundo infinito.

### Invariantes e limites

- Regras 3, 4, 5, 7, 8, 12 e 14 do `AGENTS.md` continuam valendo; não há segundo caminho de streaming nem de render.
- Sem cenário, nenhum buffer, raio ou resultado de geração muda.
- Conteúdo base em RAM: no máximo 64 KiB por chunk, e um valor só quando o chunk é uniforme. É imutável e compartilhado por `Arc`.
- Mais de 255 blocos diferentes em um chunk é erro ao exportar e ao carregar, para não cair na regra 7.
- "Pronto" significa: todos os chunks carregados ou vazios, mirror da área de simulação pronto, nenhuma edição pendente e filas vazias. A luz e a água continuam se ajustando depois.
- Zones Tracy: `scenario_load`, `scenario_stamp_base`, `scenario_reset`; plot `scenario_resident_chunks`.

## 4. Fases

- **Fase 1 — Formato (`SCN-01`..`SCN-03`)**: ler, validar e empacotar cenários. Testável na nuvem.
- **Fase 2 — Mundo finito (`SCN-04`..`SCN-08`)**: abrir um castelo por `--scenario`, com limites, água e física corretos. Primeira versão utilizável.
- **Fase 3 — Medição (`SCN-09`..`SCN-10`)**: cenas de teste e comparação com o mundo infinito. Gate: só seguir se o ganho medido justificar o restante ou se o Ruan quiser os mini games de qualquer forma.
- **Fase 4 — Criação (`SCN-11`..`SCN-13`)**: exportar o que foi construído, recortar o mundo gerado e editar no Mod Studio.
- **Fase 5 — Mini games e mundos salvos (`SCN-14`..`SCN-16`)**: SDK, reinício, saves e launcher.
- **Fase 6 — Fechamento (`SCN-17`)**: documentação e validação final.

## 5. Critérios de Aceite

1. Um castelo de 256 × 128 × 256 blocos abre por `--scenario`, sem terreno em volta e sem nenhum passe de geração de relevo na captura Tracy.
2. Depois de pronto, 60 s andando pelo cenário inteiro não geram, descarregam nem recarregam chunks.
3. O pool de chunks desse castelo ocupa no máximo 24 MiB de VRAM.
4. Jogador, mobs, água e blocos não passam dos limites; cair devolve o jogador ao início.
5. Duas execuções do mesmo replay no mesmo cenário terminam com os mesmos blocos.
6. Exportar e reabrir um cenário preserva blocos, mobs, água e componentes.
7. Um mod de exemplo faz uma corrida com largada, chegada, tempo e reinício só com o SDK.
8. O mundo infinito gera chunks idênticos aos da `main` e não fica mais lento além da variação entre execuções.
9. CI verde com 0 warnings; `0 VUIDs` e `untracked_frees = 0` com `--full-teardown`.
