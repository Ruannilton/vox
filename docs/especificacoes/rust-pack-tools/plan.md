# rust-pack-tools — Plano

## 1. Objetivo

Migrar as ferramentas de empacotamento e inspeção atualmente em Odin (`vox-mod`, `vox-pack` e `vmesh_inspect`) para Rust dentro do workspace Cargo, eliminando a dependência do compilador Odin (e suas bibliotecas STB no Linux) no `vox_cli`, no `tools/vox2vmesh` e no CI Windows/Linux, preservando paridade binária com os formatos `.vmod`, `.vpack` e `.vmesh`.

## 2. Escopo

- Adicionar `encode_vpack`, `texture_mips.rs` e `mesh_builtins.rs` em `crates/vox-vpack`.
- Criar `tools/vox-mod-cli` (`[[bin]] name = "vox-mod"`) portando `tools/vox_mod/main.odin`.
- Criar `tools/vmesh-inspect` (`[[bin]] name = "vmesh-inspect"`) portando `tools/vox2vmesh/vmesh_inspect.odin`.
- Criar `tools/vox-pack-cli` (`[[bin]] name = "vox-pack"`) portando `tools/vox_pack/` (`main.odin`, `resolver.odin`, `prefabs.odin`, `builder.odin`).
- Validar paridade contra `bin/mods/core.vmod`, `bin/game.vpack` e `bin/game.idmap.json` gerados pelo Odin.
- Atualizar `tools/vox_cli/content.py`, `tools/vox2vmesh/build.{bat,sh}`, `.github/workflows/ci.yml` e `tests/e2e_vs34/` para usar os binários Rust e remover o Odin.

### Não escopo

- Alterar o formato binário `.vmod` v1, `.vpack` v16 ou `.vmesh` v2/v3.
- Alterar o conversor C++ `tools/vox2vmesh/vox2vmesh.cpp`.
- Remover os fontes antigos em `tools/vox_mod/`, `tools/vox_pack/` e `tools/vpack/` antes da validação final no CI.

## 3. Contratos e Arquitetura

- **Crates e binários**:
  - `crates/vox-vpack`: `src/texture_mips.rs`, `src/mesh_builtins.rs`, `encode_vpack` em `src/format.rs`.
  - `tools/vox-mod-cli` (`vox-mod`): CLI `vox-mod <dir> -o <saida.vmod>` e `vox-mod --inspect <arquivo.vmod>`.
  - `tools/vmesh-inspect` (`vmesh-inspect`): CLI `vmesh-inspect <arquivo.vmesh> [--json] [--verbose|-v]`.
  - `tools/vox-pack-cli` (`vox-pack`): CLI `vox-pack <mod1.vmod> ... -o <saida.vpack> [--mods ...] [--previous-idmap ...] [--idmap-out ...] [--max-mip-levels N]`.
- **Invariantes e limites**:
  - `encode_vpack(decode_vpack(raw))` deve produzir saída idêntica byte a byte a `raw`.
  - `texture_mip_chain_generate` deve preservar a mesma aritmética inteira/ponto-fixo (Q8) do Odin.
  - `vox-mod` deve coletar as 28 categorias na mesma ordem e ordenação lexicográfica de `tools/vox_mod/main.odin`.
  - Zero comentários no código Rust (exceto máscara de bit).

## 4. Fases

- **Fase 1 — Base em `vox-vpack` e ferramentas menores (`RPK-01`..`RPK-03`)**: `encode_vpack`, `texture_mips.rs`, `mesh_builtins.rs`, `vox-mod-cli` e `vmesh-inspect`.
- **Fase 2 — Migração do `vox-pack` para Rust (`RPK-04`..`RPK-06`)**: CLI, `resolver.rs`, `prefabs.rs`, `builder.rs` e validação de paridade do `game.vpack` / `game.idmap.json`.
- **Fase 3 — Integração no ecossistema e remoção do Odin (`RPK-07`..`RPK-08`)**: troca no `vox_cli`, `tools/vox2vmesh`, CI Windows/Linux e validação final.

## 5. Critérios de Aceite

1. Paridade byte a byte de `encode_vpack(decode_vpack(bin/game.vpack))`, mipmaps e `vox-mod mods/core`.
2. `vmesh-inspect` decodifica `.vmesh` reais em modo texto e `--json`.
3. `vox-pack` Rust gera `game.vpack` e `game.idmap.json` compatíveis e validados por `decode_vpack` e pelo jogo.
4. `vox build`, `vox test --no-fail-fast`, `vox perf` e CI Linux/Windows verdes sem Odin.
