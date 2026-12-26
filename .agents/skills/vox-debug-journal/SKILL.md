---
name: vox-debug-journal
description: >-
  Grava e lê o journal de estado do Vox (build de debug): toda mudança de
  jogador, mobs, entidades, estruturas, chunks, fluidos e VRAM, com valor
  anterior, valor novo e tick. Use para descobrir quando, em que ordem e por
  qual causa um estado mudou, para reconstruir o estado de um tick passado ou
  para comparar duas execuções do mesmo replay. Para consultar o estado atual
  do jogo aberto, prefira vox-debug-api; para tempo de quadro e gargalos,
  prefira vox-performance-analysis.
---

# Journal de Estado do Vox

Guia completo, com todos os campos e receitas: [docs/obsidian/journal-de-estado.md](../../../docs/obsidian/journal-de-estado.md).

## 1. Gravar

Só funciona em build de debug; em `--release` a flag não existe. Prefira reproduzir o problema com replay: a gravação fica repetível e menor.

```bash
python tools/vox_cli run --journal --replay <arquivo.jsonl> --exit-after-replay
```

- `--journal-dir <pasta>`: grava nessa pasta (também liga o journal). Padrão: `bin/debug/<versão>/journal/<AAAAMMDD_HHMMSS>/`.
- `--journal-vram-mib <n>`: VRAM copiada por quadro (padrão 64). Use `0` quando a dúvida não envolver a placa de vídeo: a gravação fica bem menor e mais rápida.
- Caminhos relativos partem de `bin/`.
- O jogo fica cerca de 7 vezes mais lento e trava por segundos ao abrir e em teleportes. No replay, deixe alguns segundos de `Wait` depois de cada um. Não use gravações dele para medir desempenho.

## 2. Ler

Comece amplo e vá filtrando; uma linha do tempo sem filtro pode ter milhões de linhas.

```bash
python tools/vox_cli journal list <pasta>
python tools/vox_cli journal timeline <pasta> --subject game/ --subject player/
python tools/vox_cli journal timeline <pasta> --subject chunk/3_-1_7 --from-tick 1200 --to-tick 1260
python tools/vox_cli journal state <pasta> --tick 1204 --subject chunk/3_-1_7 --field fluid.
python tools/vox_cli journal text <pasta> --output <pasta-de-texto>
```

1. `list` mostra os sujeitos (`tipo/nome`), os ticks cobertos e quais mudaram mais.
2. `timeline --subject game/` acha o tick da entrada, da ação ou do evento.
3. `timeline` com o chunk, o jogador ou o mob e uma janela curta de ticks mostra a cadeia de efeitos.
4. `state --tick <n>` mostra o estado completo no fim daquele tick.

`--field <texto>` filtra pelo nome do campo. `--max-cells 0` mostra todas as células de um array (o padrão corta em 64).

## 3. Interpretar

- Ordem entre arquivos: use `#sequência`, que é global. O `tick` das threads de chunk e de fluido é o tick da thread principal no momento da cópia; uma consequência pode aparecer alguns ticks depois da causa.
- Causa: `edit_requested` traz `cause`; o chunk muda depois, em `mirror.blocks`, e a água em `fluid.mass`.
- Chunk `x_y_z` cobre os blocos de `x*32` a `x*32+31` em cada eixo.
- Linhas `[gpu]` trazem o tick do quadro copiado, mas saem depois, quando a GPU termina: não conclua que a VRAM mudou por último.
- Chunk com água sem `fluid.*`: água gerada com o mundo e ainda parada. Os campos surgem quando algo mexe perto dela.
- VRAM não é uma foto completa por quadro: o que mudou e os buffers pequenos vêm primeiro, os demais em rodízio. O valor de um trecho é o da última cópia dele, não necessariamente o do tick pedido.
- Aviso de arquivo truncado: o jogo caiu durante a gravação. Tudo antes do ponto indicado vale.

## 4. Relatar

Cite o tick, a sequência, o sujeito e o campo, com a linha do conversor. Diga o que foi observado e o que é dedução. Não commite gravações.
