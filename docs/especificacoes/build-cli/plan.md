# build-cli — Plano

## 1. Objetivo

Um único comando `vox` compila, executa, testa, mede e limpa o projeto, recompilando apenas o que mudou.

## 2. Escopo

- Comando `vox` (`run`, `tracy`, `build`, `studio`, `perf`, `test`, `clean`) no lugar de `run.bat`, `run_tracy.bat` e `run_mod_studio.bat`.
- Shaders, ferramentas Odin e pacotes de mods incrementais; shaders em paralelo.
- Versão incrementada somente em `crates/vox-app`.
- Limpeza da `target` com prévia e confirmação.

### Não escopo

- `tools/build_tracy_client.bat`, `tools/vox2vmesh/build.bat` e os scripts de `tools/sim/`.
- Limpeza de `bin/debug/`.

## 3. Contratos e Arquitetura

- **Módulos**: `vox.bat`, `tools/vox_cli/` (`commands`, `shaders`, `content`, `engine`, `cleanup`, `incremental`, `project`), `run_perf_capture.ps1`, `tools/git-hooks/pre-commit`, `Cargo.toml`, `crates/vox-app/Cargo.toml`.
- **`BuildStep`**: nome, comando, entradas, saídas e `depfile` opcional. Uma nova etapa de build é um novo `BuildStep`.
- **Invariantes**: o SPIR-V gerado é idêntico ao dos scripts anteriores; etapa com erro nunca é registrada como em dia; `clean` não roda durante um build do Cargo nem apaga sem confirmação ou `--yes`.

## 4. Fases

- **Fase 1 — Comando (`BCL-01`..`BCL-04`)**: build incremental, versão, limpeza e documentação.

## 5. Critérios de Aceite

1. Testes de `tools/vox_cli/tests` verdes.
2. Build repetido sem mudanças não recompila shaders, pacotes nem crates.
3. Um commit recompila somente o `vox-app`.
