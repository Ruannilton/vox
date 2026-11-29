---
id: VS-28
titulo: Mapeamento completo de memória RAM e VRAM no Tracy Profiler
tipo: especificacao
status_spec: aprovada
status_implementacao: concluida
status_validacao: em-validacao
depende_de: [VS-15, VS-16]
bloqueada_por: []
requisitos: [REQ-MEM-01, REQ-MEM-02, REQ-MEM-03, REQ-MEM-04, REQ-MEM-05]
ultima_atualizacao: 2026-11-29
---

# VS-28 — Mapeamento completo de memória RAM e VRAM no Tracy Profiler

## Objetivo

Instrumentar de forma completa e consistente a memória **RAM** (heap Odin via `context.allocator` e contadores de processo do sistema operacional) e a memória **VRAM** (alocações lógicas VMA com tamanho alinhado real e blocos físicos `vk.DeviceMemory`, além de uso/orçamento do heap `DEVICE_LOCAL`) na janela `Memory`, nos plots hierárquicos e nos call stacks do Tracy Profiler, eliminando as falhas de pareamento, ponteiros nulos, duplicações e lacunas de cobertura das tentativas anteriores.

## Rastreabilidade

- Backlog: cobre e prepara o fechamento de [[backlog|BLK-34]] (*Memory profiling Tracy*).
- Predecessoras: [[VS-15-tracy-profiler|VS-15]] (integração Tracy com `TRACY_MANUAL_LIFETIME` + `TRACY_DELAYED_INIT`, `TracingStartup`/`TracingShutdown`) e [[VS-16-instrumentacao-detalhada|VS-16]] (call stacks e instrumentação detalhada).
- Referências de código: `vendor/tracy/bindings.odin`, `vendor/tracy/wrapper.odin`, `tools/build_tracy_client.bat`, `src/engine/tracing.odin`, `src/engine/tracing_memory.odin`, `src/engine/tracing_memory_test.odin`, `src/engine/engine_vukan.odin`, `src/engine/gpu_buffer.odin`, `src/engine/voxel_gpu.odin`, `src/engine/voxel_rt.odin`, `src/engine/voxel_assets.odin`, `src/engine/voxel_mirror.odin`, `src/ui/ui.odin`, `src/ui/backend.odin`, `src/engine/ui_hud.odin`, `src/main.odin`.
- Requisitos vinculados:
  - **REQ-MEM-01 — Rastreamento integral do heap RAM Odin (pool padrão)**: `tracing_memory_init(backing_allocator)` envolve `context.allocator` na inicialização da aplicação (`src/main.odin`), interceptando `.Alloc`, `.Alloc_Non_Zeroed`, `.Free`, `.Resize` e `.Resize_Non_Zeroed`, emitindo `tracy.Alloc`/`tracy.Free` no pool padrão (sem nome) e mantendo a tabela-sombra `ram_pool` em `TracingMemoryRegistry`. Liberações sem entrada prévia são suprimidas e contabilizadas em `untracked_frees` sem emitir `Free` órfão ao Tracy.
  - **REQ-MEM-02 — Rastreamento completo de VRAM em dois pools nomeados**:
    - Pool `"VRAM"` (`TRACY_POOL_VRAM`): todas as alocações lógicas VMA da engine (`gpu_buffer.odin`, `voxel_gpu.odin`, `voxel_rt.odin`, depth buffer em `engine_vukan.odin`) e do pacote desacoplado `src/ui/backend.odin` (via callbacks opcionais em `ui.Setup` conectados por `src/engine/ui_hud.odin`), emitidas com `tracing_vram_alloc` / `tracing_vram_free` (`tracy.AllocN` / `tracy.FreeN`) **sempre após** a criação bem-sucedida do recurso VMA e usando o tamanho alinhado real (`vma.AllocationInfo.size`).
    - Pool `"VRAM_Blocks"` (`TRACY_POOL_VRAM_BLOCKS`): blocos físicos `vk.DeviceMemory` alocados e liberados pela VMA, capturados automaticamente pelos callbacks nativos `vma.DeviceMemoryCallbacks` fornecidos por `tracing_vma_device_memory_callbacks_ptr()` em `create_vma_allocator` (`src/engine/engine_vukan.odin`).
  - **REQ-MEM-03 — Tabelas-sombra thread-safe e ciclo de vida com `TRACY_DELAYED_INIT`**: cada um dos três pools (`ram_pool`, `vram_pool`, `vram_block_pool` do tipo `MemoryShadowPool`) mantém `map[rawptr]c.size_t`, `live_bytes`, `live_count` e `untracked_frees` protegidos por `sync.Mutex`. Alocações ocorridas antes de `TracingStartup()` são armazenadas apenas nas tabelas-sombra e descarregadas no Tracy via `flush_shadow_pool` dentro de `tracing_memory_on_startup()`, antes de ativar `profiler_ready = true`. Em `tracing_memory_on_shutdown()` e `tracing_memory_destroy()`, `profiler_ready` é desabilitado e os totais de `untracked_frees` são registrados no log. Nenhuma re-emissão baseada em `TracingIsConnected()` é realizada.
  - **REQ-MEM-04 — Plots hierárquicos `.Memory` e `.Number`**: configuração explícita via `PlotConfig` (`configure_memory_plots`) e atualização por frame em `tracing_memory_plot_frame()` (somente com `TracingIsConnected()` verdadeiro):
    - `.Memory`: `RAM/odin_heap`, `RAM/process_working_set`, `RAM/process_private`, `VRAM/vma_allocations`, `VRAM/vma_blocks`, `VRAM/device_local_used`, `VRAM/device_local_budget`.
    - `.Number`: `RAM/odin_alloc_count`, `VRAM/vma_allocation_count`, `VRAM/vma_block_count`.
    - Os contadores do processo (`RAM/process_working_set` e `RAM/process_private`) são amostrados no Windows via `GetProcessMemoryInfo` (`PROCESS_MEMORY_COUNTERS_EX`) a cada `TRACY_PROCESS_MEMORY_INTERVAL_MS` (`250.0` ms), e os de heap Vulkan (`VRAM/device_local_used` e `VRAM/device_local_budget`) usam `vma.GetHeapBudgets` no lugar da chamada custosa `vma.CalculateStatistics`.
  - **REQ-MEM-05 — Flags configuráveis e call stacks condicionais**: `TRACY_MEMORY_ENABLE` (padrão `TRACY_ENABLE`) permite compilar com Tracy ligado e profiling de memória desligado (`-define:TRACY_MEMORY_ENABLE=false`); `TRACY_MEMORY_CALLSTACK` (padrão `tracy.TRACY_CALLSTACK` quando `TRACY_ENABLE` é `true`, senão `0`) controla a captura de call stacks nos eventos de memória. Em `vendor/tracy/wrapper.odin`, `Alloc`, `Free`, `AllocN` e `FreeN` selecionam a variante com callstack somente quando `depth > 0`.

## Diagnóstico — Causas raiz das tentativas anteriores

1. **Mismatch de pool entre alocação e liberação**: `tracing_memory_alloc` emitia `tracy.AllocN(ptr, size, name)` em pools nomeados (`"vram/..."`, `"ram/..."`), mas `tracing_memory_free` emitia `tracy.Free(ptr)` no pool padrão sem nome, quebrando o pareamento no servidor Tracy e gerando erros/avisos de free órfão.
2. **Ponteiro `nil` em `rt_image_create`**: em `src/engine/voxel_rt.odin`, `tracing_memory_alloc(rawptr(image.allocation), ...)` era chamado antes de `vma.CreateImage`, registrando ponteiro `nil` incompatível com o ponteiro liberado em `rt_image_destroy`.
3. **Re-emissão duplicada via `tracing_memory_sync_connection` / gate por `IsConnected()`**: sem `TRACY_ON_DEMAND` no client C++, o Tracy já bufferiza eventos desde `StartupProfiler()`. Gating por `IsConnected()` aliado ao replay em `tracing_memory_sync_connection` re-emitia alocações vivas e produzia entradas duplicadas ou inconsistentes.
4. **Alocações pré-`TracingStartup()` descartadas sem flush**: recursos criados antes de `TracingStartup()` (configuração, assets, estruturas Vulkan/VMA iniciais) retornavam `traced = false` por `!ProfilerStarted()`, ficando invisíveis no perfil ou produzindo inconsistências no teardown.
5. **Ausência de tabelas-sombra thread-safe e cobertura parcial**: faltavam tabelas-sombra sincronizadas por mutex para múltiplas threads (`main`, `voxel_worker`, `physics`), cobertura genérica do heap Odin (`context.allocator`), rastreamento de blocos físicos `vk.DeviceMemory` via VMA, rastreamento das alocações da UI (`src/ui/backend.odin`) e uso do tamanho alinhado real (`vma.AllocationInfo.size`).

## Escopo

- `tools/build_tracy_client.bat`, `vendor/tracy/bindings.odin` e `vendor/tracy/wrapper.odin` (preservação de `allocator.odin` e despacho condicional `depth > 0` em `Alloc`/`Free`/`AllocN`/`FreeN`).
- `src/engine/tracing_memory.odin`, `src/engine/tracing.odin` e `src/engine/tracing_memory_test.odin` (núcleo `TracingMemoryRegistry` com 3 `MemoryShadowPool`, callbacks VMA, plots `RAM/*` e `VRAM/*`, lifecycle e suíte unitária).
- Integração na engine e UI: `src/main.odin`, `src/engine/engine_vukan.odin`, `src/engine/gpu_buffer.odin`, `src/engine/voxel_gpu.odin`, `src/engine/voxel_rt.odin`, `src/engine/voxel_assets.odin`, `src/engine/voxel_mirror.odin`, `src/ui/ui.odin`, `src/ui/backend.odin` e `src/engine/ui_hud.odin`.
- Documentação e skill de análise: spec, tasks, tracking (`status.md`, `dependencias.md`, `backlog.md`) e `.agents/skills/vox-performance-analysis/references/vox-tracy-zones.md`.

## Não escopo

- Alterar o comportamento de `TRACY_ON_DEMAND` ou remover `TRACY_MANUAL_LIFETIME` / `TRACY_DELAYED_INIT` (BLK-37).
- Instrumentar `context.temp_allocator` por arena (o `temp_allocator` já é resetado por frame com `free_all`).
- Alterar ou remover a telemetria CSV de VMA existente em `src/engine/telemetry.odin` (VS-05).
- Acoplar `src/ui/` diretamente a `engine` ou `vendor/tracy` (preserva-se a fronteira da ADR-UI1 via callbacks em `ui.Setup`).

## Dependências

- [[VS-15-tracy-profiler|VS-15]] concluída (lifecycle manual pós-init Vulkan via `TracingStartup`/`TracingShutdown`).
- [[VS-16-instrumentacao-detalhada|VS-16]] concluída (suporte a `TRACY_CALLSTACK` e infraestrutura de plots/locks).
- Nenhuma ADR pendente bloqueia esta spec (`bloqueada_por: []`).

## Interfaces e recursos

| Contrato / Símbolo | Papel | Origem / Proprietário |
| --- | --- | --- |
| `tracing_memory_init(backing_allocator)` | Instala `tracing_allocator_proc` sobre `context.allocator` quando `TRACY_ENABLE && TRACY_MEMORY_ENABLE` | `src/engine/tracing_memory.odin` |
| `tracing_memory_destroy()` | Libera tabelas-sombra e loga `untracked_frees` de `ram`, `vram`, `vram_blocks` | `src/engine/tracing_memory.odin` |
| `tracing_memory_on_startup()` / `tracing_memory_on_shutdown()` | Faz flush das alocações pré-startup para o Tracy, configura plots e controla `profiler_ready` | `src/engine/tracing_memory.odin` |
| `tracing_vram_alloc` / `tracing_vram_free` | Registra e libera alocações lógicas VMA no pool `"VRAM"` (`TRACY_POOL_VRAM`) | `src/engine/tracing_memory.odin` |
| `tracing_vma_device_memory_callbacks_ptr()` | Fornece `vma.DeviceMemoryCallbacks` para o pool `"VRAM_Blocks"` (`TRACY_POOL_VRAM_BLOCKS`) | `src/engine/tracing_memory.odin` |
| `tracing_memory_plot_frame()` | Emite os plots `RAM/*` e `VRAM/*` quando `TracingIsConnected()` é verdadeiro | `src/engine/tracing_memory.odin` |
| `ui.Setup` (callbacks VRAM opcionais) | Notifica alocações/liberações de `backend.elements`, `atlas_image` e staging sem acoplar `src/ui/` | `src/ui/ui.odin` + `src/ui/backend.odin` |

### Pools e plots registrados

| Pool / Plot | Tipo Tracy | Fonte dos dados |
| --- | --- | --- |
| Pool padrão (`nil`) | Memory pool | `tracing_allocator_proc` (`context.allocator` + `ram_pool`) |
| `"VRAM"` (`TRACY_POOL_VRAM`) | Memory pool nomeado | `tracing_vram_alloc` / `tracing_vram_free` com `vma.AllocationInfo.size` |
| `"VRAM_Blocks"` (`TRACY_POOL_VRAM_BLOCKS`) | Memory pool nomeado | `vma.DeviceMemoryCallbacks` sobre `vk.DeviceMemory` |
| `RAM/odin_heap`, `RAM/odin_alloc_count` | Plot `.Memory` / `.Number` | `ram_pool.live_bytes` / `ram_pool.live_count` |
| `RAM/process_working_set`, `RAM/process_private` | Plot `.Memory` | `windows.GetProcessMemoryInfo` (a cada 250 ms) |
| `VRAM/vma_allocations`, `VRAM/vma_allocation_count` | Plot `.Memory` / `.Number` | `vram_pool.live_bytes` / `vram_pool.live_count` |
| `VRAM/vma_blocks`, `VRAM/vma_block_count` | Plot `.Memory` / `.Number` | `vram_block_pool.live_bytes` / `vram_block_pool.live_count` |
| `VRAM/device_local_used`, `VRAM/device_local_budget` | Plot `.Memory` | `vma.GetHeapBudgets` no heap `DEVICE_LOCAL` |

## Cenários

### Cenário de sucesso — captura completa RAM + VRAM

- **Dado** build Tracy com `TRACY_ENABLE=true` e `TRACY_MEMORY_ENABLE=true` (padrão) conectado ao `tracy-capture.exe` ou GUI Tracy.
- **Quando** a aplicação executa inicialização (incluindo alocações pré-`TracingStartup`), replay completo de streaming/edições/UI e encerramento (fast-exit ou `--full-teardown`).
- **Então** todas as alocações pré-startup aparecem após o flush em `tracing_memory_on_startup()`, todos os pools (`RAM` padrão, `"VRAM"`, `"VRAM_Blocks"`) mantêm pareamento exato (`untracked_frees == 0`), todos os 10 plots `RAM/*` e `VRAM/*` são preenchidos e não há falhas de instrumentação nem VUIDs Vulkan.

### Falhas e concorrência

- **Alocações/liberações concorrentes**: múltiplas threads (`main`, `voxel_worker`, `physics`) alocam e liberam simultaneamente sob `sync.Mutex` por pool; `.Resize` que falha preserva a entrada original na tabela-sombra.
- **Free sem registro prévio**: liberações de ponteiros não rastreados (ex.: alocações externas ao wrapper) não emitem `tracy.Free`/`FreeN` e incrementam `untracked_frees` para diagnóstico em log.
- **Build sem memória ou sem Tracy**: com `-define:TRACY_MEMORY_ENABLE=false` ou build default (`run.bat`), `tracing_memory_init` retorna `backing_allocator` sem overhead e `tracing_vma_device_memory_callbacks_ptr()` retorna `nil`.

## Critérios de aceitação

| ID | Critério verificável | Validação planejada | Evidência |
| --- | --- | --- | --- |
| VS-28-AC-01 | Builds default (`run.bat`), Tracy (`TRACY_ENABLE=true`) e Tracy sem memória (`TRACY_MEMORY_ENABLE=false`) compilam limpos; testes unitários de tabela-sombra passam | Compilação nos 3 perfis + `odin test` em `src/engine` com e sem `TRACY_ENABLE`/`TRACY_MEMORY_ENABLE` | Verificado (2026-11-29): `odin build ./src -out:./bin/vox.exe` (exit 0), `odin build ./src -out:./bin/vox_tracy.exe -define:TRACY_ENABLE=true -define:TRACY_CALLSTACK=10` (exit 0) e `odin check ./src -no-entry-point -define:TRACY_ENABLE=true -define:TRACY_MEMORY_ENABLE=false` (exit 0); `odin test ./src/engine` 4/4 passando em 3 perfis: default (`732.3µs`), `TRACY_ENABLE=true` com `-extra-linker-flags:"msvcrt.lib ucrt.lib vcruntime.lib"` (`5.2435ms`), e `TRACY_ENABLE=true -define:TRACY_MEMORY_ENABLE=false` (`220.1µs`). |
| VS-28-AC-02 | Captura headless (`run_perf_capture.ps1`) + captura `--full-teardown` sem nenhuma falha de instrumentação no Tracy, `untracked_frees=0` em todos os pools e zero VUIDs Vulkan | `run_perf_capture.ps1` + execução com `--full-teardown` + inspeção de `log.txt` e export | Verificado (2026-11-29): `run_perf_capture.ps1 -OutputName VS-28_tracy_memory_ram_vram -KillExisting` exit 0 (`bin/debug/0.1.45/tracy/VS-28_tracy_memory_ram_vram.tracy`, `7,099,780` B, `2080` frames, `89,488` zones, `31.24 s`), `log.txt` com `Tracy IsConnected()=true`, `untracked_frees ram=0 vram=0 vram_blocks=0`, `fast-exit: teardown Vulkan pulado`, 0 VUIDs e 0 erros Tracy; captura `--full-teardown` (`VS-28_full_teardown.tracy`, `4951.07 KB`, `136` frames, `6,881` zones) igualmente limpa com teardown completo VMA/Vulkan e `untracked_frees ram=0 vram=0 vram_blocks=0`. |
| VS-28-AC-03 | Plots `RAM/*` e `VRAM/*` preenchidos no export e comparação de frame pacing vs captura anterior dentro de overhead aceitável | `extract_tracy_data.py` sobre o `.tracy` gerado + comparação com baseline anterior | Verificado (2026-11-29): `extract_tracy_data.py` em `VS-28_tracy_memory_ram_vram.tracy` confirmou os 3 pools (`Frame` max `46,022,676` B, `VRAM` max `7,352,893,504` B, `VRAM_Blocks` max `7,441,621,232` B) e todos os 10 plots (`2078` amostras): `RAM/odin_heap` (`24.41–45.48` MB), `RAM/odin_alloc_count` (`557–585`), `RAM/process_working_set` (`4.83–4.93` GB), `RAM/process_private` (`7.86–7.93` GB), `VRAM/vma_allocations` (`7,352,877,120` B / `56` allocs), `VRAM/vma_blocks` (`7,441,621,232` B / `15` blocos), `VRAM/device_local_used` (`7,385,731,648` B) e `VRAM/device_local_budget` (`2,978,340,044` B). Comparação vs baseline `bin/debug/my_trace.tracy` (`1406` frames): `mean_ms` `14.437` vs `20.821` (`-6.384 ms`), `median_ms` `11.491` vs `21.786` (`-10.295 ms`), `p95_ms` `35.158` vs `38.657`, `max_ms` `79.552` vs `92.840`, `>16.67ms` `33.54%` vs `64.15%`. |
| VS-28-AC-04 | Conferência manual na GUI Tracy: janela `Memory` exibindo pool padrão (RAM), `"VRAM"`, `"VRAM_Blocks"` e árvore de call stacks navegável | **Manual do mantenedor** abrindo a captura `.tracy` na GUI do Tracy | Pendente (aguardando inspeção manual do mantenedor em `bin/debug/0.1.45/tracy/VS-28_tracy_memory_ram_vram.tracy`) |

## Tarefas da especificação

- [x] Vincular a spec ao backlog `BLK-34` e às predecessoras `VS-15` e `VS-16`.
- [x] Documentar as 5 causas raiz das tentativas anteriores.
- [x] Especificar os 3 pools com tabelas-sombra, os 10 plots `RAM/*` e `VRAM/*` e as flags `TRACY_MEMORY_ENABLE` / `TRACY_MEMORY_CALLSTACK`.
- [x] Definir os critérios de aceitação `VS-28-AC-01`..`VS-28-AC-04` e gerar o arquivo de tarefas `VS-28-tracy-memory-ram-vram-tasks.md`.

## Tarefas de implementação

Detalhadas em [[VS-28-tracy-memory-ram-vram-tasks|VS-28 — Tarefas de implementação]]:

1. **Etapa 1 — Core e bindings** (REQ-MEM-01/03/04/05; AC-01): ajustes em `tools/build_tracy_client.bat`, `vendor/tracy/bindings.odin`, `vendor/tracy/wrapper.odin`, criação de `src/engine/tracing_memory.odin`, limpeza de `src/engine/tracing.odin` e testes em `src/engine/tracing_memory_test.odin`.
2. **Etapa 2 — Integração engine e UI** (REQ-MEM-01/02/03/04; AC-01/02): hook do allocator em `src/main.odin`, callbacks VMA e `vma.AllocationInfo.size` em `engine_vukan.odin`, `gpu_buffer.odin`, `voxel_gpu.odin`, `voxel_rt.odin` (corrigindo ordem em `rt_image_create`), remoção de chamadas manuais de RAM em `voxel_assets.odin`/`voxel_mirror.odin` e cobertura de `src/ui/backend.odin` via `src/ui/ui.odin` + `src/engine/ui_hud.odin`.
3. **Etapa 3 — Build, testes, captura e comparação** (AC-01..04): builds nos 3 modos, `odin test`, captura headless `VS-28_*.tracy` + `--full-teardown`, `extract_tracy_data.py`, comparação de overhead contra baseline anterior, validação manual na GUI Tracy e commit final.

## Questões abertas

- Nenhuma.

## Histórico

- 2026-11-29 — Especificação `VS-28` criada, aprovada e vinculada ao `BLK-34` com `VS-28-tracy-memory-ram-vram-tasks.md`; Etapa 1 (núcleo `tracing_memory.odin`, `wrapper.odin` e `tracing_memory_test.odin`) já implementada, com Etapa 2 (integração engine/UI) e Etapa 3 (validações AC-01..04) em andamento.
- 2026-11-29 — Etapas 2 e 3 concluídas (`T2.1`–`T2.4` e `T3.1`–`T3.3`), incluindo `voxel_engine_stop_workers` antes de `TracingShutdown(false)` no `fast-exit` (`src/main.odin`, `src/engine/voxel_engine.odin`, `src/engine/physics.odin`, `src/engine/voxel_worker.odin`); builds nos 3 perfis, `odin test` 4/4, captura headless `VS-28_tracy_memory_ram_vram.tracy`, captura `--full-teardown` `VS-28_full_teardown.tracy` e comparação vs `my_trace.tracy` verificados (`AC-01`..`AC-03`). Pendente apenas `VS-28-AC-04` (conferência manual na GUI Tracy) e commit final (`T3.4`).
