# wind-simulation — Plano

## 1. Objetivo

O mundo tem vento com direção e força que mudam com a hora e a região. Ele desvia de paredes e morros, move plantas, água e partículas, e, quando é muito forte, empurra o jogador e os mobs.

Item `BLK-119` do backlog, seção `evolucao`. Estudo que originou o plano: [Vento no Vox](https://claude.ai/artifact/6Xm3jDAWwf6aJDbQk7GTRX).

## 2. Escopo

- Vento regional por fórmula, com rajadas, usado por nuvens e partículas.
- Campo local em volta do jogador, com abrigo atrás de obstáculos e passagem por portas e túneis.
- Empurrão no jogador e nos mobs com vento muito forte, com opção de desligar.
- Balanço de plantas e folhas, com tipo de movimento definido no bloco.
- Ondulação da água conforme o vento do lugar.
- Leitura do vento e criação de fontes por mods.

### Não escopo

- Chuva, neve e tempestade.
- Vento que empurra a massa de água.
- Troncos, blocos dinâmicos `16³` e terreno distante em movimento.
- Planador, barco, moinho, fogo e cheiro. Podem usar a leitura por mods depois.
- Som do vento, que depende de `BLK-102`.

## 3. Contratos e Arquitetura

### Situação atual

- `voxel_clouds.rs` tem direção fixa (`WIND_DIRECTION`) e `wind_vector`, uma rajada igual no mundo inteiro calculada com o relógio do quadro, e não com o tick.
- As nuvens usam `tempo × direção` como deslocamento. Trocar a direção nessa conta faria o céu saltar.
- `particles.slang` já soma `light_globals.wind_and_time` conforme o campo `wind` de cada efeito.
- `ecs.rs` define `velocity.x/z` do jogador direto do comando a cada passo e soma a corrente só quando ele está na água.
- `apply_water_to_land_mob` (`mob.rs`) é o modelo para somar uma força externa a um mob.

### Proposta

- **Módulos novos**: `wind.rs` (vento regional e leitura), `wind_field.rs` (campo local e thread própria), `lib/wind.slang`.
- **Módulos alterados**: `voxel_clouds.rs`, `atmosphere.rs`, `ecs.rs`, `mob.rs`, `render_graph_bridge.rs`, `wasm_ecs_runtime.rs`, `vox-vpack`, `vox-config`, `vox-mod-abi`, `vox-mod-sdk`, `render.slang`, `heavy.slang`, `particles.slang`, `fluid_render.slang`, `tools/vox_pack`.
- **Unidade**: blocos por segundo. O vetor aponta para onde o ar vai.

#### Vento regional

- `regional_wind(seed, total_ticks, x, z) -> Vec2`, função pura, avaliada uma vez por tick na posição do jogador. A GPU recebe o valor pronto; só a rajada é calculada nos dois lados.
- Direção e força vêm de ruído lento no tempo (minutos) e no espaço (cerca de 1.000 blocos).
- `atmosphere.wind` do bioma, com `strength` e `gustiness`, multiplica a força. A mistura na divisa é a mesma dos tons de bioma. A altitude aumenta a força.
- A rajada é um ruído que viaja com o vento e é aplicado na leitura, sem recalcular o campo.
- As nuvens usam uma função analítica de deslocamento `D(t)`; o vento delas é a derivada de `D`. Assim a direção muda sem salto e sem estado no save.

#### Campo local

- Grade de `64 × 32 × 64` células de 2 blocos, centrada no jogador e deslocada em passos de 8 células.
- Entrada: mapa de sólidos do mirror (`MirrorChunkPage.solid`), copiado pela thread principal sob o lock de leitura do mirror, até 8 páginas por tick. Folhas e plantas com estilo de vento contam como abertas. Cada face da grade guarda a fração aberta (0 a 4 colunas de 2 blocos).
- Cálculo em duas etapas: abrigo, marchando a favor do vento; depois correção de pressão com SOR red-black, para o ar não sumir nem surgir.
- O campo é relativo (vento livre = 1). A força só multiplica, então mudar a força não recalcula nada. A direção é dividida em 32 setores, e a troca de setor mistura os dois últimos campos.
- Recalcula quando muda o setor, a janela ou um bloco sólido dentro dela, no máximo 2 vezes por segundo.
- Saída `RGBA8_SNORM` por célula, 512 KiB por campo, publicada para a main sem bloqueio e enviada à GPU.
- `wind_at(position)` é a única leitura da gameplay: `regional × campo × rajada + fontes`. Fora da janela usa só o vento regional, com transição na borda.

#### Empurrão

- Só o que passa do limite empurra: `min((força − limite) × resposta, teto)`.
- Valores iniciais, a ajustar no jogo: limite de 14 blocos/s e teto de 60% da velocidade de caminhada, para o jogador sempre conseguir avançar contra o vento.
- No jogador, soma à velocidade do comando depois do ramo de água. Não se aplica submerso.
- Nos mobs, o componente opcional `vox:wind_resistance` vai de 0 a 1. Voadores sentem mais; submersos não sentem.
- `[world] wind_push = on | off`, ligado por padrão.

#### Desenho

- Campo `wind` do bloco: `style` (`blade`, `leaves`, `hanging`) e `strength`. Fica nos bits 2 a 7 de `BlockDefinition.biome_tint`. Sem o campo, o estilo vem das tags do bloco.
- O deslocamento depende só da posição do vértice no mundo, para folhas vizinhas continuarem coladas. Limite de 0,06 bloco em folhas e 0,22 no topo de plantas. Só a posição projetada muda.
- O balanço some entre 40 e 60 blocos da câmera.

### Invariantes e limites

- A worker thread continua sendo a única dona do mundo (regra 12): a thread do vento só recebe uma cópia dos sólidos.
- O tick em que um campo novo passa a valer é fixo no pedido. Em replay a troca espera o resultado; no jogo normal, o campo anterior continua até o novo chegar.
- As caixas de descarte (frustum e Hi-Z) ganham folga igual ao maior deslocamento.
- O vento não acorda água em repouso.
- Buffers com paridade nos hooks de memória (regra 14).

**Depende de**: nada aberto. Usa o relógio (`BLK-96`), os tons de bioma (`BLK-99`) e as partículas (`BLK-101`), que já estão na `main`.

## 4. Fases

- **Fase 1 — Vento regional (`WND-01`..`WND-03`)**: fórmula, biomas, nuvens e partículas.
- **Fase 2 — Campo local (`WND-04`..`WND-06`)**: simulação, thread e envio à GPU. Gate: casa fechada sem vento e sem piora no tempo de quadro.
- **Fase 3 — Empurrão (`WND-07`..`WND-08`)**: jogador e mobs.
- **Fase 4 — Plantas e água (`WND-09`..`WND-10`)**.
- **Fase 5 — Mods (`WND-11`..`WND-12`)**: leitura e fontes; o ventilador depende de confirmação do Ruan.
- **Fase 6 — Fechamento (`WND-13`)**.

## 5. Critérios de Aceite

1. Direção e força mudam com a hora e entre regiões, sem salto nas nuvens.
2. Dentro de casa fechada o vento fica abaixo de 2% do externo; com duas portas opostas abertas, passa de 20%.
3. Com vento acima do limite, jogador e mobs são empurrados ao ar livre e não são atrás de uma parede. O jogador ainda consegue andar contra o vento.
4. O mesmo replay produz as mesmas posições de jogador e mobs em duas execuções.
5. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
6. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
7. Captura Tracy comparada com a `main`: sem piora no p95 do quadro nem no tempo de carregamento de chunks.
