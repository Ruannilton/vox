# animated-textures — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-wxi2eq`
- **Atualizado em**: 2027-01-02
- **Próximo passo**: nenhum; feature concluída
- **Bloqueios e achados**: `generate.py` reescreve cinco biomas subterrâneos só por formatação; eles ficaram de fora. No modo `6 faces`, os rótulos do Mod Studio não correspondiam às faces editadas; corrigido junto. A emissão é somada ao bloco inteiro e lavava as chamas e os tijolos (já na `main`); baixada para `[0.05, 0.02, 0.005]`, porque a luz da própria lareira já ilumina a face. Os rótulos e a prévia do Mod Studio não foram conferidos com a janela aberta.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Formato, empacotador e shader

- [x] **ATX-01 — Formato da folha e codificação da face**
  - **Escopo**: `crates/vox-vpack/src/texture_animation.rs`, `types.rs`.
  - **Validação**: testes do `vox-vpack` no CI.

- [x] **ATX-02 — Quadros como camadas no empacotador**
  - **Depende de**: `ATX-01`
  - **Escopo**: `tools/vox-pack-cli` (`resolver.rs`, `builder_assets.rs`).
  - **Validação**: `texture_sheets_become_consecutive_layers_of_the_pack` e `texture_sheet_with_an_uneven_grid_is_refused` no CI.

- [x] **ATX-03 — Simulação da escolha do quadro**
  - **Escopo**: `tools/sim/texture_animation_sim.py`.
  - **Validação**: `python tools/sim/texture_animation_sim.py`.

- [x] **ATX-04 — Quadro pelo tempo no shader**
  - **Depende de**: `ATX-03`
  - **Escopo**: `lib/texture_animation.slang`, `lib/constants.slang`, `render.slang`, `rt.slang`.
  - **Validação**: shaders compilados no CI.

## Fase 2 — Conteúdo e Mod Studio

- [x] **ATX-05 — Fogo da lareira**
  - **Escopo**: `tools/core_content/textures.py`, `blocks.py`, `check.py`.
  - **Validação**: `python tools/core_content/generate.py` sem problemas.

- [x] **ATX-06 — Edição e prévia no Vox Mod Studio**
  - **Escopo**: `model.rs`, `texture_frames.rs`, `gl_renderer.rs`, `ui/app_shell_texture_animation.rs`, `ui/texture_animation_form.rs`, `ui/blocks_tab.rs`.
  - **Validação**: testes do `vox-mod-studio` no CI.

## Fase 3 — Validação

- [x] **ATX-07 — CI verde e documentação**
  - **Escopo**: especificação raiz, arquitetura, manual técnico, SDK e guia.
  - **Validação**: CI do GitHub Actions.

- [x] **ATX-08 — Jogo aberto e custo no PC**
  - **Escopo**: lareira animada, VUIDs, `untracked_frees`, GPU e VRAM na `main` e na branch.
  - **Validação**: tabela neste arquivo.

### Medidas no PC (RTX 3050, 1600×900, release, replay padrão, `65ac0a8` contra `1313be8`)

| Captura | GPU média (ms) | GPU p95 (ms) | `draw_mesh_p1` (ms) | VRAM (MiB) |
|---|---|---|---|---|
| `main` 1 | 9,18 | 13,40 | 0,545 | 946,72 |
| nova 1 | 9,13 | 13,32 | 0,556 | 946,74 |
| `main` 2 | 9,12 | 13,39 | 0,546 | 946,72 |
| nova 2 | 9,16 | 13,03 | 0,563 | 946,74 |

O replay não tem lareiras: ele mede o custo nos blocos comuns, não o de uma tela cheia de blocos animados.

No jogo, as quatro lareiras percorrem os quadros na ordem; `ping_pong` e `blend` conferidos em sequências de fotos. `--validation --full-teardown`: 0 VUIDs e `untracked_frees` 0 nos três pools. Imagens e capturas em `C:\vox-agua\bin\debug\texturas-animadas`.
