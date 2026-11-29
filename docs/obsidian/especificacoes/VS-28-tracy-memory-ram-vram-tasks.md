---
id: VS-28-TASKS
titulo: Tarefas — mapeamento completo de memória RAM e VRAM no Tracy Profiler
tipo: tarefas
spec: VS-28
status: em-andamento
ultima_atualizacao: 2026-11-29
---

# VS-28 — Tarefas de implementação

Plano de execução da [[VS-28-tracy-memory-ram-vram|VS-28]]. Seguir as etapas em ordem; manter as regras do projeto (zero comentários no código fora de máscaras de bit, ordem imports → constantes → structs → públicas → privadas, nomes descritivos sem abreviações e sem acoplar `src/ui/` ao pacote `engine` ou `vendor/tracy`).

## Progresso (2026-11-29)

- [x] T1.1 — Bindings, wrapper condicional de callstack e script de build do client (`tools/build_tracy_client.bat`, `vendor/tracy/bindings.odin`, `vendor/tracy/wrapper.odin`).
- [x] T1.2 — Núcleo `TracingMemoryRegistry`, 3 pools com tabelas-sombra, callbacks VMA, plots `RAM/*`/`VRAM/*` e testes unitários (`src/engine/tracing_memory.odin`, `src/engine/tracing.odin`, `src/engine/tracing_memory_test.odin`).
- [x] T2.1 — Hook do allocator RAM em `src/main.odin` e substituição de `tracing_vram_plot_frame` / remoção de `tracing_memory_sync_connection`.
- [x] T2.2 — Callbacks físicos VMA (`VRAM_Blocks`) e migração das alocações VMA da engine (`engine_vukan.odin`, `gpu_buffer.odin`, `voxel_gpu.odin`, `voxel_rt.odin`) com tamanho alinhado real `vma.AllocationInfo.size`.
- [x] T2.3 — Remoção das chamadas manuais redundantes de RAM (`voxel_assets.odin`, `voxel_mirror.odin`).
- [x] T2.4 — Cobertura de VRAM da UI (`src/ui/ui.odin`, `src/ui/backend.odin`, `src/engine/ui_hud.odin`) preservando o desacoplamento do pacote `ui`.
- [x] T3.1 — Compilação limpa nos 3 perfis (default, Tracy, Tracy com `TRACY_MEMORY_ENABLE=false`) e execução dos testes unitários (`odin test`).
- [x] T3.2 — Captura headless (`run_perf_capture.ps1`) + captura `--full-teardown` validando `untracked_frees=0`, zero falhas Tracy e zero VUIDs Vulkan.
- [x] T3.3 — Extração via `extract_tracy_data.py`, conferência dos plots `RAM/*` e `VRAM/*` e comparação de overhead vs captura anterior.
- [ ] T3.4 — Conferência manual na GUI Tracy (`AC-04`), atualização final das evidências/tracking/backlog (`BLK-34`) e commit com `VS-28`.

## Etapa 1 — Core e bindings

### T1.1 — Bindings, wrapper e script de build do client Tracy

- **Requisitos / ACs:** REQ-MEM-05; VS-28-AC-01.
- **Arquivos afetados:** `tools/build_tracy_client.bat`, `vendor/tracy/bindings.odin`, `vendor/tracy/wrapper.odin`.
- **Passos:**
  1. Preservar `vendor/tracy/allocator.odin` e cópia condicional em `tools/build_tracy_client.bat` sem sobrescrever customizações locais.
  2. Garantir em `vendor/tracy/bindings.odin` as declarações `___tracy_emit_memory_*` (padrão, `_named` e `_callstack*`) e `___tracy_emit_plot_config` / `TracyPlotFormatEnum`.
  3. Atualizar `Alloc`, `Free`, `AllocN` e `FreeN` em `vendor/tracy/wrapper.odin` para despachar variantes `_callstack*` apenas quando `depth > 0`.
- **Validação da etapa:** compilação do módulo `vendor/tracy` sem erros com `TRACY_ENABLE=true` e `TRACY_ENABLE=false`.

### T1.2 — Núcleo `TracingMemoryRegistry` e suíte unitária

- **Requisitos / ACs:** REQ-MEM-01, REQ-MEM-02, REQ-MEM-03, REQ-MEM-04, REQ-MEM-05; VS-28-AC-01.
- **Arquivos afetados:** `src/engine/tracing_memory.odin`, `src/engine/tracing.odin`, `src/engine/tracing_memory_test.odin`.
- **Passos:**
  1. Definir `TRACY_MEMORY_ENABLE`, `TRACY_MEMORY_CALLSTACK`, `TRACY_POOL_VRAM`, `TRACY_POOL_VRAM_BLOCKS`, `MemoryShadowPool` e `TracingMemoryRegistry` com `ram_pool`, `vram_pool` e `vram_block_pool`.
  2. Implementar `tracing_memory_init`, `tracing_memory_destroy`, `tracing_allocator_proc`, `tracing_vram_alloc`, `tracing_vram_free`, `tracing_vma_device_memory_callbacks_ptr`, `tracing_memory_on_startup` (com `flush_shadow_pool` e `configure_memory_plots`), `tracing_memory_on_shutdown` e `tracing_memory_plot_frame` (10 plots `RAM/*` e `VRAM/*`, `vma.GetHeapBudgets` e `GetProcessMemoryInfo`).
  3. Integrar `tracing_memory_on_startup()` e `tracing_memory_on_shutdown()` em `TracingStartup` / `TracingShutdown` (`src/engine/tracing.odin`), removendo a implementação legada sem tabelas-sombra.
  4. Criar `src/engine/tracing_memory_test.odin` cobrindo ciclo pré-startup, `untracked_frees`, falha em `.Resize` preservando entrada anterior e estresse concorrente multi-thread.
- **Validação da etapa:** `odin test` verde para todos os casos em `tracing_memory_test.odin`.

## Etapa 2 — Integração na engine e UI

### T2.1 — Hook do allocator RAM e loop principal

- **Requisitos / ACs:** REQ-MEM-01, REQ-MEM-03, REQ-MEM-04; VS-28-AC-01/02/03.
- **Arquivos afetados:** `src/main.odin`.
- **Passos:**
  1. Instalar `context.allocator = engine.tracing_memory_init(context.allocator)` no início de `main` (com `defer engine.tracing_memory_destroy()` no encerramento adequado, após liberar os recursos que dependem dele).
  2. Remover a chamada obsoleta `engine.tracing_memory_sync_connection()` no loop principal.
  3. Substituir `engine.tracing_vram_plot_frame()` por `engine.tracing_memory_plot_frame()`.
- **Validação da etapa:** build limpo; alocações pré-`TracingStartup` são capturadas na `ram_pool` e descarregadas em `TracingStartup()`.

### T2.2 — Callbacks VMA (`VRAM_Blocks`) e alocações lógicas VMA (`VRAM`)

- **Requisitos / ACs:** REQ-MEM-02, REQ-MEM-03; VS-28-AC-01/02.
- **Arquivos afetados:** `src/engine/engine_vukan.odin`, `src/engine/gpu_buffer.odin`, `src/engine/voxel_gpu.odin`, `src/engine/voxel_rt.odin`.
- **Passos:**
  1. Em `create_vma_allocator` (`src/engine/engine_vukan.odin`), preencher `allocator_create_info.pDeviceMemoryCallbacks = tracing_vma_device_memory_callbacks_ptr()`.
  2. Em `create_depth_buffer` / `destroy_depth_buffer` (`src/engine/engine_vukan.odin`), passar `&allocation_info` em `vma.CreateImage`, chamar `tracing_vram_alloc(rawptr(app.depthBuffer.vmaAllocation), c.size_t(allocation_info.size))` após criar e `tracing_vram_free` antes de `vma.DestroyImage`.
  3. Em `gpu_buffer_create` / `gpu_buffer_destroy` (`src/engine/gpu_buffer.odin`), obter `vma.AllocationInfo` e migrar para `tracing_vram_alloc` / `tracing_vram_free` (removendo campo `traced` se não mais necessário).
  4. Em `src/engine/voxel_gpu.odin` (`gpu_buffer_create_host`, `gpu_image_2d_array_create`, e destrutores correspondentes), usar `allocation_info.size` e migrar para `tracing_vram_alloc` / `tracing_vram_free` (conferindo também alocações de `pbr_dummy` e `albedo_palette`).
  5. Em `rt_image_create` / `rt_image_destroy` (`src/engine/voxel_rt.odin`), corrigir a ordem chamando `tracing_vram_alloc` **somente após** `vma.CreateImage` usando `allocation_info.size`, e `tracing_vram_free` antes de `vma.DestroyImage`.
- **Validação da etapa:** zero chamadas remanescentes de `tracing_memory_alloc` / `tracing_memory_free` na engine; ponteiros `nil` eliminados; `untracked_frees` para `vram` e `vram_blocks` igual a zero.

### T2.3 — Limpeza das marcações manuais de RAM na engine

- **Requisitos / ACs:** REQ-MEM-01; VS-28-AC-01/02.
- **Arquivos afetados:** `src/engine/voxel_assets.odin`, `src/engine/voxel_mirror.odin`.
- **Passos:**
  1. Remover `tracing_memory_alloc` de `src/engine/voxel_assets.odin` (o buffer de pixels já passa por `context.allocator`).
  2. Remover `tracing_memory_alloc` / `tracing_memory_free` e o campo `pool_traced` (se não mais usado) em `src/engine/voxel_mirror.odin`, evitando dupla contagem com o allocator global.
- **Validação da etapa:** nenhuma duplicação de registro de RAM para `voxel_assets` e `voxel_mirror`; builds limpos.

### T2.4 — Cobertura de VRAM da UI mantendo desacoplamento

- **Requisitos / ACs:** REQ-MEM-02; VS-28-AC-01/02.
- **Arquivos afetados:** `src/ui/ui.odin`, `src/ui/backend.odin`, `src/engine/ui_hud.odin`.
- **Passos:**
  1. Adicionar callbacks opcionais de notificação de alocação/liberação VRAM em `ui.Setup` (sem importar `engine` nem `vendor/tracy` em `src/ui/`).
  2. Em `src/ui/backend.odin`, notificar o callback de alloc após `vma.CreateBuffer` (`host_buffer_create` para `backend.elements` e staging em `atlas_upload`) e `vma.CreateImage` (`atlas_create` para `backend.atlas_image`) com `allocation_info.size`, e notificar o callback de free antes de `vma.DestroyBuffer` / `vma.DestroyImage`.
  3. Em `src/engine/ui_hud.odin`, conectar os callbacks em `ui_hud_create_with_format` a `tracing_vram_alloc` e `tracing_vram_free`.
- **Validação da etapa:** `src/ui/` segue sem dependência de `engine`/`tracy`; alocações de `backend.elements`, `atlas_image` e staging entram no pool `"VRAM"` com pareamento exato no teardown.

## Etapa 3 — Build, testes, captura e comparação

### T3.1 — Compilação nos três perfis e testes unitários

- **Requisitos / ACs:** VS-28-AC-01.
- **Passos:**
  1. Executar build default (`run.bat` / `odin build ./src -out:./bin/vox.exe` após shaders) e confirmar saída limpa.
  2. Executar build Tracy (`-define:TRACY_ENABLE=true -define:TRACY_CALLSTACK=10`) e build Tracy com memória desligada (`-define:TRACY_ENABLE=true -define:TRACY_MEMORY_ENABLE=false`).
  3. Rodar `odin test ./src/engine` com `TRACY_ENABLE=true` (e com `TRACY_MEMORY_ENABLE=false`) e verificar 100% dos testes em `tracing_memory_test.odin` passando.
- **Validação da etapa:** todos os 3 builds e execuções de `odin test` passam sem erros ou warnings novos.

### T3.2 — Capturas headless (fast-exit e `--full-teardown`)

- **Requisitos / ACs:** VS-28-AC-02.
- **Passos:**
  1. Executar captura headless via `.agents/skills/vox-performance-analysis/scripts/run_perf_capture.ps1 -OutputName VS-28_tracy_memory_ram_vram`.
  2. Executar também uma sessão com `--full-teardown` (com validation layers ativas) para exercitar toda a destruição de buffers/imagens/VMA/UI/heap até o fim.
  3. Conferir no `log.txt` de cada execução que `Tracy IsConnected()=true`, `untracked_frees ram=0 vram=0 vram_blocks=0`, zero falhas de instrumentação Tracy e zero VUIDs Vulkan novos.
- **Validação da etapa:** arquivo `.tracy` salvo em `bin/debug/<VERSION_STRING>/tracy/VS-28_tracy_memory_ram_vram.tracy`, `untracked_frees` zerado nos três pools e zero VUIDs.

### T3.3 — Extração de métricas e comparação de performance

- **Requisitos / ACs:** VS-28-AC-03.
- **Passos:**
  1. Rodar `python .agents/skills/vox-performance-analysis/scripts/extract_tracy_data.py "<TRACE_PATH>"`.
  2. Confirmar em `plots_unwrapped.csv` e `summary.md` a presença e valores coerentes dos 10 plots: `RAM/odin_heap`, `RAM/odin_alloc_count`, `RAM/process_working_set`, `RAM/process_private`, `VRAM/vma_allocations`, `VRAM/vma_allocation_count`, `VRAM/vma_blocks`, `VRAM/vma_block_count`, `VRAM/device_local_used` e `VRAM/device_local_budget`.
  3. Comparar frame pacing global e por fase contra a captura Tracy anterior em `bin/debug/*/tracy/`, registrando o delta de overhead de CPU/memória nos ACs da spec.
- **Validação da etapa:** 10 plots populados e relatório comparativo registrado em `VS-28-tracy-memory-ram-vram.md`.

### T3.4 — Conferência manual na GUI Tracy, fechamento e commit

- **Requisitos / ACs:** VS-28-AC-04.
- **Passos:**
  1. Apresentar ao mantenedor o caminho do `.tracy` para conferência manual na GUI Tracy: janela `Memory` com os 3 pools (RAM padrão, `"VRAM"`, `"VRAM_Blocks"`) e árvore de call stacks navegável.
  2. Após aprovação do mantenedor: marcar `VS-28-AC-04` como verificado, atualizar `status_implementacao: concluida` e `status_validacao: verificada` na `VS-28`, sincronizar `docs/obsidian/tracking/status.md` e fechar `BLK-34` em `docs/obsidian/tracking/backlog.md`.
  3. Realizar commit incluindo `VS-28` na mensagem.
- **Validação da etapa:** todos os ACs verificados, tracking sincronizado e commit registrado.
