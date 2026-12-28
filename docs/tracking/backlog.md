---
id: backlog
titulo: Backlog consolidado
tipo: tracking
ultima_atualizacao: 2026-12-27
---

# Backlog consolidado

Lista única do que ainda precisa ser implementado na Vox Engine. Itens saem daqui quando viram diretório de feature em `docs/especificacoes/<slug>/` (com `plan.md` e `tasks.md`).

## Render e Shading

### Correção

| ID | Item | Notas |
| --- | --- | --- |
| BLK-89 | **Linha fina na água vista do alto** | No lago `(1728, 576)` aparece uma linha branca de 1 pixel e pontos alinhados; conferir se é a emenda entre a malha distante e a dos chunks simulados |

### Otimização

| ID | Item | Notas |
| --- | --- | --- |
| BLK-49 | **Visibility Buffer na passagem primária** | Emitir VisID 64-bit (`R32G32_UINT`) para blocos opacos e resolver materiais em compute, justificado junto com `BLK-09`. Adiado em 2026-12-27: a passagem primária custa 0,30 de 4,02 ms de GPU; reavaliar acima de 1 ms, de 20% do quadro ou com normal mapping |

### Feature

| ID | Item | Notas |
| --- | --- | --- |
| BLK-09 | **Normais e tangentes por atributo** | Substituir derivadas de tela nos templates/malhas `.vmesh`; pré-requisito de normal mapping |

## Mundo e Streaming

### Correção

| ID | Item | Notas |
| --- | --- | --- |
| BLK-95 | **Chunks sem gerar por causa das exportações do mirror** | Em `voxel_worker.rs`, as exportações passam na frente da geração; a 51 mil blocos da origem, 9 chunks ficaram em `generating`, com e sem mundo salvo. Só visto na nuvem, com placa simulada; conferir no PC |

### Feature

| ID | Item | Notas |
| --- | --- | --- |
| BLK-CPU-POST | **Pós-processamento 3D pós-voxels na CPU** | Etapa opcional `CpuPostProcessing` para regras que precisem inspecionar o volume 3D gerado antes da exposição ao render/física |

## Assets, Mods e Ferramentas

### Correção

| ID | Item | Notas |
| --- | --- | --- |
| BLK-90 | **`extract_tracy_data.py` falha com `-nan(ind)`** | O Tracy no Windows exporta esse texto no desvio padrão de zonas com uma amostra; tratar como zero |

### Otimização

| ID | Item | Notas |
| --- | --- | --- |
| BLK-94 | **Colisão lenta com o jogador preso na rocha** | Dentro de rocha sólida, cada passo do controlador do jogador custa de 1 a 10 ms na thread principal, contra cerca de 0,01 ms no chão. Aparece em teleporte para dentro do terreno. Ideia: tirar o jogador da rocha, como já acontece ao carregar um save (`RestoredPlayerUnstuck`) |

### Feature

| ID | Item | Notas |
| --- | --- | --- |
| BLK-17 | **Hot-reload de assets e mods em runtime** | Recarregar `.vmod`/`.vpack`, texturas, rigs/mobs e módulos WASM sem reiniciar a engine |
| BLK-66 | **Instalador e distribuição do launcher** | Entregar launcher, jogo, `slangc` e ferramentas do Mod Studio a jogadores sem o repositório |
| BLK-67 | **Baixar e atualizar mods pela internet** | Origem de mods, verificação e atualização dentro do launcher |
| BLK-70 | **Erros estruturados do `vox-pack`** | Trocar o texto de `stderr` por um formato que aponte mod e arquivo |
| BLK-72 | **Mais ações para mundos salvos** | Renomear, duplicar, exportar e mostrar miniatura no launcher |

## Gameplay, ECS e Física

### Correção

| ID | Item | Notas |
| --- | --- | --- |
| BLK-92 | **Resto de luz no Surface Cache ao apagar a tocha** | Em sala fechada, apagar a tocha do jogador deixa um brilho avermelhado fraco (4 de 255) que não some; investigar faces fora da tela, lidas pelos raios sem serem recalculadas |
| BLK-93 | **Ajustes finos de luz em ambientes fechados** | `gi_quality = reduced` ainda mostra granulação fina e pontos claros em alguns tijolos; a água em cavernas ainda reflete o céu |

### Feature

| ID | Item | Notas |
| --- | --- | --- |
| BLK-18 | **Replay determinístico bit-exato** | Garantir determinismo estrito para regressão visual automatizada |
| BLK-19 | **Console interativo na UI (`vox-ui`)** | Executar comandos em runtime sobre o `EventBus` / `EcsWorld` (teleporte, spawn de mobs, debug); as consultas de leitura já existem em `debug-web-api` |
| BLK-20 | **Gamepad e coalescência de `MouseMove` em gravações** | Reduzir volume de eventos gravados e adicionar suporte a controle |
| BLK-21 | **Comandos de sensibilidade e velocidade** | `SetMouseSensitivity` e `SetMoveSpeed` configuráveis em runtime |
| BLK-45 | **Entidades voxel dinâmicas com queda livre e rotação 3D** | Instanciar corpos `rapier3d` dinâmicos e render para sub-estruturas desconectadas retornadas por `MultiblockRegistry::find_disconnected_bfs6` |
| BLK-60 | **Queda d'água entre patamares de rio** | Desenhar a água caindo de um patamar para o outro nos rios em encosta |
| BLK-115 | **Animais selvagens que se aproximam de quem anda devagar** | Parte que faltou da interação INT-12 do [core-living-world](../especificacoes/core-living-world/plan.md): hoje só os domésticos chegam perto |
| BLK-116 | **Estruturas pequenas que podem se sobrepor** | Duas estruturas comuns em células vizinhas de 16 blocos podem ocupar o mesmo lugar |
| BLK-117 | **Texturas do `core` de origem não confirmada** | Refazer as listadas em [texturas-do-core](../obsidian/texturas-do-core.md) antes de distribuir o jogo |
| BLK-118 | **Subir por escadas de mão e cipós** | A engine não tem escalada; as casas na árvore usam degraus |

## evolucao

O que a engine precisa ganhar para o [mod `core` planejado](../especificacoes/00-requisitos-mod-core.md) ser possível. O conteúdo do mod é feito em [core-living-world](../especificacoes/core-living-world/plan.md), sem esperar os itens adiados. Cada item já tem `plan.md` e `tasks.md`; o andamento está no `## Estado` do `tasks.md`. A ordem dos grupos é a sugerida.

### Base

| ID | Item | Plano | Depende de | Notas |
| --- | --- | --- | --- | --- |
| BLK-96 | **Ciclo de dia e noite** | [day-night-cycle](../especificacoes/day-night-cycle/plan.md) | — | Relógio do mundo, sol, lua, estrelas e hora disponível para regras e mods. Hoje o sol é fixo |
| BLK-105 | **Nascimento de mobs por bioma** | [mob-biome-spawning](../especificacoes/mob-biome-spawning/plan.md) | `BLK-96`, só na `MBS-04` | Nascimento por bioma, solo e hora, com limite por espécie e área, com formulário no Mod Studio. **Código pronto (0.1.171); falta validar no jogo e medir** |
| BLK-08 | **Blocos e texturas que giram** | [rotated-block-textures](../especificacoes/rotated-block-textures/plan.md) | — | Porta, escada e telhado corretos em 4 direções, também dentro de estruturas giradas |
| BLK-103 | **Terreno sob estruturas e caminhos** | [terrain-adaptation](../especificacoes/terrain-adaptation/plan.md) | — | Fundação, corte do terreno, espaço interno limpo e caminhos entre povoados |
| BLK-110 | **Proteção de construções contra a natureza** | [block-provenance](../especificacoes/block-provenance/plan.md) | — | Saber o que é construção do jogador ou de estrutura, para a natureza não destruir |

### Mundo vivo

| ID | Item | Plano | Depende de | Notas |
| --- | --- | --- | --- | --- |
| BLK-106 | **Vida dos mobs: criar, crescer, reproduzir e morrer** | [mob-lifecycle](../especificacoes/mob-lifecycle/plan.md) | `BLK-105` | Criar mob por código, filhotes, reprodução, envelhecimento e morte. **Código pronto (0.1.170); falta validar no jogo e medir** |
| BLK-107 | **Ações e relações entre mobs** | [mob-behavior-actions](../especificacoes/mob-behavior-actions/plan.md) | `BLK-106` | Perseguir, caçar, seguir, dormir, beber, alertar o grupo e voltar ao abrigo. **Código pronto (0.1.170); falta validar no jogo e medir**. No Mod Studio, os componentes novos usam o editor genérico e o simulador não trata `SPAWN_MOB` |
| BLK-109 | **Crescimento conforme o ambiente** | [growth-conditions](../especificacoes/growth-conditions/plan.md) | `BLK-96`, `BLK-105` | Ritmo de crescimento por luz, água e bioma, e recuperação de vários estágios perdidos |
| BLK-108 | **Mobs na água** | [mob-aquatic-locomotion](../especificacoes/mob-aquatic-locomotion/plan.md) | `BLK-105` | Peixes, anfíbios e flutuação de mobs terrestres. **Código pronto (0.1.170); falta validar no jogo e medir** |
| BLK-111 | **Cavernas e vida subterrânea** | [underground-life](../especificacoes/underground-life/plan.md) | `BLK-105`, `BLK-99` | Cavernas com biomas, vegetação e mobs próprios. **Código pronto (0.1.170); falta validar no jogo e medir**. O terreno distante não mostra as entradas |

### Atmosfera

| ID | Item | Plano | Depende de | Notas |
| --- | --- | --- | --- | --- |
| BLK-99 | **Cor e atmosfera por bioma** | [biome-tint](../especificacoes/biome-tint/plan.md) | `BLK-96`, `BLK-105` | Tom de grama, folhas, água e céu por bioma, com mistura na divisa. **Código pronto (0.1.169); falta validar no jogo e medir** |
| BLK-97 | **Nuvens** | [sky-clouds](../especificacoes/sky-clouds/plan.md) | `BLK-96` | Camada de nuvens em blocos, com vento e sombra no chão. **Código pronto (0.1.169); falta validar no jogo e medir** |
| BLK-98 | **Neblina atmosférica** | [ground-fog](../especificacoes/ground-fog/plan.md) | `BLK-96`, `BLK-99` | Neblina baixa por altura, bioma e hora. Soma-se à neblina de distância, que já existe. **Código pronto (0.1.169); falta validar no jogo e medir** |
| BLK-101 | **Partículas ambientes** | [ambient-particles](../especificacoes/ambient-particles/plan.md) | `BLK-99`, `BLK-96` | Pétalas, folhas, pólen, esporos, brilhos e fumaça criados em JSON. **Código pronto (0.1.169); falta validar no jogo e medir** |
| BLK-102 | **Som do jogo** | [game-audio](../especificacoes/game-audio/plan.md) | `BLK-105`, `BLK-96` | Som ambiente, passos, blocos e mobs. A engine não tem áudio. **Adiado pelo Ruan em 2026-12-27** |
| BLK-100 | **Estações do ano** | [seasons](../especificacoes/seasons/plan.md) | `BLK-96`, `BLK-99`, `BLK-109` | 4 estações mudando cores, floradas e crescimento. **Adiado pelo Ruan em 2026-12-27** |
| BLK-119 | **Vento** | [wind-simulation](../especificacoes/wind-simulation/plan.md) | — | Direção e força por hora e região, abrigo atrás de paredes, balanço de plantas e água, e empurrão em jogador e mobs quando é muito forte. **Código pronto (0.1.183); falta validar no jogo e medir** |

### Jogador

| ID | Item | Plano | Depende de | Notas |
| --- | --- | --- | --- | --- |
| BLK-104 | **Ponto inicial do jogador** | [player-start-location](../especificacoes/player-start-location/plan.md) | `BLK-105` | Mundo novo começa em bioma acolhedor e chão seco. Hoje é sempre a coluna `(0, 0)`. **Adiado pelo Ruan em 2026-12-27** |
| BLK-112 | **Usar blocos** | [block-interaction](../especificacoes/block-interaction/plan.md) | `BLK-08` | Ação de usar: portas, portões, lanternas e interações de mods. **Adiado pelo Ruan em 2026-12-27** |
| BLK-113 | **Vida e perigos do jogador** | [player-vitals](../especificacoes/player-vitals/plan.md) | `BLK-107`, `BLK-104` | Vida, dano, renascimento e modo pacífico. **Adiado pelo Ruan em 2026-12-27** |
| BLK-114 | **Itens, coleta e inventário** | [inventory-items](../especificacoes/inventory-items/plan.md) | `BLK-112` | Itens, coleta, inventário, baús e recompensas. **Adiado pelo Ruan em 2026-12-27** |

Cuidados comuns:

- Vários itens mudam o `.vpack` (hoje na versão 13), a ABI dos mods, `LightGlobals` e o save. Quem implementar usa a próxima versão ou seção livre na `main`, e só um item por vez mexe em cada formato.
- Do `mob-biome-spawning`, outros itens só precisam da task `MBS-01`, que pode ser integrada antes.

## Especificações com tasks em aberto

O que falta em features já iniciadas, quase sempre validação e documentação.

- `conservative-fluids` (o passo das partículas, `FLU-12`, e a água no LOD coarse, `FLU-13` e `FLU-14`, têm pipelines criados que o frame graph não grava; o Modo Reservatório de `FLU-08` não é chamado pelo jogo; corpos `rapier3d` não têm empuxo, `FLU-15`; conferir `FLU-09`; replay `--full-teardown` e captura Tracy, `FLU-18`).
- `game-launcher` (`GLN-05`, `GLN-07`..`GLN-10`, `GLN-12`, `GLN-15`..`GLN-17` — validações no PC e medições).
- `world-saves` (`WSV-07` — conferir o clique em `Salvar mundo` no jogo).
- `debug-web-api` (`DWA-09` — diferença de tempo de quadro e memória).
- `cull-vizinho-faces-internas` (`T7`..`T9` — validação final).
- `edited-chunk-to-empty` (`ECE-07` — replay `--full-teardown`, captura Tracy e documentação).
- `event-routing` (`EVR-10` — gates finais e documentação).
- `multiblock-events-ecs` (`MBE-10` — validação final).
- `surface-cache-gi` (`SCGI-14` — benchmark Tracy comparativo e documentação).
- `fluid-system-hardening` (`FLH-20` — validação final, captura Tracy e documentação).
- `fluid-visual-smoothness` (`FVS-05` — documentação).
- `water-resting-state` (`WRS-06` — documentação consolidada dos fluidos).
- `volumetric-translucent-opacity` (`VTO-06`, `VTO-07` — validação final e documentação).
- `runtime-streaming-reconfig` (`RSR-05`..`RSR-07` — testes, validação com captura Tracy e documentação).

## Regras

1. Todo item futuro entra aqui com ID único `BLK-XX`, na subseção `Correção`, `Otimização` ou `Feature` da sua categoria.
2. Ao iniciar uma feature, mover o item para `docs/especificacoes/<slug>/plan.md` + `tasks.md` e remover/atualizar a entrada aqui. Exceção: os itens da seção `evolucao` são planejados antes e ficam aqui até a conclusão.
3. Item concluído sai da lista; o registro fica na especificação da feature.
