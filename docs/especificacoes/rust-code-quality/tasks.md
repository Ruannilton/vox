# rust-code-quality — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/rust-code-quality`
- **Atualizado em**: 2026-12-29 18:05
- **Próximo passo**: Concluído — PR [#51](https://github.com/Ruannilton/vox/pull/51) pronto para revisão/merge; evoluções incrementais registradas em `BLK-121` e `BLK-122`.
- **Bloqueios e achados**:
  - CI verde no run [`52607795183`](https://github.com/Ruannilton/vox/actions/runs/52607795183) (commit `d4a53e5`): `Build e testes (Linux)` ✓ 21m1s e `Build e testes (Windows)` ✓ 26m2s, `unreachable_pub = 0`, 0 falhas em `Testes Rust` e `Testes do comando vox`.
  - Fase 1 (`RCQ-01`, `RCQ-02`): `[workspace.lints]` configurado em `Cargo.toml` e herdado pelos 13 crates de `crates/`, `rustfmt.toml` (`newline_style = "Native"`), `clippy.toml` e etapas `cargo fmt --check` + `cargo clippy --workspace --all-targets` adicionadas em `.github/workflows/ci.yml`.
  - Fase 2 (`RCQ-04`..`RCQ-08`): 0 `.try_into().unwrap()` em produção em `wasm_ecs_runtime.rs` e `vox-vpack/src/format.rs` (mais 6 extras removidos e testes unitários de truncamento adicionados); 0 `panic!` em `voxel_gpu.rs` (`VoxelGpuError`) e `voxel_gpu_pipelines.rs`; `EngineInitError` (`thiserror`) em `engine_state.rs`; `#[must_use]`/`debug_assert!` em `vox-framegraph`; 3 bugs reais de SSA corrigidos em `render_graph_bridge/` (`chunk_emitter_masks`, `hiz_pyramid`, `subvoxel_hash_build`); `let _ =` triados em `wasm_ecs_runtime.rs` e `voxapp.rs`.
  - Fase 3 (`RCQ-09`, `RCQ-10`): `SdkCell<T>` protegido com `AtomicBool` (reentrância/concorrência) e `CMD_CURSOR`/`NEXT_TEMP_ENTITY_ID` convertidos para atomics (`mut_from_ref` removido); `AbiFluidSample` com `Pod, Zeroable`; helpers seguros `GpuBuffer::{write_bytes, write_pod, zero_bytes}`, `submit_one_time_on_queue`, `create_graphics_pipeline`, `cstr_from_vulkan_name` e `query_physical_device_features2` com comentários `// SAFETY:`.
  - Fase 4 (`RCQ-11`..`RCQ-14`): `render_graph_bridge.rs` convertido em módulo `render_graph_bridge/{mod.rs, commands.rs}` (22 funções auxiliares promovidas para `pub(super) fn`); `register_ecs_host_functions` decomposto em 8 helpers por domínio (41 `linker.func_wrap(` preservados); `on_pass_begin`/`on_pass_end` de `render_frame` tabelados em `pass_telemetry_begin_spec`/`pass_telemetry_end_slot` (-512 linhas); `VoxelGpu::create` decomposto em `create_command_pools` e `create_mob_gpu_buffers` (com `mob_atlas_table.write_pod`); `decode_vpack`, `step_simulation_with_seeder` e `step_and_update` (`ensure_world_handles`, `sync_physics_colliders_for_step`) decompostos; **0** `#[allow(clippy::type_complexity)]` e **0** `#[allow(dead_code)]` em produção (incluindo `SystemRunner`/`EditGuardRunner` em `vox-mod-sdk`); 4 sistemas ECS migrados para `#[derive(SystemParam)]` (`mob_utility_ai_system`, `mob_spawning_system`, `mob_reproduction_system`, `flora_ticker_apply_system`). Achado: `vox-mod-abi/src/lib.rs::unpack_u64` tem apenas 6 linhas.
  - Fase 5 (`RCQ-15`..`RCQ-18`): `decode_string_pairs` em `vox-vpack/src/format.rs` (44 → 2 `.clone()` em produção); clones redundantes removidos em `vox-ui/src/{input,runtime}.rs`, `wasm_ecs_runtime.rs`, `voxel_multiblock.rs` e `vox-launcher-core/src/resolver.rs`; todos os 13 métodos `get_*` internos renomeados em `crates/` (0 call sites obsoletos em `crates/` e `tools/`); backpressure seguro em `physics_world.rs`, `wind_field.rs`, `world_save/{catalog,writer}.rs`, `world_regions.rs`, `voxel_engine.rs` e `voxel_fluid_worker.rs`; 8 `unreachable_pub` de `vox-app` restringidos para `pub(crate)`/`pub(super)` (`unreachable_pub = 0`); docs atualizados (`00-especificacao-raiz.md`, `manual-tecnico.md`, `backlog.md` com `BLK-121` e `BLK-122`).
  - Correção do teste `core_cacto_ecs_breaks_only_cactus_blocks_above`: preservados `pending_components` e `pending_messages` em `WasmEcsManager::load_and_schedule_module` (consultados em runtime por `register_component`/`register_message` após `init_phase = false`).
  - Nenhum build ou teste local foi executado (Regra 17 do `AGENTS.md`).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar no CI do GitHub Actions (Regra 17 do `AGENTS.md`: não executar build nem testes localmente salvo pedido explícito).
- Respeitar as regras do `AGENTS.md` (Regra 0 com exceções para máscara de bit e `// SAFETY:`, ordem de organização, visibilidade mínima, nomes legíveis e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Guardrails, Lints e Governança

- [x] **RCQ-01 — Configurar `[workspace.lints]`, `clippy.toml` e `rustfmt.toml`**
  - **Depende de**: —
  - **Escopo**: adicionar `[workspace.lints.rust]` (ex.: `unsafe_code = "warn"` ou por crate, `unreachable_pub = "warn"`) e `[workspace.lints.clippy]` (`all = "warn"`, avaliar subconjunto útil de `pedantic` sem ruído excessivo) no `Cargo.toml` raiz; herdar com `[lints] workspace = true` nos crates de `crates/`; criar `clippy.toml` e `rustfmt.toml` mínimos.
  - **Validação**: workflow do GitHub Actions sem erro de manifesto e lista de warnings registrada para as próximas fases.

- [x] **RCQ-02 — Integrar `cargo fmt --check` e `cargo clippy` no CI**
  - **Depende de**: `RCQ-01`
  - **Escopo**: atualizar `.github/workflows/ci.yml` (Windows e Linux) para rodar `cargo fmt --check` e `cargo clippy --workspace --all-targets` (inicialmente com relatório/warnings, endurecendo para `-D warnings` ao fim das fases 2–5).
  - **Validação**: execução verde do pipeline no GitHub Actions.

- [x] **RCQ-03 — Definir exceção de governança para `// SAFETY:` vs Regra 0**
  - **Depende de**: —
  - **Escopo**: decidir com o Ruan se `AGENTS.md` Regra 0 permite comentários `// SAFETY:` (além de máscara de bit) para atender `unsafe-checker` nos 804 usos de `unsafe` em produção, e auditar as 99 linhas `//` existentes fora de testes em `crates/`.
  - **Validação**: decisão registrada em `AGENTS.md` (exceção para `// SAFETY:` aprovada pelo Ruan em 2026-12-29) e neste `tasks.md`. Auditoria das 99 linhas `//` remanescentes será feita durante as refatorações das Fases 2–5.

---

## Fase 2 — Segurança de Tipos, `unwrap()`/`panic!` e Erros

- [x] **RCQ-04 — Substituir 43 `.unwrap()` de leitura binária por helpers checados**
  - **Depende de**: `RCQ-01`
  - **Escopo**: criar helpers pequenos e reutilizáveis (`read_u32_le`, `read_u64_le`, `read_i32_le`, `read_f32_le` usando `bytes.get(offset..offset + N)` / `try_into()` mapeado para erro tipado) e substituir os 22 `.unwrap()` em `crates/vox-engine/src/wasm_ecs_runtime.rs` (linhas 268–336, 952, 980, 1296, 3181) e os 21 `.unwrap()` em `crates/vox-vpack/src/format.rs` (linhas 476, 1757–2061).
  - **Validação**: busca por `\.try_into\(\)\.unwrap\(\)` retorna 0 em produção nesses arquivos; testes unitários de `.vpack` truncado/inválido e memória WASM no CI passam.

- [x] **RCQ-05 — Eliminar `.unwrap()` e `panic!` restantes em produção**
  - **Depende de**: `RCQ-01`
  - **Escopo**:
    - `crates/vox-engine/src/voxel_lod.rs:532,1500-1501`: substituir `.pop().unwrap()` por `swap_remove(index)` ou invariante explícita em `visible_remove` / `submitted_batches`.
    - `crates/vox-engine/src/voxel_worker.rs:602,1629`: mesmo tratamento de `pop().unwrap()`.
    - `crates/vox-engine/src/wasm_ecs_runtime.rs:1013,1028`: eliminar `last_mut().unwrap()` em `u32_index_mut` e `u64_index_mut` retornando por índice ou `entry`.
    - `crates/vox-engine/src/vulkan/context.rs:160-161`: trocar `CString::new("Vox Engine").unwrap()` por literal `c"Vox Engine"`.
    - `crates/vox-engine/src/voxel_gpu.rs:1093`: propagar erro via `?` em vez de `panic!` quando `link_worldgen_shaders` falhar.
    - `crates/vox-engine/src/voxel_gpu_pipelines.rs:497`: retornar erro de leitura SPIR-V em vez de `panic!`.
  - **Validação**: 0 ocorrências de `panic!` recuperável nos arquivos citados e CI verde.

- [x] **RCQ-06 — Tipar erros de inicialização em `engine_state.rs` com `thiserror`**
  - **Depende de**: `RCQ-01`
  - **Escopo**: substituir as 19 assinaturas `Result<_, Box<dyn std::error::Error>>` em `crates/vox-app/src/voxapp/engine_state.rs` por um enum `EngineInitError` com `#[derive(Debug, thiserror::Error)]` (crate `thiserror = "2.0"` já disponível no workspace), preservando mensagens de contexto por etapa.
  - **Validação**: 0 `Box<dyn std::error::Error>` em `crates/vox-app/src/voxapp/engine_state.rs` e CI verde.

- [x] **RCQ-07 — Endurecer `vox-framegraph` contra descarte de handles SSA**
  - **Depende de**: `RCQ-01`
  - **Escopo**: revisar `read`, `write` e `read_write` em `crates/vox-framegraph/src/builder.rs:278-337`: adicionar `#[must_use]` (ou `Result` / `debug_assert!` no lugar do retorno silencioso de `INVALID_RESOURCE`), e auditar os `let _ = graph.read_write(...)` / `let _ = graph.write(...)` em `crates/vox-engine/src/render_graph_bridge.rs` (dentro dos 276 `let _ =` do arquivo), garantindo que passes subsequentes consumam o `ResourceHandle` atualizado quando aplicável.
  - **Validação**: testes unitários de `vox-framegraph` no CI verdes; quando validado localmente pelo usuário, confirmar `0 VUIDs` com `--validation`.

- [x] **RCQ-08 — Triagem de `let _ =` em `wasm_ecs_runtime.rs`, `ecs.rs` e `voxapp.rs`**
  - **Depende de**: `RCQ-07`
  - **Escopo**: revisar os `let _ =` em `crates/vox-engine/src/wasm_ecs_runtime.rs` (28), `crates/vox-engine/src/ecs.rs` (15) e `crates/vox-app/src/voxapp.rs` (13), propagando ou logando erros (`tracing::warn!`) quando o descarte ocultar falha real.
  - **Validação**: CI verde sem warnings novos.

---

## Fase 3 — Auditoria de `unsafe` e Soundness

- [x] **RCQ-09 — Auditar e restringir `SdkCell<T>` em `vox-mod-sdk`**
  - **Depende de**: `RCQ-03`
  - **Escopo**: revisar `crates/vox-mod-sdk/src/lib.rs:30-46` (`unsafe impl<T> Sync for SdkCell<T>` e `#[allow(clippy::mut_from_ref)] unsafe fn get_mut`), garantindo escopo mínimo de acesso mutável, ausência de aliasing/reentrância em `REFLECT_BLOB` e demais statics, e avaliar `Sync` somente quando `T: Send` ou `#[cfg(target_arch = "wasm32")]`.
  - **Validação**: testes de `vox-mod-sdk` e `wasm_ecs_runtime` verdes no CI; 0 uso injustificado de `clippy::mut_from_ref`.

- [x] **RCQ-10 — Revisar e encapsular hotspots de `unsafe` Vulkan/FFI**
  - **Depende de**: `RCQ-03`
  - **Escopo**: revisar por prioridade os arquivos com maior densidade de `unsafe`: `render_graph_bridge.rs` (293), `vox-mod-sdk/src/lib.rs` (111), `vulkan/context.rs` (53), `vox-ui/src/backend.rs` (50), `voxel_gpu.rs` (21), `voxel_gpu_pipelines.rs` (19), `wasm_ecs_runtime.rs` (19) e `vulkan/buffer.rs` (18); extrair helpers seguros para chamadas repetidas da API `ash`/`vk-mem` e adicionar `// SAFETY:` conforme `RCQ-03`.
  - **Validação**: redução mensurável de blocos `unsafe` duplicados e CI verde; `untracked_frees = 0` preservado na validação local quando solicitada.

---

## Fase 4 — Decomposição de Funções Gigantes e Supressões

- [x] **RCQ-11 — Decompor `record_world_and_ui_frame` e `render_graph_bridge.rs`**
  - **Depende de**: `RCQ-07`, `RCQ-10`
  - **Escopo**: quebrar `crates/vox-engine/src/render_graph_bridge.rs` (6.851 linhas; função `record_world_and_ui_frame` com 4.993 linhas na linha 410) em submódulos/funções coesas por etapa de passe (culling/LOD, fluidos, malha, iluminação/RT, pós-processamento/UI) e substituir os 18 `#[allow(clippy::too_many_arguments)]` por structs de contexto.
  - **Validação**: CI verde; nenhuma função acima de ~250 linhas em `render_graph_bridge/`; comportamento visual preservado.

- [x] **RCQ-12 — Decompor `render_frame` e `register_ecs_host_functions`**
  - **Depende de**: `RCQ-04`
  - **Escopo**: dividir `crates/vox-app/src/voxapp.rs:406` (`render_frame`, 1.413 linhas) e `crates/vox-engine/src/wasm_ecs_runtime.rs:3067` (`register_ecs_host_functions`, 1.393 linhas) em funções menores agrupadas por responsabilidade.
  - **Validação**: CI verde sem mudança de comportamento.

- [x] **RCQ-13 — Decompor demais funções monolíticas (> 600 linhas)**
  - **Depende de**: `RCQ-04`, `RCQ-05`
  - **Escopo**: refatorar `voxel_gpu.rs::create` (995L), `voxel_fluid.rs::step_simulation_with_seeder` (855L), `vox-vpack/src/format.rs::decode_vpack` (795L), `vox-mod-abi/src/lib.rs::unpack_u64` (741L) e `ecs.rs::step_and_update` (605L) em helpers legíveis e testáveis isoladamente.
  - **Validação**: CI verde; testes unitários existentes de cada módulo passando.

- [x] **RCQ-14 — Remover `#[allow(too_many_arguments)]`, `type_complexity` e `dead_code`**
  - **Depende de**: `RCQ-11`
  - **Escopo**: eliminar os 33 `#[allow(clippy::too_many_arguments)]` restantes fora de `render_graph_bridge.rs`, os 5 `#[allow(clippy::type_complexity)]` (`mob_aquatic.rs:95,211`, `mob_herd.rs:29`, `mob_ai/mod.rs:73,442`) via type aliases ou `SystemParam`, e remover ou justificar os `#[allow(dead_code)]` (`voxel_gpu_uploads.rs:713`, `debug/journal/mod.rs:336,342`, `vox-tracy/src/memory.rs:502`, `vox-vpack/src/vegetation.rs:226` — 3 em produção antes de `#[cfg(test)]`, 5 no total).
  - **Validação**: CI verde com queda drástica de `#[allow(...)]` em `crates/`.

---

## Fase 5 — Idiomaticidade, Ownership, Concorrência e Nomenclatura

- [x] **RCQ-15 — Reduzir `.clone()` desnecessários nos top hotspots**
  - **Depende de**: `RCQ-12`, `RCQ-13`
  - **Escopo**: revisar `wasm_ecs_runtime.rs` (48), `vox-vpack/src/format.rs` (44), `vox-ui/src/input.rs` (25), `vox-ui/src/runtime.rs` (24), `voxel_multiblock.rs` (20) e `vox-launcher-core/src/resolver.rs` (19), substituindo clones evitáveis por referências (`&T`, `&[T]`, `&str`, `Cow<str>`) ou `move`.
  - **Validação**: CI verde e redução verificada da contagem de `.clone()` nos arquivos alvo.

- [x] **RCQ-16 — Padronizar nomenclatura (`get_*` e idioma)**
  - **Depende de**: `RCQ-01`
  - **Escopo**: remover prefixo `get_` dos métodos internos (`camera.rs:85`, `subvoxel_pool.rs`, `voxel_multiblock.rs`, `vox-framegraph/src/builder.rs`, etc.) conforme `coding-guidelines`, preservando compatibilidade onde fizer parte da API pública de `vox-mod-sdk`; uniformizar gradualmente campos mistos PT/EN em `vox-vpack/src/format.rs` (`semente`, `num_biomas`, `forca_distorcao`, etc.).
  - **Validação**: CI verde (incluindo compilação de mods e ferramentas).

- [x] **RCQ-17 — Revisar backpressure em canais `std::sync::mpsc`**
  - **Depende de**: `RCQ-01`
  - **Escopo**: auditar os 8 módulos que usam `std::sync::mpsc` (`debug/api/mailbox.rs`, `physics_world.rs`, `voxel_engine.rs`, `voxel_fluid_worker.rs`, `wind_field.rs`, `world_regions.rs`, `world_save/catalog.rs`, `world_save/writer.rs`); garantir canais limitados (`sync_channel`) onde houver risco de fila crescer sem limite.
  - **Validação**: CI verde e testes de concorrência/streaming existentes passando.

- [x] **RCQ-18 — Reduzir visibilidade `pub` excessiva e atualizar documentação**
  - **Depende de**: `RCQ-14`, `RCQ-15`, `RCQ-16`
  - **Escopo**: usar warnings de `unreachable_pub` (de `RCQ-01`) para rebaixar funções `pub` (atualmente 1.299) não usadas fora do próprio crate para `pub(crate)` ou privadas (Regra 10 do `AGENTS.md`). Ao final, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: CI verde no GitHub Actions com `clippy` em modo estrito nos módulos migrados.
