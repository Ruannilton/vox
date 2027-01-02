# bounded-scenarios — Plano

## 1. Objetivo

Um mod entrega um cenário, como o mapa de um castelo, e o jogador fica preso à área dele por uma parede invisível. O mundo continua infinito por trás: o terreno em volta é gerado e visto normalmente.

Item `BLK-135` do backlog. Primeira evolução escolhida pelo Ruan em 2027-01-02, em [ADR-W2](../../decisoes/ADR-W2-limites-de-cenario.md).

## 2. Escopo

- **Cenário no mod**: `scenarios/<nome>.json` com semente, limites, ponto de início e regras.
- **Parede invisível**: o jogador não sai da caixa andando, pulando, nadando, empurrado ou teleportado.
- **Construções prontas**: o autor constrói em um mundo salvo e exporta os blocos para o cenário.
- **Abertura**: `--scenario <mod:nome>`, também com `--replay`, e escolha no launcher.

### Não escopo

- Mundo realmente finito, sem terreno em volta (`BLK-136`).
- Zonas, pontos marcados, teleporte e reinício pelo SDK para mini games (`BLK-137`).
- Salvar o progresso dentro de um cenário. Cada abertura começa do estado original.
- Exportar mobs, água e componentes de blocos. Nesta evolução vão só os blocos.
- Limitar mobs, água, explosões ou edições de mods.
- Cenas prontas de teste gráfico e de estresse, em [`stress-scenarios`](../stress-scenarios/plan.md).

### O que esperar do desempenho

- Memória, tempo de carga e quadro médio ficam iguais aos do mundo infinito: nada do streaming muda.
- O ganho para testes é a repetição: mesma semente, mesma construção, mesmo início e jogador sempre na mesma área. Ao andar entre chunks, a borda distante ainda pode carregar terreno.

## 3. Contratos e Arquitetura

### Situação atual

| Ponto | Hoje | Uso aqui |
| --- | --- | --- |
| `step_player_character_controller` (`ecs.rs`) | Único lugar que move o corpo do jogador a cada passo | Recebe o limite |
| `on_teleport_action`, `release_buried_player` e `restore_player_pose` | Colocam o jogador direto em uma posição | Recebem o mesmo limite |
| `mouse_press_at_body_with_rules` | Passa pelas permissões de quebrar e colocar | Recusa fora da caixa e com `edit_blocks: false` |
| `spawn_player` (`voxapp/events.rs`) | Coluna `(0, 0)` | Usa o início do cenário |
| `VoxelEngine::restore_region` | Entrega à worker e à água os blocos alterados de um save | Entrega os blocos do cenário, sem mudar shaders |
| `capture_for_reload` | Preserva alterações ao trocar a distância de visão | Mantém o cenário nesse caso, sem trabalho novo |

### Arquivos do mod

```
mods/meu_mod/scenarios/castelo.json
mods/meu_mod/scenarios/castelo.vscn   opcional
```

```json
{
  "name": "castelo",
  "title": "Castelo",
  "seed": 48213,
  "bounds": { "min": [-128, 60, -128], "max": [127, 190, 127] },
  "start": { "position": [0.5, 71, 20.5], "yaw": 180 },
  "content": "castelo.vscn",
  "edit_blocks": false,
  "time_of_day": 0.5
}
```

- Obrigatórios: `name`, `seed`, `bounds` e `start`. Padrões: sem `content`, `edit_blocks: true` e hora normal do mundo.
- `bounds` usa blocos e inclui os dois extremos. O valor de `y` pode ser `null` em `min` ou `max`, para não ter piso ou teto.
- A caixa precisa ter pelo menos 4 blocos por eixo, e o corpo do jogador em `start` precisa caber nela.
- `.vscn`: um arquivo com o manifesto e as regiões de `vox-save`, no formato que elas já têm. Blocos são identificados por nome. Limite de 4 milhões de blocos alterados.
- Campo desconhecido, arquivo ausente ou valor fora dos limites é erro no empacotamento e em `--check-content`. Bloco inexistente no `.vscn` é erro em `--check-content` e na abertura.
- `.vmod` e `.vpack` ganham as entradas `ScenarioJson` e `ScenarioContent`. Usar a próxima versão e as próximas seções livres na `main`.

### Limite do jogador

```rust
pub(crate) struct PlayerBounds {
    min: Vec3,
    max: Vec3,
}
```

- Novo `player_bounds.rs`, com uma função que limita um deslocamento e outra que limita uma posição. O limite vale para o corpo inteiro, não para o centro.
- O deslocamento desejado é cortado por eixo antes do teste de colisão: encostado na parede, o jogador ainda desliza por ela. A posição final é conferida de novo.
- Ao tocar piso ou teto, a velocidade vertical zera; sobre o piso invisível o jogador conta como apoiado e pode pular.
- Teleporte para fora vai ao ponto mais próximo dentro da caixa.
- Ao soltar o jogador preso em rocha, a busca por espaço livre respeita o teto; sem espaço, ele volta ao início.
- A parede não aparece e não bloqueia luz, visão, mobs, água nem objetos.

### Blocos do cenário

- Lidos e conferidos antes de criar a janela. Entregues por `restore_region`, uma vez por região, antes do primeiro `request_frame`: nenhum chunk é gerado sem eles.
- A semente do cenário substitui a do pacote, como já ocorre em mundos salvos.
- O restante do terreno vem do gerador. Se um mod mudar a geração, o terreno em volta da construção muda; o guia do autor avisa isso.

### Exportação

- `vox scenario export <pasta do mundo> --mod <pasta do mod> --name <nome>`, sem abrir o jogo nem usar GPU.
- Lê o save, mantém só blocos alterados dentro de `--min` e `--max`, grava `.vscn` e cria o JSON com a semente e a posição do jogador salvas. JSON existente não é sobrescrito.
- O mundo de origem é aberto só para leitura, e a exportação recusa um mundo em uso.

### Invariantes e limites

- Sem `--scenario`, nada muda no jogo, no render ou na geração.
- `--scenario` com `--save` é erro. Nenhum arquivo do cenário é alterado ao jogar.
- Regras 12 e 15 do `AGENTS.md`: os blocos chegam à worker por comando, e o limite roda no passo fixo, nunca no evento de janela.
- Zones Tracy: `scenario_load` e `scenario_restore`.

## 4. Fases

- **Fase 1 — Parede (`SCN-01`..`SCN-03`)**: formato, `--scenario` e limite do jogador. Já permite cercar uma área do mundo gerado.
- **Fase 2 — Construções (`SCN-04`..`SCN-05`)**: exportar um mundo salvo e abrir com os blocos dele.
- **Fase 3 — Acesso e fechamento (`SCN-06`..`SCN-07`)**: launcher, cenário de exemplo, documentação e validação.

## 5. Critérios de Aceite

1. O jogador não sai da caixa andando, correndo, pulando, nadando, empurrado por vento ou correnteza, nem por teleporte.
2. Encostado na parede, ele desliza por ela sem tremer nem travar.
3. Um castelo construído em um mundo salvo, exportado e aberto por `--scenario` tem os mesmos blocos, de perto e de longe.
4. Duas aberturas do mesmo cenário com o mesmo replay terminam com o jogador na mesma posição e os mesmos blocos alterados.
5. Sem `--scenario`, o replay padrão dá o mesmo resultado da `main`, sem regressão de tempo de quadro.
6. CI verde com 0 warnings; `0 VUIDs` e `untracked_frees = 0` com `--full-teardown`.
