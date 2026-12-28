# rust-pack-tools — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/linux-compatibility`
- **Atualizado em**: 2026-12-28 16:12
- **Próximo passo**: `RPK-04` (`tools/vox-pack-cli` — CLI e `resolver.rs`)
- **Bloqueios e achados**: Etapa A validada com paridade byte a byte contra os artefatos Odin:
  - `encode_vpack_round_trips_real_game_vpack_byte_exact`: OK
  - `texture_mip_chain_generate_matches_game_vpack_byte_exact`: OK
  - `vox_mod_cli_matches_core_vmod_byte_exact`: OK
  - `vmesh_inspect_decodes_real_core_vmesh`: OK

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo).
- Nunca incluir `docs/tracking/backlog.md`, `mods/core/ecs/core.wasm` ou `crates/vox-engine/cache/wasm/*` em commits.

---

## Fase 1 — Base em `vox-vpack` e ferramentas menores

- [x] **RPK-01 — Adicionar `encode_vpack`, `texture_mips.rs` e `mesh_builtins.rs` em `crates/vox-vpack`**
  - **Depende de**: —
  - **Escopo**: `crates/vox-vpack/src/texture_mips.rs`, `crates/vox-vpack/src/mesh_builtins.rs`, `encode_vpack` em `crates/vox-vpack/src/format.rs` e exports em `lib.rs`.
  - **Validação**: testes unitários de round-trip byte a byte contra `bin/game.vpack` e paridade dos mipmaps.

- [x] **RPK-02 — Criar `tools/vox-mod-cli` (`vox-mod`)**
  - **Depende de**: `RPK-01`
  - **Escopo**: `Cargo.toml`, `tools/vox-mod-cli/Cargo.toml` e `tools/vox-mod-cli/src/main.rs`.
  - **Validação**: `vox-mod mods/core -o target/test_core.vmod` idêntico byte a byte a `bin/mods/core.vmod`.

- [x] **RPK-03 — Criar `tools/vmesh-inspect` (`vmesh-inspect`)**
  - **Depende de**: `RPK-01`
  - **Escopo**: `Cargo.toml`, `tools/vmesh-inspect/Cargo.toml` e `tools/vmesh-inspect/src/main.rs`.
  - **Validação**: inspeção texto e `--json` de um `.vmesh` real em `mods/core/meshes/`.

---

## Fase 2 — Migração do `vox-pack` para Rust

- [ ] **RPK-04 — Criar `tools/vox-pack-cli` (CLI e `resolver.rs`)**
  - **Depende de**: `RPK-01`
  - **Escopo**: `tools/vox-pack-cli/Cargo.toml`, `src/main.rs`, `src/resolver.rs`.
  - **Validação**: compilação limpa e testes de resolução.

- [ ] **RPK-05 — Portar `prefabs.rs` e `builder.rs` no `vox-pack-cli`**
  - **Depende de**: `RPK-04`
  - **Escopo**: `tools/vox-pack-cli/src/prefabs.rs` e `src/builder.rs`.
  - **Validação**: compilação limpa e execução sobre `bin/mods/core.vmod`.

- [ ] **RPK-06 — Validar paridade do `game.vpack` e `game.idmap.json`**
  - **Depende de**: `RPK-05`
  - **Escopo**: comparação contra o artefato Odin + `decode_vpack` + testes do workspace.
  - **Validação**: paridade verificada e `vox test --no-fail-fast` verde.

---

## Fase 3 — Integração no ecossistema e remoção do Odin

- [ ] **RPK-07 — Atualizar `vox_cli`, `tools/vox2vmesh`, CI e `tests/e2e_vs34/` para usar Rust**
  - **Depende de**: `RPK-02`, `RPK-03`, `RPK-06`
  - **Escopo**: `tools/vox_cli/content.py`, `tools/vox2vmesh/build.{bat,sh}`, `.github/workflows/ci.yml` e `tests/e2e_vs34/common.py`.
  - **Validação**: `python tools/vox_cli/tests/test_vox_cli.py` verde e sem dependência do Odin.

- [ ] **RPK-08 — Validação final (`vox build`, `vox test`, `vox perf` e CI)**
  - **Depende de**: `RPK-07`
  - **Escopo**: execução completa no Windows, push e confirmação do CI em Windows e Linux.
  - **Validação**: `0 VUIDs`, `untracked_frees = 0`, CI verde.
