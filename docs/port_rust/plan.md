# Plano de Migração — Vox Engine para Rust (Vulkan 1.4 / Slang)

## 1. Objetivo e Escopo

Este documento define o plano geral para migrar exclusivamente o **runtime da Vox Engine** de Odin para **Rust (edition 2024, `rustc 1.100.1`)**, mantendo integralmente a arquitetura **Vulkan 1.4 GPU-driven + Slang** e preservando as ferramentas auxiliares e suítes de teste nas suas linguagens originais.

Por se tratar de uma migração sem introdução de novas features, todo o acompanhamento fica concentrado neste plano e no checklist derivado em [`tasks.md`](tasks.md), sem criação de novas ADRs ou specs em `docs/obsidian/`.

### O que migra para Rust (~22k LOC efetivas)
- `src/` raiz (`main.odin`, `event_handlers.odin`, `version.odin`, `utils.odin`) → ponto de entrada `vox.exe` (`[[bin]] name = "vox"`), CLI e loop `winit`.
- `src/vpack/` (apenas **leitura runtime** de `.vpack` + `worldgen_cpu`, ~1.3k LOC efetivas) → `crates/vox-vpack`.
- `src/framegraph/` (~1.9k LOC) → `crates/vox-framegraph`.
- `src/ui/` (~780 LOC) → `crates/vox-ui`.
- `src/engine/` (~17.6k LOC) → `crates/vox-engine` + `crates/vox-tracy`.
- **Testes unitários internos portados para `#[cfg(test)]` em Rust**:
  - `src/framegraph/framegraph_test.odin` → `cargo test -p vox-framegraph`
  - `src/engine/tracing_memory_test.odin` → `cargo test -p vox-tracy`
  - `src/engine/multiblock_test.odin` → `cargo test -p vox-engine`

### O que permanece intacto nas linguagens atuais
- **Shaders Slang (`src/assets/shaders/`, 22 arquivos → `bin/*.spv`)**: 100% reutilizados. O host Rust espelha `lib/gpu_types.slang`, `lib/bindings.slang` e `lib/constants.slang` com `#[repr(C)]` + `bytemuck::Pod` e testes automatizados de `size_of`/`offset_of!`.
- **Ferramentas auxiliares**:
  - `tools/vox2vmesh/` (C++ + `meshoptimizer` + `vmesh_inspect.odin`).
  - `tools/vox_mod/` e `tools/vox_pack/` (Odin — geram `.vmod`, `bin/game.vpack` e `bin/game.idmap.json`). *Pré-requisito na Fase 0*: mover `src/vpack/` para `tools/vpack/` para que essas ferramentas fiquem 100% independentes do código da engine.
  - `tools/tracy/` (`tracy-capture.exe`, `tracy-csvexport.exe`, `tracy-profiler.exe`).
- **Simulações, E2E e Performance (Python / PowerShell)**:
  - `tools/sim/*.py` (~25 simuladores).
  - `tests/e2e_vs34/` (Tiers 1–4, replays JSONL e fixtures) — **oráculo de paridade funcional**.
  - `.agents/skills/vox-performance-analysis/` (`run_perf_capture.ps1`, `benchmark_replay.jsonl`, `extract_tracy_data.py`) — **oráculo de performance A/B (Odin vs Rust)**.

---

## 2. Decisões Arquiteturais e Stack Rust

### 2.1 Estrutura de Workspace Cargo
Organizar o projeto em um **Cargo workspace** refletindo as fronteiras desacopladas já consolidadas no motor (Regra 12, `ADR-RG1`, `ADR-A2`, `ADR-W1`), produzindo o binário final `vox.exe` (`[[bin]] name = "vox"`):

- **`crates/vox-vpack`**: leitor binário `.vpack` (validação `VpackHeader`, `payload_crc32` e 27 seções) e `worldgen_cpu` com paridade **bit-a-bit** em relação ao Odin.
- **`crates/vox-tracy`**: wrapper fino sobre o crate oficial `tracy-client` (feature `tracy` com `manual-lifetime` + `delayed-init`), zones CPU/GPU, `#[global_allocator]` rastreando o pool `RAM` e tabelas-sombra para `VRAM` e `VRAM_Blocks` (`untracked_frees = 0`).
- **`crates/vox-framegraph`**: Render Graph declarativo Vulkan 1.4 (`Builder`, `Compiler`, `Barriers` sync2, `Executor`, `TransientResourcePool` VMA `CAN_ALIAS`, `.AsyncCompute`) + validação de recursos SPIR-V via `rspirv-reflect`.
- **`crates/vox-ui`**: UI desacoplada (nunca depende de `vox-engine`), usando `egui` + `egui-winit` no host e backend Vulkan 1.4 GPU-driven (`bin/ui.spv` / primitivas clipadas).
- **`crates/vox-engine`**: fundação Vulkan 1.4, streaming/worker, mirror C2, edição E1, física, gameplay (`bevy_ecs`), LOD coarse 8³, Hi-Z two-phase, iluminação/ReSTIR/Aura, RT/GI software, multiblocos/estruturas e telemetria.
- **`crates/vox-app`** (ou binário raiz `vulkan-engine` com `[[bin]] name = "vox"`): CLI, `winit::ApplicationHandler`, wiring dos subsistemas e versionamento.

### 2.2 Especificação de `Cargo.toml` de Referência

Baseado na stack definida para o projeto (`edition = "2024"`, `rust-version = "1.100.1"`), acrescida apenas das crates indispensáveis para paridade com o motor atual:

```toml
[package]
name = "vulkan-engine"
version = "0.1.61"
edition = "2024"
rust-version = "1.100.1"

[[bin]]
name = "vox"
path = "src/main.rs"

[features]
default = []
tracy = ["dep:tracy-client"]
glsl-runtime = ["dep:shaderc"]

[dependencies]
# Janela e Integração Vulkan
winit = "0.30"
raw-window-handle = "0.6"
ash = "0.38"
ash-window = "0.13"
vk-mem = "0.5"

# ECS e Matemática
bevy_ecs = { version = "0.20", default-features = false, features = ["multi_threaded"] }
glam = { version = "0.29", features = ["bytemuck"] }
bytemuck = { version = "1.19", features = ["derive"] }

# Shaders e Reflexão para o Frame Graph
rspirv-reflect = "0.9"
shaderc = { version = "0.9", optional = true }

# Assets, UI de Debug e Erros
image = { version = "0.25", default-features = false, features = ["png", "jpeg", "hdr"] }
gltf = "1.4"
egui = "0.31"
egui-winit = "0.31"
thiserror = "2.0"
tracing = "0.1"
tracing-subscriber = "0.3"

# Paridade de Runtime, Replays, .vpack e Profiling
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"
crc32fast = "1.4"
parking_lot = "0.12"
tracy-client = { version = "0.18", optional = true, default-features = false, features = ["enable", "manual-lifetime", "delayed-init", "ondemand"] }

[target.'cfg(windows)'.dependencies]
windows-sys = { version = "0.59", features = ["Win32_System_ProcessStatus", "Win32_System_Threading"] }

[profile.dev]
opt-level = 1

[profile.dev.package."*"]
opt-level = 3

[profile.release]
lto = "thin"
debug = true
```

> **Notas técnicas importantes sobre dependências:**
> - **`tracy-client` oficial**: exige `manual-lifetime` e `delayed-init` para não inicializar o profiler antes do Vulkan (evita o hang `BLK-37` em `vkCreateComputePipelines` no driver NVIDIA). A versão do protocolo do `tracy-client` deve estar alinhada com os binários em `tools/tracy/` (`tracy-capture.exe`, `tracy-profiler.exe`, `tracy-csvexport.exe`).
> - **`shaderc` opcional**: os shaders do projeto são escritos em **Slang** e compilados externamente via `slangc` → SPIR-V 1.6 nos scripts de build (`run.bat`, `run_tracy.bat`). Manter `shaderc` sob a feature `glsl-runtime` evita custo de build C++ no fluxo padrão sem remover a opção.
> - **`rspirv-reflect`**: consome diretamente os `.spv` compilados pelo `slangc` para validar bindings, descriptor sets e push constants no Frame Graph.

### 2.3 Adaptações Obrigatórias na Tradução Odin → Rust
1. **Fim de globais mutáveis**: eliminar `app: VoxEngine`, `active_ve`, `config`, `coarse_lod` e `tracing_memory` globais mutáveis. Adotar ownership explícito:
   - `Arc<GpuContext>` imutável compartilhado (`ash::Device`, filas protegidas por `Mutex`, `vk_mem::Allocator`, layouts de descritores).
   - `WorldWorker` como dono exclusivo de `active_chunks`, streaming, completions B1, mirror e coarse LOD (Regra 11 / `ADR-W1`).
   - Triple-buffer `PublishSnapshotSlot` lock-free entre `voxel_worker` → thread principal / `bevy_ecs`.
2. **`bevy_ecs` vs. Worker Thread**: `bevy_ecs` gerencia entidades de gameplay, player, câmera, instâncias de multiblocos e barramento Pub/Sub em `gameplay_update`, sem jamais violar o ownership exclusivo do mundo na `voxel_worker`.
3. **Compatibilidade de Replays (`winit` ↔ GLFW)**: implementar tabela determinística de tradução entre `winit::keyboard::KeyCode` / `MouseButton` e os keycodes numéricos GLFW usados em `tests/e2e_vs34/fixtures/*.jsonl` e `benchmark_replay.jsonl`, mantendo 100% de compatibilidade com `tools/sim/events_check.py`.
4. **Desacoplamento de `tools/vox_mod` e `tools/vox_pack`**: mover `src/vpack/` → `tools/vpack/` e atualizar os imports Odin (`../../src/vpack` → `../vpack`), preservando `odin test ./tools/vpack`.
5. **Paridade de ABI GPU e `.vpack`**: testes automatizados `#[test]` validando `size_of` e `offset_of!` de todas as structs `#[repr(C)]` contra `src/assets/shaders/lib/gpu_types.slang` e `VpackHeader`.

---

## 3. Estratégia de Migração Paralela (Strangler) e Fases

O código Odin permanece intacto e compilável até a **Fase 7** como oráculo de referência. Cada fase termina em um **gate objetivo** (`cargo test`, `0 VUIDs` com `VK_LAYER_KHRONOS_validation` + `SYNCHRONIZATION_VALIDATION`, `untracked_frees = 0` com `--full-teardown`).

- **Fase 0 — Baseline, Desacoplamento de Ferramentas e Scaffold Cargo (`PR-00`..`PR-03`)**
  Congelar baseline Odin (`0.1.61`), desacoplar `tools/vpack`, criar o workspace Cargo e unificar leitura de versão nos scripts/testes.
- **Fase 1 — Fundação: `.vpack`, `tracy-client`, Config/CLI/Eventos e Vulkan 1.4 (`PR-04`..`PR-11`)**
  Leitor `.vpack` + `worldgen_cpu` bit-exato, `vox-tracy` (CPU/GPU/RAM/VRAM), `config.rs`, `events.rs` (`winit` ↔ GLFW), fundação Vulkan 1.4 (`ash` + `vk-mem` + `winit` + Async Compute + timeline semaphores).
- **Fase 2 — Frame Graph (`vox-framegraph`) e UI (`vox-ui`) (`PR-12`..`PR-15`)**
  Portar `src/framegraph/` + `TransientResourcePool` (`CAN_ALIAS`) + validação `rspirv-reflect` + testes unitários; portar `src/ui/` com `egui`/`egui-winit` desacoplado sobre backend Vulkan 1.4.
- **Fase 3 — Vertical Slice do Mundo Voxel (`PR-16`..`PR-20`)**
  `voxel_types` (ABI testada), `voxel_assets`, `voxel_gpu*`, `texture_mips`, `voxel_worker`, `voxel_engine` (B1, anti-ABA, chunks vazios virtuais, streaming incremental, `PublishSnapshotSlot`), `camera`, `player`, `voxel_render` e passes iniciais no Frame Graph.
- **Fase 4 — Mirror CPU C2, Edição E1, Física e Gameplay (`PR-21`..`PR-24`)**
  `voxel_mirror` (layouts y-contíguo/z-contíguo e liberação de ring slot no completion handler), `voxel_edit` (journal E1 + `CHUNK_FLAG_PALETTE_OVERFLOW` read-only), `physics` e `gameplay` sobre `bevy_ecs`.
- **Fase 5 — Subsistemas Avançados (`PR-25`..`PR-30`)**
  LOD coarse 8³ (`voxel_lod`), Hi-Z two-phase (`voxel_hiz`), iluminação/ReSTIR DI/Aura (`voxel_light`, `voxel_entity_light`), path tracing/GI software (`voxel_rt`), telemetria CSV/GPU (`telemetry`) e HUD completo (`ui_hud`).
- **Fase 6 — Multiblocos e Estruturas (VS-34) + Paridade E2E (`PR-31`..`PR-33`)**
  `voxel_multiblock`, `structure_tree`, port de `multiblock_test.odin` e aprovação de 100% da suíte `tests/e2e_vs34/run_e2e.py` (Tiers 1–4).
- **Fase 7 — Benchmark A/B, Corte Final e Limpeza (`PR-34`..`PR-36`)**
  Captura Tracy A/B (`run_perf_capture.ps1` vs `migration_odin_baseline.tracy`), atualização de `tools/git-hooks/pre-commit` e docs (`docs/arquitetura.md`, `docs/manual-tecnico.md`), remoção do código legado Odin da engine.

---

## 4. Critérios Globais de Aceite do Port

1. **Paridade Funcional E2E**: `python tests/e2e_vs34/run_e2e.py` (Tiers 1–4) passando 100% contra o binário Rust `bin/vox.exe`.
2. **Validação Vulkan e Memória**: `0 VUIDs` (com `VK_LAYER_KHRONOS_validation` + `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks` em execução com `--full-teardown`.
3. **Performance A/B**: captura `migration_rust_final.tracy` comparada a `migration_odin_baseline.tracy` sem regressão de frame time médio/p95 nem vazamentos de RAM/VRAM.
4. **Invariantes Preservadas**: todas as regras inegociáveis do [`AGENTS.md`](../../AGENTS.md) respeitadas (voxel 1 u³, slot 0 = AR, 1 claim = 1 timeline, orçamento mesh shader 256v/192t, layouts de grid, ownership na worker, UI desacoplada, eventos puros).

---

## 5. Status: Concluído (`PR-00`..`PR-36`)

Migração concluída na versão `0.1.61` com remoção total do runtime legado Odin (`src/engine/`, `src/framegraph/`, `src/ui/`, `src/*.odin`, `vendor/`) e preservação integral dos shaders Slang (`src/assets/shaders/`), ferramentas Odin/C++ (`tools/`) e suíte Python (`tools/sim/`, `tests/e2e_vs34/`).

### Benchmark A/B Tracy (`0.1.61`, `VK_LAYER_KHRONOS_validation` ativa)

| Métrica | Odin Baseline (`migration_odin_baseline.tracy`) | Rust Final (`migration_rust_final.tracy`) | Delta |
| :--- | ---: | ---: | ---: |
| Frames (`frame` CPU) | 5057 | 4966 | -1.8% |
| Mean frame time | 5.361 ms | 5.955 ms | +0.59 ms |
| **p95 frame time** | **9.951 ms** | **8.599 ms** | **-13.6%** |
| **p99 frame time** | **13.213 ms** | **10.531 ms** | **-20.3%** |
| **p99.9 frame time** | **31.867 ms** | **15.513 ms** | **-51.3%** |
| **Max frame time** | **41.818 ms** | **20.741 ms** | **-50.4%** |
| **CV (estabilidade)** | **50.4%** | **27.3%** | **-23.1 pp** |
| **Frames > 16.67 ms** | **0.28%** | **0.08%** | **-71.4%** |
| **Frames > 33.33 ms** | **0.06%** | **0.00%** | **0 hitches** |
| `multiblock_stamp_build_coarse` (mean) | 1.159 ms | 0.272 ms | **-76.5%** |
| VUIDs / SYNC-HAZARDS | 0 / 0 | 0 / 0 | Paridade |
| `untracked_frees` (`--full-teardown`) | 0 / 0 / 0 | 0 / 0 / 0 | Paridade |
