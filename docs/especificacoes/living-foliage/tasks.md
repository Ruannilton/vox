# living-foliage — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-g13we5`
- **Atualizado em**: 2027-01-01
- **Próximo passo**: `FOL-08`, com a vez do PC
- **Bloqueios e achados**: o Ruan escolheu texturas de 16 pixels (2027-01-01), que podem mudar depois por `TEXTURE_SIZE`. As folhas usam `cull_neighbors: true`. `generate.py` na `main` já reescreve cinco biomas subterrâneos só por formatação; eles ficaram de fora deste PR. Nada foi visto no jogo ainda.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Engine e empacotador

- [ ] **FOL-01 — Campo `foliage` e modelos que passam do bloco**
  - **Escopo**: `vox-vpack/types.rs`, `voxel_types.rs`, `vox-pack-cli` (`builder.rs`, `builder_assets.rs`).
  - **Validação**: testes do `vox-pack-cli` no CI.

- [ ] **FOL-02 — Texturas de tamanhos diferentes no mesmo pacote**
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

- [ ] **FOL-06 — Troca nos blocos do `core`**
  - **Escopo**: `tools/core_content/foliage.py`, `generate.py`, `mods/core`.
  - **Validação**: `python tools/core_content/generate.py` sem problemas e pacote montado no CI.

## Fase 3 — Validação

- [ ] **FOL-07 — CI verde e documentação**
  - **Escopo**: especificação raiz, arquitetura, manual técnico, `estrutura-mod-vmod.md`, `conteudo-do-core.md`.
  - **Validação**: CI do GitHub Actions.

- [ ] **FOL-08 — Antes, depois e custo no PC**
  - **Escopo**: mesma câmera e mesmo replay na `main` e na branch; GPU, VRAM, carga, VUIDs e `untracked_frees`.
  - **Validação**: imagens e tabela neste arquivo.
