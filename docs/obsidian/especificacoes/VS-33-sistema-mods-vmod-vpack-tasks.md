---
id: VS-33-tasks
titulo: Tarefas de implementação — VS-33 (Sistema de mods .vmod / .vpack)
tipo: tasks
spec: VS-33
ultima_atualizacao: 2026-12-02
---

# VS-33 — Roteiro de Tarefas

## Fase 0 — Governança e Backlog
- [x] **T0.1** Criar `ADR-A2`, `VS-33`, `VS-33-tasks` e atualizar `00-indice.md`, `status.md`, `dependencias.md` e `backlog.md` (`BLK-43`, `BLK-44`).

## Fase 1 — Pacote Compartilhado `src/vpack/`
- [ ] **T1.1** Criar `src/vpack/types.odin` com todos os structs GPU-ready (`BlockDefinition`, `PhysicsDefinition`, `MeshTemplate`, `HeavyTemplate`, `TemplateMeshlet`, `SparseVoxelHeader`, `SparseTemplateDescriptor`, `LightEmitterDefinition`, `BiomeGlobals`, `BiomeDefinition` com `plant_block_id`, `BiomeNoiseLayer`) e `#assert(size_of(...) == ...)`.
- [ ] **T1.2** Criar `src/vpack/texture_mips.odin` (reaproveitando algoritmo determinístico VS-29) e `src/vpack/mesh_builtins.odin` (`builtin:cube`, `builtin:cross`, `builtin:inset_cube`, leitor `.vmesh` v2/v3, `compute_worst_case_tris`, `mesh_is_unit_full_cube`).
- [ ] **T1.3** Criar `src/vpack/vmod_format.odin` (VMOD v1 read/write + CRC32 + TOC) e `src/vpack/vpack_format.odin` (VPCK v1 read/write + CRC32 + 20 seções alinhadas a 16 B).
- [ ] **T1.4** Escrever testes unitários em `src/vpack/vpack_test.odin` e validar `odin test ./src/vpack`.

## Fase 2 — Mod `mods/core/`
- [ ] **T2.1** Criar estrutura `mods/core/` (`mod.json`, `blocks/*.json`, `biomes/*.json`, copiando `textures/` e `meshes/*.vmesh` de `assets/`) com todos os 16 blocos e 5 biomas atuais no formato simplificado e `block_order` preservando IDs `1..16` para compatibilidade dos replays de benchmark.

## Fase 3 — Ferramentas CLI (`vox-mod` e `vox-pack`)
- [ ] **T3.1** Implementar `tools/vox_mod/main.odin` (validação de manifesto, JSONs, `.vmesh`, PNGs, geração de `.vmod` e modo `--inspect`).
- [ ] **T3.2** Implementar `tools/vox_pack/` (`main.odin`, `resolver.odin`, `builder.odin`): carregamento de `.vmod`s / `mods.json`, resolução de dependências e overrides (`patch`/`replace`), rejeição de colisões acidentais, atribuição dinâmica de IDs (suporte a `--previous-idmap` e `--idmap-out`), deduplicação de texturas/malhas, decode PNG + flip Y + mipmaps AOT e gravação do `.vpack`.
- [ ] **T3.3** Validar `vox-mod` e `vox-pack` com `mods/core/`, mod extra de teste (>300 blocos + override em `core:grass`) e caso de erro por colisão acidental.

## Fase 4 — Shaders e Runtime da Engine
- [ ] **T4.1** Atualizar `src/assets/shaders/lib/gpu_types.slang` e `src/assets/shaders/worldgen.slang` (`plant_block_id` sem ID `4` hardcoded); recompilar shaders e validar com `spirv-val`.
- [ ] **T4.2** Migrar `src/engine/voxel_types.odin`, `voxel_assets.odin` e `voxel_biomes.odin` para consumir `src/vpack` e slices dinâmicos; remover loader JSON/PNG legado; adicionar zones Tracy `vpack_load`, `vpack_validate`, `vpack_unpack`.
- [ ] **T4.3** Atualizar `src/engine/voxel_gpu.odin` e `voxel_gpu_uploads.odin` para alocar SSBOs dinamicamente a partir do `.vpack`, validar `maxImageArrayLayers` e fazer upload direto da cadeia de mipmaps pré-computada.
- [ ] **T4.4** Atualizar `src/engine/config.odin`, `bin/vox.ini` (`[assets] pack=game.vpack` + `--pack`), `src/engine/gameplay.odin` e `src/engine/ui_hud.odin` (seleção dinâmica e nomes `namespace:name`).

## Fase 5 — Scripts de Build, Testes, Teardown e Tracy
- [ ] **T5.1** Atualizar `run.bat` e `run_tracy.bat` para compilar `vox-mod.exe`, `vox-pack.exe`, `core.vmod` e `game.vpack`.
- [ ] **T5.2** Rodar `odin test ./src/vpack`, `odin test ./src/engine`, `odin test ./src/engine -define:TRACY_ENABLE=true` e smoke `--replay ... --exit-after-replay --full-teardown` (`0 VUIDs`, `untracked_frees = 0`).
- [ ] **T5.3** Rodar captura Tracy (`VS-33_sistema_mods_vmod_vpack.tracy`), comparar startup/frame time com baseline e atualizar documentação (`docs/arquitetura.md`, `docs/manual-tecnico.md`, status e ACs da `VS-33`).
