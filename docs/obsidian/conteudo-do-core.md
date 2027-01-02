# Conteúdo do mod `core`

O conteúdo novo é gerado por `tools/core_content/`. Estética: Silvanismo, Cottagecore e Fairycore.

## Mudar e gerar de novo

```bash
python tools/core_content/generate.py
python tools/core_content/check.py
```

`generate.py` grava os JSON e as texturas em `mods/core/`, atualiza `block_order` e apaga o que deixou de ser gerado (`generated_files.txt`). Um arquivo gerado editado à mão perde a mudança na próxima geração: editar o módulo abaixo. `check.py` confere blocos, texturas, malhas, biomas, estruturas, peças, mobs e animações citados.

| Módulo | Conteúdo |
|---|---|
| `palette.py`, `textures.py` | rampas de cor e desenho das texturas 16×16. `Sheet` junta quadros em uma folha para textura animada (ex.: `flames`, o fogo da lareira) |
| `meshes.py`, `blocks.py` | malhas, blocos de construção, móveis, luzes e solos |
| `foliage.py`, `foliage_meshes.py`, `foliage_sprites.py` | aparência das plantas e folhas: modelo, textura e campo `foliage` de cada bloco. `TEXTURE_SIZE` em `foliage_sprites.py` muda o tamanho das texturas (16 ou 32) |
| `plants.py`, `trees.py` | plantas, cultivos, árvores, mudas e idades |
| `biomes.py`, `flora_names.py` | biomas e seus nomes |
| `rigs.py`, `mobs.py` | modelos animados e espécies |
| `blueprint.py`, `houses.py`, `landmarks.py` | casas e marcos |
| `areas.py`, `villages.py`, `dungeons.py`, `castles.py` | áreas montadas por peças (WFC) |
| `structures.py` | moradores, raridade e estruturas de cada bioma |

Total: 829 blocos, 45 espécies, 290 estruturas e peças.

## Biomas

| Bioma | Árvores | Plantas | Animais do bioma | Áreas grandes |
|---|---|---|---|---|
| `bosque_antigo` | ancient_oak, azaleia, bushy_oak, carvalho_mae, procedural_tree | 23 | abelha, borboleta, borboleta_azul, caracol, carpa, coelho, coruja, espirito_da_floresta, esquilo, fada, libelula, ourico, passaro_canoro, pato, raposa, sapo, vagalume, veado | aldeia_da_copa, labirinto_das_raizes, castelo_engolido |
| `bosque_de_betulas` | carvalho_palido, slender_birch | 14 | abelha, borboleta, borboleta_azul, coelho, coruja, esquilo, ourico, passaro_azul, passaro_canoro, pato, raposa, veado | aldeia_do_prado, aldeia_da_copa, masmorra |
| `bosque_de_cerejeiras` | azaleia, cerejeira, cerejeira_chorona | 13 | abelha, borboleta, borboleta_rosa, carpa, coelho, esquilo, libelula, passaro_canoro, pato, sapo, vagalume, veado | castelo_das_roseiras, cripta_do_jardim |
| `bosque_outonal` | alamo_amarelo, alamo_laranja, alamo_vermelho | 13 | alce, camundongo, coruja, esquilo, ourico, passaro_canoro, pato, raposa, veado | vila_dos_gnomos, masmorra, castelo_engolido |
| `charneca_de_lavanda` | dead_gnarled_tree | 9 | abelha, borboleta, borboleta_azul, coelho, falcao, ourico, ovelha, ovelha_escura, passaro_azul, raposa | aldeia_do_prado, castelo_das_roseiras, cripta_do_jardim |
| `clareira_das_fadas` | azaleia, carvalho_palido, cerejeira, cogumelo_gigante_luminoso | 14 | abelha, borboleta, borboleta_azul, borboleta_rosa, caracol, coelho, cogumelinho, espirito_da_floresta, fada, passaro_azul, vagalume, veado | vila_dos_gnomos, cripta_do_jardim |
| `colinas_do_pomar` | bushy_oak, macieira | 16 | abelha, borboleta, borboleta_rosa, camundongo, coelho, esquilo, galinha, ovelha, ovelha_escura, passaro_canoro, vaca, vagalume | aldeia_do_prado, castelo_das_roseiras, cripta_do_jardim |
| `deserto_florido` | cacto, dead_gnarled_tree, desert_scrub_tree, oasis_palm | 7 | abelha, antilope, borboleta, falcao, feneco, passaro_azul | cripta_do_jardim |
| `floresta_de_cogumelos` | cogumelo_gigante_luminoso, cogumelo_gigante_marrom, cogumelo_gigante_vermelho | 10 | caracol, cogumelinho, coruja, fada, sapo, vagalume | vila_dos_gnomos, labirinto_das_raizes |
| `geleira_azul` | — | 2 | coelho_branco, mariposa_de_gelo, raposa_branca | gruta_de_cristal |
| `mar_de_algas` | — | 8 | peixe_prateado, tartaruga | — |
| `pantano_dos_salgueiros` | dead_gnarled_tree, swamp_mangrove, swamp_willow | 11 | alce, caracol, carpa, libelula, pato, sapo, tartaruga, vagalume | labirinto_das_raizes |
| `pinhal_nevoento` | abeto_nevado, spruce_pine, tall_taiga_pine | 11 | alce, coelho_branco, coruja, esquilo, lobo, passaro_azul | masmorra, gruta_de_cristal, castelo_engolido |
| `prado_florido` | bushy_oak, macieira, procedural_tree | 22 | abelha, borboleta, camundongo, carpa, coelho, falcao, galinha, libelula, ovelha, ovelha_escura, passaro_canoro, pato, raposa, sapo, vaca, vagalume | aldeia_do_prado, castelo_das_roseiras, masmorra |
| `praia_das_conchas` | oasis_palm | 6 | caranguejo, gaivota, tartaruga | — |
| `savana_dourada` | baoba, desert_scrub_tree, savanna_acacia | 13 | abelha, antilope, borboleta, camundongo, falcao, passaro_azul, raposa | masmorra, aldeia_do_prado |
| `serra_musgosa` | alpine_windswept, tall_taiga_pine | 10 | cabra_montes, caracol, falcao, lobo | gruta_de_cristal, masmorra |
| `vale_nevado` | abeto_nevado, alpine_windswept | 6 | alce, cabra_montes, coelho_branco, lobo, mariposa_de_gelo, raposa_branca | gruta_de_cristal |

Gnomos e gatos nascem no chão de `trilha_batida` e nas plataformas de `tabuas_betula` das vilas. O golem de musgo nasce no piso das dungeons e nas ruínas.

## Direção dos blocos

Nenhum bloco gira. Escada, telhado, porta, cadeira e lareira existem em 4 versões (`_norte`, `_sul`, `_leste`, `_oeste`); cerca, muro, janela e cumeeira, em 2 (`_x`, `_z`). O sufixo da escada e do telhado é o lado mais alto. Norte é −Z e leste é +X.

## Vocabulário de tags

- **Blocos**: `soil`, `fertile_soil`, `sand`, `log`, `dead_log`, `leaves`, `sapling`, `flower`, `mushroom`, `shrub`, `litter`, `crop`, `aquatic_plant`, `vine`, `edible_grass`, `edible_fruit`, `nectar`, `flammable`, `ruin_stone`, `shelter`.
- **Mobs**: `prey`, `small_prey`, `predator`, `herbivore`, `large_herbivore`, `pollinator`, `seed_carrier`, `domestic`, `villager`, `guardian`, `ruin_keeper`, `fairy`, `spirit`, `songbird`, `firefly`, `rival`, `hive_defender`, `mushroom_folk`, `fish`, `vermin`.
- **Estruturas**: `tree`, `home`, `ruin`, `sacred`, `landmark`.

## Ciclo de vida das plantas

Uma flor se espalha, vira `flor_murcha` e some. Uma muda cresce até árvore em cerca de 30 minutos, mais depressa em terra com `fertile_soil`. Uma árvore solta mudas, morre em horas (`tronco_seco`, depois `tronco_musgoso`) e abre lugar para outras. Cultivos têm 4 estágios.

## Sistemas ECS (`mods/core/ecs/systems/`)

| Sistema | O que faz |
|---|---|
| `pollination` | abelhas e borboletas visitam flores e as espalham |
| `seed_carriers` | animais levam mudas, arbustos e flores |
| `fruit_foraging` | animais com fome comem frutas e cultivos maduros |
| `soil_succession` | terra volta a ser grama; plantas avançam sobre ruínas |
| `old_tree_death` | árvores velhas morrem |
| `falling_canopy` | cortar o tronco derruba a parte solta da árvore |
| `gnome_gardeners` | gnomos colhem e replantam os canteiros |
| `fairy_blooms` | fadas fazem flores nascer |
| `forest_replanting` | o espírito da floresta replanta clareiras |
| `animal_friendships` | pássaros e vaga-lumes seguem fadas e grandes herbívoros |
| `domestic_company` | animais domésticos chegam perto do jogador |
| `herd_rivalry` | veados e cabras se enfrentam sem dano |
| `mushroom_folk_patrol` | o cogumelinho afasta quem entra no seu círculo |
| `hive_defense` | quebrar uma colmeia chama as abelhas |
| `sacred_guardian` | quebrar um lugar sagrado chama um golem por alguns minutos |

Ao mudar um sistema, compilar o `core.wasm` com `vox build`.
