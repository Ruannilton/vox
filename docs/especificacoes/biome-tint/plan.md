# biome-tint — Plano

## 1. Objetivo

Grama, folhagem, água, céu e neblina mudam de cor conforme o bioma, com mistura suave na divisa e sem um bloco diferente para cada tom.

Item `BLK-99` do backlog, seção `evolucao`. Atende a ENG-09 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Bloco `atmosphere` em `biomes/*.json`: tom de grama, folhagem e água, tom do céu, cor e densidade da neblina.
- Blocos que declaram usar o tom do bioma, em faces escolhidas, com máscara para laterais que misturam terra e grama.
- Mistura das cores na divisa.
- Edição e pré-visualização no Mod Studio.

### Não escopo

- Desenhar a neblina (`ground-fog`), partículas e estações.

## 3. Contratos e Arquitetura

### Situação atual

- A cor vem só da textura do bloco. A geração conhece o bioma da coluna, mas essa informação não chega ao desenho.
- `BlockDefinition` tem `padding_5` e `padding_6` livres. `BiomeDefinition` não tem espaço para as cores.

### Proposta

- **Módulos**: novo `voxel_biome_map.rs`, novo `lib/biome_tint.slang`; `render.slang`, `lod.slang`, `heavy.slang`, `surface_cache.slang`, `wavefront_pt.slang`; `vox-vpack`, `tools/vpack`, `tools/vox_pack`, Mod Studio.
- **Formato**: seção nova do `.vpack` com um registro de atmosfera por bioma. Bioma sem `atmosphere` usa tons neutros, e pacotes antigos continuam abrindo.
- **Bloco**: `"biome_tint": {"kind": "grass" | "foliage", "faces": [...], "mask": "<textura>"}`. Tipo e faces ocupam `padding_5`; o índice da máscara, `padding_6`.
- **Mapa de biomas**: 2 texturas `512 × 512` `RGBA8` em grade toroidal, 1 texel para 4 blocos, cobrindo 1.024 blocos para cada lado da câmera. Uma thread `vox-biome-map` calcula só as faixas que entram, com o serviço de consulta de bioma de `MBS-01`, e o upload tem limite por quadro.

### Invariantes e limites

- O tom é aplicado na leitura do albedo, igual em full, coarse, heavy, luz indireta e mobs parados. Nenhum dado por voxel é acrescentado.
- A região ainda não calculada usa o tom do bioma mais próximo já conhecido, nunca preto.

**Depende de**: [`day-night-cycle`](../day-night-cycle/plan.md), [`mob-biome-spawning`](../mob-biome-spawning/plan.md) (`MBS-01`).

## 4. Fases

- **Fase 1 — Formato (`BTN-01`)**: ler `atmosphere` e `biome_tint`.
- **Fase 2 — Mapa (`BTN-02`..`BTN-03`)**: gerar o mapa de biomas em segundo plano; enviar o mapa à GPU.
- **Fase 3 — Desenho (`BTN-04`..`BTN-05`)**: aplicar o tom em todos os caminhos; aplicar os tons de céu e água.
- **Fase 4 — Autoria (`BTN-06`..`BTN-07`)**: editar no Mod Studio; dar atmosfera aos biomas do `core`.
- **Fase 5 — Fechamento (`BTN-08`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Dois biomas vizinhos com o mesmo bloco `grama` têm verdes diferentes e transição suave.
2. O terreno distante tem a mesma cor do próximo.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: até 0,05 ms de GPU, 4 MiB de VRAM e nenhuma travada da worker thread.
