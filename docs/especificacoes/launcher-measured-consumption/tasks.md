# launcher-measured-consumption — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-qw378t`
- **Atualizado em**: 2026-12-26
- **Próximo passo**: `LMC-06`, no PC do Ruan, na vez da fila:
  1. Compilar em pasta separada com `vox launcher` (build única dev).
  2. Abrir `bin/vox.exe --config <teste>.ini --pack <pacote> --no-record --full-teardown --measure-performance measurements/vox.json` com `gi_mode=off`, deixar 60 s em foco e fechar a janela; repetir com `gi_mode=wavefront_pt`.
  3. Conferir duas medições em `bin/measurements/vox.json`, a mediana do `FrameTotal` no CSV de `bin/debug/<versão>/telemetry/` a no máximo 20% e `untracked_frees` em 0 no `log.txt`.
  4. Abrir o launcher, jogar 30 s por ele, fechar o jogo e ver as barras mudarem sem reiniciar.
  5. `--validation` com 0 VUIDs e captura Tracy comparada com a versão anterior.
- **Validado na nuvem**: `vox-config` 30/31, `vox-launcher-core` 41/41, `vox-engine` 287/295, launcher 10/10 no Wine, com a `main` 0.1.143 integrada. As 9 falhas são de falta de `slangc`, `bin/game.vpack` e `bin/vox.ini`, não da mudança. A tela foi conferida no Wine com medições escritas à mão, nos três casos (sem medição, medido e parecido).
- **Bloqueios e achados**: com `FIFO` (placa sem `MAILBOX`), o `FrameTotal` pode incluir espera pela tela e sair maior que o real; a placa do Ruan deve usar `MAILBOX`, a conferir. Uma sessão fechada por falha não grava a última medição.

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

- [ ] **LMC-06 — Conferir com o jogo real e documentar**
  - **Depende de**: `LMC-05`
  - **Escopo**: jogar pelo launcher no PC em duas configurações; comparar com o HUD; `0 VUIDs`; `untracked_frees = 0`; captura Tracy; documentação e backlog.
  - **Validação**: critérios 3, 4 e 5 do plano.
