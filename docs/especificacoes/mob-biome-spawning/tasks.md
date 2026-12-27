# mob-biome-spawning — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-afeiep`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: `vox test mob_spawn` no PC; depois abrir o formulário no Mod Studio (`MBS-06`) e medir (`MBS-07`)
- **Bloqueios e achados**: A engine, os shaders e o pacote do `core` compilaram na nuvem depois da integração da `main` `39d3efd`; os testes Rust foram escritos mas não executados e o Mod Studio não foi compilado. `BiomeLookup` e `mob_spawn_rules.rs` são os da `main` (Antigravity), com o campo novo `layer` (`surface`, `cave`, `water`). O nascimento está em `mob_spawning.rs`; `mob_spawning_sim.py` passa. O formulário do Mod Studio (`mob_spawn_model.rs`, `ui/mob_spawn_form.rs`, `ui/app_shell_mob_spawn.rs`) foi escrito sem compilar, com testes em `mob_spawn_model.rs`. Documentação de `MBS-07` pronta; falta a medição.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Consulta de bioma

- [ ] **MBS-01 — Criar `BiomeLookup`**
  - **Depende de**: —
  - **Escopo**: Cache, thread principal sem espera e caminho para pipeline próprio.
  - **Validação**: `vox test biome_lookup`: igual à geração em 10.000 colunas.

## Fase 2 — Regras

- [ ] **MBS-02 — Ler e validar `spawn`**
  - **Depende de**: —
  - **Escopo**: Empacotador, `vox-vpack` e erro claro para bioma ou bloco inexistente.
  - **Validação**: `python tools/sim/pack_sim.py` e `vox test mob_spawn_rules`.

- [x] **MBS-03 — Simular populações**
  - **Depende de**: `MBS-01`, `MBS-02`
  - **Escopo**: `tools/sim/mob_spawning_sim.py`: 5 biomas, pesos, grupos e limites por 1 hora.
  - **Validação**: `python tools/sim/mob_spawning_sim.py`: proporção de espécies dentro de 15% do peso.

- [ ] **MBS-04 — Implementar o nascimento**
  - **Depende de**: `MBS-03`
  - **Escopo**: `mob_spawning.rs`, contagem por espécie com mobs guardados, zona Tracy `mob_spawning`.
  - **Validação**: `vox test mob_spawning`.

## Fase 3 — Migração

- [ ] **MBS-05 — Corrigir contagens e retirar o piloto**
  - **Depende de**: `MBS-04`
  - **Escopo**: `flora_tickers.rs`, `spawn_offset`, remoção de `mob_pilot_spawner_system`; o spawn manual na tecla `E` continua.
  - **Validação**: `vox test flora_tickers` e `vox test mob`.

- [ ] **MBS-06 — Editar no Mod Studio e configurar o `core`**
  - **Depende de**: `MBS-04`
  - **Escopo**: Formulário de nascimento na aba Mobs; regra para `morcego`.
  - **Validação**: Abrir, salvar e reabrir sem perda; conferência pela API de debug em 3 biomas.

## Fase 4 — Fechamento

- [ ] **MBS-07 — Medir no PC e documentar**
  - **Depende de**: `MBS-05`, `MBS-06`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName mob-biome-spawning` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
