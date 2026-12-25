# pbr-cook-torrance-and-translucency — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Simulação

- [x] **PBT-01 — Criar e validar simulador `tools/sim/pbr_oit_sim.py`**
  - **Depende de**: —
  - **Escopo**: validar Cook-Torrance GGX (`D`, `G`, `F`, `F_SchlickRoughness`, conservação de energia, exposição) e WBOIT (independência de ordem em 6 permutações, prioridade de profundidade, identidade `reveal=1.0`, segurança `fp16` e boost de Fresnel).
  - **Validação**: `python tools/sim/pbr_oit_sim.py` sai com código 0 e 100% dos checks aprovados.

## Fase 2 — Schema & Assets

- [x] **PBT-02 — Atualizar schema de blocos, `vox-pack`, blocos core e `vox-mod-studio`**
  - **Depende de**: `PBT-01`
  - **Escopo**: `BLOCK_DEFINITION_FLAG_TRANSLUCENT`, `base_opacity: f32` em `BlockDefinition` (80 B), parsing de `roughness`/`metallic`/`opacity`/`translucent` em `tools/vox_pack/builder.odin`, atualização dos blocos showcase em `mods/core/blocks/`, roundtrip em `tools/vox-mod-studio/src/model.rs` e rebuild de `vox-mod`/`vox-pack`/`core.vmod`/`game.vpack`.
  - **Validação**: build Odin + empacotamento `core.vmod`/`game.vpack` concluídos sem erros.

## Fase 3 — Shaders PBR (`BLK-02`)

- [x] **PBT-03 — Implementar `lib/pbr.slang` e Cook-Torrance GGX nos shaders**
  - **Depende de**: `PBT-02`
  - **Escopo**: criar `src/assets/shaders/lib/pbr.slang`, atualizar `lighting.slang` (`evaluate_direct_grid_lights_pbr`, `shade_surface`), `render.slang` (`resolve_roughness`, `shade_voxel`, `composite_image`) e `wavefront_pt.slang` (conservação de energia para metais).
  - **Validação**: compilação `slangc -O3` + `spirv-val --target-env vulkan1.4`.

## Fase 4 — Shaders WBOIT (`BLK-29`)

- [x] **PBT-04 — Implementar pass translúcido WBOIT nos shaders**
  - **Depende de**: `PBT-03`
  - **Escopo**: `lib/bindings.slang` (bindings 14/15), `render.slang` (`MESH_PASS_TRANSLUCENT`, fast-path por paleta, `shade_translucent`, composição WBOIT em `composite_image` inclusive para céu `block_id == 0u`), `heavy.slang` (`MESH_PASS_TRANSLUCENT`), `lighting.slang` (`shade_translucent_surface`).
  - **Validação**: compilação `slangc -O3` + `spirv-val --target-env vulkan1.4`.

## Fase 5 — Vulkan 1.4 & Frame Graph

- [x] **PBT-05 — Integrar pipelines translúcidos e `draw_translucent` no Frame Graph**
  - **Depende de**: `PBT-04`
  - **Escopo**: `voxel_types.rs`, `vulkan/context.rs`, `voxel_gpu.rs`, `voxel_gpu_pipelines.rs` (`create_translucent_mesh_pipeline` com Reversed-Z `CompareOp::GREATER`, `depth_write = false`), `render_graph_bridge.rs` (`oit_accum`, `oit_reveal` transientes, `draw_translucent` com `DepthAttachmentReadOnly` + `STORE_OP_NONE`, push descriptors 14/15 em `record_composite_pass`).
  - **Validação**: `cargo build --bin vox` e `cargo build --bin vox --features tracy`.

## Fase 6 — Validação & Fechamento

- [x] **PBT-06 — Validar shaders SPIR-V, simuladores e testes unitários**
  - **Depende de**: `PBT-05`
  - **Escopo**: rodar `spirv-val --target-env vulkan1.4` em todos os `.spv`, simuladores Python e `cargo test` (`vox-vpack`, `vox-framegraph`, `vox-engine`, `vox-ui`, `--features tracy` e `vox-mod-studio` não-rede).
  - **Validação**: todos os comandos concluídos com código 0.

- [x] **PBT-07 — Validar runtime (`--full-teardown`) e capturar Tracy**
  - **Depende de**: `PBT-06`
  - **Escopo**: executar replay headless com `--full-teardown`, confirmar `0 VUIDs` e `untracked_frees = 0`, capturar `pbr_translucency.tracy` e comparar com `mob_hybrid_animation.tracy`.
  - **Validação**: `log.txt` limpo e métricas extraídas via `extract_tracy_data.py`.

- [x] **PBT-08 — Atualizar documentação e backlog**
  - **Depende de**: `PBT-07`
  - **Escopo**: atualizar `tasks.md`, `docs/obsidian/tracking/backlog.md`, `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: documentação consistente com os resultados medidos.
