# launcher-measured-consumption — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-qw378t`
- **Atualizado em**: 2026-12-26
- **Próximo passo**: `LMC-01`
- **Bloqueios e achados**: —

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` e, nas telas, `tools/vox-mod-studio/AGENTS.md`.

---

## Fase 1 — Estimativa

- [ ] **LMC-01 — Definir o arquivo de medições**
  - **Depende de**: —
  - **Escopo**: `performance_log.rs` em `vox-config`: leitura tolerante, gravação por temporário e `rename`, substituição da medição equivalente e limite de 32.
  - **Validação**: `vox test performance_log`.

- [ ] **LMC-02 — Calibrar a estimativa**
  - **Depende de**: `LMC-01`
  - **Escopo**: `machine_profile.rs`; `Calibration` em `estimate_resources` e `setting_cost`; resolução de referência em números no `cost_table.json`.
  - **Validação**: `vox test machine_profile` e `vox test resource_estimate`.

---

## Fase 2 — Jogo e launcher

- [ ] **LMC-03 — Medir durante o jogo**
  - **Depende de**: `LMC-01`
  - **Escopo**: `performance_recorder.rs`, flag `--measure-performance`, tempo de CPU sem esperas em `render_frame`, gravação ao trocar de configuração e ao fechar.
  - **Validação**: `vox test performance_recorder` e `vox test cli_`.

- [ ] **LMC-04 — Pedir a medição pelo launcher**
  - **Depende de**: `LMC-03`
  - **Escopo**: `LauncherPaths::measurements_file(build)` e `game_arguments`.
  - **Validação**: `vox test launcher_game`.

- [ ] **LMC-05 — Mostrar o consumo medido**
  - **Depende de**: `LMC-02`, `LMC-04`
  - **Escopo**: reler as medições ao trocar de perfil, de build e ao fechar o jogo; barras, medidores e nota de origem.
  - **Validação**: `vox test launcher_consumption`; captura da tela com e sem medições.

---

## Fase 3 — Validação

- [ ] **LMC-06 — Conferir com o jogo real e documentar**
  - **Depende de**: `LMC-05`
  - **Escopo**: jogar pelo launcher no PC em duas configurações; comparar com o HUD; `0 VUIDs`; `untracked_frees = 0`; captura Tracy; documentação e backlog.
  - **Validação**: critérios 3, 4 e 5 do plano.
