# Tasks — Port da Vox Engine para Rust

Checklist executável derivado de [`plan.md`](plan.md). Cada task só deve ser marcada como concluída após cumprir seu critério de validação objetivo.

---

## Fase 0 — Baseline, Desacoplamento de Ferramentas e Scaffold Cargo

- [x] **PR-00 — Congelar baseline Odin (`0.1.61`)**
  - **Depende de**: —
  - **Escopo**: executar a suíte E2E atual e gerar captura Tracy de referência com a engine Odin antes do corte.
  - **Validação**: `python tests/e2e_vs34/run_e2e.py` 100% verde e `bin/debug/0.1.61/tracy/migration_odin_baseline.tracy` gerado com `0 VUIDs` e `untracked_frees = 0`.

- [x] **PR-01 — Desacoplar `tools/vox_mod` e `tools/vox_pack` de `src/vpack`**
  - **Depende de**: `PR-00`
  - **Escopo**: mover `src/vpack/` para `tools/vpack/`; atualizar imports em `tools/vox_mod/main.odin` e `tools/vox_pack/builder.odin` (`../../src/vpack` → `../vpack`).
  - **Validação**: `odin test ./tools/vpack`, `odin build ./tools/vox_mod -out:./bin/vox-mod.exe`, `odin build ./tools/vox_pack -out:./bin/vox-pack.exe` e geração limpa de `bin/mods/core.vmod` e `bin/game.vpack`.

- [x] **PR-02 — Criar workspace Cargo (`vulkan-engine` / binário `vox`)**
  - **Depende de**: `PR-01`
  - **Escopo**: criar `Cargo.toml` raiz (`edition = "2024"`, `rust-version = "1.100.1"`, `[[bin]] name = "vox"`, perfis `dev`/`release` e workspace members `crates/vox-vpack`, `crates/vox-tracy`, `crates/vox-framegraph`, `crates/vox-ui`, `crates/vox-engine`); alinhar versão do protocolo entre `tracy-client` e `tools/tracy/`.
  - **Validação**: `cargo check --workspace` e `cargo check --workspace --features tracy` compilando sem erros.

- [x] **PR-03 — Unificar leitura de versão em `tests/e2e_vs34/common.py`**
  - **Depende de**: `PR-02`
  - **Escopo**: atualizar `read_version_string()` em `tests/e2e_vs34/common.py` para ler `version` de `Cargo.toml` com fallback para `src/version.odin` durante a transição.
  - **Validação**: `python -c "import tests.e2e_vs34.common as c; print(c.read_version_string())"` retorna a versão correta.

---

## Fase 1 — Fundação: `.vpack`, `tracy-client`, Config/CLI/Eventos e Vulkan 1.4

- [x] **PR-04 — Implementar leitor `.vpack` em `crates/vox-vpack`**
  - **Depende de**: `PR-02`
  - **Escopo**: portar `VpackHeader`, `VpackSectionId` (27 seções), structs binárias (`types.odin`, `vpack_format.odin`) e validação `payload_crc32` com `crc32fast` + `bytemuck`.
  - **Validação**: `cargo test -p vox-vpack` validando `size_of`/`offset_of!` e leitura completa de `bin/game.vpack`.

- [x] **PR-05 — Implementar `worldgen_cpu` em `crates/vox-vpack`**
  - **Depende de**: `PR-04`
  - **Escopo**: portar `worldgen_cpu.odin` mantendo determinismo numérico exato.
  - **Validação**: `cargo test -p vox-vpack` com teste de paridade bit-a-bit contra fixture de coordenadas/alturas/biomas gerada pelo Odin.

- [x] **PR-06 — Implementar `crates/vox-tracy` com `tracy-client` oficial**
  - **Depende de**: `PR-02`
  - **Escopo**: portar `tracing.odin`, `tracing_gpu.odin`, `tracing_memory.odin` usando `tracy-client` (`manual-lifetime` + `delayed-init`, feature `tracy`), zones CPU/GPU, `#[global_allocator]` (`RAM`), shadow pools (`VRAM`/`VRAM_Blocks`), amostragem de memória de processo Windows (`GetProcessMemoryInfo`) e port de `tracing_memory_test.odin`.
  - **Validação**: `cargo test -p vox-tracy` e `cargo test -p vox-tracy --features tracy` 100% verdes com `untracked_frees = 0`.

- [x] **PR-07 — Implementar `debug_paths.rs`, logging (`tracing`) e CLI**
  - **Depende de**: `PR-02`
  - **Escopo**: portar `debug_paths.odin` (`bin/debug/<version>/{tracy,events,telemetry,log.txt}`), configurar `tracing-subscriber` (console + arquivo) e parser CLI (`--config`, `--replay`, `--exit-after-replay`, `--record`, `--no-record`, `--full-teardown`, `--disable-async-compute`).
  - **Validação**: execução gera `bin/debug/<version>/log.txt` com cabeçalho `Vox Engine <version>` e aceita todas as flags CLI.

- [x] **PR-08 — Implementar `config.rs` (INI + validação de máquina)**
  - **Depende de**: `PR-07`
  - **Escopo**: portar `config.odin` (todas as seções de `bin/vox.ini`, provisionamento derivado e validação contra limites/orçamentos de GPU/VMA).
  - **Validação**: testes unitários lendo `bin/vox.ini` e `bin/vox_profiling.ini` com valores efetivos idênticos aos do Odin.

- [x] **PR-09 — Implementar `events.rs` (`winit` ↔ GLFW + replay JSONL)**
  - **Depende de**: `PR-07`
  - **Escopo**: portar `events.odin` e `glfw_callbacks.odin` como produtor puro sobre `winit 0.30`, incluindo tabela determinística `winit::KeyCode`/`MouseButton` ↔ códigos GLFW, gravação e replay JSONL (`serde_json`).
  - **Validação**: `cargo test` + validação de gravação gerada com `python tools/sim/events_check.py`.

- [x] **PR-10 — Implementar fundação Vulkan 1.4 (`ash` + `vk-mem` + `winit`)**
  - **Depende de**: `PR-06`, `PR-08`, `PR-09`
  - **Escopo**: portar `engine.odin`, `engine_vukan.odin`, `gpu_queues.odin`, `gpu_buffer.odin`, `frame_submit.odin` e `types.odin`: instância Vulkan 1.4 + debug messenger + `SYNCHRONIZATION_VALIDATION`, superfície (`ash-window`), device + extensões obrigatórias (`swapchain`, `mesh_shader`, `shader_object`, `memory_budget`, `compute_shader_derivatives`), filas + detecção de Async Compute, VMA com `DeviceMemoryCallbacks`, swapchain e timeline semaphores (`Arc<GpuContext>` sem globais mutáveis).
  - **Validação**: inicialização e teardown limpos em debug e `--full-teardown`.

- [x] **PR-11 — Gate Fase 1 (Smoke de fundação)**
  - **Depende de**: `PR-04`, `PR-05`, `PR-10`
  - **Escopo**: conectar `src/main.rs` abrindo janela, carregando `bin/vox.ini` e `bin/game.vpack`, rodando replay vazio com `--exit-after-replay --full-teardown`.
  - **Validação**: `0 VUIDs`, `0 warnings` de validação, `untracked_frees = 0` em `RAM`/`VRAM`/`VRAM_Blocks`.

---

## Fase 2 — Frame Graph (`vox-framegraph`) e UI (`vox-ui`)

- [x] **PR-12 — Implementar núcleo de `crates/vox-framegraph`**
  - **Depende de**: `PR-10`
  - **Escopo**: portar `src/framegraph/` (`types.odin`, `builder.odin`, `compiler.odin`, `barriers.odin`, `executor.odin`, `vulkan14.odin`) e integrar `rspirv-reflect` para validar bindings/push constants dos `.spv`.
  - **Validação**: `cargo check -p vox-framegraph` sem avisos e compilação de grafos de teste com barreiras sync2 e `.AsyncCompute`.

- [x] **PR-13 — Implementar `TransientResourcePool` e portar `framegraph_test.odin`**
  - **Depende de**: `PR-12`
  - **Escopo**: portar `transient_pool.odin` (VMA `CAN_ALIAS` + paridade `VRAM`) e todos os testes de `src/framegraph/framegraph_test.odin`.
  - **Validação**: `cargo test -p vox-framegraph` 100% verde.

- [x] **PR-14 — Implementar `crates/vox-ui` desacoplado (`egui` + Vulkan 1.4)**
  - **Depende de**: `PR-10`
  - **Escopo**: portar `src/ui/` (`ui.odin`, `backend.odin`, `translator.odin`) usando `egui` + `egui-winit` no host e backend Vulkan 1.4 GPU-driven (`bin/ui.spv` / primitivas clipadas), sem importar `vox-engine` (Regra 12).
  - **Validação**: `cargo test -p vox-ui` verificando layout de `UIElement` (64 bytes) e isolamento no grafo de dependências (`cargo tree -p vox-ui`).

- [x] **PR-15 — Gate Fase 2 (Frame Graph + HUD mínimo)**
  - **Depende de**: `PR-13`, `PR-14`
  - **Escopo**: executar um frame completo pelo `vox-framegraph` renderizando uma janela `egui` sobre o swapchain.
  - **Validação**: `cargo test -p vox-framegraph -p vox-ui` 100% verde, `0 VUIDs` e `untracked_frees = 0` com `--full-teardown`.

---

## Fase 3 — Vertical Slice do Mundo Voxel (Streaming + Worker + Raster Full)

- [x] **PR-16 — Portar `voxel_types.rs` (ABI GPU) e `voxel_assets.rs`**
  - **Depende de**: `PR-04`, `PR-10`
  - **Escopo**: portar `voxel_types.odin`, `voxel_biomes.odin` e `voxel_assets.odin` com `#[repr(C)]` + `bytemuck::Pod` e testes de `size_of`/`offset_of!` contra `src/assets/shaders/lib/gpu_types.slang`.
  - **Validação**: `cargo test -p vox-engine` com 100% dos testes de ABI GPU passando.

- [x] **PR-17 — Portar `voxel_gpu*` e `texture_mips.rs`**
  - **Depende de**: `PR-16`
  - **Escopo**: portar `voxel_gpu.odin`, `voxel_gpu_pipelines.odin`, `voxel_gpu_uploads.odin`, `voxel_gpu_debug.odin` e `texture_mips.odin` (SSBOs, descriptor sets, push descriptors, pipelines/shader objects `voxel.spv`/`render.spv`/`heavy.spv`, upload multi-mip).
  - **Validação**: upload completo do `.vpack` para GPU sem erros de validação e com paridade de `VRAM`.

- [x] **PR-18 — Portar `voxel_worker.rs` e `voxel_engine.rs`**
  - **Depende de**: `PR-17`
  - **Escopo**: portar `voxel_worker.odin` e `voxel_engine.odin` com ownership exclusivo do mundo na worker thread (Regra 11), streaming incremental VS-17, ciclos B1 + anti-ABA, chunks vazios virtuais VS-10 e triple-buffer lock-free `PublishSnapshotSlot`.
  - **Validação**: teste de carga/streaming com parada ordenada (`voxel_engine_stop_workers`), sem data races e `untracked_frees = 0`.

- [x] **PR-19 — Portar `camera.rs`, `player.rs`, `voxel_render.rs` e passes iniciais do Frame Graph**
  - **Depende de**: `PR-15`, `PR-18`
  - **Escopo**: portar `camera.odin` (`glam` + `OPENGL_TO_VULKAN_CLIP_CORRECTION`), `player.odin` (movimentação básica), `voxel_render.odin`, `render_graph_bridge.odin` e passes iniciais (`render_graph_passes_world.odin`, `render_graph_passes_culling.odin` frustum, `render_graph_passes_raster.odin`, `render_graph_passes_ui.odin`).
  - **Validação**: renderização do mundo voxel em tempo real com movimentação de câmera.

- [x] **PR-20 — Gate Fase 3 (Vertical Slice Voxel)**
  - **Depende de**: `PR-19`
  - **Escopo**: rodar replay de exploração/câmera sobre o mundo voxel full.
  - **Validação**: mundo renderizando corretamente, `0 VUIDs` (incluindo sync validation) e `untracked_frees = 0` com `--full-teardown`.

---

## Fase 4 — Mirror CPU C2, Edição E1, Física e Gameplay (`bevy_ecs`)

- [x] **PR-21 — Portar `voxel_mirror.rs` (Mirror C2)**
  - **Depende de**: `PR-18`
  - **Escopo**: portar `voxel_mirror.odin` preservando layouts y-contíguo (`y|z<<5|x<<10`) e heightmap z-contíguo (`x|z<<5`), liberando ring slots apenas no completion handler (Regras 4 e 7).
  - **Validação**: testes de consistência de leitura de voxels/alturas no mirror e `0 VUIDs`.

- [x] **PR-22 — Portar `voxel_edit.rs` (Edição E1)**
  - **Depende de**: `PR-21`
  - **Escopo**: portar `voxel_edit.odin` (journal E1, shader `bin/edit.spv`, chunk `CHUNK_FLAG_PALETTE_OVERFLOW` estritamente read-only — Regra 6).
  - **Validação**: testes de adição/remoção de blocos refletidos no mirror e na malha GPU.

- [x] **PR-23 — Portar `physics.rs`, `gameplay.rs` e `event_handlers.rs` sobre `bevy_ecs`**
  - **Depende de**: `PR-22`, `PR-19`
  - **Escopo**: portar `physics.odin` (solver CPU sobre mirror), `gameplay.odin` (seleção/raycast, construção, pulo) e `event_handlers.odin` organizando estado de gameplay no `bevy_ecs`.
  - **Validação**: replay de caminhada, pulo e edição de blocos executando de ponta a ponta.

- [x] **PR-24 — Gate Fase 4 (Interação e Física)**
  - **Depende de**: `PR-23`
  - **Escopo**: rodar replay combinado de movimentação + edição de blocos comparando `FINAL pose` e `FINAL edits` contra o baseline Odin.
  - **Validação**: `FINAL pose` e `FINAL edits` equivalentes ao Odin, `0 VUIDs` e `untracked_frees = 0`.

---

## Fase 5 — Subsistemas Avançados de Renderização e Telemetria

- [x] **PR-25 — Portar `voxel_lod.rs` (LOD Coarse 8³)**
  - **Depende de**: `PR-22`
  - **Escopo**: portar `voxel_lod.odin` (grade coarse 8³ x-contígua `x|z<<3|y<<6`, `coarse_timeline_semaphore` próprio, dither Bayer 250 ms, regen E1, `bin/lod.spv`).
  - **Validação**: anel coarse rasterizando sem artefatos e `0 VUIDs`.

- [x] **PR-26 — Portar `voxel_hiz.rs` e Hi-Z Two-Phase Culling**
  - **Depende de**: `PR-19`, `PR-25`
  - **Escopo**: portar `voxel_hiz.odin` e a porção Hi-Z de `render_graph_passes_culling.odin` (`bin/hiz.spv`, pirâmide Hi-Z, oclusão em duas fases).
  - **Validação**: `0 VUIDs` com sync validation e redução de draw work confirmada em telemetria.

- [x] **PR-27 — Portar `voxel_light.rs`, `voxel_entity_light.rs` e passes de luz**
  - **Depende de**: `PR-19`, `PR-25`
  - **Escopo**: portar `voxel_light.odin`, `voxel_entity_light.odin` e `render_graph_passes_light.odin` (`bin/light.spv`, `bin/entity_light.spv`, Light Grid 3D, ReSTIR DI, Aura).
  - **Validação**: emissores (`tocha`/`cristal`) e iluminação direta funcionando com `0 VUIDs`.

- [x] **PR-28 — Portar `voxel_rt.rs` e passes de RT/GI software**
  - **Depende de**: `PR-27`
  - **Escopo**: portar `voxel_rt.odin` e `render_graph_passes_rt.odin` (`bin/rt.spv` multi-entry, G-buffer MRT, acumulação, denoiser à-trous, invalidações).
  - **Validação**: pipeline RT/GI ativo no Frame Graph com `0 VUIDs`.

- [x] **PR-29 — Portar `telemetry.rs` e `ui_hud.rs` completo**
  - **Depende de**: `PR-14`, `PR-28`
  - **Escopo**: portar `telemetry.odin` (queries GPU, VMA budgets, export CSV em `bin/debug/<version>/telemetry/`) e `ui_hud.odin` (HUD das 6 estatísticas em `egui`, toggle F1, captura de input).
  - **Validação**: CSV de telemetria gerado com mesmas colunas e HUD funcional sem vazamentos.

- [x] **PR-30 — Gate Fase 5 (Pipeline Completo)**
  - **Depende de**: `PR-26`, `PR-28`, `PR-29`
  - **Escopo**: rodar `vox.exe` com todos os passes ativos e validar replays completos.
  - **Validação**: `41/41` testes unitários (`default` + `--features tracy`), replays `smoke --full-teardown` (`frames=318`, `peak_coarse=46264`, `untracked_frees ram=0 vram=0 vram_blocks=0`), `s2_crystal_telemetry` (JSON snapshot válido), `s3_structure_edits` (`applied=8 rejected=0`, `VS-20 CONSTRUÇÃO place/remove`) e `s4_lod_teleport` (`peak_coarse=55737`, `VS-27: coarse`) todos com `0 VUIDs` e `0 SYNC-HAZARDS`.

---

## Fase 6 — Multiblocos e Estruturas (VS-34) + Paridade E2E

- [x] **PR-31 — Portar `voxel_multiblock.rs` e `structure_tree.rs`**
  - **Depende de**: `PR-23`, `PR-25`, `PR-27`
  - **Escopo**: portar `voxel_multiblock.odin` e `structure_tree.odin` (`MultiblockRegistry`, Stamp Buffer unificado Full + Coarse, Pub/Sub integrado em `gameplay_update`, `pending_chunk_mutations`).
  - **Validação**: estruturas procedurais (`core:procedural_tree`) e estáticas gerando, ativando, stampando em Full (`stamp_chunk_voxels`) e Coarse (`lod_stamp_cells`), e respondendo a edições.

- [x] **PR-32 — Portar `multiblock_test.odin` para `cargo test`**
  - **Depende de**: `PR-31`
  - **Escopo**: portar todos os 6 testes de `src/engine/multiblock_test.odin` para `crates/vox-engine/src/voxel_multiblock.rs`.
  - **Validação**: `cargo test --workspace` e `cargo test --workspace --features tracy` **47/47 verdes** (25 `vox-engine`, 12 `vox-framegraph`, 5 `vox-tracy`, 2 `vox-ui`, 3 `vox-vpack`).

- [x] **PR-33 — Gate Fase 6 (Paridade E2E Completa)**
  - **Depende de**: `PR-32`, `PR-30`
  - **Escopo**: executar a suíte E2E contra o binário Rust `bin/vox.exe` e `bin/vox_tracy.exe`.
  - **Validação**: `python -u tests/e2e_vs34/run_e2e.py --tier 4` **6/6 PASS** (`T4_S1`..`T4_S6`, incluindo `T4_S2` TelemetrySnapshot, `T4_S3` estrutura+edições, `T4_S4` LOD teleport, `T4_S5` mod custom `.vpack` v2 e `T4_S6` `vox_tracy.exe --full-teardown` com `0 VUIDs`, `0 SYNC-HAZARDS` e `untracked_frees ram=0 vram=0 vram_blocks=0`).

---

## Fase 7 — Benchmark A/B, Corte Final e Limpeza

- [x] **PR-34 — Benchmark A/B no Tracy (Odin vs Rust)**
  - **Depende de**: `PR-33`
  - **Escopo**: executar `powershell -ExecutionPolicy Bypass -File .agents/skills/vox-performance-analysis/scripts/run_perf_capture.ps1 -OutputName migration_rust_final -BuildProfile release` e comparar com `migration_odin_baseline.tracy` via `extract_tracy_data.py`. Corrigido cache de `PlotName` em `vox-tracy` e ordenação de `emit_tracy_ram_free` antes de `System.realloc` (evitando corrida ABA multithread).
  - **Validação**: `migration_rust_final.tracy` (4966 frames, `VK_LAYER_KHRONOS_validation` ativa): **p95 = 8.599 ms (-13.6% vs Odin 9.951 ms)**, **p99 = 10.531 ms (-20.3% vs 13.213 ms)**, **p99.9 = 15.513 ms (-51.3% vs 31.867 ms)**, **max = 20.741 ms (-50.4% vs 41.818 ms)**, **CV = 27.3% (vs 50.4%)**, **0.00% frames >33.33 ms**, `0 VUIDs`, `0 SYNC-HAZARDS` e `untracked_frees ram=0 vram=0 vram_blocks=0` com `--full-teardown`.

- [x] **PR-35 — Atualizar hook `pre-commit` e documentação integrada**
  - **Depende de**: `PR-34`
  - **Escopo**: atualizar `tools/git-hooks/pre-commit` (incremento de versão em `Cargo.toml` + `cargo doc --workspace --no-deps`), `docs/arquitetura.md`, `docs/manual-tecnico.md`, remover fallback `src/version.odin` de `tests/e2e_vs34/common.py` e `run_perf_capture.ps1`, adaptar `tests/e2e_vs34/tier{1,2,3}_*.py` ao runtime Rust (preservando `tools/vpack`, `tools/vox_mod`, `tools/vox_pack`) e remover dependências não usadas nos manifests Cargo.
  - **Validação**: 0 warnings em `cargo test --workspace` (`default` e `--features tracy`) e documentação sincronizada com a arquitetura Rust/Vulkan 1.4.

- [x] **PR-36 — Limpeza final do código legado Odin da engine**
  - **Depende de**: `PR-35`
  - **Escopo**: remover `src/engine/`, `src/framegraph/`, `src/ui/`, `src/*.odin`, `vendor/` e binários temporários (`bin/vox_rs.exe`, `bin/vox_odin_backup.exe`), preservando `src/assets/shaders/` e `tools/`.
  - **Validação**: pós-limpeza com **48/48 testes unitários Rust** (`default` + `--features tracy`, 0 warnings), **8/8 testes Odin** em `tools/vpack`, `bin/vox.exe` e `bin/vox_tracy.exe` compilados e validados (`0 VUIDs`, `untracked_frees = 0`), e suíte E2E com **Tier 1 (36/36)**, **Tier 3 (6/6)**, **Tier 4 (6/6)** e **Tier 2 (32/33; única falha pré-existente no utilitário Odin `vox-pack` `T2_FA3_06`)**.
