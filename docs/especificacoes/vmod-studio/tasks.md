# vmod-studio — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima e organização de módulo).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Camada Core em `vox-vpack`

- [x] **VM-01 — Implementar encoder/decoder `.vmod` em `vox-vpack`**
  - **Depende de**: —
  - **Escopo**: criar `crates/vox-vpack/src/vmod.rs` bit-compatível com `tools/vpack/vmod_format.odin` (`VmodHeader`, `VmodTocEntry`, FNV-1a 64-bit, CRC32, `is_valid_mod_id`) com testes de roundtrip e decodificação de `bin/mods/core.vmod`.
  - **Validação**: `cargo test -p vox-vpack vmod`.

- [x] **VM-02 — Implementar parser `.vmesh` e malhas builtin em `vox-vpack`**
  - **Depende de**: `VM-01`
  - **Escopo**: criar `crates/vox-vpack/src/vmesh.rs` (`parse_vmesh`, `vmesh_lod0_preview_vertices`, `builtin_cube_preview_vertices`, `builtin_cross_preview_vertices`, `builtin_inset_cube_preview_vertices`) com testes sobre `torch.vmesh`, `grass.vmesh` e `castle.vmesh`.
  - **Validação**: `cargo test -p vox-vpack vmesh`.

- [x] **VM-03 — Expor `biome_height` e novos módulos em `vox-vpack`**
  - **Depende de**: `VM-02`
  - **Escopo**: tornar `biome_height` pública em `crates/vox-vpack/src/worldgen.rs` e exportar `vmod` e `vmesh` em `crates/vox-vpack/src/lib.rs`.
  - **Validação**: `cargo test -p vox-vpack`.

---

## Fase 2 — Modelo, I/O, Importação `.vox` e Preview de Ruído

- [x] **VM-04 — Criar crate `tools/vox-mod-studio` e modelo `ModProject`**
  - **Depende de**: `VM-03`
  - **Escopo**: adicionar `tools/vox-mod-studio` ao `Cargo.toml` raiz, criar `tools/vox-mod-studio/Cargo.toml` (`gpui-kit = "0.12.0"`, `glow`, `image`, `rfd`, `smallvec`, `windows-sys`, `vox-vpack`) e `src/model.rs` com todos os tipos de blocos, biomas, estruturas estáticas e `validate_project`.
  - **Validação**: `cargo test -p vox-mod-studio model`.

- [x] **VM-05 — Implementar I/O de diretório/`.vmod` e importação `.png`/`.vox`**
  - **Depende de**: `VM-04`
  - **Escopo**: criar `tools/vox-mod-studio/src/io.rs` (`load_mod_directory`, `save_mod_directory`, `load_vmod_file`, `export_vmod_file`, `import_texture_png`, `import_magicavoxel_vox` via `vox2vmesh.exe`) com testes sobre `mods/core` e `tools/vox2vmesh/torch.vox`.
  - **Validação**: `cargo test -p vox-mod-studio io`.

- [x] **VM-06 — Implementar gerador de preview 2D/1D de ruído de bioma**
  - **Depende de**: `VM-05`
  - **Escopo**: criar `tools/vox-mod-studio/src/noise_preview.rs` usando `vox_vpack::worldgen::biome_height` e `worldgen_column_cpu`, gerando mapas BGRA8 (2D topográfico/grayscale + corte 1D) e estatísticas min/méd/máx.
  - **Validação**: `cargo test -p vox-mod-studio noise_preview`.

---

## Fase 3 — Renderer 3D OpenGL Offscreen + Picking Voxel

- [x] **VM-07 — Implementar contexto OpenGL 3.3 Core offscreen (WGL + FBO)**
  - **Depende de**: `VM-04`
  - **Escopo**: criar `tools/vox-mod-studio/src/gl_context.rs` com janela Win32 oculta, contexto WGL, `glow::Context`, FBO `GL_RGBA8` + `GL_DEPTH24_STENCIL8` e readback `GL_BGRA` top-down.
  - **Validação**: `cargo test -p vox-mod-studio gl_context`.

- [x] **VM-08 — Implementar `OrbitCamera` e `GlSceneRenderer` para blocos e estruturas**
  - **Depende de**: `VM-07`
  - **Escopo**: criar `tools/vox-mod-studio/src/gl_renderer.rs` com shaders GLSL 330 core, preview de bloco (texturas por face e `.vmesh`), preview de estrutura estática (face culling, grade, eixos, âncora, fatia `Y` e wireframe de cursor/caixa).
  - **Validação**: `cargo test -p vox-mod-studio gl_renderer`.

- [x] **VM-09 — Implementar picking 3D DDA e ferramentas de edição de estrutura**
  - **Depende de**: `VM-04`
  - **Escopo**: criar `tools/vox-mod-studio/src/voxel_picker.rs` (`raycast_structure`, `Attach`/`Paint`/`Erase`/`BoxFill`/`BoxErase`/`Eyedropper`, `mirror_x`/`mirror_z`, `StructureHistory` Undo/Redo).
  - **Validação**: `cargo test -p vox-mod-studio voxel_picker`.

---

## Fase 4 — Interface Desktop GPUI + `gpui-kit`

- [x] **VM-10 — Implementar shell GPUI + `ViewportImageCache` + `main.rs`**
  - **Depende de**: `VM-06`, `VM-08`, `VM-09`
  - **Escopo**: criar `src/ui/viewport_image.rs`, `src/ui/app_shell.rs`, `src/ui/mod.rs` e `src/main.rs` com barra superior (Novo/Abrir/Salvar/Exportar `.vmod`), `TabBar` principal e gestão segura de `RenderImage` com `window.drop_image`.
  - **Validação**: `cargo check -p vox-mod-studio`.

- [x] **VM-11 — Implementar aba de Blocos (`ui/blocks_tab.rs`)**
  - **Depende de**: `VM-10`
  - **Escopo**: lista de blocos + reordenação `block_order`, viewport 3D OpenGL orbital, editor de texturas por face + importar PNG, seletor de malha + importar `.vox` (MagicaVoxel), propriedades de física, emissão e luz.
  - **Validação**: `cargo check -p vox-mod-studio`.

- [x] **VM-12 — Implementar aba de Biomas (`ui/biomes_tab.rs`)**
  - **Depende de**: `VM-10`
  - **Escopo**: lista de biomas, visualizador em tempo real do ruído resultante (2D + corte 1D + modo multi-bioma), composição de camadas de ruído, propriedades climáticas/altura, seleção de blocos e spawns de estruturas com frequência.
  - **Validação**: `cargo check -p vox-mod-studio`.

- [x] **VM-13 — Implementar aba de Estruturas Estáticas (`ui/structures_tab.rs`)**
  - **Depende de**: `VM-10`
  - **Escopo**: editor 3D estilo MagicaVoxel com paleta de blocos do mod, barra de ferramentas (`Attach`/`Paint`/`Erase`/`Box`/`Eyedropper`/Mirror/Fatia Y/Undo/Redo), viewport 3D OpenGL interativo e painel de propriedades (`size`, `anchor_offset`, `random_yaw`, `events`, `layers_y`/`voxels`).
  - **Validação**: `cargo check -p vox-mod-studio`.

- [x] **VM-14 — Implementar aba de Manifesto e `run_mod_studio.bat`**
  - **Depende de**: `VM-10`
  - **Escopo**: criar `src/ui/manifest_tab.rs` (metadados do mod, `worldgen` e painel de validação) e `run_mod_studio.bat` na raiz.
  - **Validação**: `cargo build --bin vox-mod-studio`.

---

## Fase 5 — Validação Integrada e Documentação

- [x] **VM-15 — Executar suíte completa, validação `.vmod` e smoke test OpenGL**
  - **Depende de**: `VM-11`, `VM-12`, `VM-13`, `VM-14`
  - **Escopo**: rodar `cargo test --workspace`, `cargo test --workspace --features tracy`, exportar `.vmod` de `mods/core` validando com `vox-mod --inspect` e executar `vox-mod-studio.exe --smoke-test`.
  - **Validação**: todos os testes e smoke test passando com 0 warnings e 0 erros.

- [x] **VM-16 — Atualizar documentação consolidada e backlog**
  - **Depende de**: `VM-15`
  - **Escopo**: marcar tasks `[x]`, fechar `BLK-44` e `BLK-46` em `docs/obsidian/tracking/backlog.md`, atualizar `00-especificacao-raiz.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: revisão dos arquivos de documentação.

---

## Fase 6 — Melhorias de UX, Preview 3D 128×128 e Texturas em Estruturas

- [x] **VM-17 — Adicionar nomes em camadas de ruído e helpers de face/textura em `model.rs`**
  - **Depende de**: `VM-16`
  - **Escopo**: `BiomeNoiseLayerSpec.name`, `BlockTextureSpec::{slot_names, set_slot}` e `ModProject::{find_block, block_face_textures}`.
  - **Validação**: `cargo test -p vox-mod-studio model`.

- [x] **VM-18 — Renderizar texturas reais em estruturas e preview 3D de chunk 128×128 em `gl_renderer.rs`**
  - **Depende de**: `VM-17`
  - **Escopo**: batching por textura em `render_structure_preview`, `OrbitCamera::for_biome_chunk_128`, `rebuild_biome_chunk_128` e `render_biome_chunk_128_preview`.
  - **Validação**: `cargo test -p vox-mod-studio gl_renderer`.

- [x] **VM-19 — Implementar snapshots salvar/descartar, miniaturas e controles `Select`/`ColorPicker`/`Input` em `app_shell.rs`**
  - **Depende de**: `VM-18`
  - **Escopo**: `saved_blocks`/`saved_biomes`/`saved_static_structures`, `texture_thumbnails`/`block_icons`/`structure_thumbnails`, `Select` de malha, `ColorPicker` de emissão, filtros e inputs numéricos.
  - **Validação**: `cargo check -p vox-mod-studio`.

- [x] **VM-20 — Atualizar abas `blocks_tab.rs`, `biomes_tab.rs` e `structures_tab.rs`**
  - **Depende de**: `VM-19`
  - **Escopo**: filtros por nome, salvar/descartar por aba, textura por face com preview de imagem, ícones na lista/paleta, dropdown de malha, `ColorPicker` de emissão, inputs numéricos em biomas/dimensões, seed/câmera/nomes de camadas e preview 3D 128×128 + preview de bloco/estrutura.
  - **Validação**: `cargo build --bin vox-mod-studio`.

- [x] **VM-21 — Validar workspace completo, smoke test 128×128 e 0 warnings**
  - **Depende de**: `VM-20`
  - **Escopo**: `cargo test --workspace -- --test-threads=1`, `cargo test --workspace --features tracy -- --test-threads=1` e `vox-mod-studio.exe --smoke-test`.
  - **Validação**: 0 warnings e 100% PASS.
