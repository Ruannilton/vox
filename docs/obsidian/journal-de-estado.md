---
id: DOCS-JOURNAL
titulo: Journal de estado — guia de uso
tipo: docs
ultima_atualizacao: 2026-12-26
---

# Journal de estado — guia de uso

O journal grava em disco toda mudança de estado do jogo, como um dump da memória a cada tick que guarda só o que mudou. Cada jogador, mob, entidade, estrutura, chunk e buffer da placa de vídeo tem o seu próprio arquivo. Depois, o comando `vox journal` transforma a gravação em texto: o que mudou, de qual valor para qual valor, em que tick e em que ordem.

Use quando a pergunta for sobre o passado: *por que esta água vazou?*, *quem trocou este bloco?*, *como estava o jogador no tick 1204?* Para ver o jogo aberto agora, use a [[api-de-debug|API de debug]]; para tempo de quadro, use o Tracy.

O journal existe só na build de debug. Em `--release`, a flag, o código e o custo não existem.

## Começo rápido

```bash
vox run --journal
```

Jogue até o problema aparecer e feche o jogo. O log mostra a pasta da gravação ao abrir e um resumo ao fechar. Depois:

```bash
vox journal list debug/<versão>/journal/<data>_<hora>
vox journal timeline debug/<versão>/journal/<data>_<hora> --subject game/ --output linha.txt
```

No PowerShell, troque `vox` por `.\vox`; em outros shells, por `python tools/vox_cli`. Caminhos relativos partem de `bin/`, tanto no jogo quanto no conversor.

## Gravar

| Parâmetro | Efeito |
| --- | --- |
| `--journal` | Liga o journal na pasta padrão, `bin/debug/<versão>/journal/<AAAAMMDD_HHMMSS>/` |
| `--journal-dir <pasta>` | Liga o journal e grava na pasta indicada |
| `--journal-vram-mib <n>` | Quantos MiB de VRAM copiar por quadro. Padrão `64`; `0` desliga a cópia da VRAM |

### Com replay (recomendado)

O jogo grava a entrada do jogador em `bin/debug/<versão>/events/`. Reproduzir esse arquivo com o journal ligado repete a situação sem jogar de novo:

```bash
vox run --journal --replay <eventos.jsonl> --exit-after-replay
```

O journal não reproduz o jogo; quem reproduz é o `--replay`. O campo `replay` do sujeito `session` guarda qual arquivo foi usado, e `event_recording`, onde a entrada daquela sessão foi gravada.

### Custo

O jogo fica bem mais lento e a gravação cresce rápido. Medido em uma RTX 3050 Laptop, build de debug, com o replay padrão de 30 s:

| | Quadro mediano | p95 | Maior travada | Gravação |
| --- | --- | --- | --- | --- |
| Sem `--journal` | 3,4 a 3,6 ms | 6,8 ms | 25 ms | — |
| Com `--journal` | 25 ms | 142 ms | 8,5 s | 68 MiB, 12 mil arquivos |

As travadas de segundos acontecem ao abrir o mundo e em teleportes, quando milhares de chunks entram de uma vez e a fila do gravador enche. O replay segue o relógio, então durante uma travada os eventos se acumulam e chegam juntos no quadro seguinte: deixe alguns segundos de `Wait` depois de abrir e de cada teleporte. Para diminuir o custo:

- `--journal-vram-mib 0` quando a dúvida não envolver a placa de vídeo;
- um replay curto;
- raios menores em `[streaming]` e `[lod]`, em um arquivo passado por `--config`.

Nada é descartado: se o disco não acompanhar, o jogo espera. Se o disco encher ou falhar, o jogo continua, a gravação para e o log mostra o erro. Apague as pastas que não usar mais; elas não vão para o git.

## O que há na pasta

```
session.vjl        versão, linha de comando, replay, configuração, nomes de blocos e mobs
game.vjl           entrada (teclas, mouse, comandos), bloco mirado, bloco selecionado
player.vjl         jogador e câmera
mobs/              um arquivo por mob
entities/          um arquivo por entidade de bloco (tocha, forno, pavio) ou física
structures/        um arquivo por estrutura colocada no mundo
chunks/            um arquivo por chunk, com o nome x_y_z
vram/              um arquivo por buffer da placa de vídeo
```

Cada arquivo é um **sujeito**, identificado por `tipo/nome`, como `player/player` ou `chunk/3_-1_7`. Quando um mob morre ou um chunk é descarregado, o arquivo registra a saída. Se o chunk voltar, continua no mesmo arquivo.

Enquanto o jogo está aberto, os sujeitos do mesmo tipo dividem um arquivo (`chunks.vjl`, `vram.vjl`…), porque criar milhares de arquivos durante o jogo causava travadas de segundos. Ao fechar, o jogo os separa nas pastas acima, o que leva alguns segundos em gravações grandes. O `vox journal` lê as duas formas. Gravações da versão 1 do formato não são lidas.

### Campos

| Sujeito | Campos principais |
| --- | --- |
| `session/session` | `version`, `command_line`, `replay`, `event_recording`, `config.*`, `block_name.<id>`, `mob_species.<id>`, `structure_name.<id>` |
| `game/game` | `target.*` (bloco mirado), `gameplay.*` (bloco selecionado, contadores), `input.*` (teclas), `mob_spawner.*`; eventos `input_*` |
| `player/player` | `transform.*`, `previous_transform.*`, `velocity.linear`, `player_controller.*`, `camera.*` |
| `mob/…` | `species.id`, `transform.*`, `mob_vitals.*`, `mob_brain_state.*`, `mob_navigation.*`, `mob_perception.*`, `mob_diet.*`, `mob_fear.*`, `mob_animation_*.*` |
| `entity/…` | `voxel_position.value`, `voxel_block_id.value`, `fuel_burner.*`, `light_animator.*`, `explosive_fuse.*`, `rigid_body.*` |
| `structure/…` | `header.*` (posição, rotação, limites, blocos), `entity.*` (componentes da entidade da estrutura); eventos `structure_*` |
| `chunk/x_y_z` | `record.*` (estado no streaming, slot, geração, visível), `mirror.*` (`blocks`, `heights`, `edit_seq`, `pending`), `fluid.*` (`mass`, `flow`, `id`, `storage`, `active_bricks`); eventos `edit_requested`, `edit_rejected`, `voxel_edited`, `chunk_loaded`, `chunk_unloaded` |
| `vram/<buffer>` | `bytes`, `size`, `slot_bytes` (tamanho por chunk, quando o buffer é dividido em slots), `origin` (arquivo e linha que criou o buffer) |

Componentes criados por mods aparecem no sujeito da entidade, com os bytes em hexadecimal.

## Ler: `vox journal`

```
vox journal <comando> <pasta|arquivo.vjl> [opções]
```

| Comando | O que mostra |
| --- | --- |
| `list` | Cada sujeito com número de registros, primeiro e último tick e tamanho |
| `text` | As mudanças de cada sujeito. Com `--output <pasta>`, um `.txt` por sujeito |
| `timeline` | As mudanças de todos os sujeitos juntas, na ordem em que aconteceram |
| `state --tick <n>` | O estado completo de cada sujeito no fim do tick `n` |
| `separate` | Grava um `.vjl` por sujeito quando o jogo não fechou normalmente |

| Opção | Efeito |
| --- | --- |
| `--subject <texto>` | Só sujeitos cujo `tipo/nome` contém o texto. Pode repetir |
| `--field <texto>` | Só campos cujo nome contém o texto |
| `--from-tick <n>`, `--to-tick <n>` | Intervalo de ticks |
| `--max-cells <n>` | Células mostradas por array em cada registro. Padrão `64`; `0` mostra todas |
| `--output <caminho>` | Pasta (`text`) ou arquivo (`timeline`) de destino |

### Como ler uma linha

```
tick 494 +20.253567s #41753 chunk/-2_4_-1 [voxel_worker] mirror.blocks (-55,134,-7): core:grama → core:air
```

- **tick**: passo fixo da simulação.
- **+segundos**: tempo desde o início da gravação.
- **#número**: sequência global. É ela que ordena mudanças de arquivos diferentes.
- **[origem]**: a thread que gravou: `main`, `voxel_worker` (chunks), `fluid_worker` (água) ou `gpu` (VRAM).
- **campo: antes → depois**. Um campo novo mostra só o valor. Um evento mostra o nome e os seus dados.

Blocos aparecem pelo nome, com a posição no mundo. Um chunk `x_y_z` cobre de `x*32` a `x*32+31` em cada eixo; o bloco `(97, -20, 230)` está no chunk `3_-1_7`.

## Exemplo: quebrar um bloco ao lado da água

Neste replay, o jogador anda até a margem de um lago e quebra o bloco de grama que segura a água. `RemoveBlock` faz o mesmo pedido que o botão do mouse:

```
{"t": 0.5, "type": "Wait", "seconds": 5.0}
{"t": 6.0, "type": "TeleportTo", "position": [-49.5, 137.0, -6.5]}
{"t": 6.2, "type": "Wait", "seconds": 6.0}
{"t": 12.5, "type": "KeyPress", "key": 87}
{"t": 12.75, "type": "KeyRelease", "key": 87}
{"t": 13.5, "type": "LookAt", "target": [-54.5, 134.5, -6.5]}
{"t": 13.6, "type": "Wait", "seconds": 2.0}
{"t": 15.7, "type": "RemoveBlock", "position": [-55, 134, -7]}
{"t": 15.8, "type": "Wait", "seconds": 5.0}
{"t": 20.9, "type": "CloseRequested"}
```

```bash
vox run --replay poca.jsonl --exit-after-replay --journal-dir debug/poca
vox journal timeline debug/poca --subject game/ --subject player/ --subject chunk/-2_4_-1 --subject vram/ --max-cells 4
```

Trechos da saída (o mundo muda com a versão do jogo e com os mods, então as posições podem variar). O jogador anda:

```
tick 300 +17.021595s #30725 game/game [main] evento input_KeyPress: timestamp_seconds=12.5205629, key=87
tick 302 +17.023739s #30734 player/player [main] transform.position: (-49.5,136.80154,-6.5) → (-49.5,136.80165,-6.6)
```

O bloco é quebrado: a entrada, o pedido com a causa e o bloco trocado no chunk.

```
tick 491 +20.216942s #41639 game/game [main] evento input_RemoveBlock: timestamp_seconds=15.715931, vector=(-55,134,-7), block_id=0
tick 493 +20.219640s #41656 chunk/-2_4_-1 [main] evento edit_requested: world_voxel=(-55,134,-7), block_id=0, cause=player
tick 493 +20.252813s #41744 chunk/-2_4_-1 [main] evento voxel_edited: world_voxel=(-55,134,-7), old_block_id=1, new_block_id=0, cause=player
tick 494 +20.253567s #41753 chunk/-2_4_-1 [voxel_worker] mirror.blocks (-55,134,-7): core:grama → core:air
```

A água começa a sair: a massa cai na borda do lago e surge água embaixo.

```
tick 495 +20.268682s #41839 chunk/-2_4_-1 [fluid_worker] fluid.id (-56,132,-5): 0 → 1
tick 495 +20.268682s #41839 chunk/-2_4_-1 [fluid_worker] fluid.mass (-58,134,-9): 1024 → 1012
tick 495 +20.274451s #41849 chunk/-2_4_-1 [fluid_worker] fluid.id (-55,130,-4): 0 → 1
```

E a edição chega à placa de vídeo, no slot do chunk:

```
tick 493 +20.293944s #41877 vram/occupancy_pool [gpu] bytes [13558332]: 0x000004f0 → 0x000004d0
```

A última linha tem tick 493 e aparece depois das de tick 495 porque os bytes da VRAM só podem ser lidos quando a GPU termina o quadro. O tick é o do quadro copiado; a sequência é a da leitura.

## Receitas

**Quem mudou este bloco?** Ache o chunk pela divisão por 32 (arredondando para baixo) e procure os eventos:

```bash
vox journal timeline <pasta> --subject chunk/3_-1_7 | findstr "97,-20,230"
```

O evento `edit_requested` traz `cause`: `player`, `mob`, `explosion`, `growth`, `spread`, `support_collapse`, `structure`, `script` ou `ticker`.

**Como estava o jogador no momento do erro?**

```bash
vox journal state <pasta> --tick 1204 --subject player/
```

**Por que o mob parou?**

```bash
vox journal timeline <pasta> --subject mob/mob_57_0 --field mob_navigation
```

**Por onde a água passou?**

```bash
vox journal timeline <pasta> --subject chunk/ --field fluid.mass --from-tick 1200 --to-tick 1400
```

**Duas execuções do mesmo replay divergiram?** Converta as duas com `text --output` e compare as pastas. Compare os valores, não os tempos: `+segundos` e `#sequência` mudam entre execuções, e a hora em que a worker e a água avançam também pode mudar alguns ticks.

**A GPU recebeu a edição?** Compare o chunk com o slot dele. `record.slot` diz o número do slot e `slot_bytes` o tamanho de cada um; o conteúdo começa no byte `slot × slot_bytes` de `vram/occupancy_pool`, `vram/material_plane_pool` e `vram/chunk_headers`.

**O jogo travou.** A gravação perde no máximo cerca de 250 ms e fica agrupada por tipo. Para ter um arquivo por sujeito, use `vox journal separate <pasta>`. O conversor avisa que o arquivo está truncado e mostra tudo que veio antes.

## Limites

- **Tick das outras threads.** Chunks e água rodam em threads próprias. O tick gravado é o da simulação no momento da cópia, então o efeito pode aparecer alguns ticks depois da causa. A água de um lago gerado com o mundo só ganha campos `fluid.*` quando algo mexe perto dela; antes disso ela está parada e não muda. Vários passos da água entre duas cópias aparecem como uma mudança só.
- **VRAM em rodízio.** Copiar toda a VRAM a cada quadro não é possível. A cada quadro, dentro do limite de `--journal-vram-mib`, vão primeiro os slots dos chunks editados ou recém-gerados, depois os buffers de até 1 MiB e depois uma parte dos maiores, em rodízio. Uma mudança em um buffer grande pode aparecer quadros depois de acontecer.
- **Fora da gravação:** imagens e buffers do tamanho da tela (G-buffer, reservatórios de luz), que mudam por inteiro a cada quadro.
- **Buffers com o mesmo nome** recebem um número: `instances`, `instances_2`. O campo `origin` diz onde cada um foi criado.
- Não use gravações com journal para medir desempenho.

## Estender

O formato fica em `crates/vox-journal`, sem dependência da engine. A captura fica em `crates/vox-engine/src/debug/journal/`.

- **Novo componente do ECS:** uma entrada `component!` em `ecs_capture.rs`. A lista de campos é conferida pelo compilador: um campo novo no componente exige um campo novo ali.
- **Novo buffer de VRAM:** todo `GpuBuffer` de armazenamento entra sozinho, com o nome `arquivo_linha`. Para um nome legível, inclua o campo em `name_buffers!` no fim da criação.
- **Novo evento ou sujeito:** `session.writer.submit(...)` com `JournalChange::Event` ou `JournalChange::Update`, sempre em `#[cfg(debug_assertions)]`.

Detalhes do formato binário: `docs/especificacoes/state-journal/plan.md`.
