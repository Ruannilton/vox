# sky-clouds — Plano

## 1. Objetivo

O céu tem nuvens em blocos macios que se movem com o vento, mudam de cor com a hora e projetam sombras leves no chão.

Item `BLK-97` do backlog, seção `evolucao`. Atende a ENG-15 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Camada de nuvens com altura, cobertura, espessura e velocidade configuráveis.
- Nuvens vistas de baixo, de lado e de cima, passando na frente de montanhas altas quando for o caso.
- Sombra das nuvens no terreno e na água.
- Cobertura que varia devagar ao longo do dia.

### Não escopo

- Chuva, neve e tempestade. Ficam para uma especificação futura de clima.
- Nuvens dentro das quais se constrói ou colide.

## 3. Contratos e Arquitetura

### Situação atual

- Não há nenhuma nuvem na engine. O pixel de céu é resolvido em `composite_image` (`render.slang`).
- Há terreno acima de `y = 237` nos biomas gelados, então a camada pode ser atravessada por montanhas e pelo jogador.

### Proposta

- **Módulos**: novo `voxel_clouds.rs`, novo `clouds.slang` e `lib/clouds_common.slang`; `render_graph_bridge.rs`, `render.slang`, `lighting.slang`, `fluid_render.slang`, `vox-config`.
- **Dado**: mapa de cobertura `256 × 256` `R8_UNORM`, repetível, gerado na CPU a partir da semente. Cada texel é uma célula de `12 × 4 × 12` unidades. O vento só desloca a coordenada de leitura.
- **Desenho**: passe de compute `cloud_layer` em meia resolução que percorre as células por DDA dentro da camada, com no máximo 48 passos. Saída `RGBA16F` com cor e opacidade, composta no `composite_image` com teste contra a profundidade.
- **Sombra**: uma leitura do mapa no ponto em que o raio do sol cruza a camada, multiplicando a luz direta por no mínimo 0,65.
- **Configuração**: `[graphics] clouds = off | simple | full`. `simple` desliga a sombra; `Unlit` e `Low` usam `off` ou `simple`.

### Invariantes e limites

- Recursos de tela passam pelo Frame Graph e contam no orçamento de `240 MiB` em 1080p.
- O deslocamento vem do `WorldClock`, para que duas execuções com a mesma semente e hora mostrem as mesmas nuvens.

**Depende de**: [`day-night-cycle`](../day-night-cycle/plan.md).

## 4. Fases

- **Fase 1 — Mapa e simulação (`SKC-01`..`SKC-02`)**: gerar o mapa de cobertura; simular o percurso na camada.
- **Fase 2 — Desenho (`SKC-03`..`SKC-05`)**: criar o passe `cloud_layer`; compor com céu, terreno e translúcidos; projetar a sombra das nuvens.
- **Fase 3 — Opções (`SKC-06`)**: adicionar as opções e os perfis.
- **Fase 4 — Fechamento (`SKC-07`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. As nuvens têm aparência de blocos arredondados e cor coerente às 6h, 12h, 18h e 0h.
2. Atravessar a camada voando não causa piscada.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: `CloudLayer` até 0,25 ms em 1080p no nível `High`.
