# biome-preview-camera — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-y94w6o`
- **Atualizado em**: 2026-12-26
- **Próximo passo**: nenhum
- **Bloqueios e achados**: o recorte usava altitude absoluta em uma caixa fixa de `0` a `64`, e os biomas de `mods/core` ficam entre `60` e `237`. Os seletores de bloco e de gerador do bioma nunca recebiam opções e apareciam vazios; agora são preenchidos por `sync_block_choice_selects`. Ícones fora do pacote padrão do `gpui-kit` precisam entrar em `ToolIcons` (`main.rs`), senão o botão fica em branco.

---

## Fase 1 — Visualização

- [x] **BPC-01 — Ajustar a caixa à altura do bioma**
  - **Depende de**: —
  - **Escopo**: `BiomeColumnSampler`, `BiomeChunkFrame` e `build_biome_chunk_mesh`; paredes com as camadas de blocos até a base; estruturas recortadas nas laterais.
  - **Validação**: `vox test -p vox-mod-studio bounding_box`.

- [x] **BPC-02 — Trocar a seed da visualização**
  - **Depende de**: —
  - **Escopo**: campo e sorteio na barra; a seed do mod continua em `Manifesto`.
  - **Validação**: `vox test -p vox-mod-studio biome_chunk_changes_with_seed`.

- [x] **BPC-03 — Mover o foco da câmera**
  - **Depende de**: `BPC-01`
  - **Escopo**: `OrbitCamera::pan`, `pick_terrain`, marcador do foco durante o arraste e dica dos controles no viewport.
  - **Validação**: `vox test -p vox-mod-studio panning` e `vox test -p vox-mod-studio picking`.

- [x] **BPC-04 — Conferir na janela do Mod Studio**
  - **Depende de**: `BPC-01`, `BPC-02`, `BPC-03`
  - **Escopo**: abrir `mods/core`, percorrer os biomas, trocar a seed, arrastar, focar e usar `Reset câmera`.
  - **Validação**: executado em 2026-12-26 na janela do Mod Studio (Wine, OpenGL por software).
