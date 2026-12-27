# ambient-particles — Plano

## 1. Objetivo

Pétalas, folhas, pólen, esporos, brilhos e fumaça dão vida ao ar, criados por modders em JSON.

Item `BLK-101` do backlog, seção `evolucao`. Atende a ENG-08 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Novo recurso `particles/<nome>.json`: textura, vida, velocidade, gravidade, vento, tamanho, cor e brilho.
- Emissores por bioma, por bloco (cerejeira solta pétalas, chaminé solta fumaça) e por mob.
- Emissão por código, pelo SDK.
- Simulação e desenho na GPU, só em volta da câmera.

### Não escopo

- Colisão precisa com blocos e partículas que iluminam o ambiente.
- Respingos e espuma de água, que pertencem a `conservative-fluids` (`FLU-12`).

## 3. Contratos e Arquitetura

### Situação atual

- Mods não têm partículas. `fluid_particles.slang` existe, mas o Frame Graph não o grava; conferir o que dá para aproveitar antes de criar outro pool.

### Proposta

- **Módulos**: novo `voxel_particles.rs`, novo `particles.slang`; `render_graph_bridge.rs`, `vox-vpack`, `tools/vox_mod`, `tools/vox_pack`, `vox-mod-abi`, `vox-mod-sdk`.
- **Pool**: 32.768 partículas de 32 B em anel, com contagem e desenho indiretos. Partícula nova substitui a mais antiga quando o pool enche.
- **Emissores de bioma**: volume de 48 blocos em volta da câmera, com reaproveitamento pela borda oposta, para a densidade não depender da velocidade do jogador.
- **Emissores de bloco**: índice por chunk na CPU, montado a partir do mirror, limitado aos 512 mais próximos.
- **Desenho**: quads por mesh shader no passe translúcido WBOIT, com opção de brilho próprio.

### Invariantes e limites

- A partícula some ao entrar em bloco sólido, conferido na CPU só para emissores próximos; interiores usam a exposição ao céu.
- O pool pausa e zera em teleporte. Um modo `off` não aloca VRAM.

**Depende de**: [`biome-tint`](../biome-tint/plan.md), [`day-night-cycle`](../day-night-cycle/plan.md).

## 4. Fases

- **Fase 1 — Formato (`APT-01`)**: definir e empacotar `particles/*.json`.
- **Fase 2 — GPU (`APT-02`..`APT-03`)**: simular o pool e os emissores; atualizar e desenhar na GPU.
- **Fase 3 — Emissores (`APT-04`..`APT-05`)**: emitir por bioma, bloco e mob; emitir pelo SDK.
- **Fase 4 — Conteúdo e opções (`APT-06`)**: criar 6 efeitos no `core` e a opção de densidade.
- **Fase 5 — Fechamento (`APT-07`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Os 6 efeitos aparecem no lugar certo, sem atravessar telhados.
2. Correr ou voar não cria faixas vazias nem acúmulos.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: até 0,20 ms de GPU com o pool cheio.
