# mob-biome-spawning — Plano

## 1. Objetivo

Cada espécie nasce no bioma, no solo, na altitude e na hora certos, em grupos, com limite por espécie e por área.

Item `BLK-105` do backlog, seção `evolucao`. Atende a ENG-01 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Bloco `spawn` em `mobs/*.json` com biomas, solo, altitude, água por perto, hora, tamanho do grupo, peso e limites.
- Serviço de consulta de bioma por coluna para a thread principal, reutilizado por outros itens.
- Contagem de população por espécie e por área, incluindo mobs guardados em chunks descarregados.
- Volta lenta de espécies raras e fim do nascimento do mob piloto.

### Não escopo

- Predação e reprodução (`mob-behavior-actions`, `mob-lifecycle`).
- Nascimento em cavernas (`underground-life`).

## 3. Contratos e Arquitetura

### Situação atual

- `vox:chunk_mob_spawner` ignora o bioma e escolhe qualquer chão aberto perto do jogador. `max_active` e `max_nearby` contam todos os mobs do mundo (`flora_tickers.rs`), então 8 coelhos impedem o nascimento de uma raposa.
- `mob_pilot_spawner_system` (`mob.rs`) cria `herbivore_pilot` uma vez ao redor do jogador, até `MOB_DEFAULT_MAX_ACTIVE = 8`.
- `MobHabitat` já confere água no ponto de nascimento, mas todas as espécies são `Land`.

### Proposta

- **Módulos**: novo `biome_lookup.rs`, novo `mob_spawning.rs`; `flora_tickers.rs`, `mob.rs`, `ecs.rs`, `spatial_index.rs`, `vox-vpack`, empacotador, Mod Studio (aba Mobs).
- **`BiomeLookup`**: `biome_at(x, z)` sobre `worldgen_column_topographic_cpu`, com cache por área de `32 × 32` e amostra a cada 4 blocos. Com pipeline Slang próprio, usa a sonda da GPU de forma assíncrona e responde "desconhecido" até chegar.
- **Formato**: `"spawn": [{"biomes": [], "soil": [], "altitude": {}, "water_distance": {}, "time_of_day": {}, "group": {"min": 2, "max": 5}, "weight": 10, "max_per_area": 12, "area_radius": 96}]`.
- **Escolha**: a cada passo lento, sorteia um chunk entre 24 e 96 blocos do jogador, descobre o bioma, sorteia a espécie por peso entre as que cabem e cria o grupo em chão livre. Tudo derivado de semente e tick.
- **Estruturas**: `vox:structure_ambient_spawn` passa a contar só a própria espécie na área e ganha `spawn_offset` em relação à âncora.

### Invariantes e limites

- Bioma ou água desconhecidos adiam o nascimento, nunca liberam.
- Teto global de segurança: 256 mobs ativos. O orçamento de ossos (`MAX_MOB_POSE_BONES = 16.384`) continua valendo.
- Regras antigas de `chunk_mob_spawner` continuam aceitas, agora com contagem por espécie.

**Depende de**: [`day-night-cycle`](../day-night-cycle/plan.md) (só o filtro de hora, em `MBS-04`).

## 4. Fases

- **Fase 1 — Consulta de bioma (`MBS-01`)**: criar `BiomeLookup`.
- **Fase 2 — Regras (`MBS-02`..`MBS-04`)**: ler e validar `spawn`; simular populações; implementar o nascimento.
- **Fase 3 — Migração (`MBS-05`..`MBS-06`)**: corrigir contagens e retirar o piloto; editar no Mod Studio e configurar o `core`.
- **Fase 4 — Fechamento (`MBS-07`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Um bioma cheio de uma espécie ainda recebe as outras.
2. Sair e voltar a uma área não multiplica mobs.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: `mob_spawning` até 0,1 ms por execução, sem travada na consulta de bioma.
