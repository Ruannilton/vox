# core-living-world — Plano

## 1. Objetivo

Mod `core` 2.0.0 com biomas variados, plantas com ciclo de vida, animais que interagem, casas, vilas, dungeons e castelos em estética silvana, cottagecore e fairycore, conforme [`00-requisitos-mod-core.md`](../00-requisitos-mod-core.md).

## 2. Escopo

- Blocos, malhas e texturas novas, com vocabulário de tags único.
- 18 biomas de superfície e 2 de caverna.
- Árvores, plantas, cultivos e ciclo de vida.
- Mobs, rigs, nascimento e interações.
- Casas, vilas, dungeons, castelos e marcos.
- Sistemas ECS do `core`: polinização, sementes levadas por animais, morte de plantas, queda de árvores, pastagem, abrigo e zeladores.
- Verificador de conteúdo e simulação do ecossistema.

### Não escopo

- Som (`BLK-102`), estações (`BLK-100`) e o grupo Jogador (`BLK-104`, `BLK-112`, `BLK-113`, `BLK-114`), adiados pelo Ruan em 2026-12-27. Portas, portões, colheita, baús, camas e lanternas são só decoração até lá.
- Giro de blocos pela engine (`BLK-08`), ritmo por luz e bioma (`BLK-109`) e estradas entre áreas vizinhas (parte de `BLK-103`).
- Substituição das texturas antigas, cuja origem não foi confirmada.

## 3. Contratos e Arquitetura

- **Geradores**: `tools/core_content/` (Python e Pillow) desenha as texturas e escreve os JSON de `mods/core`. Os arquivos gerados são versionados e continuam editáveis no Mod Studio. `python tools/core_content/generate.py` refaz tudo; é determinístico.
- **Blocos direcionais**: uma variante por direção (`_north`, `_south`, `_east`, `_west`), porque a engine não gira blocos. Estruturas com esses blocos usam `random_yaw: false`.
- **Tags de bloco**: `soil, fertile_soil, sand, log, leaves, sapling, flower, mushroom, crop, aquatic_plant, vine, edible_grass, edible_fruit, nectar, flammable, ruin_stone, player_built, shelter`.
- **Tags de mob**: `prey, small_prey, predator, pollinator, seed_carrier, domestic, villager, guardian`.
- **Tags de estrutura**: `tree, home, ruin, sacred`.
- **Limites**: malha JSON com até 32 vértices e 24 triângulos; 16×16 por textura; até 64 espécies de vegetação por bioma; até 4.094 blocos; estrutura estática até 32×64×32; 4 tags por dieta de mob.
- **Natureza e construções**: todo sistema ECS que muda o mundo consulta `is_protected_from_nature`.

## 4. Decisões da seção 14 (recomendação adotada, sem resposta do Ruan)

- Texturas novas são desenhadas do zero; as antigas ficam como estão e entram em um inventário.
- Magia rara e discreta; perigo só em dungeons; superfície pacífica.
- Mundos salvos antigos não são preservados: a versão do `core` sobe para 2.0.0 e o recomendado é criar um mundo novo.

## 5. Fases

- **Fase 1 — Base (`CLW-01`..`CLW-03`)**: blocos, texturas e tags.
- **Fase 2 — Mundo (`CLW-04`..`CLW-06`)**: biomas, árvores, plantas e ciclo de vida.
- **Fase 3 — Animais (`CLW-07`..`CLW-08`)**: mobs, rigs e interações.
- **Fase 4 — Construções (`CLW-09`..`CLW-11`)**: casas, vilas, dungeons, castelos e marcos.
- **Fase 5 — Fechamento (`CLW-12`..`CLW-14`)**: verificador, documentação e build.

## 6. Critérios de Aceite

1. O build completo termina sem erro e o pacote do jogo é gerado.
2. `python tools/core_content/check.py` sem erros.
3. `vox --check-content` sem erros.
4. Em jogo, no PC: cada bioma aparece com sua flora, fauna e estrutura; `0 VUIDs` e `untracked_frees = 0`.
