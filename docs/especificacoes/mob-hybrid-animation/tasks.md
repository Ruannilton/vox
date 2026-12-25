# mob-hybrid-animation — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo, paridade Tracy e `tools/vox-mod-studio/AGENTS.md` para UI).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Clipes & Avaliador Compartilhado

- [x] **MHA-01 — Parsear clipes de animação em `.bbmodel` e `.rig.json` em `vox-vpack/src/bbmodel.rs`**
  - **Depende de**: —
  - **Escopo**: adicionar `ParsedAnimationClip`, `BoneAnimTrack`, `StopMotionTrack`, `AnimationLoopMode` e keyframes TRS em `crates/vox-vpack/src/bbmodel.rs`, extraindo `animations[].animators` (escala `16 px = 1 voxel`) de `.bbmodel` e `animations` de `.rig.json`.
  - **Validação**: `cargo test -p vox-vpack -- bbmodel::tests`.

- [x] **MHA-02 — Implementar avaliador de pose e vértices animados compartilhados em `bbmodel.rs`**
  - **Depende de**: `MHA-01`
  - **Escopo**: implementar `evaluate_clip_pose` (interpolação linear + `nlerp` shortest-arc + stop-motion discreto), `EvaluatedBonePose`, `rig_animated_preview_vertices` e `rig_animated_skeleton_lines` para uso conjunto entre engine e `Vox Mod Studio`.
  - **Validação**: `cargo test -p vox-vpack -- bbmodel::tests`.

---

## Fase 2 — Baker Multi-Frame Stop-Motion & `mob_cull`

- [x] **MHA-03 — Atualizar `mob_baker.rs` para todos os frames de stop-motion e clipes remapeados (cache v3)**
  - **Depende de**: `MHA-02`
  - **Escopo**: `crates/vox-engine/src/mob_baker.rs`: incrementar `MOB_BAKER_CACHE_VERSION = 3`, gravar todos os frames de cada slot em `part_frames` + `slot_ranges`, e remapear índices de ossos dos clipes para a ordem topológica.
  - **Validação**: `cargo test -p vox-engine -- mob_baker::tests`.

- [x] **MHA-04 — Selecionar frame ativo por slot via `packed_frames[2]` em `mob_render.slang`**
  - **Depende de**: `MHA-03`
  - **Escopo**: `src/assets/shaders/mob_render.slang`: ler o byte do slot em `inst.packed_frames_0`/`packed_frames_1` dentro de `mob_cull` e despachar apenas o `MobPartFrameDesc` do frame ativo. Recompilar `bin/mob_render.spv` (`-O3`).
  - **Validação**: `spirv-val --target-env vulkan1.4 bin\mob_render.spv`.

---

## Fase 3 — Runtime Híbrido & Ponte IA→Animação

- [x] **MHA-05 — Criar `crates/vox-engine/src/mob_anim.rs` com `MobAnimationState` e cross-fade**
  - **Depende de**: `MHA-03`
  - **Escopo**: criar `mob_anim.rs` (exportar em `lib.rs`), definir `MobAnimationState` e `mob_animation_controller_system` (`FixedTickSet::EveryTick`, zona Tracy `mob_anim_control`) lendo `MobAnimationIntent` (`idle`, `walk`, `graze`, `flee`, `speed_ratio`, `frozen`) com cross-fade de `0.18 s`.
  - **Validação**: `cargo test -p vox-engine -- mob_anim::tests`.

- [x] **MHA-06 — Adicionar camada procedural e avaliação no `extract_mob_render_instances_system`**
  - **Depende de**: `MHA-05`
  - **Escopo**: aplicar *look-at* amortecido na cabeça, *spring-damper* na cauda e *step-up IK* nas pernas; atualizar `crates/vox-engine/src/mob_render.rs` e `ecs.rs` para avaliar `MobAnimationState` + escrever `BoneTransform` e `packed_frames[2]` no `PoseSSBO` (zona Tracy `mob_pose_upload`).
  - **Validação**: `cargo test -p vox-engine -- mob_render::tests` e `cargo check --bin vox --features tracy`.

- [x] **MHA-07 — Adicionar clipes piloto em `mods/core/mobs/rigs/herbivore_pilot.rig.json`**
  - **Depende de**: `MHA-01`
  - **Escopo**: adicionar clipes `idle`, `walk`, `graze` e `flee` com trilhas TRS (pernas, cabeça, cauda, corpo) e trilha `stop_motion` para `face_expr` (piscar) em `herbivore_pilot.rig.json`, e `animation_map` opcional em `herbivore_pilot.json`.
  - **Validação**: parse válido em `cargo test -p vox-vpack -- bbmodel::tests`.

---

## Fase 4 — Vox Mod Studio: Listagem e Reprodução de Animações

- [x] **MHA-08 — Atualizar `gl_renderer.rs` e validação de animações em `model.rs`**
  - **Depende de**: `MHA-02`
  - **Escopo**: `tools/vox-mod-studio/src/gl_renderer.rs`: estender `render_mob_rig_preview` para receber poses avaliadas e frames stop-motion ativos. `tools/vox-mod-studio/src/model.rs`: validar duração >= 0 e referências de ossos/slots nas animações.
  - **Validação**: `cargo check -p vox-mod-studio`.

- [x] **MHA-09 — Adicionar listagem, barra de transporte e reprodução de animações em `mobs_tab.rs`**
  - **Depende de**: `MHA-08`
  - **Escopo**: `tools/vox-mod-studio/src/ui/mobs_tab.rs` e `app_shell.rs`: seguindo `tools/vox-mod-studio/AGENTS.md` (sem cores hardcoded, sem `.primary()` extra, PT-BR acentuado, `window.drop_image`), adicionar alternador `Segmented` no dock inferior (`Ossos & Peças` | `Animações (N)`), barra de transporte abaixo do viewport (`Reproduzir`/`Pausar`, `Parar`, `Loop`, velocidade `0.5×`/`1×`/`2×`, scrubber e `t / duração` em mono) e timer assíncrono (~60 FPS) pausando ao trocar de aba.
  - **Validação**: `cargo check -p vox-mod-studio` e checklist de conformidade de `tools/vox-mod-studio/AGENTS.md`.

---

## Fase 5 — Exposição WASM ABI & Simulador Python

- [x] **MHA-10 — Expor componentes POD de mob na `vox-mod-abi` e `component_registry.rs`**
  - **Depende de**: `MHA-05`
  - **Escopo**: `crates/vox-mod-abi/src/lib.rs`: adicionar `COMPONENT_MOB_SPECIES_ID`, `COMPONENT_MOB_VITALS`, `COMPONENT_MOB_BRAIN_STATE` e `COMPONENT_MOB_ANIMATION_INTENT`. `crates/vox-engine/src/component_registry.rs`: registrar os componentes nativos POD.
  - **Validação**: `cargo check --workspace`.

- [x] **MHA-11 — Criar simulador `tools/sim/mob_anim_sim.py`**
  - **Depende de**: `MHA-02`, `MHA-06`
  - **Escopo**: testar interpolação TRS, shortest-arc `nlerp`, cross-fade, empacotamento `packed_frames[2]`, *look-at* / *spring* / *step-up IK* e conversão `.bbmodel`.
  - **Validação**: `python tools\sim\mob_anim_sim.py`.

---

## Fase 6 — Validação Integrada, Captura Tracy e Documentação

- [x] **MHA-12 — Executar validação integrada, captura Tracy e atualizar documentação raiz**
  - **Depende de**: `MHA-04`, `MHA-06`, `MHA-07`, `MHA-09`, `MHA-10`, `MHA-11`
  - **Escopo**: compilar `vox-mod`, `vox-pack`, `game.vpack` V8 e shaders; rodar `cargo test --workspace`, `cargo test --workspace --features tracy`, `mob_anim_sim.py`, replay `--full-teardown` (`0 VUIDs`, `untracked_frees = 0`), captura Tracy (`mob_hybrid_animation`) e atualizar `00-especificacao-raiz.md`, `backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: todos os gates verdes sem regressão.
