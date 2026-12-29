# cpu-job-system — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/cpu-job-system`
- **Atualizado em**: 2026-12-29
- **Próximo passo**: validar `JOB-01`..`JOB-06` no CI do GitHub Actions (Windows e Linux) e marcar `[x]` após o pipeline verde; quando solicitado localmente, rodar captura Tracy (`vox perf`) para comparar `fluid_pack_delta`
- **Bloqueios e achados**: código, testes unitários e documentação de `JOB-01`..`JOB-06` implementados na branch `antigravity/cpu-job-system`. Builds e testes locais não foram executados (regra 17 do `AGENTS.md`). Migrações futuras registradas em `docs/tracking/backlog.md` como `BLK-120`.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar (CI do GitHub Actions — não rodar build/testes locais sem pedido explícito do usuário, regra 17 do `AGENTS.md`).
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Infraestrutura do Pool

- [ ] **JOB-01 — Criar módulo `job_system.rs` com pool próprio**
  - **Depende de**: —
  - **Escopo**: criar `crates/vox-engine/src/job_system.rs` e registrar em `crates/vox-engine/src/lib.rs`. Implementar `JobPriority` (`Interactive`, `Simulation`, `Background`), `JobSystem` (`new`, `default_for_machine`, `worker_count`, `submit`, `parallel_map`, `shutdown` + `Drop`), threads nomeadas (`vox-job-<n>`) e zones Tracy (`vox_tracy::zone_span`) na execução. Incluir *work-helping* na thread chamadora durante `parallel_map`.
  - **Validação**: CI verde (compilação sem warnings em `dev` e com `--features tracy`).

- [ ] **JOB-02 — Escrever testes unitários do `JobSystem`**
  - **Depende de**: `JOB-01`
  - **Escopo**: adicionar `#[cfg(test)] mod tests` em `job_system.rs` cobrindo: ordem de prioridade (`Interactive` antes de `Simulation` e `Background`), `parallel_map` preservando ordem exata dos resultados, entradas vazias e menores que `min_batch`, execução concorrente real e `shutdown()` idempotente sem threads penduradas.
  - **Validação**: CI verde nos testes de `job_system::tests`.

---

## Fase 2 — Integração na Engine

- [ ] **JOB-03 — Instanciar `JobSystem` no ciclo de vida da engine**
  - **Depende de**: `JOB-02`
  - **Escopo**: criar `Arc<JobSystem>` em `crates/vox-engine/src/voxel_engine.rs`, passar uma referência clonada para `spawn_fluid_worker` em `voxel_fluid_worker.rs` (atualizando também o teste em `voxel_fluid_worker.rs` que chama `spawn_fluid_worker`) e chamar `job_system.shutdown()` explicitamente no teardown da engine após parar a `vox-fluid-sim` e antes de finalizar o Tracy.
  - **Validação**: CI verde; se solicitado localmente, validar `--validation --full-teardown` com `0 VUIDs` e `untracked_frees = 0`.

---

## Fase 3 — Migração de `pack_fluid_page_y_to_x`

- [ ] **JOB-04 — Paralelizar empacotamento de páginas densas em `voxel_fluid_worker.rs`**
  - **Depende de**: `JOB-03`
  - **Escopo**: no bloco `fluid_pack_delta` de `crates/vox-engine/src/voxel_fluid_worker.rs`, coletar os chunks `FluidChunkStorage::Dense(page_index)` e empacotá-los via `job_system.parallel_map(JobPriority::Simulation, ...)` com threshold de fallback sequencial (ex.: `PACK_PARALLEL_THRESHOLD = 3`). Fazer o *commit* em `bridge.gpu_deltas` e `snapshot_state.chunks` na thread `vox-fluid-sim` preservando a ordem original. Instrumentar com zone Tracy `job_pack_fluid_page`.
  - **Validação**: CI verde sem warnings e sem alterações na lógica de simulação ou `FluidGpuDelta`.

- [ ] **JOB-05 — Validar paridade bit-exata do empacotamento paralelo**
  - **Depende de**: `JOB-04`
  - **Escopo**: adicionar teste unitário garantindo que o lote empacotado via `JobSystem` produz `occupancy` e `cells` idênticos ao loop sequencial de `pack_fluid_page_y_to_x`, inclusive acima e abaixo do threshold paralelo.
  - **Validação**: CI verde no teste de paridade em `voxel_fluid_worker::tests`.

---

## Fase 4 — Validação e Documentação

- [ ] **JOB-06 — Consolidar documentação e backlog de evoluções futuras**
  - **Depende de**: `JOB-05`
  - **Escopo**: atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md` e registrar em `docs/tracking/backlog.md` as migrações futuras para o `JobSystem` (solver de fluidos em 2 fases, `audit_sleeping_frontiers`, `solid_sources.snapshot`, `chunk_ticker`, `flora_tickers`, `voxel_wind`/`wind_field`, `voxel_sky_exposure`/`voxel_light` e unificação de `voxel_hydrology_stream`). Quando solicitado localmente, rodar captura Tracy (`vox perf`) para comparar `fluid_pack_delta`.
  - **Validação**: documentos consistentes e branch enviada com CI verde.
