# profiling-suite — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/profiling-suite`
- **Atualizado em**: 2026-12-30 12:00
- **Próximo passo**: acompanhar CI do GitHub Actions na branch `antigravity/profiling-suite` (Windows, Linux e `bench-linux`) e validar no próximo ciclo o breakdown completo de `VRAM/Stage/*` e boot sem recriações redundantes de swapchain
- **Bloqueios e achados**: análise local completa executada em `0.1.246` (`RTX 3050 Laptop GPU`, `1600x900`, `release`): Tracy `128.8 FPS` mediana (`7.765 ms`, `0.00% > 33.33 ms`, `4033` frames), `--bench` sem Tracy `359.6 FPS` GPU mediana (`2.781 ms`, CPU `1.511 ms`), `0 VUIDs` (com `SYNCHRONIZATION_VALIDATION`), `untracked_frees` zerado (`ram=0 vram=0 vram_blocks=0`), economia de `41.05 MiB` (`36.4%`) por aliasing no Frame Graph (pico em `wf_clear_counters`: `38.45 MiB`). Melhorias pós-análise aplicadas: `#[track_caller]` nos wrappers públicos de `GpuBuffer`/`GpuImage` + classificação completa em `infer_vram_category`, filtro de `WindowEvent::Resized` redundante no boot, amostragem ativa em `run_perf_capture.py` (elimina falso-positivo de thermal throttling pós-exit) e agrupamento `--args=` em `vox gpu-capture`. `mods/core/ecs/core.wasm` permanece intacto e fora dos commits.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit e `// SAFETY:`, visibilidade mínima, organização de módulo, paridade Tracy e não executar build/testes locais sem pedido explícito).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Endurecimento da Camada 1: Tracy, `vox perf` e Comparador de Regressão

- [ ] **PRF-01 — Corrigir leitura de versão, defaults e telemetria GPU em `run_perf_capture`**
  - **Depende de**: —
  - **Escopo**: `.agents/skills/vox-performance-analysis/scripts/run_perf_capture.py` e `run_perf_capture.ps1`: ler a versão de `crates/vox-app/VERSION` em vez de `crates/vox-app/Cargo.toml`; definir default de benchmark como `release` sem `--validation` (mantendo flag explícita para ativar validation layers); coletar snapshot de `nvidia-smi` (nome da GPU, driver, clocks SM/mem, temperatura, power draw) em arquivo JSON junto à captura quando disponível, com fallback seguro.
  - **Validação**: checagem sintática Python (`python -m py_compile`) e validação do schema de metadados da captura; CI verde após push. Validação de captura local (`vox perf`) apenas quando solicitada pelo usuário.

- [ ] **PRF-02 — Exportar `metrics.json`, corrigir `BLK-90` (`-nan(ind)`) e criar `compare_perf.py`**
  - **Depende de**: `PRF-01`
  - **Escopo**: `.agents/skills/vox-performance-analysis/scripts/extract_tracy_data.py` e novo `compare_perf.py`: tratar `-nan(ind)` / `nan` / `inf` exportados pelo `tracy-csvexport.exe` no Windows como `0.0` (corrigindo `BLK-90`); emitir `metrics.json` seguindo o schema canônico (versão, build profile, snapshot `nvidia-smi`, frame pacing global e por fase, top CPU/GPU, plots e `untracked_frees`); implementar `compare_perf.py` comparando baseline vs atual com limiares configuráveis, alerta de throttling térmico e código de saída não zero em regressão.
  - **Validação**: testes Python unitários cobrindo parsing de `-nan(ind)`, geração de `metrics.json` e detecção de regressão/alerta térmico em `compare_perf.py`.

- [ ] **PRF-03 — Adicionar `#[track_caller]`, `vox_tracy::message` e feature `tracy-sampling`**
  - **Depende de**: —
  - **Escopo**: `Cargo.toml`, `crates/vox-tracy/Cargo.toml`, `crates/vox-tracy/src/lib.rs`, `crates/vox-tracy/src/gpu.rs` e `crates/vox-app/Cargo.toml`: aplicar `#[track_caller]` (`std::panic::Location::caller()`) em `zone_span` e `TracyGpuContext::begin_span` para registrar arquivo/linha reais do chamador; expor `vox_tracy::message(&str)`; adicionar feature opcional `tracy-sampling` habilitando `sampling`, `system-tracing` e `callstack-inlines` no `tracy-client` sem impactar builds padrão.
  - **Validação**: CI do GitHub Actions (Windows e Linux) verde com `cargo clippy --workspace --all-targets` e `cargo test --workspace` (incluindo checagem com `--features tracy` / `tracy-sampling`).

- [ ] **PRF-04 — Atualizar `vox-tracy-zones.md` e `vox-performance-analysis/SKILL.md`**
  - **Depende de**: `PRF-01`, `PRF-02`, `PRF-03`
  - **Escopo**: `.agents/skills/vox-performance-analysis/references/vox-tracy-zones.md` e `.agents/skills/vox-performance-analysis/SKILL.md`: atualizar referências da engine Rust, documentar defaults `release` sem `--validation`, `metrics.json`, `compare_perf.py`, snapshot `nvidia-smi` e uso opcional da feature `tracy-sampling`.
  - **Validação**: revisão de consistência com os scripts e flags reais e sincronização via `python tools/agent_sync/sync_skills.py`.

---

## Fase 2 — Camada 0 Nativa e Replay Determinístico

- [ ] **PRF-05 — Adicionar eventos `Marker` e `WaitStreamingIdle` ao replay e `events_check.py`**
  - **Depende de**: `PRF-02`
  - **Escopo**: `crates/vox-engine/src/events.rs`, `crates/vox-app/src/voxapp/events.rs`, `tools/sim/events_check.py`, `.agents/skills/vox-performance-analysis/resources/benchmark_replay.jsonl` e `extract_tracy_data.py`: introduzir `EventType::Marker` (emite `vox_tracy::message` e delimita fases reais no modo `--bench`) e `EventType::WaitStreamingIdle` (sincroniza antes de medir fases dependentes de streaming na `voxel_worker`, respeitando ownership da Regra 12); atualizar validador e `benchmark_replay.jsonl` preservando compatibilidade com replays antigos.
  - **Validação**: `python tools/sim/events_check.py .agents/skills/vox-performance-analysis/resources/benchmark_replay.jsonl` retornando `OK`, além de testes unitários de parsing/execução em `events.rs` no CI.

- [ ] **PRF-06 — Implementar modo `--bench` e exportação `bench_summary.json` sem overhead de Tracy**
  - **Depende de**: `PRF-05`
  - **Escopo**: `crates/vox-engine/src/cli.rs`, `crates/vox-engine/src/performance_recorder.rs`, `crates/vox-engine/src/telemetry.rs`, `crates/vox-app/src/voxapp.rs` e `crates/vox-app/src/voxapp/events.rs`: adicionar flags CLI `--bench`, `--bench-warmup-frames`, `--bench-frames`, `--fixed-dt` e `--bench-out <json>`; permitir uso do `PerformanceRecorder` no modo `--bench` com `--replay`; emitir `bench_summary.json` no schema canônico (P50/P95/P99 de CPU/GPU frame, tempos por passe via `vkCmdWriteTimestamp2`, marcadores de fase, pico de RAM/VRAM e `untracked_frees`).
  - **Validação**: testes unitários em `cli.rs` e `performance_recorder.rs` verdes no CI (Windows e Linux). Validação local `vox.exe --bench` apenas quando solicitada pelo usuário.

---

## Fase 3 — Atribuição de VRAM por Etapa e Frame Graph

- [ ] **PRF-07 — Implementar `VramCategory` e agregação por etapa em `crates/vox-tracy`**
  - **Depende de**: `PRF-03`
  - **Escopo**: `crates/vox-tracy/src/memory.rs` e `crates/vox-tracy/src/lib.rs`: criar enum `VramCategory` (`#[repr(u8)]`) com `ChunksFull`, `ChunksCoarseLod`, `Lighting`, `RayTracing`, `Fluids`, `Subvoxels`, `Textures`, `Atmosphere`, `FrameGraphTransient`, `Ui`, `Staging` e `Other`; adicionar `vram_alloc_categorized(pointer, size, category)` mantendo correspondência 1:1 com `vram_free` (`untracked_frees == 0`) e expor `vram_by_category` em `MemorySummary`.
  - **Validação**: testes unitários em `crates/vox-tracy` cobrindo alloc/realloc/free por categoria, migração/soma exata e `untracked_frees == 0` no CI.

- [ ] **PRF-08 — Propagar `VramCategory`, nomes VMA e mapa detalhado em `buffer.rs`, `vox-ui` e `telemetry.rs`**
  - **Depende de**: `PRF-07`
  - **Escopo**: `crates/vox-engine/src/vulkan/buffer.rs`, subsistemas alocados (`subvoxel_pool.rs`, `voxel_biome_map.rs`, `voxel_clouds.rs`, `voxel_entity_light.rs` e demais criadores de `GpuBuffer`/`GpuImage`), `crates/vox-ui/src/backend.rs` (sem depender de `vox-engine` — Regra 13), `crates/vox-engine/src/telemetry.rs` e rota de memória em `crates/vox-engine/src/debug/`: taguear alocações persistentes com `VramCategory` + nome, chamar `vk_mem::Allocator::set_allocation_name`, emitir plots `VRAM/Stage/<categoria>` no Tracy e preencher `vma_detailed_map` no snapshot JSON de telemetria e no `bench_summary.json`.
  - **Validação**: CI (Windows e Linux) verde com 0 warnings (`clippy` + testes de formatação JSON de `telemetry.rs`). Validação local de `untracked_frees == 0` (`--full-teardown`) apenas quando solicitada pelo usuário.

- [ ] **PRF-09 — Expor `TransientMemoryReport` (lifetimes e pico por passe) em `crates/vox-framegraph`**
  - **Depende de**: `PRF-07`
  - **Escopo**: `crates/vox-framegraph/src/types.rs`, `crates/vox-framegraph/src/transient_pool.rs`, `crates/vox-framegraph/src/lib.rs` e `crates/vox-engine/src/telemetry.rs`: implementar `TransientMemoryReport` (`total_logical_bytes`, `total_allocated_bytes`, `aliased_saved_bytes`, `peak_pass_index`, `peak_pass_name`, `peak_live_bytes`, `resources: Vec<TransientResourceEntry>`) calculado a partir do plano de aliasing/lifetimes já existente, integrando o breakdown ao `telemetry_*_snapshot.json` e ao `bench_summary.json`.
  - **Validação**: testes unitários em `vox-framegraph` validando cálculo de aliasing, economia de VRAM e detecção exata do passe de pico (*high-water mark*) no CI.

---

## Fase 4 — Camada 3: `VK_EXT_debug_utils`, Nsight Graphics e Nsight Systems

- [ ] **PRF-10 — Ativar `VK_EXT_debug_utils` (labels por passe e nomes de objetos) em `GpuContext`, `voxapp.rs` e `vox-framegraph`**
  - **Depende de**: `PRF-08`, `PRF-09`
  - **Escopo**: `crates/vox-engine/src/vulkan/context.rs`, `crates/vox-engine/src/vulkan/buffer.rs`, `crates/vox-framegraph/src/transient_pool.rs` e `crates/vox-app/src/voxapp.rs`: armazenar `debug_utils_device: Option<ash::ext::debug_utils::Device>` em `GpuContext` com helpers `cmd_begin_debug_label`, `cmd_end_debug_label` e `set_object_name` (degradação limpa para no-op quando indisponível, sem alocações por frame); envolver passes nos hooks `on_pass_begin`/`on_pass_end` em `voxapp.rs` e nomear buffers/imagens persistentes e transientes.
  - **Validação**: CI (Windows e Linux) verde; checagem estática garantindo ausência de unwrap quando `debug_utils_device` é `None`. Validação com `--validation` (`0 VUIDs`) e captura Nsight Graphics apenas quando solicitada pelo usuário.

- [ ] **PRF-11 — Criar comandos `vox gpu-capture` (`ngfx-capture`) e `vox sys-capture` (`nsys`) em `tools/vox_cli`**
  - **Depende de**: `PRF-10`
  - **Escopo**: `tools/vox_cli/commands.py` e `tools/vox_cli/engine.py`: adicionar subcomandos `vox gpu-capture` (localizando `ngfx-capture.exe` em `PATH` ou `C:\Program Files\NVIDIA Corporation\Nsight Graphics*`, com suporte a `--shader-debug`, `--replay`, `--config` e diretório `bin/debug/<VERSION>/nsight/`) e `vox sys-capture` (localizando `nsys.exe` para timeline CPU↔GPU/WDDM), com mensagens claras quando a ferramenta não estiver instalada.
  - **Validação**: `python tools/vox_cli/tests/test_vox_cli.py` cobrindo parsing de argumentos, descoberta de binários e erro amigável quando ausentes.

- [ ] **PRF-12 — Documentar diagnóstico de shaders (SOL %, occupancy, warp stalls, `ngfx-mcp`) e testar CLI**
  - **Depende de**: `PRF-11`
  - **Escopo**: `.agents/skills/vox-performance-analysis/SKILL.md` e `tools/vox_cli/tests/test_vox_cli.py`: documentar o fluxo em 4 camadas (Camada 0 `--bench`, Camada 1 Tracy, Camada 2 `nsys`/`samply`/`gungraun`, Camada 3 `ngfx-capture` + `ngfx-mcp.exe` com `--shader-debug` para analisar SOL %, SM occupancy e *warp stalls* por linha Slang) e a limitação do RenderDoc com Ray Tracing ativo.
  - **Validação**: testes em `test_vox_cli.py` passando e revisão de consistência com `AGENTS.md` e sincronização de skills.

---

## Fase 5 — Camada 2: Microbenchmarks `gungraun` no CI Linux e Consolidação de Docs

- [ ] **PRF-13 — Adicionar microbenchmarks `gungraun` (`vox-framegraph` e `vox-vpack`) no CI Linux**
  - **Depende de**: `PRF-09`
  - **Escopo**: `crates/vox-framegraph/Cargo.toml`, `crates/vox-framegraph/benches/`, `crates/vox-vpack/Cargo.toml`, `crates/vox-vpack/benches/` e `.github/workflows/ci.yml`: configurar `gungraun` (sucessor do `iai-callgrind`) com benchmarks determinísticos de CPU pura (compilação/aliasing de Frame Graph e leitura/validação de `.vpack`) e adicionar job no runner `ubuntu-24.04` com `valgrind` + `gungraun-runner` publicando relatório no summary do workflow.
  - **Validação**: job Linux do GitHub Actions compilando e executando os benchmarks `gungraun` com 0 warnings e variância estável.

- [ ] **PRF-14 — Consolidar documentação da engine, encerrar `BLK-90` no backlog e sincronizar skills**
  - **Depende de**: `PRF-04`, `PRF-06`, `PRF-12`, `PRF-13`
  - **Escopo**: `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md` (encerrar `BLK-90` e referenciar novas pendências se houver), `docs/arquitetura.md`, `docs/manual-tecnico.md` e espelhamento de skills via `python tools/agent_sync/sync_skills.py`.
  - **Validação**: `python tools/agent_sync/sync_skills.py` executado sem erros, revisão dos links e CI verde na branch `antigravity/profiling-suite`.
