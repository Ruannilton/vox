---
id: requisitos-mod-core
titulo: Requisitos de evolução do mod core
tipo: requisitos
estado: rascunho para revisão do Ruan
ultima_atualizacao: 2026-12-27
---

# Requisitos de evolução do mod `core`

## 1. Objetivo

O `core` deve entregar um mundo vivo e acolhedor: biomas diversos, árvores e plantas que nascem, se espalham e morrem, mobs que dependem uns dos outros e lugares construídos que parecem fazer parte da floresta.

Este documento diz **o que** o mod precisa ter. Ele não define implementação. Cada etapa da seção 13 vira depois um diretório próprio em `docs/especificacoes/<slug>/`, com `plan.md` e `tasks.md`.

**O que o Ruan pediu**: biomas diversos, árvores, plantas e mobs; plantas vivas, com ciclo de reprodução e expansão; mobs interagindo entre si; casas simples, dungeons, castelos e pequenos povoados; estética Silvanismo, Cottagecore e Fairycore.

**O que é proposta deste documento**: nomes, quantidades, tempos, prioridades e a ordem das etapas. Tudo isso pode mudar na revisão.

### Como ler os requisitos

- **Prioridade**: `E` essencial (sem ele o pedido não está atendido), `I` importante, `D` desejável.
- **Base**: o que é preciso para cumprir o requisito.
  - `Dados`: arquivos JSON, texturas, modelos e estruturas que a engine já aceita.
  - `Código`: script ou sistema WASM dentro do mod.
  - `ENG-xx`: a engine precisa mudar antes; ver a seção 11.
- **Pronto quando**: a verificação que encerra o requisito.

## 2. Ponto de partida

Levantado na `main` em 2026-12-27 (`8a1722d`).

| Área | O que existe | O que falta para o objetivo |
|---|---|---|
| Biomas | 8: `planicies`, `planicies 2`, `pantano`, `deserto`, `montanhoso`, `gelado`, `Ice`, `oceano` | Identidade própria; `Ice` tem 1 espécie de vegetação, `gelado` e `montanhoso` têm 3 cada |
| Árvores | 13 estruturas, com 8 estilos de tronco e copa | Cerejeira, choupo, frutíferas e cogumelos gigantes |
| Plantas | 21 espécies de bloco com regra de nascimento | Dezenas de flores já têm bloco, mas não nascem no mundo |
| Ciclo de vida | Só `oak_sapling` vira árvore; `cana` e cacto crescem para cima | Nenhuma árvore solta sementes, nenhuma planta se espalha ou morre |
| Mobs | 2: `herbivore_pilot` (piloto técnico) e `morcego` | Toda a fauna; não há predador nem cadeia alimentar |
| Estruturas | Masmorra modular (WFC, 11 peças), só nas duas planícies, e um monólito | Casas, povoados, castelos e outras dungeons |
| Blocos | 474, quase todos cubos ou plantas em cruz | Porta, escada, laje, cerca, janela, telhado; só 2 blocos emitem luz |
| Tags | 8 blocos têm alguma tag | As regras vivas funcionam por tag, então troncos, folhas, flores e solos precisam delas |

## 3. Direção estética

| Pilar | Significado neste projeto | Onde mais aparece |
|---|---|---|
| **Silvanismo** | A floresta é a protagonista, antiga e respeitada: musgo, raízes, troncos enormes, ruínas tomadas pelo verde, espíritos guardiões | Florestas, dungeons, castelos |
| **Cottagecore** | Vida simples no campo: chalés, hortas, pomares, flores na janela, animais domésticos, fumaça na chaminé | Prados, casas, povoados |
| **Fairycore** | Encanto em escala pequena: cogumelos, brilhos, borboletas, círculos de fada, cristais e luz suave | Clareiras, noite, detalhes escondidos |

| ID | Requisito | Pronto quando | Pri. | Base |
|---|---|---|---|---|
| EST-01 | Cada bioma, mob e estrutura declara um pilar dominante, e todos usam a mesma linguagem visual | Uma prancha com todos os biomas é aprovada pelo Ruan | E | Dados |
| EST-02 | Existe uma paleta oficial: verdes de musgo, tons de creme e mel, rosa-antigo, lavanda e azul-crepúsculo, com contraste reservado para flores, frutos e luzes | A paleta está documentada e as texturas novas são conferidas contra ela | E | Dados |
| EST-03 | As texturas do `core` são originais ou têm origem e licença registradas (ver a decisão 1 na seção 14) | Um inventário lista origem e licença de cada textura | E | Dados |
| EST-04 | As texturas mantêm 16×16 e se repetem sem emenda visível em uma área de 16×16 blocos | Conferência visual no Mod Studio | I | Dados |
| EST-05 | A luz artificial é quente (velas, lanternas, janelas) e a luz mágica é fria e suave (cogumelos, cristais) | Os blocos de luz seguem as duas faixas de cor definidas na paleta | I | Dados |
| EST-06 | O mundo é acolhedor: não há sangue nem terror. Dungeons são misteriosas, não macabras | Revisão do Ruan sobre mobs e dungeons | E | Dados |
| EST-07 | As construções nunca parecem coladas no terreno: têm fundação, caminho, vegetação ao redor e sinais de uso ou de tempo | Cada estrutura passa pela lista de detalhes da seção 9 | I | Dados |
| EST-08 | Grama, folhagem, céu e neblina mudam de cor conforme o bioma | Dois biomas vizinhos têm atmosferas distintas na mesma captura | I | ENG-09 |
| EST-09 | O ar tem vida: pétalas, pólen, folhas caindo, esporos e brilhos | Ao menos 5 efeitos, ligados a bioma ou planta | I | ENG-08 |
| EST-10 | O mundo tem som ambiente por bioma, além de sons de mobs, água e passos | Cada bioma tem um ambiente sonoro reconhecível | D | ENG-10 |
| EST-11 | O céu tem nuvens em blocos macios, com sombra leve no chão | Capturas de manhã, ao meio-dia, no entardecer e à noite | I | ENG-15 |
| EST-12 | Vales, pântanos e florestas têm neblina baixa que muda com a hora | O pântano amanhece enevoado e limpa até o meio-dia | I | ENG-16 |

## 4. Biomas

### 4.1 Requisitos

| ID | Requisito | Pronto quando | Pri. | Base |
|---|---|---|---|---|
| BIO-01 | O mundo tem 18 biomas: os 8 atuais reformados e 10 novos, conforme a lista 4.2 | Todos aparecem em um mapa do Mod Studio e no jogo | E | Dados |
| BIO-02 | Cada bioma é reconhecível em uma foto sem legenda, por solo, relevo, árvore dominante e cor | Ruan identifica os biomas nas capturas | E | Dados |
| BIO-03 | Cada bioma terrestre tem no mínimo 2 árvores ou formas altas, 6 plantas, 3 mobs e 1 estrutura própria. Exceções: Geleira, Praia e Mar têm metade disso | Uma verificação automática conta o conteúdo por bioma | E | Dados |
| BIO-04 | Os climas são distribuídos para que nenhum bioma domine nem suma: os comuns ocupam de 4% a 15% da terra e os raros, de 0,5% a 2% | Medição de área em 5 sementes diferentes | E | Dados |
| BIO-05 | A vizinhança faz sentido: um bioma gelado não encosta em um quente | Nenhum par proibido em 5 sementes | I | Dados |
| BIO-06 | As plantas se misturam na divisa entre biomas, sem linha reta | Capturas de 6 divisas | I | Dados |
| BIO-07 | As margens de rios e lagos têm vegetação própria em qualquer bioma terrestre: juncos, íris, salgueiros, nenúfares | Capturas em 3 biomas | E | Dados |
| BIO-08 | Há variação dentro do bioma: clareiras, bosques densos, afloramentos de pedra e manchas de flores | Uma caminhada de 200 blocos passa por ao menos 3 ambientes | I | Dados |
| BIO-09 | O relevo combina com o bioma: colinas suaves nos prados, encostas em degraus na serra, terreno raso no pântano | Conferência no corte de relevo do Mod Studio | I | Dados |
| BIO-10 | Existem cavernas naturais com vida própria: musgo, raízes pendentes, cogumelos luminosos e cristais | Ao menos 2 tipos de caverna encontrados a pé | I | Código, ENG-13 |
| BIO-11 | O jogador nasce em um bioma acolhedor (Prado, Bosque Antigo ou Bétulas), com um povoado ou uma casa a até 300 blocos | 10 sementes testadas | I | ENG-14 |
| BIO-12 | Os nomes dos biomas seguem um padrão único (sem espaços e sem inglês misturado) | Os nomes estão unificados e as regras de vegetação apontam para eles | I | Dados |

### 4.2 Lista de biomas

Temperatura, umidade e altitude são indicações de projeto, não valores finais.

| # | Bioma | Vem de | Pilar | Clima e lugar | Marca visual | Árvores | Fauna principal | Etapa |
|---|---|---|---|---|---|---|---|---|
| 1 | Bosque Antigo | `planicies 2` | Silvanismo | Ameno, úmido, altitude média | Carvalhos enormes, chão de musgo, troncos caídos | Carvalho-ancião, carvalho-mãe | Veado, raposa, coruja, esquilo | 1 |
| 2 | Prado Florido | `planicies` | Cottagecore | Ameno, umidade média, baixo | Mar de flores e colinas suaves | Carvalho isolado, macieira | Coelho, ovelha, abelha, borboleta | 1 |
| 3 | Bosque de Bétulas | novo | Cottagecore | Fresco, umidade média | Troncos claros e tapete de campânulas azuis | Bétula, sorveira | Veado, ouriço, pássaros | 2 |
| 4 | Bosque de Cerejeiras | novo | Fairycore | Ameno, úmido, encostas | Copas rosa e chão com pétalas | Cerejeira, azaleia florida | Borboleta, coelho, gato | 2 |
| 5 | Bosque Outonal | novo | Cottagecore | Fresco, seco | Copas laranja, vermelhas e amarelas; abóboras | Choupo em 3 cores, carvalho | Esquilo, ouriço, raposa | 2 |
| 6 | Clareira das Fadas (raro) | novo | Fairycore | Ameno, muito úmido, dentro de florestas | Círculos de cogumelos, flores luminosas, lagoa rasa | Salgueiro prateado, carvalho pálido | Fada, vaga-lume, borboleta | 2 |
| 7 | Floresta de Cogumelos (raro) | novo | Fairycore | Ameno, muito úmido, baixo | Cogumelos do tamanho de árvores | Cogumelo gigante em 3 tipos | Cogumelinho, caracol, sapo | 5 |
| 8 | Pinhal Nevoento | novo | Silvanismo | Frio, úmido, altitude média | Pinheiros altos, amoreiras e musgo cinza | Pinheiro, abeto | Lobo, alce, coruja | 2 |
| 9 | Colinas do Pomar | novo | Cottagecore | Ameno, umidade média, ondulado | Fileiras de frutíferas, cercas-vivas, lavouras | Macieira, cerejeira frutífera | Galinha, vaca, abelha, pássaros | 4 |
| 10 | Charneca de Lavanda | novo | Cottagecore | Fresco, seco, alto e plano | Faixas roxas de lavanda e urze, pedras soltas | Pinheiro torto, espinheiro | Coelho, ovelha, abelha | 5 |
| 11 | Pântano dos Salgueiros | `pantano` | Silvanismo | Quente, muito úmido, baixo | Salgueiros pendentes, nenúfares, água escura | Salgueiro, mangue | Sapo, libélula, pato | 5 |
| 12 | Savana Dourada | novo | Cottagecore | Quente, seco | Capim alto dourado, acácias largas, lago raso | Acácia, baobá | Antílope, lebre, falcão | 5 |
| 13 | Deserto Florido | `deserto` | Fairycore | Muito quente, muito seco | Dunas claras, cactos em flor, oásis | Palmeira, arbusto seco | Feneco, antílope, borboleta | 5 |
| 14 | Serra Musgosa | `montanhoso` | Silvanismo | Frio, seco, alto | Paredões com musgo e flores alpinas | Pinheiro de vento | Cabra-montês, alce, falcão | 5 |
| 15 | Vale Nevado | `gelado` | Cottagecore | Muito frio, alto | Neve macia, pinheiros carregados, frutinhas vermelhas | Abeto nevado, bétula nua | Lebre branca, raposa branca, coruja | 5 |
| 16 | Geleira Azul | `Ice` | Fairycore | Gelado, muito alto | Gelo translúcido, cristais e fendas azuis | Cristais altos | Mariposa de gelo, raposa branca | 5 |
| 17 | Praia das Conchas | novo | Cottagecore | Qualquer clima ameno, à beira-mar | Areia clara, capim de duna, conchas | Palmeira, pinheiro torto | Caranguejo, gaivota | 5 |
| 18 | Mar de Algas | `oceano` | Fairycore | Abaixo do nível do mar | Florestas de kelp, corais e anêmonas luminosas | Kelp | Peixe-prateado, carpa, tartaruga | 5 |

## 5. Árvores e plantas

| ID | Requisito | Pronto quando | Pri. | Base |
|---|---|---|---|---|
| FLO-01 | O mundo tem no mínimo 22 formas altas: as 13 árvores atuais, revistas, mais as 9 novas da lista abaixo | Todas nascem no mundo e aparecem à distância | E | Dados, Código |
| FLO-02 | Cada árvore comum tem 3 idades visíveis: jovem, adulta e anciã | As 3 aparecem na mesma floresta | E | Dados |
| FLO-03 | O mundo tem no mínimo 45 plantas pequenas com regra de nascimento, de 6 grupos: flores, rasteiras, arbustos, cogumelos, aquáticas e trepadeiras | Contagem automática | E | Dados |
| FLO-04 | As flores que já têm bloco passam a nascer: lilás, peônia, roseira, girassol, tulipas, allium e samambaia-grande | Cada uma tem ao menos um bioma | E | Dados |
| FLO-05 | Existem plantas novas que sustentam a estética: lavanda, urze, campânula, dedaleira, trevo, nenúfar, íris, hera, musgo rasteiro, cogumelo luminoso, amoreira e flor-da-lua | Cada uma tem textura original e regra de nascimento | E | Dados |
| FLO-06 | As plantas nascem em comunidades: sombra de árvore atrai samambaia e cogumelo, margem atrai junco, clareira atrai flores | Capturas de 3 comunidades por floresta | E | Dados |
| FLO-07 | Todo tronco, folha, muda, flor, cogumelo e solo tem as tags da seção 10 | Verificação automática sem pendências | E | Dados |
| FLO-08 | Toda planta exige solo adequado e cai quando perde o apoio | Cavar embaixo de qualquer planta a remove | E | Dados |
| FLO-09 | Existem 6 cultivos de horta: trigo, cenoura, abóbora, repolho, morango e ervas, com ao menos 3 estágios visíveis | Todos amadurecem em jogo | I | Dados |
| FLO-10 | Existe detalhe de chão: folhas secas, pétalas, gravetos, pedrinhas e troncos caídos com musgo | Presente em todas as florestas | I | Dados |
| FLO-11 | Trepadeiras cobrem troncos, paredes e ruínas, e crescem para cima ou para baixo | Hera e cipó crescem em uma parede de teste | I | Código |
| FLO-12 | Plantas mágicas emitem luz suave: cogumelo luminoso, flor-da-lua e musgo estelar | Iluminam uma caverna sem tocha | I | Dados |

**Formas altas novas**: cerejeira, choupo (3 cores), macieira, azaleia arbórea, carvalho pálido, carvalho-mãe, baobá, abeto nevado e cogumelo gigante (vermelho, marrom e luminoso). As outras citadas nos biomas são variações destas ou das atuais: sorveira (bétula), salgueiro prateado (salgueiro), cerejeira frutífera (cerejeira), pinheiro torto e de vento (`alpine_windswept`) e espinheiro (`desert_scrub_tree`).

O carvalho-mãe é o marco do Bosque Antigo. Ele precisa caber no limite atual de uma estrutura procedural, `32 × 64 × 32` voxels.

## 6. Ciclo de vida das plantas

### 6.1 O ciclo

Semente ou broto → jovem → adulta → florida ou com fruto → espalha sementes → envelhece e morre → vira matéria que alimenta a próxima.

| ID | Requisito | Pronto quando | Pri. | Base |
|---|---|---|---|---|
| VID-01 | Toda árvore tem muda própria, a muda vira a árvore da mesma espécie, e a árvore adulta espalha mudas | Uma única muda forma um pequeno bosque sem o jogador | E | Dados |
| VID-02 | Toda flor, arbusto, cogumelo e planta aquática se reproduz no próprio solo | Uma mancha de cada grupo cresce em cenário de teste | E | Dados, Código |
| VID-03 | A expansão tem limite: densidade máxima, distância mínima e solo certo. Nenhuma espécie toma o bioma inteiro | Em 8 horas simuladas, cada espécie fica entre 50% e 200% da quantidade inicial | E | Dados |
| VID-04 | Plantas morrem: de velhice, por falta de solo ou por excesso de vizinhas. Árvores mortas viram tronco seco e depois tronco caído com musgo | Os 3 motivos são observados em teste | E | Código |
| VID-05 | A morte devolve vida: folhas e troncos caídos viram terra fértil, onde mudas e cogumelos crescem mais rápido | A área fértil cresce ao menos 25% mais rápido que a comum | I | Código |
| VID-06 | O terreno se recupera em ordem: terra nua, capim, flores, arbustos e árvores | Uma área limpa de 16×16 volta a ter plantas sozinha | E | Dados, Código |
| VID-07 | Flores polinizadas por abelhas e borboletas se espalham mais rápido que as sem visita | Comparação de duas áreas iguais, com e sem polinizador | E | Código |
| VID-08 | Animais espalham sementes: esquilos enterram bolotas, pássaros levam frutinhas, ovelhas espalham trevo | Uma muda nasce longe da árvore-mãe por ação de um mob | I | Código |
| VID-09 | Frutíferas e arbustos dão frutos em ciclos. O fruto colhido ou comido volta a crescer | A macieira completa 3 ciclos em teste | I | Dados, Código |
| VID-10 | Folhas sem tronco caem com o tempo, e cortar o tronco derruba o que está acima | Nenhuma copa flutua depois de 3 minutos | E | Dados, Código |
| VID-11 | A natureza respeita construções: plantas não quebram nem atravessam blocos colocados pelo jogador ou de estruturas. Musgo e hera só avançam sobre ruínas | Uma casa fica intacta após 8 horas simuladas em uma floresta | E | Código, ENG-12 |
| VID-12 | O tempo perdido conta: ao voltar a uma área distante, o jogador a encontra mais madura | Sair por 1 hora e voltar mostra mudas crescidas | I | ENG-12 |
| VID-13 | O crescimento depende do ambiente: luz, sombra e água por perto | A mesma muda tem ritmos diferentes em 2 ambientes | I | Código, ENG-11 |
| VID-14 | Estações do ano mudam cores, floradas e frutos | As 4 estações são vistas no mesmo lugar | D | ENG-04, ENG-09 |

### 6.2 Ritmo sugerido

Tempos médios de jogo, para o jogador notar a mudança sem que o mundo pareça acelerado.

| Grupo | Nascer até adulta | Intervalo entre reproduções | Vida adulta |
|---|---|---|---|
| Capim, trevo, flores | 3 a 6 min | 10 a 20 min | 40 a 90 min |
| Cogumelos | 2 a 4 min | 15 min | 20 a 40 min |
| Cultivos | 6 a 10 min | não se espalham | até a colheita |
| Arbustos | 10 a 15 min | 30 min | 3 a 5 h |
| Árvores | 20 a 40 min | 45 a 90 min | 10 a 20 h |
| Carvalho-mãe | não cresce em jogo | solta mudas a cada 2 h | não morre |

O crescimento só acontece a até 6 chunks do jogador (192 blocos). Longe disso, o tempo é recuperado na volta, um estágio por vez.

## 7. Mobs

### 7.1 Requisitos

| ID | Requisito | Pronto quando | Pri. | Base |
|---|---|---|---|---|
| MOB-01 | O mundo tem no mínimo 28 espécies, conforme a lista 7.2, e o `herbivore_pilot` deixa de aparecer no jogo | Todas nascem no ambiente certo | E | Dados, ENG-01 |
| MOB-02 | Cada espécie tem modelo e textura originais no estilo do mundo: formas arredondadas, silhueta legível e olhar gentil | Aprovação das pranchas pelo Ruan | E | Dados |
| MOB-03 | Cada espécie tem no mínimo as animações parado, andar, comer e fugir, mais uma de personalidade (o coelho limpa o focinho, a raposa se espreguiça) | Todas tocam no Mod Studio e no jogo | E | Dados |
| MOB-04 | Cada espécie nasce por bioma, ambiente e horário, em grupos do tamanho natural dela | O levantamento em 5 biomas bate com a lista | E | ENG-01, ENG-04 |
| MOB-05 | O limite de população vale por espécie e por área, não para o mundo inteiro | Um bioma cheio de coelhos ainda recebe raposas | E | ENG-01 |
| MOB-06 | Cada mob tem necessidades que guiam o dia: fome, sede, sono, segurança e companhia | O registro de um mob por 20 minutos mostra as 5 | I | Código, ENG-02 |
| MOB-07 | Mobs aquáticos nadam e só vivem na água. Patos e sapos usam água e terra | Peixes não saem da água em 1 hora de teste | I | ENG-03 |
| MOB-08 | Mobs têm hábitos diurnos ou noturnos | Vagalumes e corujas só aparecem à noite | I | ENG-04 |
| MOB-09 | Há filhotes menores que os adultos, que seguem a mãe e crescem | Um filhote vira adulto em teste | I | Código, ENG-05 |
| MOB-10 | Espécies comuns têm no mínimo 3 variações de cor | As 3 aparecem no mesmo grupo | D | Dados |
| MOB-11 | Nenhum mob comum ataca o jogador sem motivo. A hostilidade fica nas dungeons ou responde a uma agressão | Caminhada de 1 hora sem ataque gratuito | E | Dados |

### 7.2 Lista de espécies

| Grupo | Espécies | Papel | Etapa |
|---|---|---|---|
| Herbívoros | Coelho, ovelha, veado, cabra-montês, alce, antílope | Comem plantas, vivem em grupo, são presas | 1 (coelho), 3, 5 |
| Pequenos da mata | Esquilo, ouriço, caracol | Espalham sementes, limpam o chão | 3 |
| Predadores | Raposa, lobo, falcão | Controlam a população de presas | 1 (raposa), 3 |
| Noturnos | Coruja, morcego (já existe) | Caçam pequenos animais e insetos | 3 |
| Polinizadores | Abelha, borboleta, vaga-lume | Aceleram a reprodução das flores e dão brilho | 1 (abelha), 3 |
| Pássaros | Pássaro-canoro, pato | Espalham frutinhas, dão movimento ao céu e aos lagos | 3 |
| Água e margem | Sapo, libélula, peixe-prateado, carpa, tartaruga, caranguejo, gaivota | Dão vida a rios, lagos, praias e mar | 5 |
| Domésticos | Galinha, vaca, gato | Vivem em casas e povoados | 4 |
| Povo e magia | Gnomo, fada, espírito da floresta | Moram nos povoados, cuidam das plantas, guardam lugares sagrados | 4 |
| Guardiões | Golem de musgo, cogumelinho rabugento | Protegem as dungeons | 4 |

A lista soma 34 espécies; as 28 do mínimo deixam margem para cortes. Outros nomes citados nos biomas são variações de aparência: lebre e lebre branca (coelho), feneco e raposa branca (raposa) e mariposa de gelo (borboleta).

## 8. Interações entre os seres vivos

| ID | Requisito | Pronto quando | Pri. | Base |
|---|---|---|---|---|
| INT-01 | **Caça**: predadores com fome procuram, perseguem e capturam presas. Saciados, ignoram | Uma raposa caça um coelho sem intervenção | E | Código, melhor com ENG-02 |
| INT-02 | **Fuga e alerta**: a presa foge ao perceber o predador e avisa o grupo | O rebanho inteiro reage a um só susto | E | Código |
| INT-03 | **Pastagem**: herbívoros comem plantas reais, que somem e voltam a crescer | O capim comido se recupera sozinho | E | Dados |
| INT-04 | **Polinização**: abelhas visitam flores, voltam à colmeia e aumentam a florada | Atende também ao VID-07 | E | Código |
| INT-05 | **Reprodução**: dois adultos saciados e seguros da mesma espécie geram filhotes, se houver espaço e comida | A população cresce a partir de 4 coelhos | E | Código, ENG-05 |
| INT-06 | **Equilíbrio**: predador, presa e planta se regulam. Uma espécie rara volta a nascer aos poucos | Em 8 horas simuladas, nenhuma espécie some nem passa do limite da área | E | Código, ENG-01, ENG-05 |
| INT-07 | **Abrigo**: cada espécie tem casa (toca, ninho, colmeia, oco de árvore) e volta a ela para dormir ou se esconder | 6 espécies usam abrigo | I | Código |
| INT-08 | **Grupo**: rebanhos andam juntos, lobos caçam em matilha, patos nadam em fila | 3 formações reconhecíveis | I | Código |
| INT-09 | **Amizades improváveis**: pássaro pousa no veado, gato dorme perto do gnomo, vaga-lumes seguem a fada | Ao menos 4 cenas observadas | I | Código |
| INT-10 | **Zeladores**: gnomos plantam, regam e colhem. Fadas fazem flores nascer em volta. O espírito da floresta replanta áreas desmatadas | Uma horta e uma clareira se mantêm sozinhas por 1 hora | I | Código |
| INT-11 | **Rivalidade**: machos de veado se enfrentam sem se ferir, e o cogumelinho afasta quem pisa no seu círculo | As 2 cenas são observadas | D | Código |
| INT-12 | **Reação ao jogador**: animais selvagens se aproximam de quem anda devagar e fogem de quem corre. Domésticos podem seguir o jogador | 3 espécies reagem de formas diferentes | I | Código |
| INT-13 | **Defesa do lar**: quebrar uma colmeia irrita as abelhas, e destruir a árvore sagrada desperta o guardião | As 2 reações terminam sozinhas | I | Código |

### Cadeia alimentar

| Quem | Come | É caçado por | Devolve ao mundo |
|---|---|---|---|
| Coelho | Capim, trevo, horta | Raposa, falcão, lobo | Tocas |
| Ovelha, veado, alce, antílope | Capim, arbustos, brotos | Lobo | Espalham trevo e sementes |
| Cabra-montês | Musgo, flores alpinas | Lobo | Abre trilhas na serra |
| Esquilo | Bolotas, pinhas | Coruja, raposa, falcão | Enterra bolotas, que viram árvores |
| Ouriço, caracol | Folhas caídas, cogumelos | Raposa, coruja | Aceleram a terra fértil |
| Pássaro-canoro | Frutinhas, insetos | Falcão, gato | Leva sementes para longe |
| Abelha, borboleta | Néctar | Sapo, libélula, pássaro | Polinizam |
| Raposa, lobo, coruja, falcão | Presas acima | Ninguém | Controlam a população |

## 9. Estruturas

### 9.1 Requisitos

| ID | Requisito | Pronto quando | Pri. | Base |
|---|---|---|---|---|
| STR-01 | Casas simples: no mínimo 8 modelos, com interior mobiliado, conforme a lista 9.2 | Todas são encontradas no mundo e é possível andar dentro delas | E | Dados |
| STR-02 | Povoados: no mínimo 3 tipos, de 4 a 10 casas, com praça, caminhos, poço, hortas e iluminação | 5 sementes geram povoados diferentes, com todas as casas alcançáveis a pé | E | Dados |
| STR-03 | Dungeons: no mínimo 4 temas, com entrada visível, salas variadas, um desafio e uma sala final | 5 sementes por tema, sempre com caminho da entrada ao fim | E | Dados |
| STR-04 | Castelos: no mínimo 2 tipos, um habitado e um em ruínas, com muralha, torres, pátio, salão e jardim | 3 sementes de cada tipo, com os espaços ligados | E | Dados |
| STR-05 | Pequenos marcos: no mínimo 12, para que a caminhada sempre revele algo | Um marco a cada 150 a 250 blocos, em média | E | Dados |
| STR-06 | Cada estrutura usa materiais do bioma: madeira local, pedra local e flores locais | Uma mesma casa tem ao menos 3 versões regionais | I | Dados |
| STR-07 | As estruturas respeitam o terreno: não flutuam, não afundam e não nascem na água sem palafita | Nenhum erro em 100 instâncias por tipo | E | Dados, ENG-06 |
| STR-08 | As estruturas têm moradores: gnomos e domésticos nos povoados, guardiões nas dungeons, morcegos e corujas nas ruínas | Cada tipo tem população própria | E | Dados, ENG-01 |
| STR-09 | A raridade é equilibrada: casas são comuns, povoados e dungeons são ocasionais e castelos são raros | Distâncias médias de 250, 600, 700 e 1.500 blocos, medidas em 5 sementes | E | Dados |
| STR-10 | Estruturas grandes não se sobrepõem nem cortam árvores ao meio | Nenhum caso em 100 instâncias | E | Dados |
| STR-11 | Povoados têm vida própria: hortas cultivadas, lanternas acesas à noite e moradores com rotina de casa, trabalho e praça | Um dia completo é observado | I | Código, ENG-04 |
| STR-12 | As ruínas envelhecem: musgo, hera e mudas avançam sobre elas com o tempo | A diferença é visível após 2 horas de jogo | I | Código |
| STR-13 | Dungeons e casas têm recompensas para encontrar: cristais, sementes raras, livros e tesouros | Toda sala final tem recompensa | I | Dados agora; coleta depende de ENG-07 |
| STR-14 | Caminhos de terra e pontes ligam casas e povoados próximos | Ao menos metade dos povoados tem um caminho até um marco vizinho | D | ENG-06 |

**Lista de detalhes de toda construção** (EST-07): fundação de pedra, caminho até a porta, janela com flores, uma fonte de luz, um sinal de quem mora ali, uma planta que avança sobre a parede e uma pequena imperfeição.

### 9.2 Lista de estruturas

| Tipo | Modelos | Pilar | Etapa |
|---|---|---|---|
| Casas | Chalé de palha, cabana do lenhador, casa do apicultor, casa-cogumelo, casa na árvore, moinho, estufa, cabana de pescador sobre palafitas | Cottagecore, Fairycore | 1 (chalé), 4 |
| Povoados | Aldeia do prado (chalés e horta), aldeia da copa (casas nas árvores e pontes), vila dos gnomos (casas-cogumelo) | Cottagecore, Fairycore | 4 |
| Dungeons | Ruína Musgosa (evolução da masmorra atual), Labirinto das Raízes sob uma árvore antiga, Gruta de Cristal, Cripta do Jardim Esquecido | Silvanismo | 4 |
| Castelos | Castelo das Roseiras (habitado) e Castelo Engolido pela Floresta (ruínas) | Silvanismo | 4 |
| Marcos | Círculo de cogumelos, círculo de pedras, poço dos desejos, santuário da floresta, arco florido, ponte de pedra, coreto, carroça abandonada, colmeia, torre de vigia em ruínas, árvore oca, acampamento | Todos | 1 (colmeia), 2, 4 |

### 9.3 Tamanhos que cabem hoje

| Tipo | Limite atual | Consequência |
|---|---|---|
| Casa ou marco (estrutura única) | `32 × 64 × 32` voxels | Suficiente para todos os modelos da lista |
| Povoado, dungeon ou castelo (peças que se encaixam) | `128 × 64 × 128` voxels, 4.096 peças | O castelo inteiro, com jardim, precisa caber em 128 × 128 |
| Distribuição das áreas grandes | Sorteio por região de `256 × 256` | Define a menor distância entre povoados, dungeons e castelos |
| Relevo | A peça de superfície aceita 1 voxel de desnível | Povoados precisam de terreno quase plano, ou de ENG-06 |

## 10. Blocos, itens de cenário e organização

| ID | Requisito | Pronto quando | Pri. | Base |
|---|---|---|---|---|
| CON-01 | Existem as peças básicas de construção: escada, laje, cerca, portão, porta, janela, telhado de palha e de telha, em ao menos 4 madeiras e 3 pedras | O chalé é construído só com elas | E | Dados; porta depende de ENG-07 |
| CON-02 | Existem blocos de aconchego: enxaimel, reboco, lareira, chaminé, cama, mesa, cadeira, estante, tapete, vaso, floreira, varal, barril e cesto de frutas | Cada casa usa ao menos 8 | E | Dados |
| CON-03 | Existem luzes temáticas: lanterna, vela, luminária de papel, cogumelo-lâmpada, pote de vaga-lumes e cristal suave | As 6 iluminam com cores da paleta | E | Dados |
| CON-04 | Existem solos vivos: terra fértil, musgo, chão de folhas, trilha batida, lama e canteiro | Cada um tem efeito ou lugar próprio | I | Dados |
| CON-05 | Blocos com textura direcional ficam certos em qualquer rotação da estrutura | A mesma casa é correta nas 4 direções | I | `BLK-08` do backlog |
| CON-06 | As tags seguem um vocabulário único e documentado | O vocabulário abaixo está no guia de modding e todos os blocos vivos o usam | E | Dados |
| CON-07 | Blocos que não combinam com o mundo (Nether, End, sculk, concreto colorido, blocos de teste) saem dos menus e da geração, sem quebrar mundos salvos | A lista de blocos visíveis foi revisada pelo Ruan | I | Dados |
| CON-08 | Os nomes dos blocos seguem um único idioma e padrão | Não há duplicatas como `pedra` e `stone`, ou `cana` e `sugar_cane` | I | Dados |
| CON-09 | O total de blocos fica abaixo de 4.094, contando os mods carregados | O empacotador avisa ao passar de 3.000 | E | Dados |

**Vocabulário de tags proposto**: `soil`, `fertile_soil`, `sand`, `log`, `leaves`, `sapling`, `flower`, `mushroom`, `crop`, `aquatic_plant`, `vine`, `edible_grass`, `edible_fruit`, `nectar`, `flammable`, `ruin_stone`, `player_built` e `shelter`. Para mobs: `prey`, `small_prey`, `predator`, `pollinator`, `seed_carrier`, `domestic`, `villager`, `guardian`. Para estruturas: `tree`, `home`, `ruin`, `sacred`.

## 11. O que depende da engine

Conferido no código atual. Todos os itens têm plano e tasks e estão na seção `evolucao` do [backlog](../tracking/backlog.md). Também entraram lá [seasons](seasons/plan.md), pelo VID-14, e [rotated-block-textures](rotated-block-textures/plan.md) (`BLK-08`), pelo CON-05.

| ID | Mudança | Situação atual | Atende | Dá para começar sem ela? | Plano |
|---|---|---|---|---|---|
| ENG-01 | Nascimento de mobs por bioma, ambiente, grupo e limite por espécie e área | O nascimento automático ignora o bioma, e o limite conta todos os mobs do mundo | MOB-01, 04, 05, INT-06, STR-08 | Em parte: tocas e ninhos podem ser estruturas do bioma que criam mobs, mas o limite continua global | [mob-biome-spawning](mob-biome-spawning/plan.md) |
| ENG-02 | Ações nativas de ir até, perseguir, seguir, dormir e atacar | Só há parar, passear, pastar e fugir | MOB-06, INT-01 | Sim: o guia de modding tem um contorno em código, mas a cabeça do mob olha para o lado errado | [mob-behavior-actions](mob-behavior-actions/plan.md) |
| ENG-03 | Locomoção na água | O habitat de água existe no código, sem natação | MOB-07 | Não | [mob-aquatic-locomotion](mob-aquatic-locomotion/plan.md) |
| ENG-04 | Dia, noite e relógio do mundo | O sol é fixo | MOB-04, 08, STR-11, VID-14 | Não | [day-night-cycle](day-night-cycle/plan.md) |
| ENG-05 | Criar um mob completo por código | O código do mod não consegue montar um mob | MOB-09, INT-05, 06 | Em parte: abrigos podem criar mobs, sem relação com os pais | [mob-lifecycle](mob-lifecycle/plan.md) |
| ENG-06 | Preparar o terreno sob estruturas e ligar pontos por caminhos | O terreno não é nivelado para as áreas modulares | STR-07, 14 | Sim, limitando povoados a terreno plano | [terrain-adaptation](terrain-adaptation/plan.md) |
| ENG-07 | Usar blocos com clique, coletar itens, inventário e vida do jogador | O jogador só coloca e quebra blocos | CON-01, STR-13 | Sim: o mundo fica bonito e vivo, mas sem portas que abrem, colheita guardada ou perigo | [block-interaction](block-interaction/plan.md), [player-vitals](player-vitals/plan.md), [inventory-items](inventory-items/plan.md) |
| ENG-08 | Partículas ambientes | Não existem para mods | EST-09 | Em parte: borboletas e vaga-lumes podem ser mobs | [ambient-particles](ambient-particles/plan.md) |
| ENG-09 | Cor de grama, folhas, céu e neblina por bioma | A cor vem só da textura do bloco | EST-08, VID-14 | Sim: cada bioma usa um bloco de solo próprio | [biome-tint](biome-tint/plan.md) |
| ENG-10 | Som | A engine não tem áudio | EST-10 | Não | [game-audio](game-audio/plan.md) |
| ENG-11 | Condições de luz e de água para o crescimento | As regras sabem de blocos vizinhos, céu aberto, espaço e altitude | VID-13 | Sim, usando céu aberto como luz | [growth-conditions](growth-conditions/plan.md) |
| ENG-12 | Saber quem colocou um bloco e completar vários estágios perdidos de uma vez | A causa só existe no momento da mudança; a volta recupera um estágio por vez | VID-11, 12 | Em parte: o mod pode marcar blocos do jogador enquanto a área está carregada | [block-provenance](block-provenance/plan.md), [growth-conditions](growth-conditions/plan.md) |
| ENG-13 | Vegetação e mobs em cavernas | As regras de vegetação trabalham com a superfície; a caverna em si pode ser feita no gerador do mod | BIO-10 | Em parte: a vida pode vir de estruturas enterradas | [underground-life](underground-life/plan.md) |
| ENG-14 | Escolher o ponto inicial do jogador por bioma e estrutura | O jogador sempre nasce na coluna `(0, 0)` de um mundo novo | BIO-11 | Sim, escolhendo a semente do mundo | [player-start-location](player-start-location/plan.md) |
| ENG-15 | Nuvens | Não existem | EST-11 | Sim | [sky-clouds](sky-clouds/plan.md) |
| ENG-16 | Neblina baixa por bioma e hora | Só há a neblina de distância, que esconde a borda do mundo | EST-12 | Sim | [ground-fog](ground-fog/plan.md) |

**Recomendação**: ENG-01, ENG-02, ENG-04 e ENG-05 vêm primeiro. São elas que separam um cenário bonito de um mundo vivo.

## 12. Qualidade, desempenho e compatibilidade

| ID | Requisito | Pronto quando | Pri. |
|---|---|---|---|
| QUA-01 | Todo conteúdo usa os mesmos recursos disponíveis a qualquer modder. O `core` serve de exemplo | Nada do `core` fica fixo no código da engine | E |
| QUA-02 | O jogo mantém a fluidez: a etapa não piora o tempo de quadro em mais de 5% no replay de referência | Comparação Tracy antes e depois, no PC do Ruan | E |
| QUA-03 | Crescimento, expansão e IA respeitam os orçamentos atuais por tick e degradam ficando mais lentos, nunca travando | Teste com a floresta mais densa e 150 mobs ativos | E |
| QUA-04 | O ecossistema é testado sem abrir o jogo: uma simulação avança 8 horas e confere populações | Roda em `tools/sim/`, com resultado repetível por semente | E |
| QUA-05 | Uma verificação automática confere o conteúdo: tags, solo, muda, bioma, textura e referências quebradas | Falha quando falta algo exigido por este documento | E |
| QUA-06 | A mesma semente gera o mesmo mundo | Duas execuções iguais | E |
| QUA-07 | Mudanças na geração têm efeito conhecido em mundos salvos. O save guarda só as diferenças, então o terreno não alterado muda junto com o mod | O jogador é avisado e a versão do `core` sobe a cada etapa | E |
| QUA-08 | Cada espécie de planta e de mob e cada estrutura abre e é editável no Mod Studio | Abrir, salvar e reabrir sem perda | I |
| QUA-09 | O guia de modding usa o conteúdo novo do `core` como exemplo | Uma página por sistema: planta viva, mob e povoado | I |
| QUA-10 | Conteúdo raro não pesa: até 1.024 luzes dinâmicas e 64 espécies de vegetação por bioma | Verificação automática dos dois limites | E |

## 13. Etapas sugeridas

| Etapa | Entrega | Engine necessária | Encerra quando |
|---|---|---|---|
| 0. Fundação | Paleta, origem das texturas, tags, nomes, verificação automática e simulação do ecossistema | Nenhuma | EST-02, EST-03, FLO-07, CON-06, QUA-04 e QUA-05 prontos |
| 1. Amostra completa | Bosque Antigo e Prado Florido com ciclo de vida, coelho, raposa e abelha, um chalé e uma colmeia | Ideal com ENG-01 e ENG-02 | Ruan passeia por 20 minutos e aprova o clima do mundo |
| 2. Florestas | Bétulas, Cerejeiras, Outonal, Clareira e Pinhal; restante das plantas; primeiros marcos | ENG-09, se aprovada | 7 biomas completos em flora |
| 3. Fauna | Herbívoros, predadores, noturnos, polinizadores e pássaros, com reprodução e equilíbrio | ENG-01, 02, 04 e 05 | INT-01 a INT-06 prontos |
| 4. Lugares | Casas, povoados, dungeons, castelos, gnomos, fadas, guardiões e Colinas do Pomar | ENG-06, se aprovada | STR-01 a STR-10 prontos |
| 5. Mundo inteiro | Os 10 biomas restantes, vida aquática e cavernas | ENG-03 e ENG-13 | BIO-01 e BIO-03 prontos |
| 6. Atmosfera | Partículas, som e estações | ENG-08, 09, 10, 15 e 16 | EST-08 a EST-12 prontos |

A etapa 1 é pequena de propósito: valida a estética e o ciclo de vida juntos, antes de multiplicar o conteúdo.

### Fora do escopo

- Missões, comércio, fabricação e progressão do jogador.
- Combate elaborado e equipamentos.
- Multijogador.
- Dimensões além do mundo principal.
- Povoados maiores que `128 × 128` blocos.

## 14. Decisões

| # | Decisão | Recomendação | Por quê |
|---|---|---|---|
| 1 | Qual é a origem das texturas atuais do `core`? | Confirmar a origem e refazer o que não tiver licença, começando pela etapa 1 | Os nomes e o desenho de muitas são muito próximos dos do Minecraft. Se vierem de lá, não podem ser distribuídas com o jogo |
| 2 | As mudanças de engine entram junto ou o mod começa só com o que existe? | **Decidido pelo Ruan em 2026-12-27**: a engine evolui junto | Itens planejados na seção `evolucao` do backlog |
| 3 | O mundo terá dia e noite? | **Decidido pelo Ruan em 2026-12-27**: sim, com nuvens e neblina | Ver [day-night-cycle](day-night-cycle/plan.md) |
| 4 | Quanta magia? | Fadas, gnomos e espíritos raros e discretos | Mantém o equilíbrio entre os três pilares |
| 5 | Quão perigoso é o mundo? | Superfície pacífica e desafio só nas dungeons | Combina com a estética; e hoje o jogador não tem vida |
| 6 | Mundos salvos antigos precisam continuar iguais? | Não: avisar e recomendar mundo novo a cada etapa | Preservar o terreno antigo exigiria manter gerações anteriores dentro do mod |
