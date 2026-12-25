# mob-hybrid-animation — Plano

## 1. Objetivo

Implementar o sistema completo de animação híbrida de mobs (keyframes TRS + stop-motion 3D + camada procedural), a ponte reativa IA→Animação (`MobAnimationIntent` → `MobAnimationState` → `PoseSSBO`), a **listagem e reprodução interativa de animações no Vox Mod Studio** e a exposição de componentes POD de mob na ABI WASM (`vox-mod-abi`).

## 2. Escopo

- **Parser e avaliador compartilhado de clipes** (`crates/vox-vpack/src/bbmodel.rs`): suportar clipes de animação tanto em `.bbmodel` (Blockbench `animations[].animators`, canais `rotation`/`position`/`scale` na escala `16 px = 1 voxel`) quanto em `.rig.json` nativo (trilhas TRS + trilhas discretas `stop_motion`).
- **Baker multi-frame de stop-motion** (`crates/vox-engine/src/mob_baker.rs`, `MOB_BAKER_CACHE_VERSION = 3`): gravar todos os frames de cada slot em `part_frames`, compilar os clipes remapeados para índices topológicos e selecionar o frame ativo por slot no `mob_cull` (`src/assets/shaders/mob_render.slang`) via `inst.packed_frames[2]` (8 slots × 8 bits).
- **Runtime de animação híbrida** (`crates/vox-engine/src/mob_anim.rs`, `mob_render.rs`, `ecs.rs`): componente `MobAnimationState` sem tags transitórias, controlador `mob_animation_controller_system` (`FixedTickSet::EveryTick`, zona Tracy `mob_anim_control`) lendo `MobAnimationIntent` (`idle`, `walk`, `graze`, `flee`, `speed_ratio`, `frozen`) com cross-fade suave (`lerp` + `nlerp` shortest-arc em `0.18 s`), camada procedural (*look-at* amortecido na cabeça, *spring-damper* na cauda, *step-up IK* nas pernas) e escrita interpolada + `packed_frames` em `extract_mob_render_instances_system`.
- **Clipes piloto**: adicionar `idle`, `walk`, `graze`, `flee` + piscar `face_expr` (stop-motion) em `mods/core/mobs/rigs/herbivore_pilot.rig.json` e `animation_map` opcional em `mods/core/mobs/herbivore_pilot.json`.
- **Vox Mod Studio — Listagem e Reprodução de Animações** (`tools/vox-mod-studio/`, seguindo `tools/vox-mod-studio/AGENTS.md`):
  - `gl_renderer.rs`: estender `render_mob_rig_preview` para receber poses avaliadas (`&[EvaluatedBonePose]`) e frames ativos de stop-motion (`&[u8; 8]`), renderizando malha e esqueleto animados em tempo real via `rig_animated_preview_vertices` e `rig_animated_skeleton_lines` (`window.drop_image` preservado).
  - `ui/mobs_tab.rs` + `ui/app_shell.rs`:
    - **Barra de transporte abaixo do viewport 3D** (nunca sobre o 3D): `Reproduzir` / `Pausar`, `Parar` (`0.00 s`), `Checkbox` `Loop`, `Segmented` de velocidade (`0.5×` / `1×` / `2×`), barra de progresso/scrubber clicável e leitura `t / duração` em `JetBrains Mono`.
    - **Dock inferior com alternador `Segmented` (`Ossos & Peças` | `Animações (N)`)**: lista todas as animações disponíveis no rig/`.bbmodel` selecionado (mais `"Pose de repouso"`), exibindo nome, duração, modo (`Loop`/`Única`/`Manter`) e quantidade de trilhas; estado vazio `"Nenhuma animação disponível neste rig/modelo."`.
    - Timer assíncrono (~60 FPS, `mob_anim_playing` + `mob_anim_generation`) pausando automaticamente ao trocar de aba ou projeto.
  - `model.rs`: validar animações com duração negativa/NaN ou referências a ossos/slots inexistentes.
- **Exposição WASM ABI** (`crates/vox-mod-abi/src/lib.rs`, `crates/vox-engine/src/component_registry.rs`): constantes `COMPONENT_MOB_*` e registro POD de `MobSpeciesId`, `MobVitals`, `MobBrainState` e `MobAnimationIntent`.
- **Simulador Python** (`tools/sim/mob_anim_sim.py`): testar interpolação TRS, shortest-arc `nlerp`, cross-fade, stop-motion `packed_frames[2]`, *look-at* / *spring* / *step-up IK* e conversão `.bbmodel`.

### Não escopo

- Grafo visual de state machines/blending arbitrário.
- Deformação *skinned* por múltiplos pesos por vértice (mantém rigid skinning ortogonal).
- Editor visual de keyframes no Vox Mod Studio (apenas listagem, inspeção e reprodução).
- BLAS/TLAS RT dedicada para mobs e micro-peças `ActiveMicroPart` (ficam para otimização futura guiada por Tracy).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `crates/vox-vpack/src/bbmodel.rs`
  - `crates/vox-engine/src/mob_baker.rs`, `mob_anim.rs` (novo), `mob_render.rs`, `mob.rs`, `ecs.rs`, `lib.rs`, `component_registry.rs`
  - `crates/vox-mod-abi/src/lib.rs`
  - `src/assets/shaders/mob_render.slang`
  - `mods/core/mobs/rigs/herbivore_pilot.rig.json`, `mods/core/mobs/herbivore_pilot.json`
  - `tools/vox-mod-studio/src/gl_renderer.rs`, `src/model.rs`, `src/ui/mobs_tab.rs`, `src/ui/app_shell.rs`
  - `tools/sim/mob_anim_sim.py`
- **Estruturas e interfaces principais**:
  - `ParsedAnimationClip`, `BoneAnimTrack`, `StopMotionTrack`, `EvaluatedBonePose` em `vox_vpack::bbmodel` (reutilizadas pelo baker da engine e pelo preview do Vox Mod Studio).
  - `MobSlotRange` (`first_frame_desc`, `frame_count`) no `BakedMobAtlas` + empacotamento `packed_frames: [u32; 2]` (8 slots × 8 bits) lido em `mob_cull`.
  - `MobAnimationState` (ECS): clipe ativo, clipe anterior (cross-fade), `blend_alpha`, `time_seconds`, `speed_scale`, `tail_spring_angle`, `tail_spring_vel`, `head_look_yaw`, `head_look_pitch`, `packed_frames`.
  - `COMPONENT_MOB_SPECIES_ID`, `COMPONENT_MOB_VITALS`, `COMPONENT_MOB_BRAIN_STATE`, `COMPONENT_MOB_ANIMATION_INTENT` em `vox-mod-abi`.
- **Invariantes e limites**:
  - Orçamento mesh shader `<= 64v/126t` por meshlet de mob e limite de `<= 255` ossos / `<= 8` slots stop-motion.
  - Zero comentários no código Rust/Slang (apenas máscaras de bit).
  - Zero tags transitórias no ECS; `window.drop_image` obrigatório no `ViewportImageCache`; apenas 1 botão `.primary()` no Studio (`Exportar .vmod`).
  - `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0`.

## 4. Fases

- **Fase 1 — Clipes & Avaliador Compartilhado (`MHA-01`..`MHA-02`)**: parser TRS/stop-motion (`.bbmodel` + `.rig.json`) e avaliador compartilhado de pose/preview em `vox-vpack`.
- **Fase 2 — Baker Multi-Frame Stop-Motion & `mob_cull` (`MHA-03`..`MHA-04`)**: todos os frames de stop-motion no atlas/cache v3 e seleção dinâmica via `packed_frames[2]` no shader `mob_render.slang`.
- **Fase 3 — Runtime Híbrido & Ponte IA→Animação (`MHA-05`..`MHA-07`)**: `MobAnimationState`, controlador reativo com cross-fade, camada procedural (*look-at*, *spring*, *step-up IK*), interpolação no `PoseSSBO` e clipes piloto em `mods/core/`.
- **Fase 4 — Vox Mod Studio: Listagem e Reprodução (`MHA-08`..`MHA-09`)**: preview animado OpenGL, dock `Animações (N)`, barra de transporte abaixo do viewport, timer de reprodução e validação em `model.rs`.
- **Fase 5 — WASM ABI & Simulador Python (`MHA-10`..`MHA-11`)**: registro POD de componentes de mob em `vox-mod-abi`/`component_registry.rs` e simulador `tools/sim/mob_anim_sim.py`.
- **Fase 6 — Validação Integrada, Captura Tracy e Docs (`MHA-12`)**: validação de shaders, testes workspace, replay `--full-teardown`, captura Tracy e atualização da documentação raiz.

## 5. Critérios de Aceite

1. `cargo test --workspace` e `cargo test --workspace --features tracy` verdes com 0 warnings novos.
2. `spirv-val --target-env vulkan1.4 bin\mob_render.spv` e `python tools\sim\mob_anim_sim.py` passando.
3. No jogo, o herbívoro transita suavemente entre `idle`, `walk`, `graze` e `flee` conforme `MobAnimationIntent`, com *blink* stop-motion, *look-at* na cabeça e balanço na cauda.
4. No **Vox Mod Studio**, a aba `Mobs` lista todas as animações do rig/`.bbmodel` selecionado e permite reproduzir, pausar, parar, alternar `Loop`, mudar velocidade (`0.5×`/`1×`/`2×`) e scrubbing na barra de transporte abaixo do viewport 3D.
5. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`), `untracked_frees = 0` (`--full-teardown`) e captura Tracy sem regressão de frame time.
