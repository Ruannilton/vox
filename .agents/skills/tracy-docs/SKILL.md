---
name: tracy-docs
description: >-
  Consulta sob demanda a documentação oficial do Tracy Profiler dividida por contexto em
  docs/tracy/. Use quando precisar consultar macros de instrumentação CPU/GPU, C API e
  bindings (como Odin), flags TRACY_*, opções de compilação do cliente/servidor, CLI
  (tracy-capture, tracy-csvexport, tracy-update, tracy-merge, tracy-monitor), MCP Server
  Worker API, janelas da GUI, Tracy Assist ou limitações/troubleshooting. Para diagnosticar
  arquivos .tracy, prefira tracy-profiling; para rodar benchmarks do Vox, prefira vox-performance-analysis.
---

# Consulta à Documentação do Tracy Profiler

Guia de consulta econômica à documentação modular em [docs/tracy/INDEX.md](../../../docs/tracy/INDEX.md) (extraída do *Tracy Profiler User Manual*, 5 de novembro de 2026).

## Regras de Leitura Eficiente

1. **Nunca leia todos os arquivos de `docs/tracy/`**. Use a tabela de roteamento abaixo (ou [INDEX.md](../../../docs/tracy/INDEX.md)) para abrir apenas os **1–2 arquivos** necessários.
2. **Busca pontual primeiro**: Se procurar uma macro específica (ex.: `ZoneTransientN`, `___tracy_alloc_srcloc`), flag (`TRACY_ON_DEMAND`, `TRACY_VK_USE_SYMBOL_TABLE`), opção de CLI ou método do MCP `Worker` (`get_root_zone_stats`), use busca textual dentro de `docs/tracy/` antes de ler o arquivo inteiro.
3. Leia apenas o trecho/arquivo pertinente ao contexto solicitado.

## Roteamento Rápido

| Assunto / Dúvida | Arquivo em `docs/tracy/` |
| --- | --- |
| Visão geral, modelo client-server, overhead, quick-start | [01-overview.md](../../../docs/tracy/01-overview.md) |
| Integração CMake/Meson/static/multi-DLL, flags `TRACY_*`, portas, limites, plataformas, matriz de suporte | [02-client-setup-and-build-options.md](../../../docs/tracy/02-client-setup-and-build-options.md) |
| Estabilidade de hardware (SMT, Turbo, Power, AVX) e build do servidor GUI | [03-environment-and-server-build.md](../../../docs/tracy/03-environment-and-server-build.md) |
| Macros C++ (`Tracy.hpp`): frames, imagens, zonas, seções, locks, plots, mensagens, memória, fibers, trace params | [04-markup-core.md](../../../docs/tracy/04-markup-core.md) |
| Profiling GPU: Vulkan, OpenGL, D3D11/12, Metal, OpenCL, CUDA, WebGPU, ROCm | [05-gpu-profiling.md](../../../docs/tracy/05-gpu-profiling.md) |
| Call stacks (`*S`), símbolos (`pdb`/`dbghelp`/offline), sampling, wait stacks, context switches, PMU hardware, Vsync | [06-callstacks-and-system-tracing.md](../../../docs/tracy/06-callstacks-and-system-tracing.md) |
| **C API (`TracyC.h`) e funções `___tracy_*` para bindings FFI** (GPU C, `srcloc`, zonas, locks, validação) | [07-c-api-and-bindings.md](../../../docs/tracy/07-c-api-and-bindings.md) |
| Bindings oficiais de Lua, Python (`tracy_client`) e Fortran | [08-language-bindings-lua-python-fortran.md](../../../docs/tracy/08-language-bindings-lua-python-fortran.md) |
| **MCP Server (`tracy_mcp.py`)**, ferramentas MCP e **Worker API (`ctx`)** | [09-mcp-server.md](../../../docs/tracy/09-mcp-server.md) |
| CLI de captura e manutenção: `tracy-capture`, `tracy-capture-daemon`, `tracy-monitor`, `tracy-merge`, `tracy-update` | [10-capturing-and-cli-tools.md](../../../docs/tracy/10-capturing-and-cli-tools.md) |
| GUI: controle, frame graph, timeline, cores, atalhos (`WASD`/mouse), Options, Messages, Playback, anotações | [11-gui-timeline-and-options.md](../../../docs/tracy/11-gui-timeline-and-options.md) |
| GUI: Statistics, Find zone (histograma/percentis), Compare traces, Flame graph, Trace info, Zone info | [12-gui-statistics-and-comparison.md](../../../docs/tracy/12-gui-statistics-and-comparison.md) |
| GUI: Memory window, Call stack (return stacks/ICF), Source/Symbol/Assembly (`uops.info`/`llvm-mca`), Deadlocks, CPU data | [13-gui-memory-locks-source-and-cpu.md](../../../docs/tracy/13-gui-memory-locks-source-and-cpu.md) |
| Tracy Assist (LLM local com `llama.cpp`, `llama-swap`, `LM Studio`) | [14-tracy-assist.md](../../../docs/tracy/14-tracy-assist.md) |
| Exportação `tracy-csvexport`, importação Chrome/Fuchsia, arquivos de config/sidecar/cache, licença e bibliotecas | [15-export-import-config-and-reference.md](../../../docs/tracy/15-export-import-config-and-reference.md) |

## Contexto Específico do Projeto Vox

- **Bindings Odin / C API**: O Vox Engine integra o Tracy em Odin via C API / funções `___tracy_*`. Consulte [07-c-api-and-bindings.md](../../../docs/tracy/07-c-api-and-bindings.md) (em especial `3.14.3`, `3.14.8` para zonas GPU e `3.14.13` para `___tracy_alloc_srcloc*`, lembrando que cada `srcloc` alocado é consumido em uma única chamada).
- **Vulkan GPU**: Consulte [05-gpu-profiling.md](../../../docs/tracy/05-gpu-profiling.md) (`3.10.2` para `VK_EXT_calibrated_timestamps`, `VK_EXT_host_query_reset` e regras de escopo em command buffers).
- **Versão dos binários locais (`tools/tracy/`)**: O manual em `docs/tracy/` reflete a versão de novembro de 2026 do Tracy. Os executáveis locais em `tools/tracy/` podem ser de uma release anterior (por exemplo, `tracy-csvexport.exe` v0.14.1 deste repositório não possui as flags `-F`/`-S` descritas no capítulo 7). Ao gerar ou sugerir comandos CLI para `tools/tracy/*.exe`, confirme as flags suportadas executando `--help` no binário local quando houver dúvida.

## Formato da Resposta

Ao responder usando esta skill:
1. Cite o(s) arquivo(s) e seção(ões) de `docs/tracy/` consultados com links clicáveis.
2. Inclua exatamente os nomes de macros, flags `TRACY_*`, assinaturas ou flags de CLI encontrados na documentação.
3. Destaque eventuais **caveats / limitações** aplicáveis (ex.: requisitos de lifetime de strings, `TRACY_ON_DEMAND`, privilégios de sistema, limites numéricos).
