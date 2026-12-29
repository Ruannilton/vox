# cpu-job-system — Plano

## 1. Objetivo

Introduzir um pool próprio de threads (`job_system`) em `crates/vox-engine` com suporte a prioridades e execução *fork-join* determinística, instrumentado com Tracy, e migrar inicialmente apenas o empacotamento paralelo de páginas de fluido (`pack_fluid_page_y_to_x`) em `voxel_fluid_worker.rs`.

## 2. Escopo

- Módulo `crates/vox-engine/src/job_system.rs` com pool próprio baseado em `std::thread` e `parking_lot::{Mutex, Condvar}` (sem novas dependências externas).
- Classes de prioridade (`Interactive`, `Simulation`, `Background`), dimensionamento automático de workers (com reserva para main thread e `voxel_worker`), nomes de thread legíveis e *graceful shutdown* sem vazamentos.
- Primitiva `parallel_for` / `scope` bloqueante (*fork-join*) preservando a ordem determinística de saída.
- Instrumentação Tracy nas threads de trabalho e no despacho/execução de jobs (`job_dispatch`, `job_pack_fluid_page`, `fluid_pack_delta`).
- Criação/injeção do `Arc<JobSystem>` no ciclo de vida da engine (`voxel_engine.rs` → `spawn_fluid_worker`).
- Migração exclusiva de `pack_fluid_page_y_to_x` no bloco de publicação de deltas sujos em `voxel_fluid_worker.rs`, mantendo fallback sequencial quando houver poucos chunks (ex.: `<= 2`) para evitar overhead de sincronização.
- Testes unitários cobrindo execução, ordem determinística, prioridades, lotes vazios/pequenos, propagação de pânico controlada e *shutdown* limpo.

### Não escopo (Evolução futura)

- Paralelização do cálculo de fluxo do solver de fluidos (`step_simulation_with_seeder`), em 2 fases (*map* por chunk/brick em buffer local → *reduce* ordenado).
- Paralelização de `audit_sleeping_frontiers` e `solid_sources.snapshot` em `voxel_fluid_worker.rs`.
- Migração de `WaterBody` (`voxel_fluid_bodies.rs`) e hidratação sob demanda (`hydrate_or_reserve_chunk`) — permanecem seriais.
- Migração de outros sistemas de ambiente CPU:
  - `chunk_ticker.rs` e `flora_tickers.rs`;
  - `voxel_wind.rs` e `wind_field.rs`;
  - `voxel_sky_exposure.rs`, `voxel_light.rs` e `voxel_entity_light.rs`;
  - `voxel_hydrology_stream.rs` (unificação com a fila `Background`).
- Work-stealing lock-free por thread (pode ser avaliado caso o Tracy mostre contenção no mutex central).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `crates/vox-engine/src/job_system.rs` (novo, `pub(crate)` ou `pub` mínimo conforme regra 10).
  - `crates/vox-engine/src/lib.rs` (registro do módulo `job_system`).
  - `crates/vox-engine/src/voxel_fluid_worker.rs` (`spawn_fluid_worker` recebe `Arc<JobSystem>` e paraleliza o loop de `pack_fluid_page_y_to_x`).
  - `crates/vox-engine/src/voxel_engine.rs` (instancia `JobSystem`, injeta em `spawn_fluid_worker` e realiza `shutdown()` ordenado no teardown, antes de encerrar o Tracy).
- **Estruturas e interfaces**:
  - `pub enum JobPriority { Interactive, Simulation, Background }` — define a fila de despacho em ordem estrita de prioridade (com suporte futuro a envelhecimento se necessário).
  - `pub struct JobSystem` — gerencia `Arc<SharedState>`, `Vec<JoinHandle<()>>` e quantidade de workers.
    - `JobSystem::new(worker_count: usize) -> Self` (ou `JobSystem::default_for_machine() -> Self`, calculando `available_parallelism().saturating_sub(2).max(1)` com teto configurável).
    - `JobSystem::worker_count(&self) -> usize`.
    - `JobSystem::submit(&self, priority: JobPriority, job: impl FnOnce() + Send + 'static)`.
    - `JobSystem::parallel_map<T, R, F>(&self, priority: JobPriority, items: &[T], min_batch: usize, map: F) -> Vec<R>` (executa *fork-join* com a própria thread chamadora participando como worker e retorna `Vec<R>` na exata ordem de `items`).
    - `JobSystem::shutdown(&self)` (sinaliza parada, acorda todos os workers e faz `join()` idempotente; também chamado em `Drop`).
  - `voxel_fluid_worker.rs`:
    - Separa os chunks sujos em: (a) `Dense(page_index)` (candidatos a `parallel_map` quando `dense_dirty.len() > PACK_PARALLEL_THRESHOLD`), (b) `Drained` e (c) `Remove`.
    - Cada job recebe `&FluidDensePage` (ou `Arc`/referência via `scope`) e devolve `(ChunkCoordinate, Box<[u32; FLUID_OCCUPANCY_WORDS_PER_SLOT]>, Box<[u32; CHUNK_VOXEL_COUNT]>)`.
    - A thread `vox-fluid-sim` faz o *commit* em `bridge.gpu_deltas` e `snapshot_state.chunks` na ordem original após o término do lote.
- **Invariantes e limites**:
  - **Zero dependências novas**: usar apenas `std` + `parking_lot` já presentes no workspace.
  - **Sem comentários no código** (exceto máscara de bit), **visibilidade mínima** e **ordem de organização de módulo** (regra 9 e 10 do `AGENTS.md`).
  - **Determinismo**: a ordem de inserção em `gpu_deltas` e atualização de `snapshot_state` deve ser idêntica à execução sequencial.
  - **Paridade Tracy e teardown** (regra 14): todas as threads do pool devem ser encerradas (`join`) no teardown da engine antes do encerramento do cliente Tracy, garantindo `untracked_frees = 0`.
  - **Sem deadlock**: um job não deve aguardar sub-jobs de forma bloqueante sem a thread chamadora também drenar tarefas da fila (*work-helping*). Na migração inicial (`pack_fluid_page_y_to_x`), os jobs são folhas puras (não submetem outros jobs).

## 4. Fases

- **Fase 1 — Infraestrutura do Pool (`JOB-01`..`JOB-02`)**: criar `job_system.rs` com filas de prioridade, `parallel_map`, Tracy, *graceful shutdown* e testes unitários. Gate: testes do módulo verdes no CI.
- **Fase 2 — Integração na Engine (`JOB-03`)**: instanciar `JobSystem` em `voxel_engine.rs`, configurar teardown ordenado e passar `Arc<JobSystem>` para `spawn_fluid_worker`. Gate: compilação limpa e `untracked_frees = 0`.
- **Fase 3 — Migração de `pack_fluid_page_y_to_x` (`JOB-04`..`JOB-05`)**: paralelizar o empacotamento dos chunks densos em `voxel_fluid_worker.rs` com threshold de fallback sequencial e testes de paridade bit-exata. Gate: CI verde sem regressão funcional.
- **Fase 4 — Validação e Documentação (`JOB-06`)**: validar CI/CD (Windows e Linux), registrar a feature e mapear a evolução futura no backlog.

## 5. Critérios de Aceite

1. Pipeline do GitHub Actions (`.github/workflows/ci.yml`) verde em build e testes (com e sem `--features tracy`), sem warnings novos.
2. Saída de `FluidGpuDelta::Upsert` (`occupancy` e `cells`) bit-idêntica à versão sequencial para o mesmo conjunto de chunks sujos.
3. Teardown ordenado sem travamentos nem `untracked_frees` (validado quando executado localmente com `--full-teardown` e `--validation`).
4. Captura Tracy (quando solicitada localmente) mostrando threads `vox-job-*` nomeadas e redução ou estabilidade do tempo da zone `fluid_pack_delta` sob múltiplos chunks sujos.
