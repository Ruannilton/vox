# Plano — Scripts WebAssembly (`.wasm`) para Estruturas em Mods

## Objetivo
Permitir que modders definam o comportamento procedural e reativo de estruturas diretamente dentro de arquivos `.vmod` (compilados em `.wasm` e empacotados no `.vpack`), executados em sandbox na Vox Engine via `wasmtime` e editados/compilados em C ou Rust dentro do Vox Mod Studio.

## Escopo
1. **Formatos `.vmod` e `.vpack` (Odin e Rust)**:
   - `.vmod` (`VMOD_VERSION = 1`): novos tipos `WasmModule = 9` (`scripts/*.wasm`, `wasm/*.wasm`) e `ScriptSource = 10` (`scripts/*.rs`, `scripts/*.c`, `scripts/*.h`).
   - `.vpack` (`VPCK_VERSION = 3`, `VPACK_SECTION_COUNT = 28`, header `792 B`, decodificador Rust retrocompatível com v2): nova seção `WasmModules = 27` armazenando `(handler_name, wasm_bytes)` com validação de magic `\0asm`.
2. **Runtime `wasmtime` na Vox Engine (`crates/vox-engine/src/wasm_runtime.rs`)**:
   - `wasmtime = "51.0"` enxuto (`cranelift`, `runtime`, `std`), sem WASI.
   - Contrato C-ABI freestanding no módulo `"env"`: `host_palette_block`, `host_param`, `host_emit_voxel`, `host_emit_voxels_batch` (`EmittedVoxel` de 16 B), `host_set_world_voxel`, `host_schedule_tick`, `host_log`.
   - Exports do mod: `"memory"` (obrigatório) e opcionais `mod_on_generate`, `mod_on_event`, `mod_on_unload`.
   - Isolamento por *fuel metering* e limite de memória linear (16 MiB), com enum unificado `StructureHandler::Native | Wasm` em `MultiblockRegistry` e instrumentação Tracy.
   - SDKs oficiais em `sdk/c/vox_mod_sdk.h` e `sdk/rust/vox_mod_sdk.rs`.
3. **Editor de Código (C e Rust) no Vox Mod Studio (`tools/vox-mod-studio`)**:
   - Aba `Scripts Wasm` usando `gpui_kit::component::input::{Editor, EditorState}` com syntax highlighting Tree-sitter (`tree-sitter-c`, `tree-sitter-rust`), templates iniciais, compilação assíncrona (`clang --target=wasm32-unknown-unknown` e `rustc --target wasm32-unknown-unknown --crate-type cdylib`), inspeção de exports `.wasm` e vinculação a estruturas procedurais.
