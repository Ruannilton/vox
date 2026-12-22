# mob-visual-pipeline — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo, paridade Tracy e `tools/vox-mod-studio/AGENTS.md` para UI).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Extensão `.vmod`/`.vpack` V8: Tags, Espécies, Rigs e `.bbmodel`

- [ ] **MVS-01 — Estender `.vmod` e `.vpack` para V8 com `BlockTags`, `MobSpecies`, `MobRigs` e `BlockbenchModels`**
  - **Depende de**: —
  - **Escopo**:
    - `crates/vox-vpack/src/vmod.rs`: adicionar `VmodEntryKind::MobJson = 15`, `VmodEntryKind::MobRigJson = 16` e `VmodEntryKind::BlockbenchModel = 17`.
    - `crates/vox-vpack/src/types.rs` e `crates/vox-vpack/src/format.rs`: adicionar `VPCK_VERSION = 8`, `VPACK_SECTION_COUNT = 39`, `VPACK_HEADER_BYTES = 996`, seções `BlockTags = 35`, `MobSpecies = 36`, `MobRigs = 37` e `BlockbenchModels = 38`, mantendo decodificação retrocompatível de V2–V7.
    - `tools/vpack/vpack_format.odin`: espelhar exatamente o layout V8 e as novas seções.
  - **Validação**: `cargo test -p vox-vpack` (incluindo roundtrip V7/V8 e validação de header/offsets).

- [ ] **MVS-02 — Atualizar `tools/vox_mod` e `tools/vox_pack` para empacotar tags, espécies, rigs e `.bbmodel`**
  - **Depende de**: `MVS-01`
  - **Escopo**:
    - `tools/vox_mod/main.odin`: coletar `mobs/*.json` (`.MOB_JSON`), `mobs/rigs/*.rig.json` (`.MOB_RIG_JSON`) e `mobs/models/*.bbmodel` / `models/*.bbmodel` (`.BLOCKBENCH_MODEL`).
    - `tools/vox_pack/builder.odin` e `tools/vox_pack/resolver.odin`: parsear `"tags": [...]` em `blocks/*.json`, resolver overrides por namespace (`mod_id:recurso`) e serializar as seções `BLOCK_TAGS`, `MOB_SPECIES`, `MOB_RIGS` e `BLOCKBENCH_MODELS` no `.vpack` V8.
  - **Validação**: compilar `bin/vox-mod.exe` e `bin/vox-pack.exe` e gerar `bin/mods/core.vmod` + `bin/game.vpack` sem erros.

- [ ] **MVS-03 — Migrar herbívoro piloto e tag `edible_grass` para `mods/core/`**
  - **Depende de**: `MVS-02`
  - **Escopo**:
    - `mods/core/blocks/grama.json`: adicionar `"tags": ["edible_grass"]`.
    - Criar `mods/core/mobs/herbivore_pilot.json` e `mods/core/mobs/rigs/herbivore_pilot.rig.json` (esqueleto `body`, `head`, `leg_fl`, `leg_fr`, `leg_bl`, `leg_br`, `tail` + slot stop-motion `face_expr` com 2 frames).
    - `crates/vox-engine/src/voxel_assets.rs` e `crates/vox-engine/src/mob.rs`: carregar `block_tags`, `mob_species`, `mob_rigs` e `blockbench_models` em `VoxelAssets` e atualizar `MobSpeciesCatalog::from_assets` para consumir espécies e tags do `.vpack` (com fallback seguro em testes unitários).
  - **Validação**: `cargo test -p vox-vpack -- format::tests::decode_real_game_vpack` e `cargo test -p vox-engine -- mob::tests`.

---

## Fase 2 — Parser Blockbench Compartilhado e Asset Baker Adaptativo

- [x] **MVS-04 — Implementar parser compartilhado `crates/vox-vpack/src/bbmodel.rs`**
  - **Depende de**: `MVS-01`
  - **Escopo**:
    - Criar `crates/vox-vpack/src/bbmodel.rs` (exportar em `crates/vox-vpack/src/lib.rs`) decodificando JSON `.bbmodel` (`outliner`, `elements`, `textures` base64 embutidas e preservação de `animations` brutas para a Etapa 3).
    - Converter coordenadas em escala padrão (`16 px = 1 voxel`) para estrutura intermediária unificada de ossos/cuboides e gerar vértices de preview 3D compartilhados com o `Vox Mod Studio`.
  - **Validação**: `cargo test -p vox-vpack -- bbmodel::tests`.

- [x] **MVS-05 — Implementar `mob_baker.rs` com ordenação topológica e meshlets `64v/126t`**
  - **Depende de**: `MVS-03`, `MVS-04`
  - **Escopo**:
    - Criar `crates/vox-engine/src/mob_baker.rs` (exportar em `crates/vox-engine/src/lib.rs`) parseando `.rig.json` e `.bbmodel` (via `vox_vpack::bbmodel`), normalizando tanto cuboides JSON/Blockbench quanto peças `.vmesh` v2/v3.
    - Executar ordenação topológica (`parent_idx < bone_idx`), validar limites (`<= 255` ossos, `<= 8` slots stop-motion), ordenar primitivas por `bone_id` e fatiar em meshlets `64v/126t` com `single_bone_id` (`0..254` puro / `255` multi-bone), `local_bounds` e `MobPartFrameDesc`.
  - **Validação**: `cargo test -p vox-engine -- mob_baker::tests` (hierarquia topológica, meshlet single-bone vs multi-bone, `.vmesh` + cuboides + `.bbmodel` e slots stop-motion).

- [x] **MVS-06 — Implementar cache em disco (`bin/cache/mobs/`) e simulador `mob_visual_sim.py`**
  - **Depende de**: `MVS-05`
  - **Escopo**:
    - `crates/vox-engine/src/mob_baker.rs`: serializar/carregar `bin/cache/mobs/mobs_<hash>.mbake` validando hash do conteúdo e versão do baker (zona Tracy `mob_baker_load`).
    - Criar `tools/sim/mob_visual_sim.py` testando ordenação topológica, fatiamento de meshlets single/multi-bone, transformação por quatérnio, frustum/Hi-Z culling e atenuação do *blob shadow*.
  - **Validação**: `cargo test -p vox-engine -- mob_baker::tests` e `python tools/sim/mob_visual_sim.py`.

---

## Fase 3 — Buffers GPU, `PoseSSBO` (Rest Pose) e Shader `mob_render.slang`

- [x] **MVS-07 — Definir structs GPU alinhadas e criar `mob_render.rs` (avaliação de *rest pose*)**
  - **Depende de**: `MVS-05`
  - **Escopo**:
    - `crates/vox-engine/src/voxel_types.rs`: adicionar `BoneTransform` (32 B), `MobVertex` (32 B), `MobMeshletHeader` (32 B), `MobPartFrameDesc` (32 B), `MobArchetypeGpu` (32 B), `MobRenderInstance` (48 B), `MobVisibleMeshletItem` (8 B) e `MobShadowDisc` (16 B) com asserts de tamanho/alinhamento.
    - Criar `crates/vox-engine/src/mob_render.rs` (exportar em `lib.rs`): avaliar *rest pose* topológica × `Transform` interpolado (`PreviousTransform → Transform`), preenchendo `BoneTransform` por mob no buffer de pose e `MobShadowDisc` (zona Tracy `mob_pose_upload`).
  - **Validação**: `cargo test -p vox-engine -- voxel_types::tests` e `cargo test -p vox-engine -- mob_render::tests`.

- [x] **MVS-08 — Criar `src/assets/shaders/mob_render.slang` (`mob_cull` + `build_mob_meshlet` + `shade_mob_meshlet`)**
  - **Depende de**: `MVS-07`
  - **Escopo**:
    - Criar `src/assets/shaders/mob_render.slang`: compute shader `mob_cull` (frustum + Hi-Z de 1 fase + culling por membro em meshlets single-bone gerando `MobVisibleMeshletItem` e `DrawMeshTasksIndirectCommand`) e mesh/fragment shaders `build_mob_meshlet` / `shade_mob_meshlet` (`64v/126t`, skinning rígido por quatérnio, Thin G-Buffer `GUIDE_BLOCK_ID_DYNAMIC_ENTITY = 4095u`).
    - Compilar com `slangc` (`-O3`) para `bin/mob_render.spv`.
  - **Validação**: `spirv-val --target-env vulkan1.4 bin\mob_render.spv`.

- [x] **MVS-09 — Alocar buffers estáticos/rings e pipelines Vulkan para mobs articulados**
  - **Depende de**: `MVS-08`
  - **Escopo**:
    - `crates/vox-engine/src/voxel_gpu.rs` e `crates/vox-engine/src/voxel_gpu_pipelines.rs`: alocar buffers estáticos dos arquétipos baked, rings host-visible (`PoseSSBO`, `MobRenderInstance`, `MobShadowDisc`) e buffers de fila visível/indireta com paridade Tracy VRAM; criar `mob_cull_pipeline` e `mob_mesh_pipeline` (Reversed-Z `CompareOp::GREATER`, viewport positivo); destruir todos em `VoxelGpu::destroy`.
  - **Validação**: `cargo check --bin vox`.

---

## Fase 4 — Integração no `vox-framegraph`, `mob_cull` (Hi-Z) e *Blob Shadow*

- [x] **MVS-10 — Integrar passes `mob_cull` e `draw_mobs` no `render_graph_bridge.rs`**
  - **Depende de**: `MVS-09`
  - **Escopo**:
    - `crates/vox-engine/src/render_graph_bridge.rs` e `crates/vox-app/src/voxapp.rs`: executar `mob_cull` + `draw_mobs` após `draw_mesh_p2`/`hiz_build_p2` e antes de `entity_light`/`wf_raygen` (mantendo fallback para `draw_mob_proxies` se o mob não possuir rig baked) com zonas GPU Tracy `MobCull` e `MobDraw`.
    - `crates/vox-engine/src/ecs.rs`: conectar `extract_mob_render_instances_system` ao `post_fixed_schedule`.
  - **Validação**: `cargo check --bin vox` e `cargo build --bin vox --features tracy`.

- [x] **MVS-11 — Adicionar sombra de contato (*blob shadow*) em `render.slang`**
  - **Depende de**: `MVS-10`
  - **Escopo**:
    - `src/assets/shaders/render.slang` e `src/assets/shaders/lib/gpu_types.slang`: expor endereço BDA e contagem de `MobShadowDisc` e aplicar atenuação suave de contato em `composite_image` sobre superfícies estáticas próximas ao chão abaixo de cada mob (pulando pixels `is_dynamic_entity_guide(block_id)`).
  - **Validação**: `slangc` + `spirv-val --target-env vulkan1.4 bin\render.spv`.

---

## Fase 5 — Suporte a Mobs e `.bbmodel` no Vox Mod Studio

- [x] **MVS-12 — Adicionar modelo, I/O `.vmod`, validação e tags de bloco no `vox-mod-studio`**
  - **Depende de**: `MVS-01`, `MVS-04`
  - **Escopo**:
    - `tools/vox-mod-studio/src/model.rs` e `tools/vox-mod-studio/src/io.rs`: adicionar `BlockAsset.tags`, `MobAsset`, `MobRigAsset`, `BlockbenchModelAsset`, roundtrip completo de diretório e `.vmod` (`MobJson`, `MobRigJson`, `BlockbenchModel`) e validação (`<= 255` ossos, `<= 8` slots stop-motion, texturas `<= 256×256`, referências válidas).
    - `tools/vox-mod-studio/src/ui/blocks_tab.rs`: adicionar edição de `Tags` de bloco (ex.: `edible_grass`).
  - **Validação**: `cargo test -p vox-mod-studio` (roundtrip `.bbmodel`/`.vmod` e validação).

- [x] **MVS-13 — Criar aba `Mobs` (`ui/mobs_tab.rs`) com importação `.bbmodel` e preview 3D OpenGL**
  - **Depende de**: `MVS-12`
  - **Escopo**:
    - `tools/vox-mod-studio/src/ui/mobs_tab.rs`, `tools/vox-mod-studio/src/ui/app_shell.rs` e `tools/vox-mod-studio/src/gl_renderer.rs`: seguir integralmente `tools/vox-mod-studio/AGENTS.md` (Regra 16): `ListPanel` à esquerda (`uniform_list`, `Ctrl+F`, menu de contexto), toolbar única `40 px` (`Importar .bbmodel…`, `Reset câmera`, `Segmented` `"Modelo" / "Esqueleto" / "AABB"`), viewport 3D OpenGL com `window.drop_image` em `ViewportImageCache`, dock inferior de **Ossos & Peças** (hierarquia, contagens, texturas embutidas) e inspetor com `InspectorSection`s, `NumberField`, `Select` com busca, `Checkbox`, `ColorField`, tokens centralizados de `theme.rs`, 1 único botão primário (`Exportar .vmod`) e ortografia PT-BR acentuada.
  - **Validação**: `cargo test -p vox-mod-studio` e revisão do checklist de conformidade de `tools/vox-mod-studio/AGENTS.md`.

---

## Fase 6 — Validação Integrada, Captura Tracy e Documentação

- [ ] **MVS-14 — Executar validação integrada completa e replay `--full-teardown`**
  - **Depende de**: `MVS-11`, `MVS-13`
  - **Escopo**:
    - Recompilar `vox-mod`, `vox-pack`, `bin/game.vpack` V8 e shaders (`mob_render.spv`, `render.spv`).
    - Rodar `cargo test --workspace`, `cargo test --workspace --features tracy` (0 warnings), `python tools/sim/mob_visual_sim.py` e replay `--full-teardown` validando `EXIT_CODE=0`, `0 VUIDs` e `untracked_frees = 0`.
  - **Validação**: todos os comandos verdes, `0 VUIDs` e `untracked_frees = 0`.

- [ ] **MVS-15 — Rodar captura Tracy comparativa e atualizar documentação raiz**
  - **Depende de**: `MVS-14`
  - **Escopo**:
    - Executar captura headless via `.agents/skills/vox-performance-analysis/scripts/run_perf_capture.ps1 -OutputName mob_visual_pipeline` e `extract_tracy_data.py`, verificando `mob_baker_load`, `mob_pose_upload`, `MobCull` e `MobDraw`.
    - Atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: relatório comparativo Tracy sem regressão e documentação sincronizada.
