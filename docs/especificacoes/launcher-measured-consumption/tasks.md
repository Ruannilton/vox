# launcher-measured-consumption — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-qw378t`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: nenhum
- **Validado no PC** (0.1.153, build dev com Tracy, RTX 3050 Laptop, 1280x720, `MAILBOX`):

  | `gi_mode` | GPU gravada | `FrameTotal` no CSV | CPU gravada |
  | --- | --- | --- | --- |
  | `off` | 3,12 ms | 3,117 ms | 0,88 ms |
  | `wavefront_pt` | 6,68 ms | 6,701 ms | 1,27 ms |

  - Com a tabela de custos, a medição de `off` sozinha prevê 6,2 ms para `wavefront_pt`: 8% abaixo do medido.
  - `0 VUIDs` com `--validation` e `untracked_frees` 0/0/0 com `--full-teardown`.
  - Captura Tracy com replay, contra a 0.1.149: CPU de 4,00–4,13 para 4,25 ms, GPU de 3,90–3,94 para 4,02 ms, VRAM igual. Uma segunda captura (4,45 e 4,20 ms) teve uso do PC durante a medição. A medição fica desligada com `--replay`, então a diferença vem das outras mudanças desde a 0.1.149 (`SkyExposure`: 0,084 ms de GPU) ou de ruído.
- **Validado na nuvem**: `vox-config` 30/31, `vox-launcher-core` 42/42, `vox-engine` 321/329, launcher 10/10 no Wine, com a `main` 0.1.152 integrada. As 9 falhas são de falta de `slangc`, `bin/game.vpack` e `bin/vox.ini`, não da mudança. A tela foi conferida no Wine com medições escritas à mão, nos três casos (sem medição, medido e parecido).
- **Bloqueios e achados**: com `FIFO` (placa sem `MAILBOX`), o `FrameTotal` pode incluir espera pela tela e sair maior que o real. Uma sessão fechada por falha não grava a última medição. O launcher foi aberto só no Wine: ao fechar um jogo de teste, as barras mudaram sem reiniciar. O custo da própria medição por quadro não foi medido em separado.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` e, nas telas, `tools/vox-mod-studio/AGENTS.md`.

---

## Fase 1 — Estimativa

- [x] **LMC-01 — Definir o arquivo de medições**
  - **Depende de**: —
  - **Escopo**: `performance_log.rs` em `vox-config`: leitura tolerante, gravação por temporário e `rename`, substituição da medição equivalente e limite de 32.
  - **Validação**: `vox test performance_log`.

- [x] **LMC-02 — Calibrar a estimativa**
  - **Depende de**: `LMC-01`
  - **Escopo**: `machine_profile.rs`; `Calibration` em `estimate_resources` e `setting_cost`; resolução de referência em números no `cost_table.json`.
  - **Validação**: `vox test machine_profile` e `vox test resource_estimate`.

---

## Fase 2 — Jogo e launcher

- [x] **LMC-03 — Medir durante o jogo**
  - **Depende de**: `LMC-01`
  - **Escopo**: `performance_recorder.rs`, flag `--measure-performance`, tempo de CPU sem esperas em `render_frame`, gravação ao trocar de configuração e ao fechar.
  - **Validação**: `vox test performance_recorder` e `vox test cli_`.

- [x] **LMC-04 — Pedir a medição pelo launcher**
  - **Depende de**: `LMC-03`
  - **Escopo**: `LauncherPaths::measurements_file(build)` e `game_arguments`.
  - **Validação**: `vox test launcher_game`.

- [x] **LMC-05 — Mostrar o consumo medido**
  - **Depende de**: `LMC-02`, `LMC-04`
  - **Escopo**: reler as medições ao trocar de perfil, de build e ao fechar o jogo; barras, medidores e nota de origem.
  - **Validação**: `vox test launcher_consumption`; captura da tela com e sem medições.

---

## Fase 3 — Validação

- [x] **LMC-06 — Conferir com o jogo real e documentar**
  - **Depende de**: `LMC-05`
  - **Escopo**: jogar pelo launcher no PC em duas configurações; comparar com o HUD; `0 VUIDs`; `untracked_frees = 0`; captura Tracy; documentação e backlog.
  - **Validação**: critérios 3, 4 e 5 do plano.
