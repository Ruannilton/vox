# mob-aquatic-locomotion — Plano

## 1. Objetivo

Peixes nadam em três dimensões, sapos e patos usam água e terra, e mobs terrestres boiam em vez de andar no fundo.

Item `BLK-108` do backlog, seção `evolucao`. Atende a ENG-03 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Locomoção aquática e anfíbia, configurada em JSON.
- Habitat lido do JSON da espécie.
- Flutuação e correnteza para qualquer mob.
- Reação a encalhar.

### Não escopo

- Nado do jogador e empuxo de corpos físicos (`FLU-15`).
- Cardumes com física própria; o grupo vem de `vox:mob_herd`.

## 3. Contratos e Arquitetura

### Situação atual

- `MobHabitat::Water` existe e confere o ponto de nascimento, mas nenhuma espécie o usa e não há como nadar. Os modos de locomoção são `Ground` e `Aerial`.
- O A* terrestre já dá custo à água (`aquatic_step_cost`), e `find_aerial_path_3d` já resolve caminho em 3D.

### Proposta

- **Módulos**: novo `mob_aquatic.rs`; `mob.rs`, `mob_nav.rs`, `mob_ai`, `vox-mod-abi`, SDK, empacotador.
- **ABI (aditiva)**: `MOB_LOCOMOTION_MODE_AQUATIC = 2` e `MOB_LOCOMOTION_MODE_AMPHIBIOUS = 3`; componente `vox:mob_aquatic_locomotion` (velocidades, profundidade mínima e máxima, tempo fora d'água, flutuação).
- **Água**: sempre pela `FluidBridge` (`sample_at`, `is_water_known`). Água desconhecida é intransponível para quem nada.
- **Navegação**: `find_aerial_path_3d` generalizado por um critério de célula livre: ar para voar, água para nadar.

### Invariantes e limites

- Peixe não atravessa a superfície nem entra em célula com menos de 60% de água.
- Encalhado: busca água por perto; sem água, perde vida depois do tempo limite.
- A superfície segue o nível fluido; boiar não pode tremer com água em movimento.

**Depende de**: [`mob-biome-spawning`](../mob-biome-spawning/plan.md).

## 4. Fases

- **Fase 1 — Nado (`MAQ-01`..`MAQ-04`)**: simular nado e flutuação; generalizar a navegação 3D; implementar a locomoção aquática e anfíbia; fazer mobs terrestres boiarem.
- **Fase 2 — Conteúdo (`MAQ-05`)**: criar 1 peixe e 1 anfíbio de referência.
- **Fase 3 — Fechamento (`MAQ-06`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Peixes, sapos e um mob terrestre dividem o mesmo lago sem erro.
2. Esvaziar o lago encalha os peixes sem travar o jogo.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: 40 peixes ativos até 0,2 ms por tick.
