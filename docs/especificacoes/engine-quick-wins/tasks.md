# engine-quick-wins — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-82t20c`
- **Atualizado em**: 2026-12-25 20:35
- **Próximo passo**: `QWN-01`
- **Bloqueios e achados**: —

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Implementação

- [ ] **QWN-01 — Ligar o worldgen em paralelo com `-O1`**
  - **Depende de**: —
  - **Escopo**: `slang_linker.rs`, `voxel_gpu.rs`, `voxel_gpu_pipelines.rs`. Um processo `slangc` por `WorldgenEntryPoint` ausente do cache, com as mesmas `-conformance`; nível de otimização no hash; cada pipeline usa o módulo do seu ponto de entrada. Se um processo falhar, o erro traz a saída do `slangc` e o diretório temporário é removido.
  - **Validação**: `cargo test --workspace slang_linker` (gerador único, vários geradores, acerto e acerto parcial de cache, `spirv-val` em cada módulo).

- [ ] **QWN-02 — Ativar a validação do Vulkan com `--validation`**
  - **Depende de**: —
  - **Escopo**: `cli.rs`, `context.rs`, `engine_state.rs`; `run_perf_capture.ps1` passa `--validation`, exceto com `-DisableValidation`; `tests/e2e_vs34/common.py` passa `--validation`; aviso no log quando a opção é pedida e a camada não está instalada.
  - **Validação**: `cargo test --workspace cli`; log de execução com e sem a opção.

- [ ] **QWN-03 — Buscar mobs uma vez por lote de chunks descarregados**
  - **Depende de**: —
  - **Escopo**: `mob.rs` e `ecs.rs`. Os mobs dos chunks descarregados no lote são guardados com uma única consulta ao ECS.
  - **Validação**: `cargo test --workspace mob`, incluindo vários chunks no lote, mob fora do lote e chunk descarregado e recarregado no mesmo lote.

## Fase 2 — Validação e documentação

- [ ] **QWN-04 — Validar no jogo e medir**
  - **Depende de**: `QWN-01`..`QWN-03`
  - **Escopo**: comparar o terreno `-O1` e `-O3`, tempo de ligação, `ecs_stateful_sync` no teleporte e quadros com e sem validação.
  - **Validação**: capturas com o replay de teste, `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.

- [ ] **QWN-05 — Atualizar documentação**
  - **Depende de**: `QWN-04`
  - **Escopo**: `AGENTS.md`, `00-especificacao-raiz.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md` e `docs/tracking/backlog.md`.
  - **Validação**: `rg "worldgen_<hash>|--validation" docs AGENTS.md` coerente com o código.
