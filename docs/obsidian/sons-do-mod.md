---
id: SONS-DO-MOD
titulo: Sons em um mod
tipo: docs
ultima_atualizacao: 2026-12-31
---

# Sons em um mod

Este guia mostra como dar som a blocos, mobs, água, vento, biomas e construções. Tudo fica em `sounds/`, dentro da pasta do mod. O mod `core` usa exatamente este formato em `mods/core/sounds/`, então qualquer arquivo de lá serve de exemplo.

## As cinco peças

| Pasta | O que é |
| --- | --- |
| `sounds/assets/*.ogg` | Gravações em Ogg Vorbis |
| `sounds/patches/*.json` | Sons gerados por cálculo, sem gravação |
| `sounds/materials/*.json` | Como os blocos barram e refletem o som |
| `sounds/zones/*.json` | Ambiente contínuo de um bioma, caverna ou construção |
| qualquer outro `sounds/**/*.json` | Evento: o que tocar quando algo acontece |

O nome de um recurso é `mod:caminho`, sem a pasta do tipo e sem a extensão. O arquivo `sounds/assets/passos/madeira_1.ogg` do `core` se chama `core:passos/madeira_1`.

## Evento

```json
{
  "event": "block.step",
  "targets": ["core:oak_planks"],
  "layers": [
    { "asset": "core:passos/madeira_1" },
    { "asset": "core:passos/madeira_2" }
  ],
  "selection": "random",
  "gain": 0.8,
  "pitch_jitter": 0.1,
  "radius": 16
}
```

- `targets` aceita nomes e tags (`#core:tag`). O nome vence a tag, e a tag vence o som sem `targets`, que é o padrão do evento.
- Cada camada usa `asset` **ou** `patch`, com `gain` e `pitch` próprios.
- `selection`: `random` sorteia uma camada, `sequence` segue a ordem e `all` toca todas juntas.
- `category`: `ambience`, `effects`, `mobs`, `music` ou `ui`. Define qual volume do menu vale para o som.
- `radius` é a distância máxima em blocos (até 160). `cooldown_ms` evita repetição e `priority` decide quem fica quando as 64 vozes acabam.

| Grupo | Eventos |
| --- | --- |
| Blocos | `block.step`, `block.break`, `block.place`, `block.hit`, `block.collapse`, `block.interact` |
| Mobs | `mob.action.` + `idle`, `walk`, `graze`, `flee`, `chase`, `attack`, `drink`, `sleep`, `hurt`, `death`, `ambient`; `mob.anim.start`, `mob.anim.marker` |
| Água | `fluid.enter`, `fluid.exit`, `fluid.submerge`, `fluid.emerge`, `fluid.flow` |
| Vento | `wind.gust`, `wind.foliage_rustle`, `wind.aperture_whistle` |
| Zonas e interface | `zone.enter`, `zone.exit`, `ui.action` |

`mob.anim.marker` toca no instante marcado na animação. No Blockbench, basta um quadro-chave de som na faixa `effects`.

## Som gerado (`patches/`)

O campo `kind` escolhe o tipo:

- `modal`: batida em um material. Lista `modes` com `frequency`, `decay_seconds` e `gain`, mais o estalo inicial (`transient_*`).
- `noise`: vento, mar, rumor. `color` (`white`, `pink`, `brown`), `lowpass_hz`, `highpass_hz` e `modulation_*`.
- `granular`: chuva de grãos curtos, para água, folhas e insetos. `grains_per_second`, `grain_seconds`, `frequency_hz`, `noise` e `glide`.

## Material acústico (`materials/`)

`blocks` lista blocos ou tags. `absorption` abafa o eco, `reflectivity` o alimenta, `transmission` é quanto atravessa a parede e `lowpass_hz` corta os agudos do que atravessa.

## Zona (`zones/`)

```json
{
  "match": { "underground": true, "underwater": false },
  "priority": 10,
  "fade_seconds": 5,
  "layers": [
    { "patch": "core:rumor", "gain": 0.3 },
    { "patch": "core:gota", "gain": 0.2, "interval_seconds": [3, 11] }
  ]
}
```

- `match` combina `biomes`, `structures`, `underground`, `underwater` e `time_of_day`. Com `trigger_only: true`, a zona só liga por uma caixa ou por um mod.
- A zona de maior `priority` cobre as outras. Com `"blend": "add"`, ela soma em vez de cobrir.
- Camada sem `interval_seconds` toca sem parar; com ele, toca de vez em quando dentro da faixa. `wind` faz a camada seguir a força do vento.
- `on_enter` e `on_exit` tocam um som ao entrar e ao sair.

## Caixas dentro de uma construção

As propriedades da estrutura aceitam `trigger_boxes` (até 64), em blocos a partir da origem dela:

```json
"trigger_boxes": [
  { "min": [2, 0, 2], "max": [9, 5, 9], "zone": "core:estruturas/masmorra", "priority": 20, "fade_blocks": 2 }
]
```

## Pelo código do mod

```rust
use vox_mod_sdk::audio;

audio::play("meu_mod:sino", [10.0, 64.0, -3.0], 1.0);
audio::trigger_event("block.break", audio::ANY_TARGET, [10.0, 64.0, -3.0], 1.0);
```

- As duas funções devolvem `false` quando o som não existe ou passou do limite: 32 sons por mod em cada tick e 8 por região de 16 blocos.
- O componente `vox:audio_trigger_box` (`AudioTriggerBox`) cria uma caixa em volta de uma entidade. `sound_id` e `zone_id` dão os números que ele pede.
- As mensagens `vox:audio_zone_entered` e `vox:audio_zone_exited` avisam quando o jogador muda de zona.

## Pelo Mod Studio

A aba `Áudio` cria e edita as cinco peças sem escrever JSON:

- A lista separa eventos, materiais, zonas e sons gerados, com pastas. O painel de baixo guarda as amostras `.ogg`; `Importar .ogg` recusa outro formato.
- O botão de ouvir toca o item escolhido. Dá para ouvir como ao ar livre, em uma sala, em uma caverna, debaixo d'água ou atrás de uma parede. O desenho mostra o som já com esse ambiente.
- Em `Blocos` e `Mobs`, a seção `Áudio` mostra que som toca em cada ação e se ele veio do próprio item, de uma tag ou do som padrão. Dali dá para trocar, criar um som só para o item ou abrir na aba `Áudio`.
- Em `Mobs`, com uma animação escolhida, `Marcar som neste instante` prende um som ao tempo atual. Os riscos na barra de animação são os marcadores, e eles tocam junto com a reprodução.
- Em `Biomas`, a seção `Áudio` liga zonas ao bioma. Em `Estruturas`, `Áudio e caixas de som` liga zonas à construção inteira ou a caixas menores, desenhadas em 3D.

## Conferir

- `vox run -- --check-content` recusa nome errado, campo desconhecido e valor fora da faixa, e diz o arquivo.
- Com o jogo de debug aberto, `/api/audio` mostra as zonas ativas e os sons que tocam agora ([[api-de-debug]]).
- Só publique gravação cuja licença permita. No `core`, cada `.ogg` tem uma linha em `mods/core/sounds/CREDITOS.md`, e `tools/core_content/check.py` falha sem ela.
