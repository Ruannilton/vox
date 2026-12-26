# debug-web-api — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-y7mo52`
- **Atualizado em**: 2026-12-26
- **Próximo passo**: `DWA-08`
- **Bloqueios e achados**: `untracked_frees ram=7` apareceu em 1 de 4 execuções; é a corrida já registrada em `BLK-63`, também vista em versões anteriores. O journal é feito em paralelo em `debug/journal/`; os dois só compartilham `debug/mod.rs`, `cli.rs` e pontos de chamada em `voxel_worker.rs`.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Base

- [x] **DWA-01 — Leitura e resposta HTTP**
  - **Depende de**: —
  - **Escopo**: `debug/api/http.rs`: `Request { path, parameters }` a partir de um `impl Read`, com decodificação de `%XX` e `+`; escrita da resposta JSON com `Content-Length` e `Connection: close`; erros 400, 403, 405 e 431.
  - **Validação**: testes de consulta com parâmetros codificados, método diferente de `GET`, `Host` estranho, `Host` ausente, cabeçalho acima de 8 KiB e requisição truncada.

- [x] **DWA-02 — `QueryMailbox`**
  - **Depende de**: —
  - **Escopo**: `debug/api/mailbox.rs` conforme o contrato do plano.
  - **Validação**: testes de resposta entre threads, tempo esgotado com 503, consulta abandonada não executada e `service` sem pendências não chama a função.

- [x] **DWA-03 — Servidor e tabela de rotas**
  - **Depende de**: `DWA-01`, `DWA-02`
  - **Escopo**: `debug/api/mod.rs` (`DebugApi::start`, `stop`, `Drop`) e `routes.rs`. Uma thread de aceitação (`debug_api`) e uma por conexão, com máximo de 16 simultâneas (acima disso, 503). `stop` encerra a aceitação sem depender de nova conexão externa.
  - **Validação**: teste com `TcpStream` em porta 0: `/`, rota inexistente (404), parâmetro inválido (400), porta ocupada devolve erro e `stop` libera a porta.

## Fase 2 — Consultas

- [x] **DWA-04 — Consultas do mundo**
  - **Depende de**: `DWA-03`
  - **Escopo**: `world_queries.rs` e as structs de `debug/state.rs`; `WorldDebugPort` (mailbox + catálogo de nomes) em `VoxelEngineShared`; atendimento a cada volta de `worker_thread_process`, com zone Tracy só quando há consulta.
  - **Validação**: testes de chunks por estado, filtro, paginação e ordem; bloco no mirror, em chunk vazio, fora do mirror e não carregado, com coordenadas negativas; estruturas por nome, handler com e sem prefixo e tag.

- [x] **DWA-05 — Consultas da thread principal**
  - **Depende de**: `DWA-03`
  - **Escopo**: `main_queries.rs`: status, config, jogador e mobs a partir de `EcsWorld`, `Config` e `WorldSnapshotMeta`.
  - **Validação**: testes com `EcsWorld::new()`: jogador ausente (404), jogador em coordenada negativa no chunk certo, mobs por espécie, e config com todas as chaves de `setting_catalog()`.

- [x] **DWA-06 — Flags e integração no jogo**
  - **Depende de**: `DWA-04`, `DWA-05`
  - **Escopo**: `cli.rs`, `voxapp.rs`, `voxapp/events.rs`: iniciar em `resumed`, atender em `render_frame`, parar no início de `shutdown`, antes de parar as workers.
  - **Validação**: testes de CLI (porta válida, inválida, ausente e `--no-debug-api`); `cargo check -p vulkan-engine` e `cargo check --release -p vulkan-engine` com 0 warnings; release sem o texto `/api/chunks`.

## Fase 3 — Fechamento

- [x] **DWA-07 — Documentação**
  - **Depende de**: `DWA-06`
  - **Escopo**: `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md`, `manual-tecnico.md` e flags em `AGENTS.md`.
  - **Validação**: rotas e flags documentadas iguais às do código.

- [ ] **DWA-08 — Validação no jogo**
  - **Depende de**: `DWA-06`
  - **Escopo**: no PC, `vox run --validation`, consultar todas as rotas parado e andando, fechar o jogo com uma consulta em andamento, e capturar Tracy com a API ociosa.
  - **Validação**: respostas coerentes com o HUD, `0 VUIDs`, `untracked_frees=0`, sem regressão de tempo de quadro.
