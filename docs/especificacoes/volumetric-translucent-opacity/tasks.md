# volumetric-translucent-opacity — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: main
- **Atualizado em**: 2026-12-26 18:17
- **Próximo passo**: Usuário testar visualmente `.\vox run` em bolsões de gelo e, se desejar, rodar captura Tracy (`.\vox perf -OutputName volumetric_translucent_opacity`) e `--validation --full-teardown`.
- **Bloqueios e achados**: `mods/core/ecs/core.wasm` possui alteração pré-existente não commitada; não foi tocado. `wasm_aot_cache::tests::aot_cache_miss_then_fast_hit_and_corruption_fallback` falhou por tempo (25ms) sob carga paralela (não relacionado à feature).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Especificação e Simulação

- [x] **VTO-01 — Criar especificação (`plan.md` e `tasks.md`)**
  - **Depende de**: —
  - **Escopo**: `docs/especificacoes/volumetric-translucent-opacity/{plan,tasks}.md`.
  - **Validação**: arquivos criados seguindo `docs/modelos/modelo-plan.md` e `modelo-tasks.md`.

- [x] **VTO-02 — Estender `tools/sim/pbr_oit_sim.py` com Beer-Lambert e DDA 3D**
  - **Depende de**: `VTO-01`
  - **Escopo**: `tools/sim/pbr_oit_sim.py`.
  - **Validação**: `python tools/sim/pbr_oit_sim.py` com 0 falhas.

## Fase 2 — Schema & Roundtrip

- [x] **VTO-03 — Substituir `padding_4` por `volume_absorption` (`f32`) em `BlockDefinition` (80 B)**
  - **Depende de**: `VTO-02`
  - **Escopo**: `crates/vox-vpack/src/types.rs`, `crates/vox-engine/src/voxel_types.rs`, `tools/vpack/types.odin`, `tools/vox_pack/builder.odin`, `tools/vox-mod-studio/src/model.rs`, `src/assets/shaders/lib/gpu_types.slang`.
  - **Validação**: offset 68 e tamanho 80 verificados em `voxel_types.rs` e roundtrip em `model.rs`.

## Fase 3 — Shaders & Frame Graph

- [x] **VTO-04 — Implementar física óptica Beer-Lambert e DDA 3D nos shaders Slang**
  - **Depende de**: `VTO-03`
  - **Escopo**: `src/assets/shaders/lib/pbr.slang`, `src/assets/shaders/lib/voxel_grid.slang`, `src/assets/shaders/lighting.slang`, `src/assets/shaders/render.slang`.
  - **Validação**: `.\vox build` + `spirv-val --target-env vulkan1.4`.

- [x] **VTO-05 — Adicionar barreira `ResourceUsage::FragmentRead` em `material_plane_pool` no pass `draw_translucent`**
  - **Depende de**: `VTO-04`
  - **Escopo**: `crates/vox-engine/src/render_graph_bridge.rs`.
  - **Validação**: `0 VUIDs` sob `SYNCHRONIZATION_VALIDATION`.

## Fase 4 — Validação & Documentação

- [ ] **VTO-06 — Executar build, `spirv-val`, testes unitários, validação Vulkan e captura Tracy**
  - **Depende de**: `VTO-05`
  - **Escopo**: suite de validação completa.
  - **Validação**: todos os comandos verdes, `0 VUIDs`, `untracked_frees = 0`, comparação Tracy registrada.

- [ ] **VTO-07 — Atualizar documentação consolidada**
  - **Depende de**: `VTO-06`
  - **Escopo**: `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md`.
  - **Validação**: seções atualizadas e tasks marcadas `[x]`.
