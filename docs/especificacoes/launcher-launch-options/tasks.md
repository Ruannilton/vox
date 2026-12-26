# launcher-launch-options — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-dend5h`
- **Atualizado em**: 2026-12-26
- **Próximo passo**: nenhum obrigatório; falta clicar nas abas `Inicialização` e `Mundos` no Windows, incluindo os seletores de pasta
- **Bloqueios e achados**: conferido no Windows (`acfb2d1`): `vox launcher --release` publica builds diferentes, jogo real nas duas, API de debug só na de debug, 0 VUIDs, mundo gravado na pasta escolhida e mudança D: → C: → D: com hashes idênticos, chamando `vox-launcher-core` por um programa de teste. `vox test`: 509 passam; `load_real_vox_ini_and_profiling_ini` só passa com `bin/vox.ini`, que fica fora do Git. Telas conferidas apenas no Wine. `launcher_pack_keeps_block_ids_across_builds` falha quando `bin/vox-pack` é antigo (sem `--previous-idmap`); recompilado, passa. Fechar o launcher durante a mudança dos mundos pode deixá-los na pasta nova com o perfil ainda apontando para a antiga: basta escolher a pasta nova.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` e, nas telas, `tools/vox-mod-studio/AGENTS.md`.

---

## Fase 1 — Núcleo e comando

- [x] **LLO-01 — Guardar build e flags no perfil**
  - **Depende de**: —
  - **Escopo**: `launch.rs` em `vox-launcher-core` com catálogo, `LaunchSettings` e argumentos; campos em `Profile`; teste em `vox-engine` contra `CliOptions`.
  - **Validação**: `vox test launcher_launch` e `vox test launcher_flags_are_known_by_the_game`.

- [x] **LLO-02 — Abrir e conferir com a build do perfil**
  - **Depende de**: `LLO-01`
  - **Escopo**: `game_executable(build)`, `GameContentVerifier { build }`, `GameLaunchOptions` e `game_arguments`.
  - **Validação**: `vox test launcher_game` e `vox test launcher_pack`; perfil sem os campos novos gera o mesmo comando de antes.

- [x] **LLO-03 — Escolher a pasta dos mundos**
  - **Depende de**: `LLO-01`
  - **Escopo**: `WorldLocation`, validação, listagem segura, `move_worlds`, duplicar e excluir perfil.
  - **Validação**: `vox test launcher_world`, cobrindo pasta comum ignorada, cópia entre discos (caminho de cópia chamado direto), falha com retorno, nome repetido e mundo aberto.

- [x] **LLO-04 — Publicar `vox-debug.exe`**
  - **Depende de**: —
  - **Escopo**: `tools/vox_cli` em `vox launcher`, com e sem `--release`; `vox run` sem mudança.
  - **Validação**: `python -m unittest discover -s tools/vox_cli/tests`.

---

## Fase 2 — Telas

- [x] **LLO-05 — Aba Inicialização**
  - **Depende de**: `LLO-02`
  - **Escopo**: build, flags, eventos, comando resultante, avisos e linha no inspetor.
  - **Validação**: roteiro manual: ligar flags, trocar de build, restaurar, reabrir o launcher e conferir o `profile.json` e o comando recebido pelo jogo.

- [x] **LLO-06 — Pasta dos mundos na aba Mundos**
  - **Depende de**: `LLO-03`
  - **Escopo**: escolher, mover, deixar, voltar ao padrão; mensagens ao excluir e ao compartilhar.
  - **Validação**: roteiro manual com mundos existentes nas quatro ações.

---

## Fase 3 — Integração

- [x] **LLO-07 — Validar no Windows e documentar**
  - **Depende de**: `LLO-04`, `LLO-05`, `LLO-06`
  - **Escopo**: `00-especificacao-raiz.md`, `manual-tecnico.md`, `arquitetura.md`, `AGENTS.md`; abrir o jogo real nas duas builds.
  - **Validação**: `vox test`; `vox launcher --release` publica builds diferentes; a API de debug responde só na build de debug.
