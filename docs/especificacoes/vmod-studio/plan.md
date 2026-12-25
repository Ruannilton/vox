# vmod-studio — Plano

## 1. Objetivo

Entregar o **Vox Mod Studio** (`tools/vox-mod-studio`), uma ferramenta gráfica desktop em Rust (`gpui` + `gpui-kit`) com renderer 3D OpenGL 3.3 Core offscreen para criar, editar, validar e exportar pacotes `.vmod` (blocos, biomas com preview de ruído e estruturas estáticas estilo MagicaVoxel), fechando `BLK-44` e `BLK-46`.

## 2. Escopo

- **Camada Core (`crates/vox-vpack`)**: encoder/decoder `.vmod` bit-compatível com `tools/vpack/vmod_format.odin`, parser `.vmesh` v2/v3 compatível com `tools/vox2vmesh`, geometria preview para malhas builtin (`cube`, `cross`, `inset_cube`) e exposição de `biome_height`.
- **Editor de Blocos**: propriedades completas (`solid`, `transparent`, `cast_shadows`, `emission`, `physics`, `light` `point`/`spot`/`directional`/`aura`), texturas por face (`all`, `top`/`sides`/`bottom`, 6 faces + importação `.png`), malhas builtin e importação de `.vox` (MagicaVoxel → `.vmesh` via `vox2vmesh.exe`) com preview 3D OpenGL interativo.
- **Editor de Biomas**: composição ordenada de camadas de ruído (`simplex`/`perlin`/`cellular`, `add`/`subtract`, `amplitude`, `frequency`, `octaves` 1..8), visualização em tempo real do ruído resultante (mapa 2D topográfico/escala de cinza + perfil de corte 1D + modo multi-bioma), propriedades climáticas/altura, seleção de blocos (`surface`, `subsurface`, `deep`, `plant`) e spawns de estruturas com `chance_per_mille` e faixa `[min_terrain_y, max_terrain_y]`.
- **Editor de Estruturas Estáticas**: editor 3D estilo MagicaVoxel com picking 3D DDA (`Attach`, `Paint`, `Erase`, `BoxFill`, `BoxErase`, `Eyedropper`), espelhamento X/Z, filtro de fatia `Y`, paleta de blocos do mod, `Undo`/`Redo`, redimensionamento preservando voxels (`1..32 × 1..64 × 1..32`), `anchor_offset`, `random_yaw` e eventos.
- **Manifesto & I/O**: abrir/salvar diretórios de mod (`mods/<id>/`) e arquivos `.vmod`, preservando estruturas procedurais, overrides e `block_order`, com validação integrada e script `run_mod_studio.bat`.

### Não escopo

- Edição visual de código de estruturas procedurais (`kind: "procedural"` — preservadas intactas no roundtrip).
- Shaders Slang customizados por bioma (`BLK-43`).
- Hot-reload em runtime na engine Vulkan (`BLK-17`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `Cargo.toml` (novo membro `tools/vox-mod-studio`).
  - `crates/vox-vpack/src/{lib.rs, vmod.rs, vmesh.rs, worldgen.rs}`.
  - `tools/vox-mod-studio/Cargo.toml` e `tools/vox-mod-studio/src/{main.rs, model.rs, io.rs, noise_preview.rs, gl_context.rs, gl_renderer.rs, voxel_picker.rs}` + `src/ui/{mod.rs, viewport_image.rs, app_shell.rs, blocks_tab.rs, biomes_tab.rs, structures_tab.rs, manifest_tab.rs}`.
  - `run_mod_studio.bat`.
- **Estruturas e interfaces**:
  - `vox_vpack::vmod::{vmod_encode, vmod_decode, is_valid_mod_id, VmodEntryKind, VmodArchive}`.
  - `vox_vpack::vmesh::{parse_vmesh, vmesh_lod0_preview_vertices, builtin_cube_preview_vertices, builtin_cross_preview_vertices, builtin_inset_cube_preview_vertices, PreviewVertex}`.
  - `OffscreenGlContext` (Win32 WGL + `glow` FBO `GL_RGBA8` + `GL_DEPTH24_STENCIL8` → `GL_BGRA` top-down) integrado ao GPUI via `ViewportImageCache` (`Arc<gpui_kit::RenderImage>` com `window.drop_image` na troca).
- **Invariantes e limites**:
  - Compatibilidade binária estrita com `.vmod` (`VMOD` v1, header 80 B, TOC 48 B, alinhamento 16 B, FNV-1a 64-bit, CRC32) e `.vmesh` (`VMSH` v2/v3).
  - Limites da engine preservados na UI e na validação: texturas `<= 256×256`, `octaves` `1..=8`, `chance_per_mille` `0..=1000`, `climate` `[-1, 1]`, estruturas `1..=32 × 1..=64 × 1..=32`.
  - Zero vazamento de atlas no GPUI (`window.drop_image` obrigatório ao substituir frames).

## 4. Fases

- **Fase 1 — Camada Core em `vox-vpack` (`VM-01`..`VM-03`)**: `.vmod` binário, parser `.vmesh` + malhas builtin e exposição de `biome_height`.
- **Fase 2 — Modelo, I/O, `.vox` e Preview de Ruído (`VM-04`..`VM-06`)**: crate `tools/vox-mod-studio`, `ModProject`, roundtrip pasta/`.vmod`, importação `.png` e `.vox` via `vox2vmesh.exe`, gerador de preview 2D/1D de ruído.
- **Fase 3 — Renderer 3D OpenGL Offscreen + Picking (`VM-07`..`VM-09`)**: contexto WGL + FBO, `GlSceneRenderer` (blocos e estruturas) e `voxel_picker` 3D DDA + `StructureHistory`.
- **Fase 4 — Interface Desktop GPUI + `gpui-kit` (`VM-10`..`VM-14`)**: shell principal, abas `Blocos`, `Biomas`, `Estruturas Estáticas`, `Manifesto` e `run_mod_studio.bat`.
- **Fase 5 — Validação Integrada e Documentação (`VM-15`..`VM-16`)**: testes workspace + compatibilidade com `vox-mod`/`vox-pack` + smoke test OpenGL + atualização da documentação raiz e backlog.

## 5. Critérios de Aceite

1. `cargo test --workspace` e `cargo test --workspace --features tracy` verdes com 0 warnings.
2. Roundtrip completo de `mods/core` → `.vmod` validado por `vox-mod --inspect` e testes unitários.
3. Importação de `.vox` (MagicaVoxel) gerando `.vmesh` válido e renderizado no viewport OpenGL.
4. Smoke test do `vox-mod-studio` confirmando contexto OpenGL offscreen, render 3D de bloco/estrutura e preview de ruído com saída 0.
