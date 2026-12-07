# Relatório Arquitetural: Suporte a Mods Multi-Linguagem via WebAssembly

Esta estratégia utiliza o runtime **`wasmtime`** embutido na engine para executar scripts de mods compilados para WebAssembly (`wasm32`), permitindo que terceiros desenvolvam conteúdos em **Rust, C, C++, Zig e Odin** com distribuição em binário único (`.wasm`) e isolamento total da aplicação hospedeira.

---

## 1. Pilares da Estratégia

* **Sandbox e Segurança:** Módulos `.wasm` não possuem acesso a sistema de arquivos, rede ou memória nativa da engine. O mod interage exclusivamente com as funções explicitamente registradas no `Linker` do `wasmtime`.
* **Binário Único Multiplataforma:** O modder compila um único arquivo `.wasm` que executa sem modificações em Windows, Linux e macOS, eliminando *cross-compilation*.
* **Isolamento de Falhas e *Fuel Metering*:** Um `panic!`, erro de memória ou loop infinito dentro de um mod apenas interrompe a execução daquele callback e retorna um `Err` controlado ao `bevy_ecs`. O orçamento de instruções (*fuel*) impede que callbacks como `Tick` ou `on_generate` congelem o *frame time* ou os *worker threads*.
* **Coexistência Nativa (`Native` vs. `Modded`):** Estruturas base da engine permanecem compiladas em Rust nativo via ponteiros de função diretos, enquanto estruturas de terceiros são despachadas pelo runtime Wasm através de um enum unificado (`StructureHandler`).

---

## 2. Contrato de ABI e Alinhamento entre as 5 Linguagens

**Rust, C, C++, Zig e Odin** são linguagens de sistemas capazes de compilar no modo *freestanding* (sem sistema operacional ou *Garbage Collector*). Isso permite adotar um **contrato plano de ABI C** sem exigir bibliotecas pesadas de WASI (`wasi_snapshot_preview1`):

1. **Exports do Mod:** O binário `.wasm` expõe sua memória linear sob o nome `"memory"` e exporta os pontos de entrada opcionais (`mod_on_generate`, `mod_on_event`, `mod_on_unload`).
2. **Imports do Host (`"env"`):** A engine injeta funções primitivas para consulta de paleta (`host_palette_block`), leitura de parâmetros (`host_param`) e manipulação de voxels.
3. **Transferência em Lote (*Batching*):** Para estruturas procedurais (como árvores ou construções), o mod acumula os blocos em um buffer local na própria memória linear do Wasm e envia todo o conjunto em uma única chamada (`host_emit_voxels_batch(ptr, count)`), evitando milhares de cruzamentos de fronteira Wasm $\leftrightarrow$ Host.
4. **Layout Binário Padronizado:** Structs compartilhadas via buffer seguem alinhamento natural de 4 bytes (C-ABI), compatível nativamente com as cinco linguagens:

| Campo | Tipo | Offset (Bytes) | Tamanho |
| --- | --- | --- | --- |
| `x`, `y`, `z` | `i32` (3x) | `0`, `4`, `8` | 12 bytes |
| `block_id` | `u16` | `12` | 2 bytes |
| `_pad` | `u16` | `14` | 2 bytes (Total: 16 bytes) |

---

## 3. Matriz de Suporte e Compilação por Linguagem

Para distribuir o SDK oficial aos modders, basta fornecer um único arquivo de cabeçalho/bindings por linguagem declarando os `imports` do módulo `"env"` e a struct `EmittedVoxel`:

| Linguagem | Arquivo SDK | Target Wasm | Comando de Compilação |
| --- | --- | --- | --- |
| **Rust** | Crate `engine_mod_sdk` | `wasm32-unknown-unknown` | `cargo build --target wasm32-unknown-unknown --release` |
| **C** | `engine_mod_sdk.h` | `wasm32-unknown-unknown` | `clang --target=wasm32-unknown-unknown -nostdlib -Wl,--no-entry -Wl,--export-dynamic -O3 mod.c -o mod.wasm` |
| **C++** | `engine_mod_sdk.hpp` | `wasm32-unknown-unknown` | `clang++ --target=wasm32-unknown-unknown -nostdlib -fno-exceptions -fno-rtti -Wl,--no-entry -Wl,--export-dynamic -O3 mod.cpp -o mod.wasm` |
| **Zig** | `engine_mod_sdk.zig` | `wasm32-freestanding` | `zig build-exe mod.zig -target wasm32-freestanding -fno-entry -rdynamic -O ReleaseFast` |
| **Odin** | `engine_mod_sdk.odin` | `freestanding_wasm32` | `odin build . -target:freestanding_wasm32 -out:mod.wasm -o:speed` |

*(Nota: Caso modders em C++, Zig ou Odin precisem de alocação dinâmica dentro do `.wasm` para mapas ou listas temporárias, recomenda-se incluir um alocador arena ou bump-allocator simples no próprio SDK de cada linguagem para evitar dependências externas de `libc`.)*

---

## 4. Integração no Ciclo Assíncrono da Engine

* **Geração Procedural Assíncrona:** Como os módulos compilados (`wasmtime::Module`) são imutáveis e compartilháveis entre threads (`Send + Sync`), cada *worker thread* do `AsyncComputeTaskPool` (`bevy_tasks`) mantém seu próprio `Store<WasmHostState>` para executar `mod_on_generate` em paralelo durante a criação de chunks, sem bloquear o Frame Graph Vulkan.
* **Eventos e Ticks Determinísticos:** Callbacks como `VoxelBroken`, `VoxelReplaced` e `Tick` são executados no `Schedule` de simulação do `bevy_ecs`, vinculando o ponteiro temporário do `MultiblockContext` ao `Store` apenas durante a execução da chamada e invalidando-o imediatamente no retorno.