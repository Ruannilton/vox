# event-routing — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — ABI e SDK Tipada

- [x] **EVR-01 — Adicionar `EventRouteRule` e `fnv1a_64_hash` em `vox-mod-abi`**
  - **Depende de**: —
  - **Escopo**: `crates/vox-mod-abi/src/lib.rs` (constantes de match/flag, struct POD 16 B, `fnv1a_64_hash`, asserts e testes).
  - **Validação**: `cargo test -p vox-mod-abi`

- [x] **EVR-02 — Adicionar API tipada `app.on_event::<M>()` em `vox-mod-sdk`**
  - **Depende de**: `EVR-01`
  - **Escopo**: `crates/vox-mod-sdk/src/lib.rs` (host import `register_event_routes`, traits `HasBlockTarget`/`HasStructureTarget`/`HasMobSpeciesTarget`/`HasEntityTarget`, `EventSystemBuilder` com sentinelas anti-wildcard e testes).
  - **Validação**: `cargo test -p vox-mod-sdk`

---

## Fase 2 — Runtime da Engine

- [x] **EVR-03 — Implementar arena contígua `EventFrameBuffer` e `BlockTagLookup`**
  - **Depende de**: `EVR-01`
  - **Escopo**: `crates/vox-engine/src/wasm_ecs_runtime.rs` e `crates/vox-engine/src/ecs.rs`.
  - **Validação**: `cargo test -p vox-engine -- wasm_ecs_runtime`

- [x] **EVR-04 — Implementar `register_event_routes` e `EventRouter` indexado**
  - **Depende de**: `EVR-02`, `EVR-03`
  - **Escopo**: `crates/vox-engine/src/wasm_ecs_runtime.rs` (índice denso O(1) + fallback esparso, expansão de tags no load, deduplicação por watermark e `route_wasm_events_system`).
  - **Validação**: `cargo test -p vox-engine -- wasm_ecs_runtime`

- [x] **EVR-05 — Integrar execução preguiçosa e testes unitários do roteador**
  - **Depende de**: `EVR-04`
  - **Escopo**: `crates/vox-engine/src/wasm_ecs_runtime.rs` e `crates/vox-engine/src/ecs.rs`.
  - **Validação**: `cargo test -p vox-engine -- wasm_ecs_runtime stateful_voxel`

---

## Fase 3 — Vox Mod Studio

- [x] **EVR-06 — Estender modelo e codegen para `event_filters` e `app.on_event`**
  - **Depende de**: `EVR-02`
  - **Escopo**: `tools/vox-mod-studio/src/ecs_model.rs` e `tools/vox-mod-studio/src/ecs_codegen.rs`.
  - **Validação**: `cargo test -p vox-mod-studio --target-dir target/studio_check ecs_codegen`

- [x] **EVR-07 — Suportar `register_event_routes` no simulador WASM do Studio**
  - **Depende de**: `EVR-06`
  - **Escopo**: `tools/vox-mod-studio/src/wasm_simulator.rs`.
  - **Validação**: `cargo test -p vox-mod-studio --target-dir target/studio_check wasm_simulator`

- [x] **EVR-08 — Adicionar UI de filtros em `ECS → Sistemas` e seção `"Eventos & Reações"`**
  - **Depende de**: `EVR-06`, `EVR-07`
  - **Escopo**: `tools/vox-mod-studio/src/ui/{event_bindings.rs,mod.rs,ecs_tab.rs,app_shell.rs,app_shell_ecs.rs,blocks_tab.rs,structures_tab.rs,mobs_tab.rs}`.
  - **Validação**: `cargo test -p vox-mod-studio --target-dir target/studio_check`

---

## Fase 4 — Migração e Validação

- [x] **EVR-09 — Migrar `mods/core`, recompilar pacotes e criar `tools/sim/event_routing_sim.py`**
  - **Depende de**: `EVR-05`, `EVR-08`
  - **Escopo**: `mods/core/ecs/core.rs`, `mods/core/ecs/systems/cacto_*.system.json`, `bin/mods/core.vmod`, `bin/game.vpack` e `tools/sim/event_routing_sim.py`.
  - **Validação**: `python tools/sim/event_routing_sim.py` e testes de `vox-engine`/`vox-mod-studio`.

- [ ] **EVR-10 — Executar gates finais e atualizar documentação**
  - **Depende de**: `EVR-09`
  - **Escopo**: `cargo test --workspace`, `--features tracy`, captura Tracy e atualização de `00-especificacao-raiz.md`, `backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: Gates verdes, `0 VUIDs`, `untracked_frees = 0`.
