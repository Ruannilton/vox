# Tasks — Scripts WebAssembly (`wasm-mods`)

- [x] **WM-01**: Instalar target `wasm32-unknown-unknown` e criar `plan.md`/`tasks.md`.
- [x] **WM-02**: Adicionar `WasmModule = 9` e `ScriptSource = 10` em `.vmod` (`tools/vpack/vmod_format.odin`, `tools/vox_mod/main.odin`, `crates/vox-vpack/src/vmod.rs`).
- [x] **WM-03**: Adicionar seção `WasmModules = 27` no `.vpack` v3 em Odin (`tools/vpack/`, `tools/vox_pack/`) e em Rust (`crates/vox-vpack/`) com retrocompatibilidade v2.
- [x] **WM-04**: Recompilar `bin/vox-mod.exe`, `bin/vox-pack.exe`, `bin/mods/core.vmod` e `bin/game.vpack`, validando com `cargo test -p vox-vpack`.
- [x] **WM-05**: Adicionar `wasmtime` (`51.0`) e implementar `crates/vox-engine/src/wasm_runtime.rs` com contrato C-ABI `"env"`, *fuel metering*, limite de memória e zones Tracy.
- [x] **WM-06**: Integrar `WasmStructureHandler` em `VoxelAssets`, `MultiblockRegistry` (`StructureHandler::Native | Wasm`) e `VoxelEngine`.
- [x] **WM-07**: Criar SDKs oficiais `sdk/c/vox_mod_sdk.h` e `sdk/rust/vox_mod_sdk.rs`.
- [x] **WM-08**: Adicionar testes unitários da runtime Wasm (`mod_on_generate` batch, `mod_on_event`, fuel exhaustion, validação de exports, pipeline `.vmod` -> `.vpack` -> `MultiblockRegistry`).
- [x] **WM-09**: Habilitar `tree-sitter-c` e `tree-sitter-rust` no `vox-mod-studio` e adicionar `ScriptAsset` + `ProceduralStructureAsset` em `model.rs` e `io.rs`.
- [x] **WM-10**: Implementar `tools/vox-mod-studio/src/wasm_compiler.rs` (templates C/Rust, compilação via `clang`/`rustc`, parser de exports `.wasm` e testes unitários).
- [x] **WM-11**: Implementar aba `Scripts Wasm` (`ui/scripts_tab.rs` + `ui/app_shell.rs`) com `Editor`/`EditorState`, compilação assíncrona, console e vínculo a estrutura procedural.
- [x] **WM-12**: Executar `cargo test --workspace -- --test-threads=1` e `--features tracy` com 0 warnings.
- [x] **WM-13**: Executar smoke test do `vox-mod-studio` (`SMOKE TEST OK`) e build de `vox.exe` (default e `--features tracy`).
- [x] **WM-14**: Atualizar `00-especificacao-raiz.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
