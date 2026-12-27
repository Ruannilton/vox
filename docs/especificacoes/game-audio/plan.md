# game-audio — Plano

## 1. Objetivo

O mundo tem som: ambiente por bioma e hora, passos, blocos, água, mobs e música, com recursos criados por mods.

Item `BLK-102` do backlog, seção `evolucao`. Atende a ENG-10 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Novo crate `vox-audio`, sem dependência da engine, com som 3D, volumes por categoria e mistura de ambientes.
- Recursos `sounds/<nome>.json` com arquivos `.ogg`, variações, volume, alcance e categoria.
- Sons de passo e de bloco por tag, vozes de mob por ação, ambiente por bioma e hora.
- Tocar som pelo SDK.

### Não escopo

- Eco calculado por raios, voz e música adaptativa.

## 3. Contratos e Arquitetura

### Situação atual

- A engine não tem áudio nem dependência para isso.

### Proposta

- **Módulos**: novo `crates/vox-audio`; `crates/vox-app` (ligação), novo `audio_events.rs` na engine, `vox-vpack`, empacotadores, `vox-config`, SDK.
- **Biblioteca candidata**: `kira` (0.12.6 em crates.io em 2026-12-27), feita para jogos, contra `rodio` e `cpal`. A escolha é a primeira task e vira ADR.
- **Fronteira**: a engine publica `AudioEvent` (som, posição, categoria, volume) e a posição do ouvinte em uma fila limitada. O crate consome; nunca o contrário.
- **Limites**: 64 vozes. Acima disso, sai a mais distante e de menor prioridade.

### Invariantes e limites

- Sem placa de som, ou em `--replay` e captura headless, o jogo roda em silêncio e sem erro.
- Nenhuma leitura de disco ou decodificação na thread principal ou na worker. Alocações continuam contadas no pool `RAM` do Tracy.
- Todo arquivo de som do `core` tem origem e licença registradas.

**Depende de**: [`mob-biome-spawning`](../mob-biome-spawning/plan.md) (`MBS-01`), [`day-night-cycle`](../day-night-cycle/plan.md).

## 4. Fases

- **Fase 1 — Base (`AUD-01`..`AUD-03`)**: escolher a biblioteca; criar `vox-audio`; empacotar `sounds/*.json` e `.ogg`.
- **Fase 2 — Ligação com o jogo (`AUD-04`..`AUD-05`)**: emitir sons de passos, blocos, água e mobs; misturar ambientes por bioma e hora.
- **Fase 3 — Mods e opções (`AUD-06`)**: tocar som pelo SDK e ajustar volumes.
- **Fase 4 — Fechamento (`AUD-07`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Cada bioma do `core` tem um ambiente reconhecível de olhos fechados.
2. Tirar o dispositivo de som durante o jogo não trava nem fecha.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: até 0,1 ms por quadro na thread principal.
