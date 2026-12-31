---
name: vox-debug-api
description: >-
  Consulta o estado do Vox em execução pela API HTTP da build de debug: chunks por
  estado, bloco ou água em (x, y, z), árvores e outras estruturas, jogador, mobs,
  configuração, filas, tempos e memória. Use ao testar ou depurar o jogo aberto,
  conferir se uma mudança teve efeito no mundo, ou escrever um teste que precise ler
  ou esperar um estado do jogo. Para o histórico de mudanças ao longo do tempo,
  prefira vox-debug-journal; para medir desempenho, vox-performance-analysis.
---

# Consultar o Vox em execução

Guia completo, com todos os campos de cada rota: `docs/obsidian/api-de-debug.md`.

## Passo 1 — Garantir que o jogo responde

```powershell
python .agents/skills/vox-debug-api/scripts/vox_query.py /api/status --field version --until "!= null" --timeout 120
```

Se sair com código `3`, o jogo não está aberto ou está sem a API. Abra com `.\vox run` (build de debug; na de release a API não existe). Antes de abrir, confira se o Ruan já não está com o jogo aberto; não feche uma janela que você não abriu. Com outra instância aberta, use `--debug-api-port <porta>` no jogo e `--port <porta>` no script.

Na nuvem (Linux, sem GPU) o jogo não abre: registre a verificação como pendente.

## Passo 2 — Esperar o mundo

Espere por condição, nunca por tempo fixo:

```powershell
python .agents/skills/vox-debug-api/scripts/vox_query.py /api/chunks limit=0 --field counts_by_state.renderable --until "> 0" --timeout 60
python .agents/skills/vox-debug-api/scripts/vox_query.py /api/world --field generation_queues.pending_tasks --until "== 0" --timeout 60
```

## Passo 3 — Consultar

| Pergunta | Argumentos do script |
| --- | --- |
| Rotas e parâmetros | `/` |
| Chunks por estado | `/api/chunks limit=0` |
| Chunks em um estado (`generating`, `cached`, `renderable`, `empty`) | `/api/chunks state=generating` |
| Um chunk (coordenada de chunk, não de bloco) | `/api/chunk x=0 y=1 z=-2` |
| Bloco e fluido (coordenada de bloco) | `/api/block x=10 y=64 z=-3` |
| Árvores | `/api/structures handler=procedural_tree limit=0` |
| Outras estruturas | `/api/structures name=masmorra` ou `tag=<tag>` |
| Jogador | `/api/player` |
| Som (dispositivo, vozes, zonas, eco) | `/api/audio` |
| Mobs | `/api/mobs limit=0` ou `species=<nome>` |
| Configuração | `/api/config` |
| Slots, filas, mirror, edições | `/api/world` |
| Versão, tick, tempos, memória | `/api/status` |

`--field a.b` seleciona um campo; `--until "<operador> <valor>"` repete até valer. Saída `0` certo, `1` consulta inválida, `2` condição não atingida, `3` jogo sem resposta.

## Cuidados ao interpretar

- `/api/block` com `available: false` não significa ar: leia `reason`. Ar é `available: true` com `block_id: 0`.
- Muitos chunks distantes com `load=true` de uma vez esgotam o mirror e voltam `not_in_mirror`: leia em grupos menores que `mirror.free_pages` de `/api/world`, com 3 s entre eles.
- `load=true` em `/api/block` traz o chunk para o mirror e altera o estado observado. Não use quando a pergunta for sobre o próprio mirror.
- Água não é bloco: aparece em `fluid`, com `block_id` 0.
- Uma edição leva alguns quadros para ser aplicada. Espere o campo mudar com `--until`.
- `counts_by_state` obedece ao filtro `state`; para ver todos os estados, não filtre.
- Árvores vistas só no horizonte não têm instância e não entram na contagem.
- `settings` é o que o jogador pediu; `effective` é o que está valendo depois do ajuste à memória.
- 503 em `status`, `config`, `player` ou `mobs`, com `/api/world` respondendo, indica que o jogo parou de desenhar quadros.
- Em medição de desempenho, não consulte durante a captura.

## Criar uma rota

Variante em `MainQuery` ou `WorldQuery` (conforme a thread dona do dado, regra 12 do `AGENTS.md`), resposta com teste, item em `ROUTES` e atualização de `docs/obsidian/api-de-debug.md`. Detalhes no fim do guia.
