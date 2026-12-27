# distant-terrain-fixes — Plano

## 1. Objetivo

O terreno distante (LOD coarse) mostra o que o jogador cavou, não deixa colunas sem desenho perto da troca entre o terreno perto e o distante, e some aos poucos no céu antes da borda.

## 2. Escopo

- **Escavações vistas de longe** (antigo `BLK-71`): a geração coarse a partir do worldgen ignora os voxels que têm alteração registrada.
- **Frestas entre o terreno perto e o distante** (antigo `BLK-86`):
  - o coarse cobre todo chunk que o full não pode desenhar;
  - slots full lidos pela geração coarse não são reciclados antes do fim da leitura;
  - a borda do anel coarse ganha as faces laterais viradas para os chunks full.
- **Neblina de distância** (antigo `BLK-47`): o terreno e a água viram a cor do céu antes da borda do anel coarse.

### Não escopo

- Copas das árvores distantes (`BLK-85`) e água distante, que têm entregas próprias.
- Tornar a neblina configurável no `vox.ini`.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `voxel_lod.rs`, `voxel_worker.rs`, `voxel_engine.rs` (`RetiringSlot`), `voxel_light.rs`, `voxel_gpu.rs`, `voxel_types.rs`; `worldgen_lod.slang`, `render.slang`, `fluid_render.slang`, `lib/distance_fog.slang`; `tools/sim/lod_coarse_sim.py`.
- **Quem desenha cada chunk** (decidido na worker):

| Chunk full | Coarse | Desenho |
|---|---|---|
| Não pode ser desenhado (ausente, `GENERATING` ou `CACHED`) | `Cached`, mesmo regenerando | Coarse |
| `RENDERABLE` | Regenerando ou ainda não gerado | Full |
| `RENDERABLE` | Pronto | Nível da histerese ou transição entre os dois |
| `EMPTY` | Qualquer um | Nível da histerese |

- **Máscara de alterações**: 1 bit por voxel (`1.024` palavras por job), em uma região no fim do binding `49` (`coarse_stamp_cells`), a partir da palavra `131.072`. Ocupa 1 MiB. O job a usa quando `source_full_slot == COARSE_SOURCE_EDITED_WORLDGEN` (`0xFFFFFFFD`).
- **Origem da regeneração**: escolhida ao enviar o lote, não ao enfileirar. Se o chunk full já foi descarregado, a origem é o worldgen com a máscara.
- **Slot full em leitura**: `RetiringSlot.release_coarse_value` guarda o valor da `coarse_timeline` do último lote que lê o slot.
- **Borda**: perto do anel, `VisibleCoarseChunk.neighbor_slots` só aponta para vizinhos desenhados apenas como coarse. Os demais viram `NEIGHBOR_SLOT_INVALID`, e a malha emite a face lateral.
- **Neblina**: `LightGlobals.distance_fog` (`inicio`, `fim`) passa a estrutura para 192 B. `fim = (lod_radius_coarse - 2) * 32` e `inicio = 0,65 * fim`. O terreno recebe a neblina antes da mistura das camadas translúcidas, e cada camada perde opacidade pela própria distância. Não se aplica com a câmera dentro de um fluido.
- **Invariantes**: orçamento `192v/96t` por região inalterado; nunca liberar slot em voo; `CoarseGenerationJob` continua com 32 B e `CoarseStampJob` com 16 B.

## 4. Fases

- **Fase 1 — Implementação (`DTF-01`..`DTF-04`)**: código, simulação e testes, sem placa de vídeo.
- **Fase 2 — Validação (`DTF-05`..`DTF-06`)**: conferência no jogo, captura Tracy e documentação.

## 5. Critérios de Aceite

1. `python tools/sim/lod_coarse_sim.py` e os testes de `vox-engine` passando, com 0 avisos.
2. No jogo: uma escavação grande aparece vista de longe, e nenhuma coluna de terreno fica com a cor do céu ao voltar de outro lugar.
3. `0 VUIDs` e `untracked_frees = 0` com `--full-teardown`.
4. Captura Tracy sem piora do tempo de quadro.
