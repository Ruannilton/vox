# event-routing — Plano

## 1. Objetivo

Substituir o broadcast de eventos ECS em WASM com filtragem manual por um roteamento declarativo indexado na engine (`EventRouteRule` + `EventRouter`), mantendo compatibilidade com eventos futuros, eliminando execuções WASM ociosas e integrando autoria bidirecional no Vox Mod Studio.

## 2. Escopo

- Contrato ABI extensível `EventRouteRule` (16 bytes, `match_kind`, `field_offset`, `match_value`) e `fnv1a_64_hash` compartilhado em `crates/vox-mod-abi`.
- API tipada no SDK Rust (`app.on_event::<M>()`) com traits `HasBlockTarget`, `HasStructureTarget`, `HasMobSpeciesTarget` e `HasEntityTarget`, além de fallback sentinela para alvos não resolvidos (nunca degradar em wildcard).
- Arena contígua `EventFrameBuffer` em `DynamicMessageBus` (zero alocações por evento em regime permanente), `BlockTagLookup` com expansão de tags no load e `EventRouter` indexado com tabela densa O(1) e deduplicação O(1) por watermark.
- Execução preguiçosa (`EVENT_ROUTE_FLAG_REACTIVE_ONLY`): sistemas reativos não travam instância WASM nem cruzam FFI quando não há evento compatível.
- Catálogo de eventos, filtros de roteamento na aba `ECS → Sistemas`, geração de código `app.on_event::<M>()...` e seção bidirecional `"Eventos & Reações"` no Vox Mod Studio.
- Suporte a filtragem roteada no simulador WASM do Studio (`wasm_simulator.rs`).
- Migração dos sistemas `cacto_block_break` e `cacto_structure_break` em `mods/core`, recompilação do `core.wasm` / `core.vmod` / `game.vpack` e simulador Python `tools/sim/event_routing_sim.py`.

### Não escopo

- Despawn adiado de entidades stateful ao quebrar bloco (para ler componentes da entidade no `BlockBrokenMessage`) — anotado para backlog futuro.
- Regras compostas AND/grupos (`rule_group_id`) na primeira entrega.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `crates/vox-mod-abi/src/lib.rs`
  - `crates/vox-mod-sdk/src/lib.rs`
  - `crates/vox-engine/src/wasm_ecs_runtime.rs`
  - `crates/vox-engine/src/ecs.rs`
  - `tools/vox-mod-studio/src/ecs_model.rs`
  - `tools/vox-mod-studio/src/ecs_codegen.rs`
  - `tools/vox-mod-studio/src/wasm_simulator.rs`
  - `tools/vox-mod-studio/src/ui/event_bindings.rs`
  - `tools/vox-mod-studio/src/ui/{mod.rs,ecs_tab.rs,app_shell.rs,app_shell_ecs.rs,blocks_tab.rs,structures_tab.rs,mobs_tab.rs}`
  - `mods/core/ecs/core.rs` e `mods/core/ecs/systems/cacto_*.system.json`
  - `tools/sim/event_routing_sim.py`
- **Estruturas, componentes e interfaces**:
  - `EventRouteRule` (`#[repr(C)]`, 16 bytes, align 8): `message_handle: u32`, `match_kind: u16`, `field_offset: u16`, `match_value: u64`.
  - Host import `"engine" :: "register_event_routes"(system_id: u32, flags: u32, rules_ptr: u32, rules_len: u32)`.
  - `EVENT_MATCH_ANY = 0`, `EVENT_MATCH_FIELD_U32 = 1`, `EVENT_MATCH_FIELD_U64 = 2`, `EVENT_MATCH_BLOCK_TAG_AT_U32 = 3`, `EVENT_MATCH_ENTITY_HAS_COMPONENT_AT_U64 = 4`.
  - `EVENT_ROUTE_FLAG_REACTIVE_ONLY = 1 << 0`.
  - `fnv1a_64_hash(bytes: &[u8]) -> u64` em `vox-mod-abi`.
- **Invariantes e limites**:
  - `MAX_EVENT_ROUTE_RULES = 64` por sistema.
  - `DENSE_ROUTE_LIMIT = 65_536` para tabela densa O(1) de `u32`; fallback esparso via `HashMap`.
  - `ABI_VERSION` mantido em `1` (retrocompatível com sistemas `add_message_system` legados, que mantêm `reactive_only = false`).
  - Alvo não resolvido em `for_block` / `for_structure` emite `log::warn` e registra sentinela (`INVALID_BLOCK_ID` / `INVALID_STRUCTURE_ID`), nunca wildcard.
  - Deduplicação O(1) por `last_pushed_record: u32` e ordenação determinística por `(route_id)`.

## 4. Fases

- **Fase 1 — ABI e SDK Tipada (`EVR-01`..`EVR-02`)**: descritor `EventRouteRule`, `fnv1a_64_hash`, traits de alvo e `EventSystemBuilder` (`app.on_event::<M>()`).
- **Fase 2 — Runtime da Engine (`EVR-03`..`EVR-05`)**: arena contígua `EventFrameBuffer`, `BlockTagLookup`, `register_event_routes`, `EventRouter` indexado e execução preguiçosa com testes unitários.
- **Fase 3 — Vox Mod Studio (`EVR-06`..`EVR-08`)**: catálogo de eventos, validação/codegen `on_event`, simulador WASM filtrado e UI bidirecional (`Filtros de Roteamento` + `Eventos & Reações`).
- **Fase 4 — Migração e Validação (`EVR-09`..`EVR-10`)**: migração de `mods/core`, recompilação de pacotes, simulador Python, gates de teste, Tracy e documentação.

## 5. Critérios de Aceite

1. Testes unitários (`cargo test --workspace` e `--features tracy`) verdes sem regressões.
2. `python tools/sim/event_routing_sim.py` passando.
3. Sistemas reativos de `mods/core` (`cacto_block_break`, `cacto_structure_break`) migrados para `app.on_event::<M>()` sem `resolve_block` / `if` manual e validados no runtime e simulador.
4. Captura Tracy sem `VUIDs` e com `untracked_frees = 0`.
