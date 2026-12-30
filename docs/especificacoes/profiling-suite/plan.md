# profiling-suite — Plano

## 1. Objetivo

Evoluir a suíte de profiling do Vox Engine para uma arquitetura em camadas reproduzível (Camada 0 nativa `--bench`, Camada 1 Tracy com gate de regressão, Camada 2 CPU/Sync com `gungraun` no CI Linux + `nsys`/`samply`, e Camada 3 GPU com `VK_EXT_debug_utils` + Nsight Graphics CLI), capaz de responder objetivamente qual shader está subutilizando a GPU e qual etapa/subsistema consome mais VRAM (persistente e transiente).

## 2. Escopo

- Endurecimento do pipeline Tracy (`run_perf_capture.py/.ps1`, `extract_tracy_data.py`, `compare_perf.py`, correção de `BLK-90` `-nan(ind)` e leitura de `crates/vox-app/VERSION`, default `release` sem `--validation` em benchmark, coleta de telemetria de GPU via `nvidia-smi`).
- Aprimoramentos em `crates/vox-tracy` (`#[track_caller]` em `zone_span`/`begin_span`, `vox_tracy::message`, feature opcional `tracy-sampling` com `sampling` + `system-tracing` + `callstack-inlines`).
- Replay determinístico e Camada 0 (`EventType::Marker`, `EventType::WaitStreamingIdle`, modo CLI `--bench` com `--bench-warmup-frames`, `--bench-frames`, `--fixed-dt` e `--bench-out <json>`).
- Atribuição de VRAM por etapa/subsistema (`VramCategory` em `vox-tracy` + `GpuBuffer`/`GpuImage` + `vox-ui`, `vk_mem::Allocator::set_allocation_name`, preenchimento de `vma_detailed_map` em `telemetry.rs`, e `TransientMemoryReport` com high-water mark por passe em `vox-framegraph`).
- `VK_EXT_debug_utils` (`ash::ext::debug_utils::Device` em `GpuContext`, labels automáticos nos hooks `on_pass_begin`/`on_pass_end` em `voxapp.rs`, nomes de buffers/imagens/pipelines) e wrappers CLI `vox gpu-capture` (`ngfx-capture.exe`) e `vox sys-capture` (`nsys.exe`).
- Microbenchmarks determinísticos CPU (`gungraun`) para `vox-framegraph` e `vox-vpack` integrados no job Linux (`ubuntu-24.04`) do `.github/workflows/ci.yml`.
- Atualização da documentação (`vox-tracy-zones.md`, `vox-performance-analysis/SKILL.md`, `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md`).

### Não escopo

- Runner self-hosted de GitHub Actions com GPU dedicada (infraestrutura externa ao repositório).
- Implementação completa de coleta de contadores via `VK_KHR_performance_query` em `gpu_perf_counters.rs` (coberto com maior precisão pela Camada 3 via Nsight Graphics).
- Suporte a RenderDoc com Ray Tracing ativo (limitação do próprio RenderDoc; uso de RenderDoc permanece opcional apenas com RT desativado).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `Cargo.toml`, `crates/vox-tracy/Cargo.toml`, `crates/vox-tracy/src/lib.rs`, `crates/vox-tracy/src/gpu.rs`, `crates/vox-tracy/src/memory.rs`
  - `crates/vox-framegraph/src/types.rs`, `crates/vox-framegraph/src/transient_pool.rs`, `crates/vox-framegraph/benches/`
  - `crates/vox-vpack/benches/`
  - `crates/vox-engine/src/vulkan/context.rs`, `crates/vox-engine/src/vulkan/buffer.rs`, `crates/vox-engine/src/events.rs`, `crates/vox-engine/src/cli.rs`, `crates/vox-engine/src/telemetry.rs`, `crates/vox-engine/src/performance_recorder.rs`, `crates/vox-engine/src/debug/` (rota de memória da API de debug)
  - `crates/vox-ui/src/backend.rs` (mantendo desacoplamento total de `vox-engine` — Regra 13)
  - `crates/vox-app/Cargo.toml`, `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/events.rs`
  - `tools/vox_cli/commands.py`, `tools/vox_cli/engine.py`, `tools/vox_cli/tests/test_vox_cli.py`, `tools/sim/events_check.py`
  - `.agents/skills/vox-performance-analysis/scripts/run_perf_capture.py`, `run_perf_capture.ps1`, `extract_tracy_data.py`, `compare_perf.py` (novo), `resources/benchmark_replay.jsonl`, `references/vox-tracy-zones.md`, `SKILL.md`
  - `.github/workflows/ci.yml`
- **Estruturas, componentes e interfaces**:
  - `vox_tracy::VramCategory` (`#[repr(u8)]`): `ChunksFull`, `ChunksCoarseLod`, `Lighting`, `RayTracing`, `Fluids`, `Subvoxels`, `Textures`, `Atmosphere`, `FrameGraphTransient`, `Ui`, `Staging`, `Other`.
  - `vox_tracy::vram_alloc_categorized(pointer: usize, size: usize, category: VramCategory)`, `vox_tracy::message(text: &str)` e `MemorySummary::vram_by_category: [(VramCategory, PoolSnapshot); COUNT]`.
  - `vox_framegraph::TransientMemoryReport`: `total_logical_bytes`, `total_allocated_bytes`, `aliased_saved_bytes`, `peak_pass_index`, `peak_pass_name`, `peak_live_bytes`, `resources: Vec<TransientResourceEntry>`.
  - `GpuContext`: `debug_utils_device: Option<ash::ext::debug_utils::Device>`, `cmd_begin_debug_label`, `cmd_end_debug_label`, `set_object_name`.
  - `EventType::Marker` e `EventType::WaitStreamingIdle`; `CliOptions` com `bench_enabled`, `bench_warmup_frames`, `bench_frames`, `fixed_dt`, `bench_output_path`.
  - Schema JSON canônico de `metrics.json` / `bench_summary.json`: versão da engine, perfil de build, snapshot `nvidia-smi`, frame pacing global e por fase, top CPU/GPU, breakdown de VRAM persistente + transiente e `untracked_frees`.
- **Invariantes e limites**:
  - Respeitar as regras do `AGENTS.md`: Regra 0 (zero comentários exceto `// SAFETY:` e máscaras de bit), Regra 9 (organização), Regra 10 (visibilidade mínima), Regra 11 (nomes sem abreviação), Regra 12 (ownership do mundo na `voxel_worker`), Regra 13 (`vox-ui` nunca depende de `vox-engine`), Regra 14 (`untracked_frees == 0` em `RAM`, `VRAM` e `VRAM_Blocks` — cada alocação categorizada mantém correspondência 1:1 no `vram_free`), Regra 17 (não rodar builds/testes locais sem pedido explícito).
  - `VK_EXT_debug_utils` deve degradar graciosamente para no-op quando a extensão não estiver disponível.
  - Nenhuma alocação no hot path por frame para labels de debug (usar `CStr` / nomes estáticos ou buffer scratch reutilizável).
  - Em GPU de notebook (RTX 3050 Laptop), toda captura deve registrar clocks/temperatura/energia via `nvidia-smi` para detectar *thermal throttling* antes de declarar regressão.

## 4. Fases

- **Fase 1 — Endurecimento da Camada 1: Tracy, `vox perf` e Comparador de Regressão (`PRF-01`..`PRF-04`)**: corrigir leitura de versão e `BLK-90` (`-nan(ind)`), ajustar defaults de benchmark (`release` sem `--validation`), capturar telemetria `nvidia-smi`, adicionar `metrics.json` + `compare_perf.py`, aprimorar `vox-tracy` (`#[track_caller]`, `message`, feature `tracy-sampling`) e atualizar documentação da skill.
- **Fase 2 — Camada 0 Nativa e Replay Determinístico (`PRF-05`..`PRF-06`)**: adicionar eventos `Marker` e `WaitStreamingIdle` no replay e implementar o modo CLI `--bench` com `bench_summary.json` sem overhead de Tracy.
- **Fase 3 — Atribuição de VRAM por Etapa e Frame Graph (`PRF-07`..`PRF-09`)**: introduzir `VramCategory` em `vox-tracy`, propagar categorias e nomes VMA em `buffer.rs`, `vox-ui` e `telemetry.rs` (preenchendo `vma_detailed_map`), e expor `TransientMemoryReport` em `vox-framegraph`.
- **Fase 4 — Camada 3: `VK_EXT_debug_utils`, Nsight Graphics e Nsight Systems (`PRF-10`..`PRF-12`)**: ativar labels de passe e nomes de objetos Vulkan em `GpuContext`, `voxapp.rs` e `vox-framegraph`, criar wrappers CLI `vox gpu-capture` (`ngfx-capture.exe`) e `vox sys-capture` (`nsys.exe`) e documentar diagnóstico de shaders (SOL %, occupancy, warp stalls, `ngfx-mcp`).
- **Fase 5 — Camada 2: Microbenchmarks `gungraun` no CI Linux e Consolidação de Docs (`PRF-13`..`PRF-14`)**: integrar microbenchmarks determinísticos CPU (`vox-framegraph` e `vox-vpack`) no job `ubuntu-24.04` do CI, consolidar documentação e encerrar `BLK-90`.

## 5. Critérios de Aceite

1. Pipeline do GitHub Actions (Windows e Linux, incluindo `cargo clippy`, `cargo test --workspace`, `test_vox_cli.py` e job `gungraun` no Linux) verde com 0 warnings.
2. `events_check.py` validando o `benchmark_replay.jsonl` atualizado com `Marker` e `WaitStreamingIdle`, e testes unitários cobrindo `VramCategory`, `TransientMemoryReport`, `CliOptions` (`--bench`), `compare_perf.py` e `extract_tracy_data.py` (`-nan(ind)`).
3. Quando validado localmente sob solicitação do usuário: `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`), `untracked_frees = 0` (`--full-teardown`), captura Nsight Graphics exibindo passes nomeados e métricas de shader (SOL % / SM occupancy / warp stalls), e `metrics.json`/`bench_summary.json` exibindo breakdown completo de VRAM persistente e transiente.
4. Documentação consolidada e skills sincronizadas via `python tools/agent_sync/sync_skills.py`.
