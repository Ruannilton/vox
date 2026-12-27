# ground-fog — Plano

## 1. Objetivo

Vales, pântanos e florestas têm neblina baixa que se forma de madrugada, se dissipa de dia e varia conforme o bioma.

Item `BLK-98` do backlog, seção `evolucao`. Atende a ENG-16 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Neblina com densidade por altura: mais forte no chão e em baixadas, rala no alto.
- Densidade e cor por bioma e por hora, com transição suave ao andar.
- Brilho em volta do sol quando ele é visto através da neblina.
- Mesmo efeito em terreno, água, translúcidos, mobs, sub-blocos e nuvens.

### Não escopo

- Raios de luz volumétricos e neblina iluminada por tochas.
- Mudar o alcance da visão ou a neblina de distância.

## 3. Contratos e Arquitetura

### Situação atual

- Já existe a **neblina de distância** (`lib/distance_fog.slang`), entregue em `distant-terrain-fixes`: esconde a borda do mundo carregado, entre 65% e 100% do raio coarse. Ela continua como está, e este item é uma segunda camada, com outra função.
- Com a câmera dentro de um fluido, a absorção do fluido substitui a neblina. Essa regra vale também para a neblina nova.

### Proposta

- **Módulos**: novo `lib/atmospheric_fog.slang`; `render.slang`, `fluid_render.slang`, `clouds.slang`, `lib/gpu_types.slang`; `voxel_light.rs`, `voxel_types.rs`, `vox-config`.
- **Modelo**: densidade exponencial em `y`, com integral fechada ao longo do raio da câmera ao ponto. Uma conta por pixel, sem passe novo e sem textura.
- **`LightGlobals`** ganha `fog_color_density` e `fog_height_params` (altura base, queda, intensidade do brilho do sol, reserva).
- **Origem dos valores**: `atmosphere.fog` do bioma (`biome-tint`), vezes a curva da hora. A CPU mistura os biomas ao redor da câmera e suaviza a mudança em 3 segundos.
- **Interior**: a exposição ao céu na câmera e no ponto reduz a neblina, para casas e cavernas não ficarem enevoadas.

### Invariantes e limites

- A ordem é fixa: neblina atmosférica sobre a superfície, depois a neblina de distância, depois as camadas translúcidas.
- Densidade zero produz a mesma imagem de antes.

**Depende de**: [`day-night-cycle`](../day-night-cycle/plan.md), [`biome-tint`](../biome-tint/plan.md).

## 4. Fases

- **Fase 1 — Modelo (`GFG-01`..`GFG-02`)**: simular a integral da neblina; escrever `lib/atmospheric_fog.slang`.
- **Fase 2 — Aplicação (`GFG-03`..`GFG-04`)**: aplicar em todas as superfícies; tirar a neblina de interiores.
- **Fase 3 — Bioma e hora (`GFG-05`..`GFG-06`)**: ligar densidade e cor ao bioma e à hora; adicionar opção no jogo.
- **Fase 4 — Fechamento (`GFG-07`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. A neblina aparece no Pântano de madrugada e some perto do meio-dia.
2. O interior de uma casa e de uma caverna fica limpo.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: até 0,08 ms de GPU em 1080p.
