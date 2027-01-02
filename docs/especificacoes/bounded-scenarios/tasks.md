# bounded-scenarios — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: livre
- **Branch**: —
- **Atualizado em**: 2027-01-02
- **Próximo passo**: `SCN-01`
- **Decidido pelo Ruan (2027-01-02)**: primeira evolução com mundo infinito e parede invisível para o jogador
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `0423e83`; nada foi implementado nem medido.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Build e testes no GitHub Actions (regra 17). O que diz "no PC" exige GPU.
- Conferir a versão do `.vpack` e as seções livres na `main` antes de `SCN-01`.
- Ao concluir a última fase, atualizar `00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Parede

- [ ] **SCN-01 — Ler, validar e empacotar cenários**
  - **Depende de**: —
  - **Escopo**: `vox-vpack/src/scenario.rs` com tipos e validação; entradas novas no `.vmod` e no `.vpack`, em Rust e Odin; `--check-content`; `docs/sdk/estrutura-mod-vmod.md`.
  - **Validação**: testes `scenario_json` no CI: exemplo do plano aceito, um caso de erro por regra, ida e volta do pacote e pacote antigo ainda legível.

- [ ] **SCN-02 — Abrir com `--scenario`**
  - **Depende de**: `SCN-01`
  - **Escopo**: flag em `cli.rs`, recusa com `--save`, semente, hora e início do cenário em `voxapp/`; funciona com `--replay`.
  - **Validação**: testes no CI das flags e do cenário inexistente, com a lista dos disponíveis no erro.

- [ ] **SCN-03 — Limitar o jogador à caixa**
  - **Depende de**: `SCN-02`
  - **Escopo**: `player_bounds.rs` e uso em `step_player_character_controller`, `on_teleport_action`, `release_buried_player` e `restore_player_pose`; recusa de edição do jogador fora da caixa e com `edit_blocks: false`.
  - **Validação**: testes `player_bounds` no CI: seis faces, quina, deslizar na diagonal, teto, piso com pulo, `y` nulo, teleporte, vento e saída de rocha; no PC, critérios 1 e 2.

## Fase 2 — Construções

- [ ] **SCN-04 — Exportar um mundo salvo**
  - **Depende de**: `SCN-01`
  - **Escopo**: leitura e escrita de `.vscn` em `vox-save`; `vox scenario export` em `tools/vox_cli` com um binário Rust pequeno, sem a engine.
  - **Validação**: testes `scenario_export` no CI: ida e volta, recorte pela caixa, bloco removido, mundo em uso, arquivo truncado e mundo de origem idêntico depois da exportação.

- [ ] **SCN-05 — Aplicar os blocos do cenário ao abrir**
  - **Depende de**: `SCN-02`, `SCN-04`
  - **Escopo**: nomes do `.vscn` ligados aos blocos do pacote e entrega por `restore_region` antes do primeiro quadro, com a água avisada dos sólidos.
  - **Validação**: testes `scenario_restore` no CI: blocos presentes no primeiro chunk gerado, no terreno distante e depois de trocar a distância de visão; bloco ausente recusado. No PC, critérios 3 e 4, com o tempo de abertura de um cenário de 1 milhão de blocos registrado aqui.

## Fase 3 — Acesso e fechamento

- [ ] **SCN-06 — Abrir cenários pelo launcher**
  - **Depende de**: `SCN-02`
  - **Escopo**: lista dos cenários dos mods do perfil na aba `Mundos`, com `Jogar` e aviso de que o progresso não é salvo; `vox-launcher-core` passa `--scenario`.
  - **Validação**: testes `launcher_scenario` no CI; conferência da tela no Windows pelo Ruan.

- [ ] **SCN-07 — Publicar um exemplo, documentar e validar**
  - **Depende de**: `SCN-03`, `SCN-05`, `SCN-06`
  - **Escopo**: cenário de castelo em um mod de exemplo, guia do autor, documentação consolidada e backlog.
  - **Validação**: critérios de aceite do plano; no PC, replay padrão comparado com a `main` no Tracy.
