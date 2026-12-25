# build-cli — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-4tcdk5`
- **Atualizado em**: 2026-12-25 16:00
- **Próximo passo**: validar
- **Bloqueios e achados**: —

## Fase 1 — Comando

- [ ] **BCL-01 — Criar o comando `vox` com etapas incrementais**
  - **Depende de**: —
  - **Escopo**: `vox.bat`, `tools/vox_cli/`, remoção dos três `.bat` da raiz.
  - **Validação**: `python -m unittest discover -s tools/vox_cli/tests`; `vox build` duas vezes, a segunda sem recompilar.
- [ ] **BCL-02 — Incrementar a versão só no `vox-app`**
  - **Depende de**: —
  - **Escopo**: `Cargo.toml`, `crates/vox-app/Cargo.toml`, `tools/git-hooks/pre-commit`.
  - **Validação**: commit seguido de `vox build` compila apenas `vulkan-engine`.
- [ ] **BCL-03 — Limpar a `target` com confirmação**
  - **Depende de**: `BCL-01`
  - **Escopo**: `tools/vox_cli/cleanup.py`.
  - **Validação**: `vox clean` sem resposta não apaga; com confirmação, o build seguinte funciona.
- [ ] **BCL-04 — Usar o mesmo build na captura de performance e atualizar a documentação**
  - **Depende de**: `BCL-01`
  - **Escopo**: `run_perf_capture.ps1`, `AGENTS.md`, `CLAUDE.md`, `docs/`, skill `vox-performance-analysis`.
  - **Validação**: `vox perf -OutputName build_cli` gera o trace.
