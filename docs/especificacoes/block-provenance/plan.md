# block-provenance — Plano

## 1. Objetivo

A engine sabe quais blocos o jogador colocou e quais são de estruturas, e a natureza não os destrói sem permissão.

Item `BLK-110` do backlog, seção `evolucao`. Atende a ENG-12 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Marca de blocos colocados pelo jogador, salva com o mundo.
- Consulta de estrutura por posição, também para estruturas sem eventos.
- Proteção automática contra crescimento, expansão, mobs e tickers, com exceção declarada.
- Condição `player_built` nas regras e consulta no SDK.

### Não escopo

- Dono por jogador e áreas privadas.
- Proteção contra explosões e contra o próprio jogador.

## 3. Contratos e Arquitetura

### Situação atual

- `EDIT_CAUSE_PLAYER` existe só na mensagem da mudança. Depois dela, nada distingue um bloco do jogador, nem no save, que grava apenas a diferença em relação ao terreno.
- Só estruturas com eventos registram seus voxels em `voxel_to_mb`.

### Proposta

- **Módulos**: novo `block_provenance.rs`; `voxel_worker.rs`, `voxel_edit.rs`, `voxel_multiblock.rs`, `world_conditions.rs`, `vox-save/src/region.rs`, `world_save/`, SDK.
- **Dado**: por chunk, lista ordenada de `u16` ou mapa de 4 KiB, o que for menor. Só existe onde o jogador construiu e acompanha as regiões carregadas do save.
- **Save**: seção nova `PLAYER_BLOCKS = 7`. Versões antigas do jogo preservam seções desconhecidas.
- **Onde barrar**: na worker thread, ao aceitar a edição. Edições com causa `GROWTH`, `SPREAD`, `TICKER` ou `MOB` em voxel protegido são recusadas, e quem pediu é avisado.
- **Exceção**: `"overgrows": ["ruin_stone"]` no bloco que cresce libera alvos por tag; estruturas podem declarar `"weathering": true`.

### Invariantes e limites

- O dono do mundo continua sendo a worker thread. A main consulta uma cópia publicada, sem bloqueio.
- Quebrar o bloco apaga a marca. Mundo antigo começa sem marcas e não recebe proteção retroativa.

**Depende de**: nenhum outro item.

## 4. Fases

- **Fase 1 — Marca (`BPR-01`..`BPR-02`)**: registrar blocos do jogador; salvar as marcas.
- **Fase 2 — Proteção (`BPR-03`..`BPR-04`)**: localizar estrutura por posição; recusar edições da natureza.
- **Fase 3 — Uso por mods (`BPR-05`)**: expor condição e consulta.
- **Fase 4 — Fechamento (`BPR-06`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Uma cabana do jogador e um chalé gerado ficam intactos cercados de mudas, musgo e hera.
2. Uma ruína marcada para envelhecer é coberta aos poucos.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: até 1 MiB de RAM para 100 mil blocos colocados.
