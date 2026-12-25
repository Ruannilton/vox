# dynamic-ecs-authoring — Plano

## 1. Objetivo

Substituir a autoria engessada do **Vox Mod Studio** por um fluxo dinâmico ponta a ponta entre editor, empacotador e runtime `bevy_ecs` + WASM: catálogo visual de componentes (com propriedades e defaults), anexação de componentes a blocos, mobs e estruturas (implicando criação automática de entidade ECS na engine), criação visual de sistemas com geração de um único arquivo `.rs` inspecionável/editável por mod (compilado para um único `.wasm` por mod) e desacoplamento completo da IA de mobs para componentes ECS.

## 2. Escopo

- **Marco 1 — Contrato ABI/SDK, Prefabs no `.vpack` V9 e Runtime ECS Automático (`DEA-01`..`DEA-06`)**:
  - Expor na ABI/SDK (`vox-mod-abi`, `vox-mod-sdk`) `VoxBool`, os structs POD nativos de mob (`AbiMobSpeciesId`, `AbiMobVitals`, `AbiMobBrainState`, `AbiMobAnimationIntent`, `AbiMobLocomotion`), `AbiStructureInstance` (`vox:structure_instance`) e a host function `structure_get_entity` (retrocompatível com `ABI_VERSION = 1`).
  - Estender `.vmod` (`EcsComponentJson = 18`, `EcsSystemJson = 19`) e `.vpack` para **V9** (`VPCK_VERSION = 9`, `VPACK_SECTION_COUNT = 40`, `VPACK_HEADER_BYTES = 1016`, seção `EntityPrefabs = 39`, flag `BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY = 1 << 8`, retrocompatível V2–V8) em Rust (`crates/vox-vpack`) e Odin (`tools/vpack`, `tools/vox_mod`, `tools/vox_pack`), compilando `"components"` de blocos, mobs e estruturas AOT para bytes `#[repr(C)]` com resolução de `block_ref`, `structure_ref`, `mob_species_ref` e `block_tag_ref`.
  - Implementar no `vox-engine` spawn automático de entidades ECS para blocos com prefab (em `VoxelEdited` e em primeira carga de chunk via scan de `MirrorChunkPage` guardado por `HAS_ECS_ENTITY`), entidades ECS de estruturas (`StructureInstance`, `StructureEntityIndex`, `DormantStructureStore`) e aplicação de prefabs + preservação de `dynamic_components` em `DormantMobRecord` para mobs.
  - Migrar `core:tocha` (`mods/core/blocks/tocha.json` + `mods/core/ecs/torch.rs`) para prefab declarativo, removendo o spawn manual em `spawn_placed_torches`.
- **Marco 2 — Catálogo de Componentes e Anexação nos Inspetores do Vox Mod Studio (`DEA-07`..`DEA-10`)**:
  - Persistir metadados de componentes em `ecs/components/*.component.json` e sistemas em `ecs/systems/*.system.json`, além de `"components"` em blocos, mobs e estruturas (`model.rs`, `io.rs`).
  - Criar catálogo unificado de componentes na nova aba `ECS` (modo `Componentes` via `Segmented`), reunindo componentes nativos `vox:*`, de dependências e do mod atual, com busca (`Ctrl+F`), criação, duplicação, edição de propriedades/defaults/limites e exclusão com checagem de referências.
  - Criar `ComponentAttachmentsInspector` reutilizável e plugá-lo nos inspetores de **Blocos**, **Mobs** e **Estruturas** com renderização dinâmica de campos (`NumberField`, `Checkbox`, `ColorField`, `Select`), badge `"Entidade ECS ativa"`, reset para default e alerta de performance ao anexar ECS a blocos de terreno denso de biomas.
  - Hidratar prefabs de componentes de estruturas/blocos no simulador local do Studio (`wasm_simulator.rs`).
- **Marco 3 — Editor de Sistemas, Codegen `.rs` Único e Build WASM Unificado por Mod (`DEA-11`..`DEA-14`)**:
  - Implementar `ecs_codegen.rs` com trait `EcsCodeGenerator` (extensível para futuras linguagens alvo) e `RustEcsGenerator` gerando **um único arquivo `ecs/<mod_id>.rs` por mod** contendo structs POD (campos ordenados por alinhamento decrescente + padding explícito compatível com `bytemuck::Pod`, `impl Default`, `VoxBool`), assinaturas dos sistemas e `export_mod!(init)`.
  - Criar editor visual de sistemas na aba `ECS` (modo `Sistemas`): seleção de até 16 colunas (`Read`/`Mut`/`With`/`Without`), `EntityId`, `MessageReader`/`MessageWriter`, periodicidade (`Stage` + `FixedCustomInterval`), validação anti-aliasing em tempo real e editor livre do `ecs/<mod_id>.rs` — a UI **nunca sobrescreve edições manuais silenciosamente** e só regenera o arquivo mediante confirmação explícita do usuário (detectando divergência via hash do último código gerado).
  - Refatorar `wasm_compiler.rs` e `ide_project.rs` para compilar o crate unificado em **um único `ecs/<mod_id>.wasm` por mod**, reutilizando `CARGO_TARGET_DIR` persistente (`.vox-projects/rust/target`) para builds incrementais rápidos e suporte completo a `rust-analyzer` no VS Code.
  - Criar simulador/validador Python `tools/sim/dynamic_ecs_sim.py`.
- **Marco 4 — Desacoplamento da IA de Mobs para Componentes ECS (`DEA-15`..`DEA-18`)**:
  - Converter `MobLocomotion` em POD `#[repr(C)]` (`vox:mob_locomotion`, 52 B) e criar componentes nativos POD `MobMovementConfig` (`vox:mob_movement_config`, 24 B) e `MobHerbivoreAi` (`vox:mob_herbivore_ai`, 40 B, com `edible_tag_hash: u64` e `grazed_replacement_block_id: u32`).
  - Refatorar `mob_ai.rs`, `mob_nav.rs` e `mob.rs` para dirigir locomoção, steering e Utility AI a partir desses componentes (mantendo fallback retrocompatível para mobs legados sem `"components"`).
  - Migrar `mods/core/mobs/herbivore_pilot.json` para declarar `vox:mob_movement_config` e `vox:mob_herbivore_ai` em `"components"` e remover as seções fixas `"Física & Colisão"` e `"IA & Dieta"` de `mobs_tab.rs`, mantendo apenas `"Identidade & Modelo"` + `"Componentes ECS"`.

### Não escopo

- Geradores de código para outras linguagens além de Rust nesta entrega (apenas a abstração `EcsCodeGenerator` fica pronta para C/Zig/AssemblyScript futuros).
- Persistência em disco de saves de mundo/entidades entre sessões (`BLK-22`).
- Hot-reload em runtime de `.vpack`/`.wasm` sem reiniciar a engine (`BLK-17`).
- Campos de tamanho dinâmico (`String`, `Vec`) em componentes ECS (o contrato da ABI permanece estritamente POD `#[repr(C)]`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - ABI/SDK: `crates/vox-mod-abi/src/lib.rs`, `crates/vox-mod-macros/src/lib.rs`, `crates/vox-mod-sdk/src/lib.rs`.
  - Empacotamento Rust e Odin: `crates/vox-vpack/src/vmod.rs`, `types.rs`, `format.rs`, `wasm_reflect.rs`; `tools/vpack/vmod_format.odin`, `vpack_format.odin`, `types.odin`, `wasm_reflect.odin`; `tools/vox_mod/main.odin`; `tools/vox_pack/resolver.odin`, `builder.odin`.
  - Engine runtime: `crates/vox-engine/src/voxel_assets.rs`, `wasm_ecs_runtime.rs`, `ecs.rs`, `stateful_voxel.rs`, `mob.rs`, `mob_ai.rs`, `mob_nav.rs`, `mob_anim.rs`.
  - Vox Mod Studio: `tools/vox-mod-studio/src/model.rs`, `io.rs`, `ecs_codegen.rs` (novo), `wasm_compiler.rs`, `ide_project.rs`, `wasm_simulator.rs`, `ui/app_shell.rs`, `ui/ecs_tab.rs` (novo), `ui/component_attachments.rs` (novo), `ui/blocks_tab.rs`, `ui/mobs_tab.rs`, `ui/structures_tab.rs`, `ui/mod.rs`.
  - Mod core e testes: `mods/core/blocks/tocha.json`, `mods/core/ecs/`, `mods/core/mobs/herbivore_pilot.json`, `tools/sim/dynamic_ecs_sim.py`.
- **Estruturas, componentes e interfaces**:
  - `VoxBool(pub u8)` (`#[repr(transparent)]`, `Pod + Zeroable`) — evita UB de `bool` com `bytemuck::Pod`.
  - `AbiStructureInstance` (`vox:structure_instance`, `#[repr(C)]`, 28 B, align 4): `structure_id: u32`, `instance_index: u32`, `instance_generation: u32`, `rotation_yaw: u32`, `anchor: [i32; 3]`.
  - `AbiMobSpeciesId` (`vox:mob_species_id`, 2 B), `AbiMobVitals` (`vox:mob_vitals`, 20 B), `AbiMobBrainState` (`vox:mob_brain_state`, 40 B), `AbiMobAnimationIntent` (`vox:mob_animation_intent`, 24 B) — paridade verificada por `const _: () = assert!(size_of::<...>() == ...)`.
  - `MobLocomotion` / `AbiMobLocomotion` (`vox:mob_locomotion`, `#[repr(C)]`, 52 B, align 4): `desired_velocity_xz: [f32; 2]`, `velocity: [f32; 3]`, `yaw_radians: f32`, `max_step_up: f32`, `min_step_width: f32`, `snap_to_ground: f32`, `half_extents: [f32; 3]`, `grounded: u8`, `frozen: u8`, `jump_requested: u8`, `reserved: u8`.
  - `MobMovementConfig` / `AbiMobMovementConfig` (`vox:mob_movement_config`, `#[repr(C)]`, 24 B, align 4): `walk_speed: f32`, `flee_speed: f32`, `half_extents: [f32; 3]`, `max_step_up: u8`, `max_safe_drop: u8`, `reserved: u16`.
  - `MobHerbivoreAi` / `AbiMobHerbivoreAi` (`vox:mob_herbivore_ai`, `#[repr(C)]`, 40 B, align 8): `edible_tag_hash: u64`, `perception_radius: i32`, `flee_trigger_distance: f32`, `flee_safe_distance: f32`, `hysteresis_bonus: f32`, `hunger_decay_per_second: f32`, `graze_duration_seconds: f32`, `graze_satiety_gain: f32`, `grazed_replacement_block_id: u32`.
  - `.vmod`: `VmodEntryKind::EcsComponentJson = 18` (`ecs/components/*.component.json`), `VmodEntryKind::EcsSystemJson = 19` (`ecs/systems/*.system.json`).
  - `.vpack` V9: `VPCK_VERSION = 9`, `VPACK_SECTION_COUNT = 40`, `VPACK_HEADER_BYTES = 1016` (+4 B `entity_prefab_count` + 16 B seção `EntityPrefabs = 39`), registros `VpackEntityPrefab { target_kind: u8 (0=Block, 1=Mob, 2=Structure), target_id: u32, component_name: String, raw_bytes: Vec<u8> }`.
  - Flag `BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY: u32 = 1 << 8`.
  - Host function ABI: `structure_get_entity(instance_index: u32, instance_generation: u32) -> u64` em `"engine"`.
  - Metadados de autoria no mod: `ecs/components/<nome>.component.json` (tipos primitivos, vetores e tipos semânticos `block_ref`, `structure_ref`, `mob_species_ref`, `block_tag_ref`, `color_rgb`, `enum`), `ecs/systems/<nome>.system.json`, código único gerado/editável `ecs/<mod_id>.rs` (com hash do último codegen para proteção contra sobrescrita) e binário único `ecs/<mod_id>.wasm`.
  - Trait `EcsCodeGenerator` no Studio (`fn language_id(&self) -> &'static str`, `fn file_extension(&self) -> &'static str`, `fn generate_mod_source(&self, mod_id: &str, components: &[ComponentSchemaAsset], systems: &[SystemSchemaAsset], native_catalog: &[ComponentSchemaAsset]) -> Result<String, String>`).
- **Invariantes e limites**:
  - Granularidade fixa de **1 único `.rs` e 1 único `.wasm` ECS por mod** no fluxo do Studio (mantendo retrocompatibilidade no `vox-pack` para mods legados com múltiplos `ecs/*.wasm`).
  - `bytemuck::Pod` sem padding implícito: codegen ordena campos por alinhamento decrescente e insere `_pad: [u8; N]` explícito no final; `vox_reflect` usa `offset_of!` real, preservando casamentos por nome.
  - Limites da ABI preservados: `MAX_QUERY_COLUMNS = 16`, `MAX_COMPONENT_SIZE_BYTES = 4096`, `DEFAULT_ECS_WASM_MEMORY_BYTES = 16 MiB`, `DEFAULT_ECS_WASM_FUEL_PER_TICK = 1_000_000`.
  - Ownership do mundo na `voxel_worker` preservado: `EcsWorld` consome apenas `WorldLifecycleEvent` + leituras via `MirrorHandle`.
  - Conformidade estrita com `tools/vox-mod-studio/AGENTS.md` (tema único sem `rgb(...)` hardcoded, 1 botão `.primary()` por tela, `ListPanel` virtualizado com `Ctrl+F` e menu de contexto, `NumberField`/`Select`/`Checkbox`/`ColorField`, PT-BR acentuado, `window.drop_image`).
  - Zero comentários no código (exceto máscaras de bit), visibilidade mínima, organização de módulos (`use` → `const` → tipos → `pub` → privadas) e paridade Tracy (`0 VUIDs`, `untracked_frees = 0`).

## 4. Fases

- **Marco 1 — Contrato ABI/SDK, Prefabs `.vpack` V9 e Runtime ECS (`DEA-01`..`DEA-06`)**: ABI/SDK completos, `.vmod`/`.vpack` V9 com pré-serialização AOT, spawn/hidratação automática de blocos, estruturas e mobs, e migração da `core:tocha` para prefab declarativo. Gate: `cargo test --workspace`, `vox-pack` V9 e testes unitários/integração do runtime ECS.
- **Marco 2 — Catálogo de Componentes e Anexação nos Inspetores (`DEA-07`..`DEA-10`)**: persistência de schemas `.component.json`/`.system.json`, tela de Catálogo de Componentes, `ComponentAttachmentsInspector` em Blocos/Mobs/Estruturas e suporte a prefabs no simulador do Studio. Gate: `cargo test -p vox-mod-studio` e checklist de conformidade UI.
- **Marco 3 — Editor de Sistemas, Codegen `.rs` Único e Build WASM Unificado (`DEA-11`..`DEA-14`)**: `EcsCodeGenerator` (`RustEcsGenerator`), editor de sistemas com confirmação antes de regenerar código editado, compilação incremental para `ecs/<mod_id>.wasm` + integração VS Code, e simulador Python `dynamic_ecs_sim.py`. Gate: compilação `wasm32-unknown-unknown` verde em teste automatizado + `dynamic_ecs_sim.py`.
- **Marco 4 — Desacoplamento da IA de Mobs e Validação Integrada (`DEA-15`..`DEA-18`)**: `MobLocomotion` POD + `MobMovementConfig` + `MobHerbivoreAi`, refatoração de `mob_ai.rs`/`mob_nav.rs`/`mob.rs`, limpeza da aba `Mobs` no Studio, migração de `herbivore_pilot.json`, captura Tracy (`0 VUIDs`, `untracked_frees = 0`) e atualização da documentação raiz.

## 5. Critérios de Aceite

1. `cargo test --workspace` e `cargo test --workspace --features tracy` verdes com 0 warnings novos.
2. `python tools/sim/dynamic_ecs_sim.py` e `python tests/e2e_vs34/run_e2e.py` passando sem regressão.
3. No **Vox Mod Studio**, é possível criar/pesquisar/duplicar/editar/excluir componentes no catálogo, anexá-los a blocos, mobs e estruturas com sobrescrita de valores default, criar sistemas declarativos, gerar `ecs/<mod_id>.rs`, editar livremente o código (com proteção por confirmação contra regeneração acidental) e compilar `ecs/<mod_id>.wasm`.
4. Na **Vox Engine**, blocos (colocados e de worldgen), estruturas e mobs com componentes declarados criam/hidratam/desidratam entidades ECS automaticamente; `core:tocha` opera via prefab declarativo sem spawn manual; e `herbivore_pilot` executa IA via `vox:mob_movement_config` + `vox:mob_herbivore_ai`, enquanto um mob sem `vox:mob_herbivore_ai` não executa IA herbívora nativa e pode ser controlado por sistema WASM customizado.
5. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`), `untracked_frees = 0` (`--full-teardown`) e captura Tracy (`dynamic_ecs_authoring`) sem regressão de frame time.
