# Documentação Modular do Tracy Profiler — Índice Mestre

> **Fonte**: *Tracy Profiler — The user manual* (Bartosz Taudul, 5 de novembro de 2026, pp. 1–133).
>
> Este diretório divide o manual oficial do Tracy em **15 arquivos focados por contexto** para consulta rápida e econômica em tokens.

## Regras de Consulta Eficiente

1. **Nunca leia todos os arquivos de `docs/tracy/` de uma vez.** Use a tabela de roteamento abaixo para abrir apenas os **1–2 arquivos** relevantes ao problema.
2. Para procurar uma macro, flag `TRACY_*`, opção de CLI ou método do MCP `Worker` específico, faça busca pontual (`rg` / `grep`) em `docs/tracy/` e leia apenas a seção correspondente.
3. Os arquivos `01`–`15` mantêm o texto técnico em inglês com os nomes oficiais de macros, flags `TRACY_*`, comandos CLI e rótulos da GUI preservados exatamente como no manual.

---

## Mapa de Arquivos

| Arquivo | Seções do Manual | Páginas | Contexto Principal |
| --- | --- | --- | --- |
| [01-overview.md](./01-overview.md) | Quick overview, Quick-start, Cap. 1 (1.1–1.9.1) | 2, 9–13 | Visão geral, modelo client-server, resolução em ns, overhead (2.25 ns/zona, x64 asm), releases binárias |
| [02-client-setup-and-build-options.md](./02-client-setup-and-build-options.md) | Cap. 2, 2.1–2.1.14, 2.4–2.6 | 13–24, 29–31 | Integração CMake/Meson/estática/multi-DLL, todas as flags `TRACY_*` (Tabela 2), plataformas (Windows/Linux/Android/Apple/VMs/Docker), portas, limites, threads, crash handler, matriz de suporte (Tabela 4) |
| [03-environment-and-server-build.md](./03-environment-and-server-build.md) | 2.2–2.3.5 | 24–29 | Ambiente de medição (SMT, Turbo Boost, power saving, AVX offset), compilação do servidor GUI (`profiler/`), dependências Linux/Wayland, VS Code, servidor embarcado, DPI |
| [04-markup-core.md](./04-markup-core.md) | Cap. 3, 3.1–3.9, 3.11, 3.19–3.21 | 31–44, 50, 75–76 | Instrumentação C++ (`Tracy.hpp`): strings e ponteiros únicos, cores, frames/imagens (DXT1 + OpenGL PBO), zonas (`ZoneScoped*`, `ZoneNamed*`, `ZoneTransient*`), seções, locks, plots, mensagens, memória/pools, fibers, trace parameters, source callback |
| [05-gpu-profiling.md](./05-gpu-profiling.md) | 3.10–3.10.11 | 44–50 | Instrumentação GPU: OpenGL, Vulkan (calibrado, host query reset, symbol table), D3D11, D3D12, Metal, OpenCL, CUDA, WebGPU, ROCm, múltiplas zonas e caveats de driver |
| [06-callstacks-and-system-tracing.md](./06-callstacks-and-system-tracing.md) | 3.12–3.12.1.4, 3.18–3.18.8 | 51–54, 71–75 | Call stacks (`*S`, `TRACY_CALLSTACK`, Tabela 7), símbolos (PDB/debuginfod/`dbghelp`/resolução offline), elevação de privilégios, CPU usage, context switches, topologia, sampling, wait stacks, hardware PMU (IPC/branch/cache), code transfer, Vsync |
| [07-c-api-and-bindings.md](./07-c-api-and-bindings.md) | 3.14–3.14.13 | 56–62 | C API (`TracyC.h`): `TracyCZone*`, `TracyCZoneCtx`, `TRACY_NO_VERIFY`, locks, memória, plots/mensagens, GPU C (`___tracy_emit_gpu_*`), fibers e funções `___tracy_*` para bindings (Odin, Rust, Zig, etc.) |
| [08-language-bindings-lua-python-fortran.md](./08-language-bindings-lua-python-fortran.md) | 3.13, 3.15, 3.17 | 55–56, 62–64, 67–71 | Bindings oficiais para Lua (`TracyLua.hpp`, Tabela 8, hooks), Python (`tracy_client` via pybind11, wheel) e Fortran (`tracy` module, `TracyClientF90`) |
| [09-mcp-server.md](./09-mcp-server.md) | 3.16–3.16.6 | 64–67 | Tracy MCP Server (`tracy_mcp.py`): build (`TRACY_CLIENT_PYTHON`), transporte HTTP/SSE, 9 ferramentas MCP (`load_capture`, `eval`, `save_trace`, etc.) e Worker API (`ctx`) |
| [10-capturing-and-cli-tools.md](./10-capturing-and-cli-tools.md) | Cap. 4 (4.1–4.10) | 77–87 | CLI e captura: `tracy-capture`, `tracy-capture-daemon`, `tracy-monitor` (Linux), `tracy-merge`, `tracy-profiler` (welcome/global settings/connection popup), banda/RAM, `tracy-update` (LZ4/Zstd Tabelas 9–11, stripping `-s`, rescan `-c`) |
| [11-gui-timeline-and-options.md](./11-gui-timeline-and-options.md) | 5.1–5.5, 5.21, 5.23–5.25 | 87–100, 120–122 | GUI principal: menu de controle, notificações, frame time graph, timeline (zonas, ghost zones, samples, context switches, CPU data, locks, plots), navegação (`WASD`/mouse), time ranges, anotações, Options menu, Messages, Playback, Limits |
| [12-gui-statistics-and-comparison.md](./12-gui-statistics-and-comparison.md) | 5.6–5.9, 5.13–5.15 | 100–108, 110–112 | GUI de análise estatística: Statistics (Instrumentation/Sampling/GPU), Find zone (`Ctrl+F`, histograma, percentis P50–P99.9, agrupamentos), Compare traces (Zones/Frames/Source diff), Flame graph, Trace info (substituição de paths), Frame statistics, Zone info |
| [13-gui-memory-locks-source-and-cpu.md](./13-gui-memory-locks-source-and-cpu.md) | 5.10–5.12, 5.16–5.20, 5.22 | 108–121 | GUI avançada: Memory window (leaks, memory map, trees), Call stack window (return stacks / ICF), Source/Symbol view (disassembly, microarquitetura `uops.info`, `llvm-mca`, dependências de registradores, hardware samples), Stacks windows, Deadlock detection, Lock info, CPU data |
| [14-tracy-assist.md](./14-tracy-assist.md) | Cap. 6 (6.1–6.5) | 122–128 | Tracy Assist (LLM local): `llama.cpp`/`llama-swap`/`LM Studio`, `llama.ini`, seleção de modelos (Chat/Embeddings/Fast), configurações, 10 tools internas e 6 tipos de anexos |
| [15-export-import-config-and-reference.md](./15-export-import-config-and-reference.md) | Caps. 7–9, Apêndices A–B | 128–133 | `tracy-csvexport` (colunas e flags `-f`, `-F`, `-S`, `-e`, `-u`, `-g`, `-m`, `-p`, `-t`), `tracy-import-chrome`, `tracy-import-fuchsia`, diretórios de config/sidecars/cache, licença BSD e bibliotecas externas |

---

## Roteamento Rápido por Assunto / Tarefa

| Preciso saber sobre... | Arquivo recomendado | Seção chave |
| --- | --- | --- |
| Ativar/configurar `TRACY_ENABLE`, `TRACY_ON_DEMAND`, `TRACY_NO_EXIT`, `TRACY_ONLY_LOCALHOST`, portas, limites | [02-client-setup-and-build-options.md](./02-client-setup-and-build-options.md) | `2.1.3` (Tabela 2), `2.1.6`, `2.1.13`, `2.1.14` |
| Usar Tracy em múltiplos DLLs (`TRACY_IMPORTS`, `TRACY_MANUAL_LIFETIME`) ou MSVC `/ZI` | [02-client-setup-and-build-options.md](./02-client-setup-and-build-options.md) | `2.1.9`, `2.1.10.1` |
| Verificar suporte de recursos por SO (Windows/Linux/macOS/Android) | [02-client-setup-and-build-options.md](./02-client-setup-and-build-options.md) | `2.6` (Tabela 4) |
| Compilar a GUI do servidor ou estabilizar ambiente de CPU (SMT/Turbo/Power) | [03-environment-and-server-build.md](./03-environment-and-server-build.md) | `2.2`, `2.3` |
| Instrumentar frames, imagens de frame, zonas C++, seções, locks, plots, mensagens, memória ou fibers | [04-markup-core.md](./04-markup-core.md) | `3.1`–`3.9`, `3.11` |
| Instrumentar GPU (**Vulkan**, OpenGL, D3D11/12, Metal, OpenCL, CUDA, WebGPU, ROCm) | [05-gpu-profiling.md](./05-gpu-profiling.md) | `3.10`, `3.10.2` (Vulkan) |
| Capturar call stacks (`*S`, `TRACY_CALLSTACK`), resolver PDBs/`dbghelp`/offline ou habilitar sampling/PMU/context switches | [06-callstacks-and-system-tracing.md](./06-callstacks-and-system-tracing.md) | `3.12`, `3.18` |
| Usar a **C API (`TracyC.h`)** ou implementar bindings FFI (**Odin**, Rust, Zig) | [07-c-api-and-bindings.md](./07-c-api-and-bindings.md) | `3.14.3`, `3.14.8`, `3.14.13` |
| Instrumentar código Lua, Python ou Fortran | [08-language-bindings-lua-python-fortran.md](./08-language-bindings-lua-python-fortran.md) | `3.13`, `3.15`, `3.17` |
| Consultar o **Tracy MCP Server** e métodos `ctx` dentro de `eval` | [09-mcp-server.md](./09-mcp-server.md) | `3.16.4`, `3.16.5` |
| Rodar `tracy-capture`, `tracy-capture-daemon`, `tracy-monitor`, `tracy-merge` ou `tracy-update` | [10-capturing-and-cli-tools.md](./10-capturing-and-cli-tools.md) | `4.1`–`4.4`, `4.8` |
| Entender a timeline, cores de context switches/locks, atalhos de navegação, filtros e Options menu | [11-gui-timeline-and-options.md](./11-gui-timeline-and-options.md) | `5.2.3.4`, `5.2.4`, `5.4` |
| Ler estatísticas, histogramas (`Find zone`), comparar dois traces ou usar Flame graph | [12-gui-statistics-and-comparison.md](./12-gui-statistics-and-comparison.md) | `5.6`–`5.9`, `5.15` |
| Analisar leaks de memória, deadlocks, call stacks (tail call/ICF), disassembly e hardware samples | [13-gui-memory-locks-source-and-cpu.md](./13-gui-memory-locks-source-and-cpu.md) | `5.10`, `5.16`–`5.20` |
| Configurar o assistente local Tracy Assist (`llama.cpp` / `LM Studio`) | [14-tracy-assist.md](./14-tracy-assist.md) | `6.1`–`6.5` |
| Exportar CSV com `tracy-csvexport`, importar Chrome/Fuchsia traces ou localizar sidecars/configs | [15-export-import-config-and-reference.md](./15-export-import-config-and-reference.md) | Caps. `7`, `8`, `9` |
