# dynamic-ecs-authoring — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo, paridade Tracy e `tools/vox-mod-studio/AGENTS.md` para toda UI do Mod Studio).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Marco 1 — Contrato ABI/SDK, Prefabs `.vpack` V9 e Runtime ECS

- [x] **DEA-01 — Expandir `vox-mod-abi` e `vox-mod-sdk` com `VoxBool`, componentes de mob/estrutura e `structure_get_entity`**
  - **Depende de**: —
  - **Escopo**:
    - `crates/vox-mod-abi/src/lib.rs`: adicionar `VoxBool(pub u8)` (`#[repr(transparent)]`, `Pod + Zeroable`), `COMPONENT_STRUCTURE_INSTANCE = "vox:structure_instance"`, `AbiStructureInstance` (28 B), `AbiMobSpeciesId` (2 B), `AbiMobVitals` (20 B), `AbiMobBrainState` (40 B), `AbiMobAnimationIntent` (24 B) e asserts de `size_of`/`align_of`/`offset_of!`.
    - `crates/vox-mod-macros/src/lib.rs`: reconhecer `VoxBool` em `infer_reflect_kind` (`REFLECT_KIND_BOOL`).
    - `crates/vox-mod-sdk/src/lib.rs`: implementar `PodField` para `VoxBool`, `Component` + aliases públicos para `MobSpeciesId`, `MobVitals`, `MobBrainState`, `MobAnimationIntent` e `StructureInstance`, e adicionar import/wrapper `voxel::get_structure_entity(instance_index, instance_generation) -> Option<EntityId>`.
  - **Validação**: `cargo test -p vox-mod-abi -p vox-mod-sdk`.

- [x] **DEA-02 — Estender `.vmod` e `.vpack` V9 com `EntityPrefabs` AOT em Rust e Odin**
  - **Depende de**: `DEA-01`
  - **Escopo**:
    - `.vmod`: adicionar `VmodEntryKind::EcsComponentJson = 18` (`ecs/components/*.component.json`) e `VmodEntryKind::EcsSystemJson = 19` (`ecs/systems/*.system.json`) em `crates/vox-vpack/src/vmod.rs`, `tools/vpack/vmod_format.odin` e `tools/vox_mod/main.odin`.
    - `.vpack` V9: atualizar `VPCK_VERSION = 9`, `VPACK_SECTION_COUNT = 40`, `VPACK_HEADER_BYTES = 1016`, `BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY = 1 << 8`, seção `EntityPrefabs = 39` e decodificação retrocompatível V2–V8 em `crates/vox-vpack/src/{types.rs,format.rs,wasm_reflect.rs}` e `tools/vpack/{types.odin,vpack_format.odin,wasm_reflect.odin}`.
    - `tools/vox_pack/{resolver.odin,builder.odin}`: coletar `"components"` de blocos, mobs e estruturas; combinar schemas nativos `vox:*`, `vox_reflect` dos `.wasm` e `*.component.json` (defaults + resolução de `block_ref`, `structure_ref`, `mob_species_ref` e `block_tag_ref` via FNV-1a 64-bit); emitir `EntityPrefabs` em bytes `#[repr(C)]`, marcar `BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY` em blocos com prefab e ligar `STRUCTURE_EVENT_ON_SPAWN` em estruturas com prefab.
  - **Validação**: `cargo test -p vox-vpack` e `odin test tools/vpack` + compilação de `vox-mod`/`vox-pack`.

- [x] **DEA-03 — Integrar `EntityPrefabs`, `StructureInstance` e `structure_get_entity` no `vox-engine`**
  - **Depende de**: `DEA-01`, `DEA-02`
  - **Escopo**:
    - `crates/vox-engine/src/voxel_assets.rs`: carregar `entity_prefabs` do `.vpack` V9 e indexar lookups O(1) `block_prefabs(block_id)`, `mob_prefabs(species_id)` e `structure_prefabs(structure_id)` + `has_any_block_prefabs()`.
    - `crates/vox-engine/src/wasm_ecs_runtime.rs`: registrar `StructureInstance` (`vox:structure_instance`) como componente nativo no `ComponentRegistry` (com asserts de paridade ABI para todos os nativos de mob/estrutura), adicionar função `apply_prefab_components(world, entity, prefabs)` (inserindo dinâmicos via `insert_by_id` e aplicando overrides em nativos POD) e expor `structure_get_entity` no linker `wasmtime`.
  - **Validação**: `cargo test -p vox-engine -- wasm_ecs_runtime::tests`.

- [x] **DEA-04 — Implementar spawn automático de entidades ECS para Blocos (edição E1 e primeira carga de chunk)**
  - **Depende de**: `DEA-03`
  - **Escopo**:
    - `crates/vox-engine/src/stateful_voxel.rs` e `crates/vox-engine/src/ecs.rs`:
      - Em `WorldLifecycleEvent::VoxelEdited`: quando `new_block_id != 0` possuir flag `BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY`, spawnar automaticamente `(VoxelPosition, VoxelChunk, VoxelBlockId, LastSimulatedTick)` e chamar `apply_prefab_components` (zone Tracy `ecs_prefab_spawn`).
      - Em `WorldLifecycleEvent::ChunkLoaded`: após `hydrate_chunk`, se o chunk ainda não foi escaneado na sessão (`ScannedPrefabChunks`) e `assets.has_any_block_prefabs()`, varrer `MirrorChunkPage.ids` (leitura concorrente via `MirrorHandle`) para materializar blocos de worldgen com `HAS_ECS_ENTITY` que ainda não estejam em `VoxelEntityIndex` (zone Tracy `ecs_chunk_prefab_scan`).
  - **Validação**: testes unitários em `stateful_voxel.rs` cobrindo bloco colocado, bloco quebrado, chunk unload/reload (preservação em `DormantVoxelStore`) e materialização em chunk load.

- [x] **DEA-05 — Implementar entidades ECS de Estruturas e preservação dinâmica na desidratação de Mobs**
  - **Depende de**: `DEA-03`
  - **Escopo**:
    - `crates/vox-engine/src/stateful_voxel.rs` (ou módulo dedicado `structure_entity.rs`) e `crates/vox-engine/src/ecs.rs`: criar `StructureInstance`, `StructureEntityIndex` (`HashMap<(u32, u32), Entity>`) e `DormantStructureStore` (indexado por `(structure_id, anchor)`). Em `WorldLifecycleEvent::StructureSpawned`, hidratar ou spawnar entidade da estrutura com `StructureInstance` + `LastSimulatedTick` + `apply_prefab_components`; em `StructureUnloaded`, desidratar componentes dinâmicos e despawnar (zone Tracy `ecs_structure_entity_sync`).
    - `crates/vox-engine/src/mob.rs`: aplicar `mob_prefabs(species_id)` em `spawn_mob_entity` e `spawn_mob_with_commands`; adicionar `dynamic_components: Vec<DormantDynamicComponent>` a `DormantMobRecord` e salvar/restaurar componentes dinâmicos em `dehydrate_mobs_in_chunk` / `hydrate_mobs_in_chunk`.
  - **Validação**: `cargo test -p vox-engine -- mob::tests` e testes unitários de spawn/unload/reload de estrutura com componente dinâmico.

- [x] **DEA-06 — Migrar `core:tocha` para prefab declarativo e validar Marco 1 ponta a ponta**
  - **Depende de**: `DEA-04`, `DEA-05`
  - **Escopo**: declarar `"components": { "vox:dynamic_voxel_light": { ... }, "core:torch_fuel": { ... } }` em `mods/core/blocks/tocha.json`, remover o sistema manual `spawn_placed_torches` de `mods/core/ecs/torch.rs`, recompilar `torch.wasm`, gerar `bin/mods/core.vmod` e `bin/game.vpack` V9.
  - **Validação**: `cargo test --workspace` e verificação em runtime/teste de que colocar `core:tocha` cria automaticamente a entidade ECS com `DynamicVoxelLight` + `TorchFuel` e consome combustível até trocar para `core:tocha_apagada`.

---

## Marco 2 — Catálogo de Componentes e Anexação nos Inspetores do Vox Mod Studio

- [x] **DEA-07 — Adicionar schemas de Componentes/Sistemas, catálogo nativo e `custom_components` unificados em `model.rs` e `io.rs`**
  - **Depende de**: `DEA-02`
  - **Escopo**:
    - `tools/vox-mod-studio/src/model.rs`: definir `ComponentFieldKind` (primitivos, vetores, `Bool`, `BlockRef`, `StructureRef`, `MobSpeciesRef`, `BlockTagRef`, `ColorRgb`, `Enum`), `ComponentFieldSpec`, `ComponentSchemaAsset`, `ComponentOrigin` (`Native | Dependency | Local`), `QueryAccessMode`, `QueryColumnSpec`, `SystemStageSpec`, `SystemSchemaAsset` e tabela embutida de componentes nativos `vox:*`. Adicionar `custom_components: BTreeMap<String, Value>` em `StaticStructureAsset`, `ProceduralStructureAsset` e parser/serializer de definições de mob (`mob_definitions`).
    - Adicionar validações em `validate_project`: nomes de campos/IDs válidos, tipos/valores coerentes com schema, referências quebradas e **aviso de performance** se um bloco com componentes ECS for usado como `surface_block`, `subsurface_block` ou `deep_block` de algum bioma.
    - `tools/vox-mod-studio/src/io.rs`: carregar/salvar `ecs/components/*.component.json`, `ecs/systems/*.system.json` e exportar/importar no `.vmod`, além de ler schemas de mods listados em `manifest.dependencies`.
  - **Validação**: `cargo test -p vox-mod-studio -- model::tests` e round-trip de carga/salvamento de diretório e `.vmod`.

- [x] **DEA-08 — Criar aba `ECS` e tela de Catálogo de Componentes no Vox Mod Studio**
  - **Depende de**: `DEA-07`
  - **Escopo**:
    - Criar `tools/vox-mod-studio/src/ui/ecs_tab.rs`, registrar `StudioTab::Ecs` em `ui/app_shell.rs` e `ui/mod.rs` com `Segmented` (`Componentes` | `Sistemas`), seguindo integralmente `tools/vox-mod-studio/AGENTS.md` (zero `rgb(...)` hardcoded, 1 botão `.primary()` na shell, PT-BR acentuado, escala `4·8·12·16·24 px`).
    - Na visão `Componentes`: `ListPanel` à esquerda (busca `Ctrl+F`, filtro por origem `Todos`/`Mod`/`Nativos`/`Dependências`, botão secundário `+`, menu de contexto `Duplicar`/`Excluir` — bloqueado para nativos/dependências), `Workspace` central com editor de metadados + tabela de propriedades (`Nome`, `Tipo`, `Default`, `Min`/`Max`/`Step`, `Variantes` para enum, reordenação, `Tag ZST`) e pré-visualização da struct Rust gerada (`JetBrains Mono`), e `Inspetor` à direita mostrando layout estimado (bytes/alinhamento) e lista de usos em blocos/mobs/estruturas/sistemas.
  - **Validação**: `cargo check -p vox-mod-studio` e revisão contra o checklist de conformidade de `tools/vox-mod-studio/AGENTS.md`.

- [x] **DEA-09 — Criar `ComponentAttachmentsInspector` e integrar em Blocos, Mobs e Estruturas**
  - **Depende de**: `DEA-08`
  - **Escopo**:
    - Criar `tools/vox-mod-studio/src/ui/component_attachments.rs` renderizando uma `InspectorSection` `"Componentes ECS"` com: badge `"Entidade ECS ativa"` quando houver >= 1 componente, botão secundário `+ Adicionar componente` (`Select` com busca filtrando pelo `allowed_targets`), cards recolhíveis por componente anexado com controles dinâmicos derivados do schema (`NumberField`, `Checkbox`, `ColorField`, `Select` de blocos/estruturas/mobs/tags/enum), botão de restaurar default por campo/componente e remoção em `danger`.
    - Integrar em `tools/vox-mod-studio/src/ui/blocks_tab.rs`, `structures_tab.rs` e `mobs_tab.rs`.
  - **Validação**: `cargo check -p vox-mod-studio` e testes unitários de serialização/override/reset de `custom_components` nos 3 tipos de asset.

- [x] **DEA-10 — Hidratar prefabs de componentes no simulador local do Studio (`wasm_simulator.rs`)**
  - **Depende de**: `DEA-09`
  - **Escopo**: `tools/vox-mod-studio/src/wasm_simulator.rs`: ao iniciar a simulação de uma estrutura ou bloco no Studio, serializar os `custom_components` via `vox_vpack::wasm_reflect::serialize_component_json` (usando o schema refletido do `.wasm` compilado) e injetá-los no mini-runtime ECS do simulador.
  - **Validação**: `cargo test -p vox-mod-studio -- wasm_simulator::tests`.

---

## Marco 3 — Editor de Sistemas, Codegen `.rs` Único e Build WASM Unificado

- [x] **DEA-11 — Implementar `ecs_codegen.rs` (`EcsCodeGenerator` + `RustEcsGenerator`) para arquivo `.rs` único por mod**
  - **Depende de**: `DEA-07`
  - **Escopo**:
    - Criar `tools/vox-mod-studio/src/ecs_codegen.rs` com trait `EcsCodeGenerator` e implementação `RustEcsGenerator`.
    - Gerar **um único `ecs/<mod_id>.rs`** contendo: imports consolidados de `vox_mod_sdk`, structs de todos os componentes do mod com campos ordenados por alinhamento decrescente + padding explícito (`_pad: [u8; N]`) garantindo `#[repr(C)] #[derive(Clone, Copy, Pod, Zeroable, Component)]`, `impl Default` com valores default do schema, constantes de variantes enum, funções de cada sistema com assinatura exata da Query (`&T`, `&mut T`, `With<T>`, `Without<T>`, `EntityId`, `MessageReader`/`MessageWriter`, `Commands`, `Res<Time>`, `Res<WorldInfo>`) e `fn init(app: &mut App)` + `export_mod!(init)`.
    - Calcular hash FNV-1a do código gerado para detectar edições manuais posteriores no arquivo.
  - **Validação**: testes unitários em `ecs_codegen.rs` validando layout sem padding implícito (ex.: mistura de `u8`, `VoxBool`, `f32`, `u64`, `[f32; 3]`), queries com filtros/mensagens e compilação real do código gerado para `wasm32-unknown-unknown`.

- [x] **DEA-12 — Implementar editor visual de Sistemas e fluxo de regeneração sob confirmação**
  - **Depende de**: `DEA-08`, `DEA-11`
  - **Escopo**:
    - `tools/vox-mod-studio/src/ui/ecs_tab.rs` e `ui/app_shell.rs`: na visão `Sistemas` da aba `ECS`:
      - `ListPanel` de sistemas (`+`, busca `Ctrl+F`, menu de contexto `Duplicar`/`Excluir`).
      - `Inspetor` declarativo do sistema selecionado: periodicidade (`Select` dos estágios + `NumberField` de `period`/`phase` quando `FixedCustomInterval`), checkbox `Incluir EntityId`, construtor de colunas da Query (escolher componente do catálogo + `Segmented` `Ler` | `Mut` | `Com` | `Sem`, com validação imediata anti-aliasing e limite de 16 colunas), e seletores opcionais de `Mensagem lida` / `Mensagem escrita`.
      - `Workspace` central: editor de código `JetBrains Mono` exibindo o arquivo único `ecs/<mod_id>.rs` para inspeção e edição livre; toolbar única `40 px` com botões `Gerar / Regenerar código`, `Compilar WASM`, `Abrir no VS Code` e badge de estado (`Sincronizado` / `Editado manualmente`).
      - **Proteção obrigatória**: se `ecs/<mod_id>.rs` tiver hash diferente do último gerado, clicar em `Regenerar código` abre diálogo de confirmação explícita antes de sobrescrever (com opção de cancelar ou confirmar).
  - **Validação**: `cargo check -p vox-mod-studio` e testes de detecção de edição manual + fluxo de confirmação.

- [x] **DEA-13 — Compilação incremental do crate unificado (`ecs/<mod_id>.wasm`) e integração VS Code**
  - **Depende de**: `DEA-11`, `DEA-12`
  - **Escopo**:
    - `tools/vox-mod-studio/src/wasm_compiler.rs`: adicionar `compile_unified_mod_ecs_to_wasm(work_root, mod_id, source)` apontando para um crate persistente em `.vox-projects/rust/members/ecs_<mod_id>/` com `CARGO_TARGET_DIR = .vox-projects/rust/target` (builds incrementais rápidos), gravando o binário final em `ecs/<mod_id>.wasm`, validando `vox_reflect` e exports (`memory`, `mod_init`, `mod_run_system`) e exibindo logs no `Dock inferior`.
    - `tools/vox-mod-studio/src/ide_project.rs`: gerar membro Cargo apontando para `ecs/<mod_id>.rs` com dependências `vox-mod-sdk` e `bytemuck` configuradas para `rust-analyzer` e sincronização bidirecional (`Recarregar do disco`).
  - **Validação**: teste automatizado compilando um mod gerado (componente + sistema) para `ecs/<mod_id>.wasm` e verificando `parse_wasm_reflection` + `inspect_wasm_exports`.

- [x] **DEA-14 — Criar simulador/validador Python `tools/sim/dynamic_ecs_sim.py`**
  - **Depende de**: `DEA-02`, `DEA-11`
  - **Escopo**: criar `tools/sim/dynamic_ecs_sim.py` testando o algoritmo de ordenação de campos/padding POD, resolução de `block_ref`/`structure_ref`/`block_tag_ref` (FNV-1a 64-bit), serialização JSON → `#[repr(C)]`, validação anti-aliasing de queries e limites (`MAX_QUERY_COLUMNS = 16`, `MAX_COMPONENT_SIZE_BYTES = 4096`).
  - **Validação**: `python tools/sim/dynamic_ecs_sim.py`.

---

## Marco 4 — Desacoplamento da IA de Mobs e Validação Integrada

- [x] **DEA-15 — Converter `MobLocomotion` em POD e criar `MobMovementConfig` e `MobHerbivoreAi`**
  - **Depende de**: `DEA-01`, `DEA-03`, `DEA-05`
  - **Escopo**:
    - `crates/vox-mod-abi/src/lib.rs` e `crates/vox-mod-sdk/src/lib.rs`: adicionar `COMPONENT_MOB_LOCOMOTION` (`AbiMobLocomotion`, 52 B), `COMPONENT_MOB_MOVEMENT_CONFIG` (`AbiMobMovementConfig`, 24 B) e `COMPONENT_MOB_HERBIVORE_AI` (`AbiMobHerbivoreAi`, 40 B) com `impl Component` e asserts de layout.
    - `crates/vox-engine/src/mob.rs`: ajustar `MobLocomotion` para `#[repr(C)]` POD idêntico a `AbiMobLocomotion`, definir `MobMovementConfig` e `MobHerbivoreAi` e registrá-los como nativos em `ComponentRegistry` (`wasm_ecs_runtime.rs`).
    - `crates/vox-engine/src/voxel_assets.rs`: adicionar `blocks_with_tag_hash(tag_hash: u64) -> Vec<u16>` (FNV-1a 64-bit) para resolução de `MobHerbivoreAi.edible_tag_hash`.
    - `tools/vox-mod-studio/src/model.rs`: incluir `vox:mob_locomotion`, `vox:mob_movement_config` e `vox:mob_herbivore_ai` no catálogo nativo de componentes (com tipos semânticos `block_tag_ref` e `block_ref`).
  - **Validação**: `cargo test -p vox-mod-abi -p vox-mod-sdk -p vox-engine -- mob`.

- [x] **DEA-16 — Refatorar `mob_ai.rs`, `mob_nav.rs` e `mob.rs` para dirigir comportamento pelos componentes ECS**
  - **Depende de**: `DEA-15`
  - **Escopo**:
    - `crates/vox-engine/src/mob.rs`: em `spawn_mob_entity`/`spawn_mob_with_commands`, sincronizar `MobLocomotion.half_extents` e `max_step_up` a partir de `MobMovementConfig` quando anexado via prefab; manter fallback para `MobSpeciesSpec` apenas quando `MobMovementConfig`/`MobHerbivoreAi` não vierem no prefab (retrocompatibilidade com JSONs legados).
    - `crates/vox-engine/src/mob_nav.rs`: `mob_steering_system` lê `walk_speed` e `max_safe_drop` de `Option<&MobMovementConfig>` (fallback `MobSpeciesSpec`).
    - `crates/vox-engine/src/mob_ai.rs`: `mob_utility_ai_system` consulta `&MobHerbivoreAi` e `Option<&MobMovementConfig>` — mobs **sem** `MobHerbivoreAi` não executam a Utility AI herbívora nativa, ficando livres para qualquer sistema WASM controlar `MobLocomotion`, `MobBrainState` e `MobAnimationIntent`.
  - **Validação**: testes unitários em `mob_ai.rs` e `mob.rs` provando que (a) mob com `MobHerbivoreAi` pasta e foge normalmente e (b) mob sem `MobHerbivoreAi` não sofre mutação da IA nativa e responde a sistema WASM customizado.

- [x] **DEA-17 — Migrar `herbivore_pilot.json` e remover seções hardcoded de `mobs_tab.rs`**
  - **Depende de**: `DEA-09`, `DEA-15`, `DEA-16`
  - **Escopo**:
    - `mods/core/mobs/herbivore_pilot.json`: declarar `vox:mob_movement_config` e `vox:mob_herbivore_ai` em `"components"` (mantendo `rig`, `animation_map` e `base_color_hex` como metadados visuais da espécie).
    - `tools/vox-mod-studio/src/ui/mobs_tab.rs` e `ui/app_shell.rs`: remover as seções hardcoded `"Física & Colisão"` e `"IA & Dieta"` (e inputs fixos obsoletos) do inspetor de mobs, deixando `"Identidade & Modelo"` + `"Componentes ECS"` (`ComponentAttachmentsInspector`).
  - **Validação**: `cargo test -p vox-mod-studio`, build `core.vmod` → `game.vpack` V9 e verificação no jogo de que o `herbivore_pilot` mantém o comportamento esperado.

- [x] **DEA-18 — Validação integrada, captura Tracy e atualização da documentação raiz**
  - **Depende de**: `DEA-06`, `DEA-10`, `DEA-13`, `DEA-14`, `DEA-17`
  - **Escopo**:
    - Recompilar `vox-mod`, `vox-pack`, `mods/core` (`core.vmod` → `bin/game.vpack` V9) e engine Rust.
    - Executar `cargo test --workspace`, `cargo test --workspace --features tracy`, `python tools/sim/dynamic_ecs_sim.py` e `python tests/e2e_vs34/run_e2e.py`.
    - Executar replay com `--full-teardown` validando `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0`.
    - Rodar captura headless Tracy (`run_perf_capture.ps1 -OutputName dynamic_ecs_authoring`), extrair métricas e comparar frame time com a versão anterior.
    - Atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: todos os gates verdes sem regressão.
