# rust-code-quality — Plano

## 1. Objetivo

Elevar a legibilidade, idiomaticidade e segurança contra bugs do código Rust em `crates/` (116.996 linhas de produção em 230 arquivos, 146.657 linhas totais), eliminando riscos concretos de pânico, falhas silenciosas, `unsafe` sem invariante documentada, supressões de lint e funções monolíticas — sem alterar comportamento de gameplay nem layout de GPU/WASM.

## 2. Escopo

- Configuração centralizada de lints (`[workspace.lints]`, `clippy.toml`, `rustfmt.toml`) e checagem automática no CI (`.github/workflows/ci.yml`).
- Alinhamento de governança entre a Regra 0 do `AGENTS.md` e a exigência de comentários `// SAFETY:` da skill `unsafe-checker`.
- Eliminação de `.unwrap()`, `panic!` e `Box<dyn std::error::Error>` evitáveis em código de produção.
- Endurecimento de `vox-framegraph` e correção de `let _ =` que descartam handles SSA ou erros.
- Auditoria de `unsafe` e soundness (incluindo `SdkCell<T>` em `crates/vox-mod-sdk/src/lib.rs`).
- Decomposição incremental dos arquivos e funções monolíticas mais críticos e remoção de `#[allow(clippy::too_many_arguments)]` / `type_complexity` / `dead_code`.
- Redução de `.clone()` desnecessários, padronização de nomenclatura (`get_*` e idioma), revisão de canais `std::sync::mpsc` e visibilidade mínima (`pub` vs `pub(crate)`).

### Não escopo

- Reescrita de shaders Slang ou alteração de layouts de buffer/binding Vulkan.
- Crates Rust em `tools/` (80 arquivos `.rs`, ex.: `vox-mod-studio`, `vox-launcher`, `vox-desktop-ui`), que podem ganhar especificação própria posteriormente.
- Otimizações de performance algorítmica ou mudança de arquitetura do worker thread / Frame Graph além da decomposição mecânica e correção de bugs de API.
- Refatoração dos arquivos de teste (`#[cfg(test)]` / `tests.rs`), onde `.unwrap()`/`.expect()` permanecem aceitáveis (495 `.unwrap()` e 454 `.expect()`).
- Alteração nos arquivos não commitados pré-existentes na `main` (`Cargo.lock`, `crates/vox-engine/src/world_save/tests.rs`).

## 3. Contratos e Arquitetura

- **Base auditada**: branch `main` (230 arquivos `.rs` em `crates/`, 116.996 linhas de produção antes de `#[cfg(test)]`).
- **Diagnóstico quantitativo (produção em `crates/`)**:

| Métrica | Ocorrências | Principais focos |
| --- | ---: | --- |
| `.unwrap()` em produção | 57 | `wasm_ecs_runtime.rs` (22), `vox-vpack/src/format.rs` (21), `voxel_lod.rs` (3), `voxel_worker.rs` (2), `vulkan/context.rs` (2) |
| `.expect()` em produção | 32 | `vox-launcher-core/src/pack.rs` (9), `voxel_worker.rs` (4), `vox-mod-macros/src/lib.rs` (4), `vulkan/buffer.rs` (2) |
| `panic!` em produção | 3 | `voxel_gpu.rs:1093`, `voxel_gpu_pipelines.rs:497`, `vox-mod-sdk/src/lib.rs:2363` |
| `Box<dyn std::error::Error>` | 19 | `crates/vox-app/src/voxapp/engine_state.rs` (todas as 19) |
| `let _ =` em produção | 441 | `render_graph_bridge.rs` (276), `wasm_ecs_runtime.rs` (28), `ecs.rs` (15), `voxapp.rs` (13) |
| `unsafe` em produção | 804 | `render_graph_bridge.rs` (293), `vox-mod-sdk/src/lib.rs` (111), `vulkan/context.rs` (53), `vox-ui/src/backend.rs` (50) |
| `// SAFETY:` antes de `unsafe` | 0 | Tensão direta com a Regra 0 do `AGENTS.md` |
| `#[allow(...)]` em produção | 61 | `clippy::too_many_arguments` (51), `clippy::type_complexity` (5), `dead_code` (3), `clippy::mut_from_ref` (1) |
| `.clone()` em produção | 467 | `wasm_ecs_runtime.rs` (48), `vox-vpack/src/format.rs` (44), `vox-ui/src/input.rs` (25), `vox-ui/src/runtime.rs` (24), `voxel_multiblock.rs` (20) |
| `fn get_*` (exceto `get_or_*`) | 20 | `camera.rs`, `subvoxel_pool.rs`, `voxel_multiblock.rs`, `wasm_ecs_runtime.rs`, `vox-framegraph/src/builder.rs`, `vox-mod-sdk/src/lib.rs` |
| `std::sync::mpsc` | 8 arquivos | `mailbox.rs`, `physics_world.rs`, `voxel_engine.rs`, `voxel_fluid_worker.rs`, `wind_field.rs`, `world_regions.rs`, `world_save/{catalog,writer}.rs` |
| Linhas `//` em produção | 99 | Regra 0 do `AGENTS.md` |
| Funções >= 150 linhas | 20+ | `record_world_and_ui_frame` (4.993L), `render_frame` (1.413L), `register_ecs_host_functions` (1.393L), `voxel_gpu::create` (995L), `step_simulation_with_seeder` (855L), `decode_vpack` (795L), `unpack_u64` (741L), `step_and_update` (605L) |
| Visibilidade de `fn` | 1.299 `pub` | 485 `pub(crate)` e 1.712 privadas |

- **Skills Rust aplicadas**: `coding-guidelines`, `m01-ownership`, `m05-type-driven`, `m06-error-handling`, `m07-concurrency`, `m09-domain`, `m12-lifecycle`, `m13-domain-error`, `m15-anti-pattern` e `unsafe-checker`.
- **Invariantes e limites**:
  - Preservar paridade de memória `tracy-client` (`untracked_frees = 0` em `RAM`, `VRAM`, `VRAM_Blocks`).
  - Preservar ownership exclusivo do mundo na worker thread (VS-18) e desacoplamento de `vox-ui` (VS-25).
  - Não alterar ABI binária de `.vpack`, `.vmod` ou `vox-mod-abi` ao extrair helpers de leitura segura.
  - Builds e testes são validados via GitHub Actions (Regra 17 do `AGENTS.md`), nunca localmente salvo pedido explícito.
  - Nenhum arquivo de produção em `crates/` pode perder validação de limites ou invariantes durante a refatoração.

## 4. Fases

- **Fase 1 — Guardrails, Lints e Governança (`RCQ-01`..`RCQ-03`)**: `[workspace.lints]`, `rustfmt.toml`/`clippy.toml`, checagem no CI e decisão formal sobre `// SAFETY:` vs Regra 0. **Gate**: CI verde com `fmt` e `clippy` configurados em modo não-destrutivo.
- **Fase 2 — Segurança de Tipos, `unwrap()`/`panic!` e Erros (`RCQ-04`..`RCQ-08`)**: leitores binários seguros, remoção de `.unwrap()`/`panic!` em produção, `EngineInitError` com `thiserror`, proteção de handles SSA em `vox-framegraph` e triagem de `let _ =`. **Gate**: 0 `.unwrap()` em leitura binária (`wasm_ecs_runtime.rs`, `format.rs`), 0 `panic!` evitáveis em inicialização/I/O, CI verde.
- **Fase 3 — Auditoria de `unsafe` e Soundness (`RCQ-09`..`RCQ-10`)**: correção de `SdkCell<T>` em `vox-mod-sdk` e revisão/encapsulamento dos maiores focos de `unsafe` Vulkan/FFI. **Gate**: `SdkCell<T>` com invariante formal e sem `clippy::mut_from_ref` injustificado; wrappers seguros criados onde houver repetição.
- **Fase 4 — Decomposição de Funções Gigantes e Supressões (`RCQ-11`..`RCQ-14`)**: quebra modular das 8 maiores funções (`record_world_and_ui_frame`, `render_frame`, `register_ecs_host_functions`, `voxel_gpu::create`, `step_simulation_with_seeder`, `decode_vpack`, `unpack_u64`, `step_and_update`) e remoção dos 60 `#[allow(...)]` de design (`too_many_arguments`, `type_complexity`, `dead_code`). **Gate**: CI verde sem regressão funcional ou de sincronização Vulkan.
- **Fase 5 — Idiomaticidade, Ownership, Concorrência e Nomenclatura (`RCQ-15`..`RCQ-18`)**: redução de `.clone()`, padronização de `get_*`/idioma, revisão de backpressure em `std::sync::mpsc` e redução de `pub` excessivo. **Gate**: CI verde e atualização da documentação raiz.

## 5. Critérios de Aceite

1. Pipeline do GitHub Actions (Windows e Linux) verde com `cargo test --workspace`, `cargo fmt --check` e `cargo clippy --workspace --all-targets`.
2. Zero `.unwrap()` em parsing binário de `.vpack` e memória WASM (`vox-vpack/src/format.rs`, `vox-engine/src/wasm_ecs_runtime.rs`).
3. Zero `panic!` em caminhos recuperáveis de I/O/link de shader (`voxel_gpu.rs`, `voxel_gpu_pipelines.rs`).
4. `vox-framegraph` com `#[must_use]` / proteção contra descarte acidental de handles SSA de `write`/`read_write` em `render_graph_bridge.rs`.
5. `EngineState::new` e helpers de `crates/vox-app/src/voxapp/engine_state.rs` usando erro tipado (`thiserror`) em vez de `Box<dyn std::error::Error>`.
6. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` (`--full-teardown`) validados quando houver execução local autorizada.
7. Sem regressão de frame time nas capturas Tracy (quando solicitadas localmente pelo usuário).
