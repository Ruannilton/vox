# bounded-scenarios — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: livre
- **Branch**: —
- **Atualizado em**: 2027-01-02
- **Próximo passo**: revisão do plano e da `ADR-W2` pelo Ruan; depois, `SCN-01`
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `0423e83`; nada foi implementado nem medido. `SCN-05` e `SCN-06` alteram `voxel_gpu*.rs` e `voxel_lod.rs`, também usados por `compute-geometry-pipeline`: conferir se ela está em andamento antes de começar.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Build e testes no GitHub Actions (regra 17). Tasks com "no PC" exigem GPU e o pedido do Ruan.
- Conferir a versão do `.vpack` e as seções livres na `main` antes de `SCN-02`.
- Ao concluir a última fase, atualizar `00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Formato

- [ ] **SCN-01 — Ler e validar `scenarios/*.json`**
  - **Depende de**: —
  - **Escopo**: `vox-vpack/src/scenario.rs`: tipos, limites da caixa, campos obrigatórios, referências a blocos, estruturas, bioma e marcadores, com erro que aponta o campo.
  - **Validação**: testes `scenario_json` no CI: exemplo do plano aceito e um caso de erro por regra.

- [ ] **SCN-02 — Empacotar cenários em `.vmod` e `.vpack`**
  - **Depende de**: `SCN-01`
  - **Escopo**: `VmodEntryKind` novos, seções do `.vpack` em Rust e Odin, `--check-content`, leitura das versões anteriores. Atualizar `docs/sdk/estrutura-mod-vmod.md`.
  - **Validação**: testes de ida e volta no CI; pacote antigo continua abrindo; `vox --check-content` recusa um cenário com bloco inexistente.

- [ ] **SCN-03 — Criar o formato `.vscn`**
  - **Depende de**: —
  - **Escopo**: `vox-save/src/scenario.rs` e `SECTION_BASE_CHUNKS` em `region.rs`: chunk uniforme, paleta local, limite de 255 blocos por chunk, versão e CRC32.
  - **Validação**: testes `scenario_content` no CI: ida e volta de chunk vazio, uniforme, com 2, 17 e 255 blocos; arquivo truncado e versão futura recusados.

## Fase 2 — Mundo finito

- [ ] **SCN-04 — Montar o conteúdo base e abrir por `--scenario`**
  - **Depende de**: `SCN-02`, `SCN-03`
  - **Escopo**: `world_scenario.rs`: junta `fill`, `content` e `structures` por chunk, com a ordem do plano. Flag `--scenario <mod:nome>` em `cli.rs`, `WorldSource` em `VoxelEngine::start` e início do jogador em `start`.
  - **Validação**: testes `scenario_world` no CI: sobreposição, estrutura rotacionada na divisa de chunks, WFC igual para a mesma semente e memória por chunk dentro do limite.

- [ ] **SCN-05 — Carregar chunks do cenário sem gerar terreno**
  - **Depende de**: `SCN-04`
  - **Escopo**: `GenerationSource` no lugar de `clear_empty`; conteúdo base em `build_full_batch_stamps`, depois das alterações; passes de relevo, decoração e minérios fora do lote quando todo ele é de cenário; chunk sem conteúdo entra como `EMPTY` sem slot. Estender `tools/sim/edit_sim.py`.
  - **Validação**: simulador e testes no CI, incluindo os testes atuais de chunk esvaziado por edição; no PC, `--validate-surface-readback` com 0 VUIDs.

- [ ] **SCN-06 — Limitar streaming, LOD e memória à caixa**
  - **Depende de**: `SCN-05`
  - **Escopo**: cursor e descarregamento em `voxel_worker.rs`; modos inteiro e por distância; `CoarseLodManager` recortado, com células do conteúdo base em `build_coarse_batch_stamps`; capacidades em `vox-config`, incluindo `fit_to_memory_budget` e `streaming_pool_signature`. Estender `tools/sim/lod_coarse_sim.py`.
  - **Validação**: testes no CI: castelo de 8 × 4 × 8 chunks fica inteiro, caixa grande cai no modo por distância, nenhum chunk fora da caixa é pedido e a configuração sem cenário não muda. No PC, critérios 1, 2 e 3 do plano.

- [ ] **SCN-07 — Tratar o lado de fora em física e edição**
  - **Depende de**: `SCN-06`
  - **Escopo**: resposta do mirror fora da caixa sem pedir chunk, paredes, queda, mobs fora da caixa, recusa de edição no `EditManager` e `edit_blocks`.
  - **Validação**: testes `scenario_bounds` no CI: raio de seleção, jogador e mob nas seis faces, explosão e edição de mod na borda.

- [ ] **SCN-08 — Desligar os sistemas que dependem do terreno**
  - **Depende de**: `SCN-06`
  - **Escopo**: hidrologia, água gerada, nível do mar, vegetação, estruturas de bioma, áreas grandes, estradas e vida de cavernas desligadas; faces sólidas para líquidos; `BiomeLookup` com bioma fixo em clima, som, vento, mapa de tons e mobs; hora fixa.
  - **Validação**: testes no CI: água encostada na borda conserva a massa e assenta; consultas de bioma não chamam o gerador; nenhum job de hidrologia é criado. No PC, um lago no cenário.

## Fase 3 — Medição

- [ ] **SCN-09 — Começar a medir só com o cenário pronto**
  - **Depende de**: `SCN-08`
  - **Escopo**: estado "pronto" do plano na worker e na API de debug; `WaitStreamingIdle` e o aquecimento de `--bench` esperam por ele em um cenário; `--scenario` com `--replay` e `--bench`.
  - **Validação**: testes no CI do estado pronto com lote em voo, mirror pendente e edição pendente; no PC, duas execuções do mesmo replay terminam com os mesmos blocos.

- [ ] **SCN-10 — Criar cenas de teste e comparar**
  - **Depende de**: `SCN-09`
  - **Escopo**: mod `mods/bench`, fora do pacote distribuído, com castelo, interior com muitas luzes, lago e floresta densa; `vox perf -Scenario <nome>`; comparar o castelo finito com o mesmo castelo no mundo infinito com barreira.
  - **Validação**: no PC, captura Tracy das duas versões: VRAM, tempo até ficar pronto, quadro médio, p99 e pior quadro. Registrar a tabela aqui e atualizar a `ADR-W2`.

## Fase 4 — Criação

- [ ] **SCN-11 — Exportar um cenário construído no jogo**
  - **Depende de**: `SCN-08`
  - **Escopo**: ação no menu do jogo que grava `.vscn` com blocos, mobs, componentes, estruturas e líquidos da caixa atual, para a pasta escolhida.
  - **Validação**: teste de ida e volta no CI; no PC, construir sobre um cenário só com `fill`, exportar e reabrir.

- [ ] **SCN-12 — Recortar uma área do mundo gerado**
  - **Depende de**: `SCN-11`
  - **Escopo**: escolher dois cantos no jogo e exportar por partes, usando a exportação do mirror sem prender mais que a folga dos 64 slots de ring; mostra progresso e recusa chunk com excesso de paleta.
  - **Validação**: no PC, recortar 256 × 128 × 256 blocos com rio e árvores e comparar os blocos com os do mundo de origem.

- [ ] **SCN-13 — Editar cenários no Mod Studio**
  - **Depende de**: `SCN-02`
  - **Escopo**: aba com lista, limites, regras, ambiente, estruturas, marcadores e zonas, com visão de cima. Seguir `tools/vox-mod-studio/AGENTS.md`.
  - **Validação**: testes de leitura e gravação no CI; capturas da tela e conferência no Windows pelo Ruan.

## Fase 5 — Mini games e mundos salvos

- [ ] **SCN-14 — Expor cenários ao SDK**
  - **Depende de**: `SCN-08`
  - **Escopo**: mensagens e funções do plano em `vox-mod-abi`, `vox-mod-sdk` e `sdk/c`, incluindo `player_teleport`; guia em `docs/sdk/`.
  - **Validação**: testes de módulo WASM no CI: entrada e saída de zona sem repetição, marcador inexistente e chamada fora de cenário.

- [ ] **SCN-15 — Reiniciar o cenário**
  - **Depende de**: `SCN-14`
  - **Escopo**: comando na worker que descarta alterações e refaz os chunks afetados; mobs, componentes, estruturas e líquidos recolocados; aviso ao fim. Mod de exemplo com a corrida do critério 7.
  - **Validação**: testes no CI: reinício com edição em voo e duas vezes seguidas; no PC, `untracked_frees = 0` depois de 20 reinícios.

- [ ] **SCN-16 — Salvar e abrir pelo launcher**
  - **Depende de**: `SCN-08`
  - **Escopo**: `scenario` e regiões iniciadas no manifesto, `format_version = 2` só nesses mundos, `scenario` na criação em `vox-launcher-core` e escolha em `Novo mundo…`.
  - **Validação**: testes no CI: mob derrotado não volta, bloco original restaurado, cenário ausente recusado, mundo comum continua na versão 1; no PC, criar, jogar, sair e reabrir.

## Fase 6 — Fechamento

- [ ] **SCN-17 — Validar e documentar**
  - **Depende de**: `SCN-10`, `SCN-12`, `SCN-13`, `SCN-15`, `SCN-16`
  - **Escopo**: documentação consolidada, portal `docs/learn/`, mapa de módulos do `CLAUDE.md` e remoção do item do backlog.
  - **Validação**: critérios de aceite do plano, com captura Tracy do mundo infinito comparada com a `main`.
