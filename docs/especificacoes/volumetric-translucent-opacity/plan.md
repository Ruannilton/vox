# volumetric-translucent-opacity — Plano

## 1. Objetivo

Fazer blocos translúcidos com `cull_same_block: true` (`ice`, `frosted_ice`, `tinted_glass`, `cristal`) acumularem opacidade volumetricamente via lei de Beer-Lambert (DDA 3D no grid voxel) à medida que há mais blocos contíguos do mesmo tipo atrás da face de entrada, eliminando a aparência de erro de renderização/X-ray em bolsões de gelo sem alterar a transparência cutout de plantas e folhas.

## 2. Escopo

- Simulador Python `tools/sim/pbr_oit_sim.py` validando absorção Beer-Lambert, paridade de bloco único, pilhas mistas, interação com plantas cutout e DDA 3D Amanatides-Woo.
- Extensão de `BlockDefinition` (80 B preservados) reaproveitando `padding_4` (offset 68) como `volume_absorption: f32` (campo JSON opcional `"absorption"` clampado em `[0.0, 16.0]`, padrão `0.0`).
- Parsing de `"absorption"` em `tools/vox_pack/builder.odin` e roundtrip em `tools/vox-mod-studio/src/model.rs`.
- Funções ópticas em `src/assets/shaders/lib/pbr.slang`, DDA `trace_same_block_thickness` e `read_world_block_id` em `src/assets/shaders/lib/voxel_grid.slang`, escurecimento sutil de corpo por profundidade em `src/assets/shaders/lighting.slang`, e integração em `shade_translucent` (`src/assets/shaders/render.slang`).
- Barreira `ResourceUsage::FragmentRead` para `material_plane_pool` no pass `draw_translucent` (`crates/vox-engine/src/render_graph_bridge.rs`).

### Não escopo

- Alterações no caminho opaco/cutout (`shade_voxel`) de plantas, folhas e grades.
- Alteração de UI no Vox Mod Studio (apenas roundtrip em `model.rs`).
- Refração screen-space ou caustics.
- Bump de versão do `.vpack` (`BlockDefinition` mantém 80 B).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `tools/sim/pbr_oit_sim.py`
  - `crates/vox-vpack/src/types.rs`, `crates/vox-engine/src/voxel_types.rs`
  - `tools/vpack/types.odin`, `tools/vox_pack/builder.odin`, `tools/vox-mod-studio/src/model.rs`
  - `src/assets/shaders/lib/gpu_types.slang`, `src/assets/shaders/lib/pbr.slang`, `src/assets/shaders/lib/voxel_grid.slang`, `src/assets/shaders/lighting.slang`, `src/assets/shaders/render.slang`
  - `crates/vox-engine/src/render_graph_bridge.rs`
- **Estruturas, componentes e interfaces**:
  - `BlockDefinition` (80 B): `padding_4` (offset 68) → `volume_absorption: f32`.
  - `trace_same_block_thickness(entry_world_position, outward_normal, ray_direction, target_block_id, maximum_distance)` (máx. 24 passos, 16.0 u).
  - `shade_translucent_surface(..., base_alpha, thickness, roughness, metallic, block_id, ...)`.
- **Invariantes e limites**:
  - `shade_voxel` permanece 100% inalterado.
  - `max(thickness, 1.0)` garante que bordas/cantos de blocos isolados nunca fiquem invisíveis.
  - Com `volume_absorption = 0.0`, `N` blocos contíguos têm transmitância `(1 - surface_alpha)^N`, idêntica a `N` blocos separados por ar via WBOIT.
  - `draw_translucent` declara `ResourceUsage::FragmentRead` em `material_plane_pool`.

## 4. Fases

- **Fase 1 — Especificação e Simulação (`VTO-01`..`VTO-02`)**: `plan.md`, `tasks.md` e extensão de `tools/sim/pbr_oit_sim.py`.
- **Fase 2 — Schema & Roundtrip (`VTO-03`)**: `volume_absorption` em Rust, Odin, Slang e Mod Studio.
- **Fase 3 — Shaders & Frame Graph (`VTO-04`..`VTO-05`)**: Beer-Lambert + DDA nos shaders Slang e barreira `FragmentRead`.
- **Fase 4 — Validação & Documentação (`VTO-06`..`VTO-07`)**: build, `spirv-val`, testes, Vulkan validation, captura Tracy e atualização de docs.

## 5. Critérios de Aceite

1. `python tools/sim/pbr_oit_sim.py` e `python tools/sim/render_sim.py` passando com 0 falhas.
2. Shaders Slang recompilados com `-O3` e validados por `spirv-val --target-env vulkan1.4`.
3. `.\vox test`, `.\vox test --tracy` e `cargo test --manifest-path tools/vox-mod-studio/Cargo.toml` verdes.
4. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` (`--full-teardown`).
5. Captura Tracy sem regressão significativa em `DrawTranslucent`.
