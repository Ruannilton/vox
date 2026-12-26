# engine-quick-wins — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-82t20c`
- **Atualizado em**: 2026-12-25 22:20
- **Próximo passo**: revisar e integrar à `main`
- **Bloqueios e achados**:
  - Ligação do worldgen sem cache: 29,5 s antes e 3,5 s depois (RTX 3050 Laptop, i5-11400H). O terreno `-O1` e `-O3` é idêntico nos 106 chunks comparados.
  - `ecs_stateful_sync` no teleporte, maior quadro de cada captura: 44 a 58 ms antes (4 capturas) e 5 a 34 ms depois (3 capturas).
  - `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`. No encerramento rápido, algumas capturas mostram de 1 a 8 liberações de RAM não rastreadas, também na versão anterior.
  - A primeira abertura depois de mudar os shaders ainda espera o driver compilar os pipelines (8 a 17 s nesta placa), como antes.
  - A suíte `tests/e2e_vs34` tem 37 de 81 testes falhando; as falhas vistas são de expectativas antigas (`.vpack` v2, versão lida do `Cargo.toml` da raiz, documentos movidos) ou de tempo esgotado em `cargo test -p`. Não foi comparada com a `main`.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Implementação

- [x] **QWN-01 — Ligar o worldgen em paralelo com `-O1`**
  - **Depende de**: —
  - **Escopo**: `slang_linker.rs`, `voxel_gpu.rs`, `voxel_gpu_pipelines.rs`. Um processo `slangc` por `WorldgenEntryPoint` ausente do cache, com as mesmas `-conformance`; nível de otimização no hash; cada pipeline usa o módulo do seu ponto de entrada. Se um processo falhar, o erro traz a saída do `slangc` e o diretório temporário é removido.
  - **Validação**: `cargo test --workspace slang_linker` (gerador único, vários geradores, acerto e acerto parcial de cache, `spirv-val` em cada módulo).

- [x] **QWN-02 — Ativar a validação do Vulkan com `--validation`**
  - **Depende de**: —
  - **Escopo**: `cli.rs`, `context.rs`, `engine_state.rs`; `run_perf_capture.ps1` passa `--validation`, exceto com `-DisableValidation`; `tests/e2e_vs34/common.py` passa `--validation`; aviso no log quando a opção é pedida e a camada não está instalada.
  - **Validação**: `cargo test --workspace cli`; log de execução com e sem a opção.

- [x] **QWN-03 — Buscar mobs uma vez por lote de chunks descarregados**
  - **Depende de**: —
  - **Escopo**: `mob.rs` e `ecs.rs`. Os mobs dos chunks descarregados no lote são guardados com uma única consulta ao ECS.
  - **Validação**: `cargo test --workspace mob`, incluindo vários chunks no lote, mob fora do lote e chunk descarregado e recarregado no mesmo lote.

## Fase 2 — Validação e documentação

- [x] **QWN-04 — Validar no jogo e medir**
  - **Depende de**: `QWN-01`..`QWN-03`
  - **Escopo**: comparar o terreno `-O1` e `-O3`, tempo de ligação, `ecs_stateful_sync` no teleporte e quadros com e sem validação.
  - **Validação**: capturas com o replay de teste, `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.

- [x] **QWN-05 — Atualizar documentação**
  - **Depende de**: `QWN-04`
  - **Escopo**: `AGENTS.md`, `00-especificacao-raiz.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md` e `docs/tracking/backlog.md`.
  - **Validação**: `rg "worldgen_<hash>|--validation" docs AGENTS.md` coerente com o código.
