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

---

## Fase 8 — Arquitetura ECS Core, Input e Gameplay (`bevy_ecs`)

- [x] **PR-37 — Estruturar `EcsWorld` com Schedules, Tempo Fixo e Componentes Base**
  - **Depende de**: `PR-36`
  - **Escopo**: evoluir `crates/vox-engine/src/ecs.rs` com `fixed_schedule` (`FIXED_DT = 1/60 s`, acumulador com `frame_dt.min(0.25)`, máx. 5 passos/frame) e `update_schedule`, componentes `Transform`, `PreviousTransform`, `Velocity`, `CameraRig`, `PlayerTag`, `MainCamera`, recursos `InputState` (`HashSet<i32>`), `FixedTimeAccumulator`, `Messages<MouseDelta>` e manutenção explícita `.update()` das filas `Messages<T>` ao final de cada frame.
  - **Validação**: testes unitários em `vox-engine` cobrindo acumulador de passo fixo, interpolação `render_alpha` e rotação de `Messages<T>` sem vazamento.

- [x] **PR-38 — Ponte `EventBus` → ECS (`InputState`, `Messages<MouseDelta>` e `Observers`)**
  - **Depende de**: `PR-37`
  - **Escopo**: implementar `ingest_event_bus_into_ecs` mantendo `winit` como produtor puro no `EventBus` (Regra 15 / VS-07): sincronizar `pressed_keys` → `InputState`, `MouseMove` → `Messages<MouseDelta>`, e disparar `Observers` (`On<JumpAction>`, `On<PlaceBlockAction>`, `On<RemoveBlockAction>`, `On<TeleportAction>`, `On<LookAtAction>`) respeitando o bloqueio da UI (`F1`) e preservando 100% de compatibilidade com `--record` e `--replay`.
  - **Validação**: testes unitários validando ingestão de teclado/mouse/replay e disparo de `Observers` com e sem captura de UI.

- [x] **PR-39 — Migrar `Player`, `Camera` e `GameplayManager` para Sistemas ECS**
  - **Depende de**: `PR-38`
  - **Escopo**: substituir os métodos hardcoded em `player.rs`, `gameplay.rs`, `event_handlers.rs` e `crates/vox-app/src/main.rs` por sistemas ECS (`camera_look_system`, `player_input_system`, `gameplay_target_system`, `gameplay_action_observers`, `render_extract_interpolated_camera`), mantendo o solver de física atual temporariamente para transição segura.
  - **Validação**: `VoxApp` em `main.rs` reduzido a shell fina (`winit` + `EventBus` + `EcsWorld` + Frame Graph), `cargo test --workspace` verde.

- [x] **PR-40 — Gate Fase 8 (Paridade ECS sem Regressão)**
  - **Depende de**: `PR-39`
  - **Escopo**: validar a refatoração ECS completa antes da entrada do `rapier3d`.
  - **Validação**: `cargo test --workspace` e `--features tracy` 100% verdes, `python -u tests/e2e_vs34/run_e2e.py --tier 4` 6/6 PASS, `0 VUIDs` e `untracked_frees = 0`.

---

## Fase 9 — Fundação `rapier3d` e Colisores Voxel por Chunk

- [x] **PR-41 — Integrar `rapier3d`, `physics_math.rs` e Recurso `PhysicsWorld`**
  - **Depende de**: `PR-40`
  - **Escopo**: adicionar `rapier3d` ao workspace (`Cargo.toml` e `crates/vox-engine/Cargo.toml`), criar módulo interno de conversão `physics_math.rs` (`glam` ↔ `rapier3d`, sem vazar tipos externos para componentes ECS) e encapsular `RigidBodySet`, `ColliderSet`, `PhysicsPipeline`, `IslandManager`, `BroadPhase`, `NarrowPhase`, `ImpulseJointSet`, `MultibodyJointSet`, `CCDSolver` e `ChannelEventCollector` no recurso `PhysicsWorld`.
  - **Validação**: `cargo check --workspace` (`default` e `--features tracy`) sem warnings e teste unitário de criação/destruição limpa de `PhysicsWorld`.

- [x] **PR-42 — Pipeline de 4 Etapas no `fixed_schedule` e Cleanup Reativo**
  - **Depende de**: `PR-41`
  - **Escopo**: implementar no `fixed_schedule`: (1) `spawn_physics_bodies` (`Added<RigidBodyDesc>`, gravando `entity.to_bits()` em `collider.user_data` e anexando `PhysicsHandle`), (2) `sync_ecs_to_physics` (`Changed<Transform>` → `RigidBodySet`), (3) `step_physics_world` (`PhysicsPipeline::step` + drenagem de `ChannelEventCollector` → `Messages<GameCollisionEvent>`), (4) `sync_physics_to_ecs` (atualizando `PreviousTransform` e `Transform` com `bypass_change_detection()`) + `Observer` de `On<Remove, PhysicsHandle>` para desalocar corpos/colisores ao sofrer `despawn`.
  - **Validação**: testes unitários validando `bypass_change_detection()` (sem loop de re-sincronização), lookup $O(1)$ de colisões e desalocação zero-leak no `despawn`.

- [x] **PR-43 — Extração Bitwise de *Surface Voxels* e `VoxelColliderCache`**
  - **Depende de**: `PR-42`
  - **Escopo**: implementar extração de *surface voxels* a partir de `MirrorChunkPage.solid` (layout y-contíguo, bordas `0`/`31` conservadoras) e recurso `VoxelColliderCache` (`ChunkCoordinate → (last_edit_seq, ColliderHandle)`) construindo colisores nativos via `ColliderBuilder::voxels(Vector::new(1.0, 1.0, 1.0), &coords)`, sincronizando chunks modificados por `edit_seq`, removendo colisores no unload do mirror e aplicando orçamento de rebuild por frame (2–4 chunks/frame priorizados por distância).
  - **Validação**: testes unitários validando extração bitwise, rebuild apenas de dirty chunks, remoção no unload e ausência de *ghost collisions* em emendas entre blocos.

- [x] **PR-44 — Guarda de Mundo Desconhecido (`FrozenInUnknownChunk`)**
  - **Depende de**: `PR-43`
  - **Escopo**: impedir que qualquer corpo cinemático ou dinâmico caia no vazio quando sua AABB intersecta um chunk sem `MirrorPageState::Materialized` ou sem colisor pronto no `VoxelColliderCache`, marcando `FrozenInUnknownChunk` e disparando requisição de página para a `voxel_worker` (invariante VS-19).
  - **Validação**: teste unitário confirmando congelamento imediato em chunk desconhecido e retomada automática assim que o chunk é materializado e o colisor construído.

- [x] **PR-45 — Gate Fase 9 (Rapier3D + Voxel Colliders Integrados)**
  - **Depende de**: `PR-44`
  - **Escopo**: validar compilação, testes unitários e execução headless com `PhysicsWorld` e `VoxelColliderCache` ativos.
  - **Validação**: `cargo test --workspace` (`default` + `--features tracy`) 100% verde e smoke `--full-teardown` com `0 VUIDs` e `untracked_frees = 0`.

---

## Fase 10 — Player `KinematicCharacterController` e Colisões Híbridas

- [x] **PR-46 — Migrar Movimentação do Jogador para `KinematicCharacterController`**
  - **Depende de**: `PR-45`
  - **Escopo**: substituir o solver manual do player pelo `KinematicCharacterController` (`PLAYER_SIZE = [0.6, 2.0, 0.6]`, `PLAYER_EYE_HEIGHT = 2.0`, `autostep` `max_height = 1.05` / `min_width = 0.25`, `snap_to_ground = 0.5` desabilitado no tick de pulo, `offset = 0.01`, wall sliding, gravidade `-24.0 u/s²`, pulo de `1.5` voxels preservando log `VS-20 PULO apice` e guarda `FrozenInUnknownChunk`).
  - **Validação**: teste unitário de subida automática de degrau de 1 voxel, deslizamento em parede e ápice de pulo de `1.5` voxels.

- [x] **PR-47 — Eventos `GameCollisionEvent` e Convivência Híbrida com Raycast DDA**
  - **Depende de**: `PR-46`
  - **Escopo**: consumir `Messages<GameCollisionEvent>` no `update_schedule` e validar convivência híbrida com o raycast 3D DDA tri-state sobre o `MirrorManager` para mira, colocação e remoção de blocos (`hittable` vs `blocking`, plantas/tochas, retorno `Unknown`).
  - **Validação**: testes unitários e replays de construção/remoção e teleporte passando sem regressão.

- [x] **PR-48 — Gate Fase 10 (Paridade E2E Completa com Rapier3D)**
  - **Depende de**: `PR-47`
  - **Escopo**: executar a suíte E2E completa contra os binários Rust com `bevy_ecs` + `rapier3d`.
  - **Validação**: `python -u tests/e2e_vs34/run_e2e.py --tier 4` 6/6 PASS (incluindo `T4_S3` edições, `T4_S4` teleporte e `T4_S6` `--full-teardown` com `0 VUIDs`, `0 SYNC-HAZARDS` e `untracked_frees = 0`).

---

## Fase 11 — Remoção do Solver Legado, Benchmark A/B Tracy e Documentação

- [x] **PR-49 — Remover Solver Manual Legado e Thread Antiga de Física**
  - **Depende de**: `PR-48`
  - **Escopo**: remover o solver manual AABB e a thread dedicada antiga em `crates/vox-engine/src/physics.rs`, preservando `BlockPhysicsTables` e o raycast 3D DDA tri-state.
  - **Validação**: `cargo test --workspace` (`default` + `--features tracy`) 59/59 verde com 0 warnings; `physics.rs` reduzido a `BlockPhysicsTables` + `physics_aabb_voxels` + `physics_raycast_with_mirror`.

- [x] **PR-50 — Instrumentação Tracy Completa de ECS e Rapier3D**
  - **Depende de**: `PR-49`
  - **Escopo**: adicionar zones (`ecs_ingest_events`, `ecs_fixed_step`, `rapier_sync_chunks`, `rapier_step`, `ecs_update`, `ecs_extract_render`) e plots (`rapier_chunk_colliders`, `rapier_rebuild_us`, `rapier_bodies`) via `vox-tracy`, garantindo paridade de memória (Regra 14).
  - **Validação**: `T4_S6 --full-teardown` PASS com `0 VUIDs` e `untracked_frees ram=0 vram=0 vram_blocks=0`.

- [x] **PR-51 — Benchmark A/B no Tracy (`ecs_rapier3d_final` vs `migration_rust_final`)**
  - **Depende de**: `PR-50`
  - **Escopo**: rodar `run_perf_capture.ps1 -OutputName ecs_rapier3d_final -BuildProfile release -KillExisting` e extrair métricas via `extract_tracy_data.py`.
  - **Validação**: `ecs_rapier3d_final.tracy` capturado (4406 frames em 29.92 s, **160.4 FPS mediano**, `mean = 6.675 ms`, `median = 6.235 ms`, `p95 = 10.081 ms`, `p99 = 17.415 ms`, `max = 35.383 ms`; `walk_sprint` e `block_edits` com **0.00% > 16.67 ms**; `distant_teleport` com **0.00% > 33.33 ms**; `rapier_sync_chunks` = 0.049 ms médio / `rapier_rebuild_us` mediana 14 µs com 76 chunk colliders; `ecs_fixed_step` = 0.102 ms; `rapier_step` = 0.022 ms; 24/24 edições aplicadas sem rejeições).

- [x] **PR-52 — Atualizar Documentação Integrada e Encerrar Ciclo**
  - **Depende de**: `PR-51`
  - **Escopo**: atualizar `docs/arquitetura.md`, `docs/manual-tecnico.md`, `docs/port_rust/plan.md` e `docs/port_rust/tasks.md` com a arquitetura final `bevy_ecs` + `rapier3d` e tabela de benchmark A/B verificada.
  - **Validação**: documentação sincronizada e `python -u tests/e2e_vs34/run_e2e.py` verde.
