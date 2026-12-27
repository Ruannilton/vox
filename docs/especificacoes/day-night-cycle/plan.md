# day-night-cycle — Plano

## 1. Objetivo

O mundo tem um relógio próprio: o sol nasce, cruza o céu e se põe, a lua ilumina a noite, e mobs, plantas e mods podem perguntar que horas são.

Item `BLK-96` do backlog, seção `evolucao`. Atende a ENG-04 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Relógio do mundo derivado do tick da simulação, salvo com o mundo e com duração do dia configurável (padrão de 20 minutos).
- Direção e cor da luz principal, cor do céu, luz ambiente e exposição calculadas pela hora, com transições no amanhecer e no entardecer.
- Céu desenhado de verdade: gradiente, disco do sol, lua com fases e estrelas.
- Hora do dia acessível às regras em JSON e ao SDK WASM, com um evento a cada mudança de período (amanhecer, dia, entardecer, noite).

### Não escopo

- Nuvens (`sky-clouds`), neblina (`ground-fog`), cores por bioma (`biome-tint`) e estações (`seasons`).
- Dormir para passar a noite.

## 3. Contratos e Arquitetura

### Situação atual

- O sol é a constante `LIGHT_SUN_DIRECTION` (`voxel_types.rs`), copiada para `LightGlobals` em `voxel_light.rs`. O fundo do céu é `SKY_BACKGROUND_LINEAR_COLOR` (`lib/constants.slang`), usado também como cor da neblina de distância.
- `LIGHT_ANIM_DAY_NIGHT` (`block_behaviors.rs`) já varia luzes por um ciclo próprio de 20.000 ticks, sem relação com o céu. Ele passa a usar o relógio novo.

### Proposta

- **Módulos**: novo `world_clock.rs`; `voxel_light.rs`, `voxel_types.rs`, `block_behaviors.rs`, `world_conditions.rs`, `wasm_ecs_runtime.rs`; `vox-config`, `vox-save`, `vox-mod-abi`, `vox-mod-sdk`; novo `lib/sky.slang`, `render.slang`, `lib/pbr.slang`, `lib/gpu_types.slang`.
- **`WorldClock`** (recurso ECS): `day_length_ticks`, `offset_ticks`; `day_fraction()` de 0 a 1 (0,25 = nascer do sol, 0,5 = meio-dia) e `day_index()`. Sempre derivado de `SimulationClock.tick`, nunca do relógio do computador.
- **`sky_state(day_fraction, day_index) -> SkyState`**: função pura com direção e cor da luz principal, zênite, horizonte, intensidade das estrelas e fase da lua. A luz principal é uma só: sol de dia, lua à noite. A troca acontece com intensidade zero, para a sombra não saltar.
- **Configuração**: `[world] day_length_minutes` (5 a 120) e `[world] fixed_time` (vazio = ciclo ligado).
- **Regras e SDK**: condição `{"time_of_day": {"from": 0.75, "to": 0.25}}`, com intervalo que cruza a meia-noite; import `world_time_of_day`; mensagem `vox:day_phase_changed`.

### Invariantes e limites

- `--replay` usa hora fixa igual à luz atual, salvo pedido explícito, para manter comparáveis os replays e as capturas existentes.
- `LightGlobals` muda junto em Rust e em Slang, com assert de tamanho. Reservatórios e Surface Cache não podem guardar a luz do sol antiga por mais de 2 segundos.
- Mundo salvo antes desta mudança abre às 9h do dia 0.

**Depende de**: nenhum outro item.

## 4. Fases

- **Fase 1 — Relógio e céu na CPU (`DNC-01`..`DNC-03`)**: criar o relógio do mundo; salvar e restaurar a hora; calcular `sky_state` e simular as curvas.
- **Fase 2 — Desenho (`DNC-04`..`DNC-06`)**: alimentar `LightGlobals` pela hora; desenhar céu, sol, lua e estrelas; fazer a luz indireta acompanhar a hora.
- **Fase 3 — Uso pelo jogo (`DNC-07`)**: expor a hora a regras e mods.
- **Fase 4 — Fechamento (`DNC-08`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Um dia completo roda sem salto visível de sombra, cor ou exposição.
2. Salvar às 22h e reabrir mantém 22h.
3. Os níveis `Unlit`, `Low`, `Medium`, `High`, `HighGi` e `Ultra` têm noite legível.
4. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
5. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
6. Captura Tracy comparada com a `main`: custo de GPU até 0,10 ms acima da `main` no nível `High`.
