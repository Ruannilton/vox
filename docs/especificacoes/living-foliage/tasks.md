# living-foliage — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-g13we5`
- **Atualizado em**: 2027-01-01
- **Próximo passo**: aprovação do Ruan sobre a aparência e o custo, e merge do PR 66
- **Bloqueios e achados**: o Ruan escolheu texturas de 16 pixels (2027-01-01), que podem mudar depois por `TEXTURE_SIZE`. As folhas usam `cull_neighbors: true`. `generate.py` na `main` já reescreve cinco biomas subterrâneos só por formatação; eles ficaram de fora deste PR. Primeira rodada no PC (e4a7190 contra 5662e20, RTX 3050): 0 VUIDs, `untracked_frees` 0, sem buracos nem cortes, mas cores desbotadas e copas em remendos. Causa: a normal quase vertical do `soft_light` trocava a face usada pelo Surface Cache, e as texturas eram mais claras que as antigas. Corrigido em bb21b3a e conferido nas fotos. A segunda rodada achou riscos pretos em plantas rasteiras (normal para baixo), corrigidos com o valor absoluto de y; conferidos na rodada final (07b8b27). Ficou de fora: margarida e girassol parecem lâminas cruzadas vistos de raspão.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Engine e empacotador

- [x] **FOL-01 — Campo `foliage` e modelos que passam do bloco**
  - **Escopo**: `vox-vpack/types.rs`, `voxel_types.rs`, `vox-pack-cli` (`builder.rs`, `builder_assets.rs`).
  - **Validação**: testes do `vox-pack-cli` no CI.

- [x] **FOL-02 — Texturas de tamanhos diferentes no mesmo pacote**
  - **Escopo**: `builder_assets.rs`, ampliação por repetição de pixel.
  - **Validação**: testes do `vox-pack-cli` no CI.

- [x] **FOL-03 — Simulação do orçamento e da caixa de culling**
  - **Escopo**: `tools/sim/foliage_sim.py`.
  - **Validação**: `python tools/sim/foliage_sim.py`.

- [x] **FOL-04 — Tufos, variação e luz suave nos shaders**
  - **Depende de**: `FOL-03`
  - **Escopo**: `lib/foliage.slang`, `lib/constants.slang`, `render.slang`, `voxel.slang`, `edit.slang`.
  - **Validação**: `slangc` e `spirv-val --target-env vulkan1.4`.

## Fase 2 — Conteúdo

- [x] **FOL-05 — Modelos e texturas de folhagem**
  - **Escopo**: `tools/core_content/foliage_meshes.py`, `foliage_sprites.py`.
  - **Validação**: limites conferidos ao gerar.

- [x] **FOL-06 — Troca nos blocos do `core`**
  - **Escopo**: `tools/core_content/foliage.py`, `generate.py`, `mods/core`.
  - **Validação**: `python tools/core_content/generate.py` sem problemas e pacote montado no CI.

## Fase 3 — Validação

- [x] **FOL-07 — CI verde e documentação**
  - **Escopo**: especificação raiz, arquitetura, manual técnico, `estrutura-mod-vmod.md`, `conteudo-do-core.md`.
  - **Validação**: CI do GitHub Actions.

- [x] **FOL-08 — Antes, depois e custo no PC**
  - **Escopo**: mesma câmera e mesmo replay na `main` e na branch; GPU, VRAM, carga, VUIDs e `untracked_frees`.
  - **Validação**: imagens e tabela neste arquivo.

### Primeira rodada (média de 2 capturas, release)

| | Replay padrão, base | Replay padrão, nova | Floresta, base | Floresta, nova |
|---|---|---|---|---|
| GPU média (ms) | 9,00 | 9,02 | 9,04 | 9,79 |
| GPU p95 (ms) | 12,90 | 12,95 | 9,25 | 9,99 |
| `draw_mesh_p1` (ms) | 0,45 | 0,55 | 1,92 | 2,92 |
| VRAM (MiB) | 946,1 | 946,0 | 946,1 | 946,0 |
| Carga do terreno (s) | 5,6 | 5,8 | 8,8 | 8,7 |

### Segunda rodada, floresta densa (`bb21b3a`)

| | Base (4 capturas) | Nova (2 capturas) |
|---|---|---|
| GPU média (ms) | 9,00 | 9,99 |
| GPU p95 (ms) | 9,19 | 10,18 |
| `draw_mesh_p1` (ms) | 1,90 | 2,94 |
| VRAM (MiB) | 946,1 | 946,0 |

### Rodada final, floresta densa (`07b8b27`, base `5662e20`)

| | Base (4 capturas) | Nova (2 capturas) |
|---|---|---|
| GPU média (ms) | 9,00 | 9,92 |
| GPU p95 (ms) | 9,19 | 10,13 |
| `draw_mesh_p1` (ms) | 1,90 | 2,91 |
| VRAM (MiB) | 946,1 | 946,0 |

0 VUIDs e `untracked_frees` 0 nos três pools, com `--validation --full-teardown`. Cores médias do carvalho a até 5 níveis por canal da base. Sem tremulação na aproximação de 97 a 43 blocos. Imagens em `C:\vox-agua\bin\debug\vegetacao\fotos`.
