# worldgen-slang-mods — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Shaders Slang e Mod `core`

- [x] **WG-01 — Criar contrato `worldgen_api.slang`, kernels isolados e atualizar `gpu_types`/`bindings`**
  - **Depende de**: —
  - **Escopo**: expandir `BiomeDefinition` para 64 B e adicionar `WorldgenProbeGlobals` (`binding 50`); criar `worldgen_api.slang`, `worldgen_chunk.slang`, `worldgen_lod.slang`, `worldgen_probe.slang`; limpar `voxel.slang`/`lod.slang` e remover `worldgen.slang`.
  - **Validação**: `slangc` + `spirv-val --target-env vulkan1.4` em `voxel.slang`, `lod.slang` e composição linkada.

- [x] **WG-02 — Portar geração padrão para `mods/core/worldgen/` e criar simulador Python**
  - **Depende de**: `WG-01`
  - **Escopo**: criar `mods/core/worldgen/{layered_biome,climate_pipeline}.slang`, atualizar `mods/core/mod.json` com `worldgen.pipeline` e `worldgen.default_biome_generator`, criar `tools/sim/worldgen_link_sim.py`.
  - **Validação**: `python tools/sim/worldgen_link_sim.py` e linkagem `slangc` + `spirv-val --target-env vulkan1.4` (estática e dinâmica com `-conformance`).

---

## Fase 2 — `.vmod` e `.vpack` v4

- [x] **WG-03 — Adicionar `WorldgenSlang` ao `.vmod` e empacotamento em `vox-mod`**
  - **Depende de**: `WG-02`
  - **Escopo**: `tools/vpack/vmod_format.odin`, `crates/vox-vpack/src/vmod.rs`, `tools/vox_mod/main.odin`, ajuste de match em `tools/vox-mod-studio/src/io.rs`.
  - **Validação**: rebuild `bin/vox-mod.exe` + geração de `bin/mods/core.vmod` contendo entradas `WORLDGEN_SLANG`.

- [x] **WG-04 — Evoluir `.vpack` para v4 com seções de worldgen e `BiomeDefinition` 64 B**
  - **Depende de**: `WG-03`
  - **Escopo**: `tools/vpack/{types,vpack_format}.odin`, `tools/vox_pack/{resolver,builder}.odin`, `crates/vox-vpack/src/{types,format,lib}.rs` com decode retrocompatível v2/v3.
  - **Validação**: rebuild `bin/vox-pack.exe`, gerar `bin/game.vpack`, rodar `cargo test -p vox-vpack`.

---

## Fase 3 — Linker Slang no Host

- [x] **WG-05 — Implementar `slang_linker.rs` com cache em disco e validação `rspirv-reflect`**
  - **Depende de**: `WG-04`
  - **Escopo**: criar `crates/vox-engine/src/slang_linker.rs`, exportar em `lib.rs`, instrumentar com Tracy e adicionar testes unitários (core single-gen + cache hit, multi-gen com BDA, override de `IWorldPipeline`).
  - **Validação**: `cargo test -p vox-engine slang_linker -- --test-threads=1`.

---

## Fase 4 — Vulkan, BDA e GPU Probe

- [x] **WG-06 — Integrar SPIR-V linkado, buffer BDA `biome_custom_params` e binding 50 no `VoxelGpu`**
  - **Depende de**: `WG-05`
  - **Escopo**: `crates/vox-engine/src/{voxel_assets,voxel_types,voxel_gpu,voxel_gpu_uploads,voxel_gpu_pipelines,vulkan/context}.rs`, `run.bat`, `run_tracy.bat`.
  - **Validação**: `cargo test -p vox-engine -- --test-threads=1`.

- [x] **WG-07 — Conectar `probe_worldgen_columns` ao spawn inicial e ao `MultiblockRegistry`**
  - **Depende de**: `WG-06`
  - **Escopo**: `crates/vox-engine/src/{voxel_multiblock,voxel_worker,voxel_lod}.rs`, `crates/vox-app/src/main.rs`.
  - **Validação**: `cargo build --bin vox` e `cargo test --workspace -- --test-threads=1`.

---

## Fase 5 — Validação Final e Documentação

- [x] **WG-08 — Captura Tracy, validação Vulkan (`0 VUIDs`, `untracked_frees = 0`) e atualização de docs**
  - **Depende de**: `WG-07`
  - **Escopo**: rodar `cargo test --workspace --features tracy -- --test-threads=1`, captura headless Tracy, atualizar `00-especificacao-raiz.md`, `backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: `0 VUIDs`, `untracked_frees = 0`, todos os testes verdes.
