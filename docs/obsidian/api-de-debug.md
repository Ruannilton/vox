---
id: DOCS-DEBUG-API
titulo: API de consulta em debug
tipo: docs
ultima_atualizacao: 2026-12-26
---

# API de consulta em debug

Com o jogo aberto, a API responde perguntas sobre o que está acontecendo **agora**: quantos chunks existem em cada estado, qual bloco ocupa uma posição, quantas árvores foram criadas, onde está o jogador. Ela é um pequeno servidor web dentro do próprio jogo e responde em JSON, então serve tanto para olhar no navegador quanto para um teste automático.

A API só lê. Ela não move o jogador, não edita blocos e não cria mobs. Para saber o que mudou ao longo do tempo, use o journal ([[journal-de-estado|Journal de estado]]).

## Primeira consulta

1. Abra o jogo pela build de debug: `vox run` (no PowerShell, `.\vox run`).
2. Espere o mundo aparecer. O `log.txt` mostra `API de depuração em http://127.0.0.1:8690/`.
3. Abra `http://127.0.0.1:8690/` no navegador. A resposta lista todas as rotas, com os parâmetros de cada uma.

No terminal, a mesma consulta pode ser feita de três formas:

```powershell
curl.exe "http://127.0.0.1:8690/api/player"
Invoke-RestMethod "http://127.0.0.1:8690/api/player"
python .agents/skills/vox-debug-api/scripts/vox_query.py /api/player
```

Mantenha as aspas quando a URL tiver `&`: sem elas, o terminal corta o endereço.

## Ligar, desligar e trocar a porta

| Situação | O que fazer |
| --- | --- |
| Uso normal | Nada. A API já vem ligada na build de debug. |
| Desligar | `vox run --no-debug-api` |
| Trocar a porta | `vox run --debug-api-port 9000` |
| Dois jogos abertos | O segundo encontra a porta ocupada, avisa no log e segue sem a API. Dê outra porta a ele. |
| Build de release (`--release`) | A API não existe no executável e as duas flags são ignoradas. |

O servidor só aceita conexões do próprio computador.

## Perguntas comuns

| Pergunta | Consulta | Onde olhar |
| --- | --- | --- |
| Quantos chunks há em cada estado? | `/api/chunks?limit=0` | `counts_by_state` |
| Quais chunks ainda estão sendo gerados? | `/api/chunks?state=generating` | `chunks` |
| O mundo terminou de carregar? | `/api/world` | `generation_queues.pending_tasks` e `batches_in_flight` em zero |
| Qual bloco está em (10, 64, -3)? | `/api/block?x=10&y=64&z=-3` | `block_name` |
| Há água nessa posição? | a mesma | `fluid` |
| Quantas árvores existem? | `/api/structures?handler=procedural_tree&limit=0` | `total` |
| Quantas de cada tipo? | a mesma | `counts_by_name` |
| Em qual chunk o jogador está? | `/api/player` | `chunk` (câmera) e `body_chunk` (corpo) |
| Para qual bloco ele está olhando? | `/api/player` | `target` |
| Quantos mobs de cada espécie? | `/api/mobs?limit=0` | `counts_by_species` |
| Que sons tocam agora e em que zona o jogador está? | `/api/audio` | `sounds` e `zones` |
| O dispositivo de som abriu? | `/api/audio` | `device` (`null` sem som) |
| Qual é a configuração em uso? | `/api/config` | `settings` e `effective` |
| Alguma edição foi rejeitada? | `/api/world` | `edits.rejected` |

## Regras das listas

`/api/chunks`, `/api/structures` e `/api/mobs` devolvem contagens e uma lista.

- `limit` define quantos itens vêm na lista: 100 por padrão, 1000 no máximo. `limit=0` traz só as contagens.
- `offset` pula itens, para ler uma lista longa em partes.
- `total` e as contagens respeitam os filtros, mas ignoram `limit` e `offset`.
- A ordem não muda entre consultas iguais: chunks por coordenada, estruturas por índice, mobs por identificador.
- Nomes aceitam a forma completa (`core:bushy_oak`) ou só o final (`bushy_oak`).

Cada resposta é um retrato de um instante. Entre a leitura de uma página e a da seguinte o mundo pode ter mudado.

## Rotas

Os exemplos vêm do jogo real e foram encurtados: `…` marca o que foi cortado.

### `/api/status`

Sem parâmetros. Mostra se o jogo está vivo e como ele está.

```json
{"version":"0.1.123","uptime_seconds":7.51,"frame":651,"tick":410,"frame_milliseconds":8.93,"gpu_milliseconds":6.61,"entity_count":63,
 "snapshot":{"visible_count":6932,"coarse_visible_count":25069,"loaded_count":20479,"camera_chunk":[0,2,0],"world_revision":651,…},
 "memory":{"ram":{"live_bytes":165037232,"live_count":13094,"untracked_frees":0},"vram":{…},"vram_blocks":{…},
           "process":{"working_set_bytes":475770880,"private_bytes":2599391232}}}
```

| Campo | Significado |
| --- | --- |
| `frame`, `tick` | Quadros desenhados e passos de simulação (60 por segundo) desde a abertura |
| `frame_milliseconds` | Tempo do último quadro, limitado a 250 ms |
| `gpu_milliseconds` | Tempo de GPU do último quadro medido; `null` se ainda não houve medição |
| `entity_count` | Todas as entidades do jogo, incluindo jogador, mobs e blocos com comportamento |
| `snapshot` | O retrato do mundo usado no quadro anterior; pode estar alguns quadros atrás de `/api/world` |
| `memory` | Memória acompanhada pela engine por grupo, e a do processo inteiro (só no Windows) |

### `/api/config`

Sem parâmetros. `settings` traz as opções como o jogador as pediu, separadas pelas seções do `vox.ini`. `effective` traz os valores que estão valendo, que podem ser menores quando a distância é reduzida para caber na memória da placa.

```json
{"preset":"Ultra","preset_label":"Ultra",
 "settings":{"streaming":{"vision":16,"generation":22,"unload":23,"simulation":3,…},"occlusion":{"hiz":true},…},
 "effective":{"radius_vision":16,"radius_simulation":3,"full_radius_generation":17,"resident_slots":25626,"mirror_pages":185,"pack_path":"game.vpack",…}}
```

`preset` é `null` quando as opções não correspondem a nenhum nível pronto.

### `/api/player`

Sem parâmetros.

```json
{"position":[0.5,93.8,0.5],"rotation":[-50.0,-90.0,0.0],"direction":[0.0,-0.766,-0.643],"chunk":[0,2,0],
 "body_min":[0.2,92.0,0.2],"body_chunk":[0,2,0],"velocity":[0.0,0.0,0.0],"grounded":true,"frozen":false,
 "selected_block":{"block_id":1,"block_name":"core:grama"},
 "target":{"result":"miss","voxel":null,"block_id":null,"block_name":null,"distance":null,"normal":null,"unknown_chunk":null}}
```

| Campo | Significado |
| --- | --- |
| `position`, `chunk` | Posição dos olhos (câmera) e o chunk que a contém |
| `body_min`, `body_chunk` | Canto inferior do corpo, na altura dos pés, e o chunk que o contém |
| `frozen` | `true` quando o jogador está parado à espera de um chunk que ainda não chegou |
| `target.result` | `hit` (há um bloco na mira), `miss` (nada ao alcance) ou `unknown` (o chunk ainda não está na memória; veja `unknown_chunk`) |
| `target.normal` | Face atingida; somada a `voxel`, dá a posição onde um bloco novo entraria |

### `/api/mobs`

| Parâmetro | Obrigatório | Valor |
| --- | --- | --- |
| `species` | não | Nome ou número da espécie |
| `limit`, `offset` | não | Ver [Regras das listas](#regras-das-listas) |

```json
{"total":8,"counts_by_species":{"core:herbivore_pilot":8},"offset":0,"limit":2,
 "mobs":[{"id":4294967233,"species":"core:herbivore_pilot","species_id":0,"position":[1.5,76.55,-6.5],"rotation":[0.0,0.27,0.0],"chunk":[0,2,-1],
          "vitals":{"health":1.0,"hunger":0.542,"fear":0.0,"energy":1.0},"action":"idle"},…]}
```

`action` é `idle`, `wander`, `graze`, `flee`, `chase`, `attack`, `follow`, `drink`, `sleep`, `go_to` ou `shelter`. Mobs de chunks descarregados ficam guardados fora do mundo e não aparecem.

### `/api/world`

Sem parâmetros. Mostra o trabalho interno da worker do mundo.

```json
{"revision":651,"camera_chunk":[0,2,0],"chunk_count":20479,"visible_chunk_count":10055,
 "slots":{"resident":25626,"free":13710,"retiring":0,"retiring_compute":0,"starved":false,"empty_chunks_active":8563,"saved_total":8563},
 "generation_queues":{"pending_tasks":0,"pending_exports":0,"pending_empty_transitions":0},"batches_in_flight":0,"highest_completed_compute_value":656,
 "mirror":{"pool_pages":185,"free_pages":62,"live_pages":123,"pending_retries":0,"materialized_total":123,"pool_misses":0,"ring_misses":480},
 "edits":{"queued":0,"pending_chunks":0,"applied":0,"noop":0,"rejected":0,"deferred":0},
 "structures":{"active":140,"created_total":140,"pending_mutations":0}}
```

| Campo | Significado |
| --- | --- |
| `revision` | Aumenta a cada mudança no conjunto de chunks |
| `slots.free` | Espaços livres para chunks na placa de vídeo |
| `slots.starved` | `true` quando faltou espaço e há chunks esperando |
| `slots.empty_chunks_active` | Chunks só de ar, que não gastam espaço |
| `generation_queues`, `batches_in_flight` | Trabalho pendente; tudo em zero significa mundo carregado |
| `mirror.pool_misses` | Vezes em que faltou página para copiar um chunk à memória principal |
| `edits` | Totais desde a abertura: aplicadas, sem efeito, rejeitadas e adiadas |

### `/api/chunks`

| Parâmetro | Obrigatório | Valor |
| --- | --- | --- |
| `state` | não | `generating`, `cached`, `renderable` ou `empty` |
| `limit`, `offset` | não | Ver [Regras das listas](#regras-das-listas) |

```json
{"total":20479,"counts_by_state":{"cached":1861,"empty":8563,"generating":0,"renderable":10055},"offset":0,"limit":2,
 "chunks":[{"coordinate":[-17,2,0],"loaded":true,"state":"cached","storage_slot_index":5248,"generation":1},…]}
```

| Estado | Significado |
| --- | --- |
| `generating` | Na fila ou sendo gerado pela placa de vídeo |
| `cached` | Pronto, mas fora da distância de visão |
| `renderable` | Pronto e dentro da distância de visão |
| `empty` | Só ar; não ocupa espaço, por isso `storage_slot_index` é `null` |

Com o filtro `state`, os outros estados aparecem com zero em `counts_by_state`.

### `/api/chunk`

`x`, `y` e `z` são obrigatórios e são coordenadas **de chunk**: a posição do bloco dividida por 32, arredondada para baixo. O bloco (-1, 70, 40) está no chunk (-1, 2, 1).

```json
{"coordinate":[0,2,0],"loaded":true,"state":"renderable","storage_slot_index":25625,"generation":1}
```

Um chunk que não está carregado responde `loaded: false`, com os demais campos em `null`.

### `/api/block`

| Parâmetro | Obrigatório | Valor |
| --- | --- | --- |
| `x`, `y`, `z` | sim | Posição do bloco no mundo, em números inteiros |
| `load` | não | `true` traz o chunk para a memória principal, se preciso, e espera até 2 s |

```json
{"position":[0,93,0],"local":[0,29,0],"chunk":{"coordinate":[0,2,0],"loaded":true,"state":"renderable",…},
 "available":true,"reason":null,"block_id":0,"block_name":"core:air","solid":false,
 "fluid":{"fluid_id":1,"fluid_name":"core:water","mass":1568,"fill_fraction":1.0,"flow_xz":[0.0,0.0]}}
```

Esse é o caso de água: o bloco é ar e o líquido vem em `fluid`. Em terra firme, `fluid` é `null` e o bloco aparece normalmente (`"block_id":18,"block_name":"core:gravel","solid":true`). `fill_fraction` vai de 0 a 1.

Quando o jogo não sabe a resposta, `available` é `false`, os campos do bloco são `null` e `reason` explica:

| `reason` | Significado | O que fazer |
| --- | --- | --- |
| `chunk_not_loaded` | O chunk está fora da distância de geração | Aproximar o jogador; `load=true` não ajuda |
| `chunk_generating` | O chunk ainda está sendo gerado | Repetir, ou usar `load=true` |
| `not_in_mirror` | O chunk existe só na placa de vídeo, longe do jogador | Usar `load=true` |

Com `load=true`, o chunk trazido fica na memória principal por pelo menos 3 segundos e a água dele passa a ser simulada nesse período. É o único caso em que uma consulta altera o jogo.

Há espaço para poucos chunks trazidos assim ao mesmo tempo: `mirror.free_pages`, em `/api/world`, mostra quantos cabem. Ao ler muitos chunks distantes, faça em grupos menores que esse número e espere 3 segundos entre eles; sem espaço, a resposta continua `not_in_mirror`.

### `/api/structures`

Árvores, cactos, masmorras e tudo o que nasce como estrutura.

| Parâmetro | Obrigatório | Valor |
| --- | --- | --- |
| `name` | não | Nome da estrutura, como `bushy_oak` |
| `handler` | não | Gerador usado. Todas as árvores do mod `core` usam `procedural_tree` |
| `tag` | não | Tag definida no mod |
| `limit`, `offset` | não | Ver [Regras das listas](#regras-das-listas) |

```json
{"total":120,"created_total":140,"counts_by_name":{"core:bushy_oak":12,"core:savanna_acacia":30,…},"counts_by_handler":{"core:procedural_tree":120},"offset":0,"limit":2,
 "structures":[{"index":0,"generation":1,"definition_index":19,"name":"core:procedural_tree","handler":"core:procedural_tree","anchor":[-7,136,119],"rotation_yaw":0,
                "bounds_min":[-16,134,111],"bounds_max":[1,160,130],"voxel_count":1506,"active_chunk_count":4,"instance_seed":3950262832},…]}
```

| Campo | Significado |
| --- | --- |
| `anchor` | Bloco de origem, na base da estrutura |
| `bounds_min`, `bounds_max` | Caixa que contém a estrutura |
| `voxel_count` | Blocos que ainda existem; diminui quando o jogador quebra um deles |
| `active_chunk_count` | Chunks carregados que a estrutura ocupa |
| `index` + `generation` | Identificam a instância; o mesmo `index` é reaproveitado com outra `generation` |

`created_total` ignora os filtros: conta todas as estruturas, não só as árvores.

## Erros

O corpo de um erro é sempre `{"error": "mensagem"}`.

| Código | Significado |
| --- | --- |
| 400 | Parâmetro ausente, desconhecido, repetido ou inválido. A mensagem diz qual. |
| 403 | O endereço usado não foi `127.0.0.1` nem `localhost`. |
| 404 | A rota não existe, ou ainda não há jogador no mundo. |
| 405 | Método diferente de `GET`. |
| 503 | O jogo não respondeu em 2 segundos, está fechando, ou há mais de 16 conexões abertas. |

## Uso em testes

`vox_query.py`, da skill `vox-debug-api`, faz a consulta, seleciona um campo e pode esperar uma condição. Ele usa só a biblioteca padrão do Python.

```powershell
$consulta = ".agents/skills/vox-debug-api/scripts/vox_query.py"
python $consulta /api/world --field generation_queues.pending_tasks --until "== 0" --timeout 60
python $consulta /api/block x=10 y=64 z=-3 --field block_name
python $consulta /api/structures handler=procedural_tree limit=0 --field total
```

- `--field` percorre a resposta por pontos; em listas, use o índice (`chunk.0`).
- `--until` aceita `==`, `!=`, `>`, `<`, `>=` e `<=`, e repete a consulta até a condição valer. Também espera o jogo terminar de abrir.
- Código de saída: `0` deu certo, `1` consulta inválida, `2` a condição não foi atingida no prazo, `3` o jogo não respondeu.

Um roteiro típico abre o jogo com `--replay`, espera o mundo carregar, consulta e compara. Prefira esperar por uma condição a esperar um tempo fixo.

## Limites

- **Blocos distantes**: a memória principal só guarda os blocos perto do jogador, na cópia chamada mirror ([[sistema-mirror-fisica|Mirror e física]]). Longe dali, `/api/block` responde `available: false`. Use `load=true` para trazer o chunk.
- **Árvores distantes**: as que aparecem só na malha simplificada do horizonte não são contadas, porque o jogo não cria uma instância para elas.
- **`created_total`** soma todas as estruturas desde a abertura do jogo. Uma árvore descarregada e recriada conta duas vezes.
- **Janela parada**: as rotas `status`, `config`, `player` e `mobs` são respondidas a cada quadro. Se o jogo parar de desenhar, elas devolvem 503. As demais continuam respondendo.
- **Memória de vídeo**: a API mostra o uso em bytes, não o conteúdo.

## Como funciona por dentro

A thread `debug_api` (`crates/vox-engine/src/debug/api/mod.rs`) recebe as conexões, mas não lê o estado do jogo. Ela coloca a pergunta em uma caixa de entrada (`QueryMailbox`, em `mailbox.rs`) e espera. Quem responde é a thread dona do dado: `render_frame` para jogador, mobs, configuração e tempos (`main_queries.rs`), e a worker do mundo para chunks, blocos e estruturas (`world_queries.rs`). Assim, a resposta nunca mistura dois momentos do mundo. Sem perguntas, o custo é uma leitura atômica por quadro.

Para criar uma rota:

1. Acrescente uma variante em `WorldQuery` ou `MainQuery`, conforme a thread dona do dado.
2. Escreva a resposta no arquivo correspondente, com um teste. Struct nova vai em `debug/state.rs`.
3. Registre caminho, descrição e parâmetros em `ROUTES` (`routes.rs`). A página inicial da API se atualiza sozinha.
4. Atualize este documento.
