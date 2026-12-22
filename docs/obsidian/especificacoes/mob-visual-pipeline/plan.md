# mob-visual-pipeline — Plano

## 1. Objetivo

Implementar a Etapa 2 (visual e assets) do suporte a mobs na Vox Engine: estender `.vmod`/`.vpack` (V8) com tags de bloco, espécies data-driven (`mobs/*.json`), rigs articulados híbridos (`mobs/rigs/*.rig.json` aceitando `.vmesh` e cuboides JSON estilo Blockbench) e modelos nativos do Blockbench (`mobs/models/*.bbmodel`), criar o parser compartilhado `crates/vox-vpack/src/bbmodel.rs`, adicionar suporte completo no **Vox Mod Studio** (`tools/vox-mod-studio/`), construir o Asset Baker adaptativo em Rust com cache em `bin/cache/mobs/` e evoluir o passe `draw_mob_proxies` para o pipeline GPU-driven `mob_cull` (frustum + Hi-Z de 1 fase) + `draw_mobs` (`PoseSSBO` com `BoneTransform` 32 B em *rest pose*, meshlets `single_bone_id` `64v/126t`, Thin G-Buffer `4095u` e *blob shadow* de contato).

## 2. Escopo

- **Extensão `.vmod` / `.vpack` V8 (Rust + Odin)**:
  - `VmodEntryKind::MobJson = 15` (`mobs/*.json`), `VmodEntryKind::MobRigJson = 16` (`mobs/rigs/*.rig.json`) e `VmodEntryKind::BlockbenchModel = 17` (`mobs/models/*.bbmodel` ou `models/*.bbmodel`).
  - `.vpack` V8 (`VPCK_VERSION = 8`, `VPACK_SECTION_COUNT = 39`, `VPACK_HEADER_BYTES = 996`, retrocompatível V2–V7) adicionando as seções `BlockTags = 35`, `MobSpecies = 36`, `MobRigs = 37` e `BlockbenchModels = 38`, com paridade entre `crates/vox-vpack` (Rust) e `tools/vpack` / `tools/vox_mod` / `tools/vox_pack` (Odin).
  - Suporte a `"tags": [...]` em `blocks/*.json` e resolução de overrides por namespace (`mod_id:recurso`) entre mods.
- **Parser compartilhado de Blockbench (`crates/vox-vpack/src/bbmodel.rs`)**:
  - Decodificação de `.bbmodel` (JSON: `outliner`, `elements`, `textures` embutidas em base64 e preservação de `animations` para a Etapa 3).
  - Conversão em escala padrão (`16 px = 1 voxel`) para estrutura intermediária unificada de rig/ossos/cuboides, extração de cores/texturas e geração de vértices de preview 3D, reutilizada tanto pelo `mob_baker.rs` da engine quanto pelo `Vox Mod Studio`.
- **Migração do herbívoro piloto para `mods/core/`**:
  - Adicionar `"tags": ["edible_grass"]` em `mods/core/blocks/grama.json`.
  - Criar `mods/core/mobs/herbivore_pilot.json` e `mods/core/mobs/rigs/herbivore_pilot.rig.json` (esqueleto articulado `body`, `head`, `leg_fl`, `leg_fr`, `leg_bl`, `leg_br`, `tail` + slot stop-motion `face_expr` com 2 frames, exercitando cuboides JSON e suporte a `.vmesh` / `.bbmodel`).
  - Atualizar `MobSpeciesCatalog::from_assets` (`mob.rs`) para popular espécies e blocos comestíveis a partir do `.vpack` V8 (mantendo fallback seguro em testes unitários).
- **Asset Baker adaptativo em Rust (`mob_baker.rs`) + cache em disco**:
  - Parsear `.rig.json` e `.bbmodel` normalizando peças `.vmesh` v2/v3 e cuboides JSON para a mesma representação intermediária.
  - Ordenação topológica do esqueleto (`parent_idx < bone_idx`, até `255` ossos) e até `8` slots de stop-motion por arquétipo.
  - Empacotamento em meshlets `64v/126t` ordenados por `bone_id`, preenchendo `single_bone_id` (`0..254` puro / `255` multi-bone), `bounds_center`/`bounds_radius` e `MobPartFrameDesc`.
  - Cache em disco `bin/cache/mobs/mobs_<hash>.mbake` validado por hash/versão e instrumentado com zona Tracy `mob_baker_load`.
- **Pipeline GPU-driven (`mob_render.rs` + `mob_render.slang`)**:
  - Avaliação da *rest pose* topológica × `Transform` interpolado (`PreviousTransform → Transform`) gravando `BoneTransform` (32 B) no `PoseSSBO` ring por `frames_in_flight`.
  - Compute pass `mob_cull` (frustum + Hi-Z de 1 fase após `hiz_build_p2`, com culling por membro em meshlets single-bone) gerando `MobVisibleMeshletItem` e `DrawMeshTasksIndirectCommand`.
  - Mesh pass indireto `draw_mobs` (`vkCmdDrawMeshTasksIndirectEXT`, BDA, Reversed-Z `CompareOp::GREATER`, viewport positivo, Thin G-Buffer `GUIDE_BLOCK_ID_DYNAMIC_ENTITY = 4095u`), mantendo fallback automático para o cubo proxy (`draw_mob_proxies`) quando um mob não possuir rig baked.
  - Sombra de contato (*blob shadow*) via `MobShadowDisc` BDA em `render.slang` (`composite_image`).
- **Suporte no Vox Mod Studio (`tools/vox-mod-studio/`, conforme `tools/vox-mod-studio/AGENTS.md`)**:
  - `model.rs` e `io.rs`: `BlockAsset.tags`, `MobAsset`, `MobRigAsset`, `BlockbenchModelAsset`, roundtrip completo de diretório e `.vmod` (incluindo `MobJson`, `MobRigJson`, `BlockbenchModel`) e validação de projeto (`<= 255` ossos, `<= 8` slots stop-motion, texturas `<= 256×256`, referências válidas).
  - `blocks_tab.rs`: edição de `Tags` de bloco (ex.: `edible_grass`).
  - Nova aba `Mobs` (`ui/mobs_tab.rs` + `ui/app_shell.rs` + `gl_renderer.rs`): `ListPanel` à esquerda (`uniform_list`, `Ctrl+F`, menu de contexto), toolbar única `40 px` (`Importar .bbmodel…`, `Reset câmera`, `Segmented` `"Modelo" / "Esqueleto" / "AABB"`), viewport 3D OpenGL (`GlSceneRenderer` + `window.drop_image` em `ViewportImageCache`), dock inferior de **Ossos & Peças** (hierarquia, contagens, texturas embutidas) e inspetor à direita com `InspectorSection`s, `NumberField`, `Select` com busca, `Checkbox`, `ColorField`, tokens centralizados de `theme.rs` (zero `rgb(...)` hardcoded), apenas 1 botão primário na tela (`Exportar .vmod`) e ortografia PT-BR acentuada.
- **Simulador Python e observabilidade**:
  - Criar `tools/sim/mob_visual_sim.py` (ordenação topológica, fatiamento de meshlets single/multi-bone, transformação por quatérnio, frustum/Hi-Z culling e *blob shadow*) e instrumentar zones Tracy CPU (`mob_baker_load`, `mob_pose_upload`) e GPU (`MobCull`, `MobDraw`).

### Não escopo

- Reprodução de clipes de animação TRS, blending, 2-bone IK, *spring physics*, ponte reativa `MobAnimationIntent → Animação`, timeline de animação no Studio e exposição `vox-mod-abi`/WASM (`BLK-51` — Etapa 3).
- Bucket separado de micro-peças (`ActiveMicroPart`) e sombras por proxies em `wf_shadow_traverse` (otimizações sob demanda guiadas por Tracy na Etapa 3 / `BLK-51`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - Formatos & Ferramentas: `crates/vox-vpack/src/vmod.rs`, `crates/vox-vpack/src/types.rs`, `crates/vox-vpack/src/format.rs`, `crates/vox-vpack/src/bbmodel.rs` (novo), `tools/vpack/vpack_format.odin`, `tools/vox_mod/main.odin`, `tools/vox_pack/builder.odin`, `tools/vox_pack/resolver.odin`.
  - Vox Mod Studio: `tools/vox-mod-studio/src/model.rs`, `tools/vox-mod-studio/src/io.rs`, `tools/vox-mod-studio/src/gl_renderer.rs`, `tools/vox-mod-studio/src/ui/app_shell.rs`, `tools/vox-mod-studio/src/ui/blocks_tab.rs`, `tools/vox-mod-studio/src/ui/mobs_tab.rs` (novo).
  - Conteúdo `core`: `mods/core/blocks/grama.json`, `mods/core/mobs/herbivore_pilot.json` (novo), `mods/core/mobs/rigs/herbivore_pilot.rig.json` (novo).
  - Engine (novos): `crates/vox-engine/src/mob_baker.rs`, `crates/vox-engine/src/mob_render.rs`.
  - Engine (alterados): `crates/vox-engine/src/lib.rs`, `crates/vox-engine/src/mob.rs`, `crates/vox-engine/src/ecs.rs`, `crates/vox-engine/src/voxel_assets.rs`, `crates/vox-engine/src/voxel_types.rs`, `crates/vox-engine/src/voxel_gpu.rs`, `crates/vox-engine/src/voxel_gpu_pipelines.rs`, `crates/vox-engine/src/render_graph_bridge.rs`.
  - App: `crates/vox-app/src/voxapp.rs`.
  - Shaders: `src/assets/shaders/mob_render.slang` (novo), `src/assets/shaders/render.slang`, `src/assets/shaders/lib/gpu_types.slang`.
  - Simulador: `tools/sim/mob_visual_sim.py` (novo).

- **Estruturas GPU alinhadas (`#[repr(C)]`, `Pod`/`Zeroable`, asserts de tamanho em compilação)**:
  - `BoneTransform` (32 B): `rotation: [f32; 4]`, `translation: [f32; 3]`, `scale: f32`.
  - `MobVertex` (32 B): `position: [f32; 3]`, `bone_id: u32`, `normal: [f32; 3]`, `color_rgba: u32`.
  - `MobMeshletHeader` (32 B): `vertex_offset: u32`, `triangle_offset: u32`, `vertex_count: u16`, `triangle_count: u16`, `single_bone_id: u32` (`0..254` puro / `255` multi-bone), `bounds_center: [f32; 3]`, `bounds_radius: f32`.
  - `MobPartFrameDesc` (32 B): `first_meshlet: u32`, `meshlet_count: u32`, `bone_id: u32`, `flags: u32`, `bounds_center: [f32; 3]`, `bounds_radius: f32`.
  - `MobArchetypeGpu` (32 B): `rigid_meshlet_offset: u32`, `rigid_meshlet_count: u32`, `stopmotion_slot_offset: u32`, `stopmotion_slot_count: u32`, `bone_count: u32`, `flags: u32`, `reserved: [u32; 2]`.
  - `MobRenderInstance` (48 B): `pose_offset: u32`, `archetype_id: u32`, `packed_frames: [u32; 2]`, `world_bounds_center: [f32; 3]`, `world_bounds_radius: f32`, `tint_rgba: u32`, `shadow_radius: f32`, `ground_y: f32`, `flags: u32`.
  - `MobVisibleMeshletItem` (8 B): `instance_index: u32`, `meshlet_index: u32`.
  - `MobShadowDisc` (16 B): `center_world: [f32; 3]`, `radius: f32`.

- **Invariantes e limites**:
  - `.vpack` V8: `VPCK_VERSION = 8`, `VPACK_SECTION_COUNT = 39`, `VPACK_HEADER_BYTES = 996`, retrocompatível V2–V7.
  - Orçamento mesh shader em `mob_render.slang`: `64v / 126t` por meshlet (`<= 256v / 192t` — Regra 6).
  - Reversed-Z (`vk::CompareOp::GREATER`) e viewport positivo (`width`, `height`).
  - `GUIDE_BLOCK_ID_DYNAMIC_ENTITY = 4095u` preservado no Thin G-Buffer.
  - `MAX_MOB_INSTANCES = 1024`, `MAX_MOB_BONES_PER_ARCHETYPE = 255`, `MAX_STOPMOTION_SLOTS = 8`.
  - Vox Mod Studio: seguir integralmente `tools/vox-mod-studio/AGENTS.md` (Regra 16 — `theme.rs`, `ListPanel`, `NumberField`, `window.drop_image`, 1 botão primário `Exportar .vmod`, ortografia PT-BR).
  - Zero comentários no código (exceto máscara de bit — Regra 0), visibilidade mínima (Regra 10) e `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`.

## 4. Fases

- **Fase 1 — Extensão `.vmod`/`.vpack` V8: Tags, Espécies, Rigs e `.bbmodel` (`MVS-01`..`MVS-03`)**: formato binário V8 retrocompatível em Rust e Odin, coleta em `vox_mod`/`vox_pack`, herbívoro piloto em `mods/core/` e leitura no `MobSpeciesCatalog`. Gate: `cargo test -p vox-vpack` e `bin/game.vpack` V8 gerado.
- **Fase 2 — Parser Blockbench Compartilhado e Asset Baker Adaptativo (`MVS-04`..`MVS-06`)**: `crates/vox-vpack/src/bbmodel.rs`, `mob_baker.rs` híbrido (`.vmesh` + cuboides JSON + `.bbmodel`), cache `bin/cache/mobs/` e simulador `tools/sim/mob_visual_sim.py`. Gate: `cargo test -p vox-vpack -- bbmodel::tests`, `cargo test -p vox-engine -- mob_baker::tests` e `python tools/sim/mob_visual_sim.py`.
- **Fase 3 — Buffers GPU, `PoseSSBO` (Rest Pose) e Shader `mob_render.slang` (`MVS-07`..`MVS-09`)**: structs GPU alinhadas, `mob_render.rs`, `mob_render.slang` (`mob_cull` + `build_mob_meshlet` + `shade_mob_meshlet`), alocação/teardown em `voxel_gpu.rs` e pipelines em `voxel_gpu_pipelines.rs`. Gate: `spirv-val --target-env vulkan1.4 bin\mob_render.spv` e `cargo test -p vox-engine -- mob_render::tests`.
- **Fase 4 — Integração no `vox-framegraph`, `mob_cull` (Hi-Z) e *Blob Shadow* (`MVS-10`..`MVS-11`)**: passes `mob_cull` e `draw_mobs` após `hiz_build_p2`, fallback proxy, *blob shadow* em `render.slang` (`composite_image`) e wiring em `voxapp.rs`. Gate: `spirv-val --target-env vulkan1.4 bin\render.spv` e `cargo check --bin vox`.
- **Fase 5 — Suporte a Mobs e `.bbmodel` no Vox Mod Studio (`MVS-12`..`MVS-13`)**: modelo/I/O `.vmod`, validação, tags em `blocks_tab.rs`, nova aba `Mobs` (`ui/mobs_tab.rs`) com importação `.bbmodel` e preview 3D OpenGL seguindo `tools/vox-mod-studio/AGENTS.md`. Gate: `cargo test -p vox-mod-studio`.
- **Fase 6 — Validação Integrada, Captura Tracy e Documentação (`MVS-14`..`MVS-15`)**: `cargo test --workspace` (com e sem `--features tracy`), replay `--full-teardown` (`0 VUIDs`, `untracked_frees = 0`), captura Tracy comparativa e atualização da documentação raiz.

## 5. Critérios de Aceite

1. `cargo test --workspace` e `cargo test --workspace --features tracy` verdes com 0 warnings.
2. `bin/game.vpack` V8 (`39` seções, `996 B`) gerado e decodificado com paridade Rust ↔ Odin.
3. `cargo test -p vox-mod-studio` verde (incluindo roundtrip `.bbmodel`/`.vmod` e validação) e checklist de `tools/vox-mod-studio/AGENTS.md` cumprido.
4. `mob_render.spv` e `render.spv` compilados com `-O3` e validados com `spirv-val --target-env vulkan1.4`; `python tools/sim/mob_visual_sim.py` aprovado.
5. Replay headless `--full-teardown` com `EXIT_CODE=0`, `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`.
6. Captura Tracy em `bin/debug/<version>/tracy/` validando `mob_baker_load`, `mob_pose_upload`, `MobCull` e `MobDraw` sem regressão de frame time.
