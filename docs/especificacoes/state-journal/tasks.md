# state-journal — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-w6ssc8`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: cronometrar no PC a separação paralela ao fechar (`vox-journal separate`)
- **Bloqueios e achados**:
  - Replay padrão com `--journal` no PC (dev, RTX 3050; capturas em `C:\vox-agua\bin\debug\0.1.154\tracy/`, `journal_antes`, `journal_depois` e `journal_desligado`): maior quadro de 9386 para 87 ms, p99 de 8415 para 53 ms, mediana de 61 para 32 ms; sem o journal, 35, 10 e 4 ms. Maior espera na fila: 42 ms. `untracked_frees = 0`. O replay completou 894 quadros, contra 71 antes, e por isso gravou mais (243 MB contra 65 MB).
  - Separar 12,9 mil arquivos ao fechar levou 15,6 s com uma thread; a separação passou a usar até 8.
  - Causa das travadas (`BLK-81`): no PC, criar 12 mil arquivos leva 3,6 a 4,3 s e acrescentar neles 2,5 a 2,7 s por gravação; o mesmo volume (68 MiB) em um arquivo só leva 0,1 s. A codificação passa de 1,5 GB/s (medida na nuvem) e não é o gargalo das travadas.
  - Custo (replay padrão, dev, RTX 3050, capturas em `bin/debug/0.1.127/tracy/`): mediana de 3,4–3,6 ms sem o journal e 25,3 ms com ele, com travadas de até 8,5 s (`BLK-81`). Sem `--journal`, nenhuma zona `journal_*` aparece. Não houve captura da `main` anterior para comparar.
  - Conferido no PC (RTX 3050): 0 VUIDs com `--journal --validation --full-teardown`; a quebra na beira do lago aparece como entrada, pedido, bloco, água e VRAM.
  - `untracked_frees ram` saía de 1 a 3, também sem o journal: era a corrida em `TracingGlobalAllocator::realloc` (antigo `BLK-63`), corrigida aqui com teste que falhava antes. `vram` e `vram_blocks` já ficavam em 0.
  - O driver simulado do Linux (llvmpipe) não serve para abrir o jogo: a compilação dos shaders esgota 15 GB de RAM.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Formato e conversor

- [x] **JRN-01 — Criar o modelo e a codificação binária**
  - **Depende de**: —
  - **Escopo**: `model.rs` e `format.rs` do crate `vox-journal`; membro do workspace.
  - **Validação**: `cargo test -p vox-journal` (ida e volta de cada tipo de valor e registro, CRC inválido, arquivo truncado).
- [x] **JRN-02 — Implementar o escritor em thread própria**
  - **Depende de**: `JRN-01`
  - **Escopo**: `writer.rs`: fila limitada, diferenças, blocos com hash, append periódico, `finish`.
  - **Validação**: testes de valor repetido sem registro, uma célula alterada grava um bloco, remoção e retorno, várias threads com `sequence` crescente por arquivo, erro de E/S sem bloqueio.
- [x] **JRN-03 — Implementar o leitor**
  - **Depende de**: `JRN-01`
  - **Escopo**: `reader.rs`: iteração com valor anterior e novo, estado em um tick, intercalação por `sequence`.
  - **Validação**: teste que compara o estado reconstruído com o modelo após uma sequência pseudoaleatória de mudanças.
- [x] **JRN-04 — Implementar o conversor e `vox journal`**
  - **Depende de**: `JRN-03`
  - **Escopo**: `report.rs`, `main.rs`, `tools/vox_cli`.
  - **Validação**: testes do texto gerado e `python -m unittest discover tools/vox_cli/tests`.

## Fase 2 — Captura de CPU

- [x] **JRN-05 — Abrir a sessão pelas flags**
  - **Depende de**: `JRN-02`
  - **Escopo**: `cli.rs`, `debug/journal/mod.rs`, `vox_app_config.rs`, encerramento em `VoxApp::shutdown`.
  - **Validação**: testes de CLI e `cargo check --release -p vulkan-engine`.
- [x] **JRN-06 — Capturar o ECS e os eventos**
  - **Depende de**: `JRN-05`
  - **Escopo**: `fields.rs`, `ecs_capture.rs`, chamadas em `ecs.rs`.
  - **Validação**: teste com `EcsWorld` que move o jogador, altera um mob e o remove, e lê a gravação.
- [x] **JRN-07 — Capturar chunks e estruturas**
  - **Depende de**: `JRN-05`
  - **Escopo**: `world_capture.rs`, chamadas em `voxel_worker.rs` e no pedido de edição.
  - **Validação**: teste com `MirrorManager` e `active_chunks` que edita um bloco, descarrega o chunk e lê a gravação.
- [x] **JRN-08 — Capturar fluidos**
  - **Depende de**: `JRN-05`
  - **Escopo**: `fluid_capture.rs`, chamada em `voxel_fluid_worker.rs`.
  - **Validação**: teste com `FluidManager` em que a água escorre e a massa reconstruída bate com a página.

## Fase 3 — VRAM

- [x] **JRN-09 — Registrar os buffers e planejar as cópias**
  - **Depende de**: `JRN-05`
  - **Escopo**: `vulkan/buffer.rs`, planejamento puro em `vram_capture.rs`, `name_buffers!`.
  - **Validação**: testes do planejador: orçamento, prioridade dos slots, rotação cobre todos os bytes.
- [x] **JRN-10 — Copiar e ler a VRAM por quadro**
  - **Depende de**: `JRN-09`
  - **Escopo**: gravação dos comandos e leitura após o fence em `voxapp.rs`.
  - **Validação**: engine com `--journal --validation --full-teardown`, 0 VUIDs, `untracked_frees = 0`.

## Fase 4 — Fechamento

- [x] **JRN-11 — Validar o exemplo da poça com replay**
  - **Depende de**: `JRN-04`, `JRN-06`, `JRN-07`, `JRN-08`, `JRN-10`
  - **Escopo**: replay que quebra um bloco ao lado de água; conferir a linha do tempo.
  - **Validação**: critério de aceite 1 do plano.
- [x] **JRN-12 — Documentar e medir**
  - **Depende de**: `JRN-11`
  - **Escopo**: `AGENTS.md` (flags e comando), `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md`, `manual-tecnico.md`; captura Tracy com e sem `--journal`.
  - **Validação**: captura salva em `bin/debug/<version>/tracy/`.

## Fase 5 — Travadas do gravador (`BLK-81`)

- [x] **JRN-13 — Gravar por tipo e separar por sujeito ao fechar**
  - **Depende de**: `JRN-12`
  - **Escopo**: `writer.rs`, `separate.rs`, `reader.rs`, `report.rs`, comando `vox journal separate`, zonas Tracy do gravador.
  - **Validação**: `cargo test -p vox-journal`; no PC, replay padrão com `--journal` e captura Tracy, comparando a maior travada com os 8,5 s anteriores.
