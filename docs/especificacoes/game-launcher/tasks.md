# game-launcher — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-dend5h`
- **Atualizado em**: 2026-12-26
- **Próximo passo**: no PC do Ruan, rodar `vox launcher`, abrir o jogo por um perfil e concluir as validações em aberto abaixo
- **Validado na nuvem** (Linux e Windows simulado com Wine, `main` 0.1.120 integrada):
  - A cadeia inteira compila. Testes: `vox-launcher-core` 23/23, telas do launcher 4/4, `vox_cli` 12/12, `vox-config` 23/24, `vox-engine` 167/173, `vox-framegraph` 14/15, Mod Studio 53/61.
  - Falhas restantes por falta de ferramenta ou arquivo do Windows: `load_real_vox_ini_and_profiling_ini` (`bin/vox.ini`), 6 `slang_linker` e 2 do Mod Studio (`slangc`), `vox-framegraph` (`bin/ui.spv`), 6 do Mod Studio que chamam `cargo`, `rustc` ou `clang`. Conferir com `vox test` no PC.
  - Roteiros manuais de `GLN-11`, `GLN-13` e `GLN-14` executados na janela; pacote montado com o `vox-pack` real. `Jogar` só foi exercitado com um `vox.exe` falso.
- **No PC do Ruan (2026-12-26)**: a aplicação compila e abre normalmente. Os 27 avisos do Mod Studio que apareceram nesse build foram corrigidos.
- **Em aberto**:
  - `GLN-05`: `vox test config` com o `bin/vox.ini` real (`cargo tree` já sem `ash` e sem `vox-engine`).
  - `GLN-07`, `GLN-08`: `--check-content` e códigos de saída com o `vox.exe` real.
  - `GLN-09`: comparar as abas do Mod Studio com a versão anterior (`--smoke-test` já sai com `0`).
  - `GLN-10`: jogar com o `vox.exe` real; criar, duplicar, renomear e excluir já conferidos.
  - `GLN-12`: preset do launcher no jogo e mudança salva no jogo de volta no launcher.
  - `GLN-15`: `vox launcher` duas vezes no Windows.
  - `GLN-16`: documentação e `ADR-GL1` escritas; faltam `vox test --tracy`, captura Tracy, `0 VUIDs` e `untracked_frees = 0`.
  - `GLN-17`: medir as opções que aparecem como `Sem medição` e conferir a soma dos presets.
- **Achados**:
  - `cost_table.json` vem dos níveis medidos em 1080p; a divisão entre sombras, `restir_di` e luz indireta é estimada. `render_scale` multiplica o custo pela fração de pixels.
  - A releitura de mods e perfis ao voltar o foco roda na thread da interface; medir com bibliotecas grandes.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` e, nas telas, `tools/vox-mod-studio/AGENTS.md`.
- Os testes usam o prefixo citado em cada task. No Linux, trocar `vox test <filtro>` por `cargo test -p <crate> <filtro>`.

---

## Fase 1 — Núcleo

- [x] **GLN-01 — Criar `vox-launcher-core` com a biblioteca de mods**
  - **Depende de**: —
  - **Escopo**: `crates/vox-launcher-core` no workspace; `LauncherPaths`; `ModLibrary` (listar versões por id, importar, substituir, remover) sobre `vox_vpack::vmod::vmod_decode`; `ModInspection` com manifesto, entradas agrupadas por `VmodEntryKind` e erro de leitura por arquivo.
  - **Validação**: `vox test launcher_library`, cobrindo `.vmod` válido, corrompido, de formato não suportado, duas versões do mesmo id e a mesma versão com conteúdo diferente.

- [x] **GLN-02 — Guardar perfis em disco**
  - **Depende de**: `GLN-01`
  - **Escopo**: `Profile`, `ProfileStore` (criar, renomear, duplicar, excluir, primeira abertura) e `launcher.json`; slug único e seguro para nomes de pasta do Windows; gravação por temporário e `rename`; no máximo uma versão por id; `format_version` desconhecida é erro, sem sobrescrever o arquivo.
  - **Validação**: `vox test launcher_profile`.

- [x] **GLN-03 — Resolver dependências e ordem**
  - **Depende de**: `GLN-02`
  - **Escopo**: escolher e trocar a versão de um mod, versão ausente como problema, ativar com dependências, listar ausentes, listar dependentes ao desativar, ordenação topológica estável com `core` primeiro, erro em ciclo.
  - **Validação**: `vox test launcher_resolver`.

- [x] **GLN-04 — Montar o `.vpack` do perfil**
  - **Depende de**: `GLN-03`
  - **Escopo**: impressão digital, `build.json`, estados do pacote, execução do `vox-pack` em segundo plano com captura de `stderr`, troca atômica no sucesso; etapa de conferência opcional até `GLN-07`.
  - **Validação**: `vox test launcher_pack`, com executável falso para sucesso e falha; teste com `bin/vox-pack` real montando `core` e `minecraft`.

---

## Fase 2 — Jogo

- [ ] **GLN-05 — Extrair `vox-config` da engine**
  - **Depende de**: branch de otimização na `main`
  - **Escopo**: mover `crates/vox-engine/src/config.rs` para `crates/vox-config`; `vox-engine` reexporta como `config`; constante de memória das superfícies de água em `vox-config`, conferida em tempo de compilação contra a de `voxel_fluid_gpu.rs`; generalizar `update_ini_section_keys` para gravar qualquer seção.
  - **Validação**: `vox test config` sem alterar os testes existentes; `cargo tree -p vox-config` sem `ash` e sem `vox-engine`.

- [x] **GLN-06 — Criar o catálogo de configurações**
  - **Depende de**: `GLN-05`
  - **Escopo**: `SettingDescriptor` para todas as chaves expostas, com rótulo em português, grupo, nível básico ou avançado e limites iguais aos de `derive_and_validate`; leitura e gravação de um valor por descritor; lista explícita de chaves internas; presets.
  - **Validação**: `vox test settings_catalog`, com teste que falha quando uma chave aceita por `parse_ini` não está no catálogo nem na lista interna.

- [ ] **GLN-07 — Adicionar `--check-content` ao `vox.exe`**
  - **Depende de**: `GLN-04`, `GLN-05`
  - **Escopo**: flag em `cli.rs`; caminho sem janela em `vox-app` que chama `Config::load`, `VoxelAssets::load`, `link_worldgen_shaders` e `load_or_compile_module` para os módulos ECS, com a mesma configuração de `wasmtime::Engine` do jogo (função única em `wasm_ecs_runtime.rs`); erro em `stderr` e saída `1`; zones Tracy; ligar a conferência à montagem.
  - **Validação**: `vox test check_content`; `vox.exe --check-content` com o pacote atual sai com `0`, e a abertura seguinte registra `Slang worldgen cache HIT`; um mod com erro de Slang sai com `1` e a mensagem do compilador.

- [ ] **GLN-08 — Abrir o jogo e detectar falhas**
  - **Depende de**: `GLN-04`
  - **Escopo**: `vox-app` guarda a falha de inicialização e sai com código diferente de `0`; `GameLauncher` em `vox-launcher-core` monta os argumentos, impede dois jogos, acompanha o processo e lê o fim do `log.txt`.
  - **Validação**: `vox test launcher_game`; `vox.exe --pack inexistente.vpack` sai com código diferente de `0`; fechar o jogo normalmente sai com `0`.

- [ ] **GLN-17 — Medir e estimar o consumo das configurações**
  - **Depende de**: `GLN-06`; relatório de iluminação da thread de otimização
  - **Escopo**: `ResourceEstimate`, `estimate_resources` e `CostTable` em `vox-config`; importar os custos de iluminação já medidos; medir com Tracy, no computador do Ruan, os demais valores do catálogo, um por vez a partir do mesmo perfil e com o computador livre; registrar máquina, resolução e versão; opção sem medição fica explícita.
  - **Validação**: `vox test resource_estimate`, incluindo memória igual a `provisioned_device_bytes` e opções sem efeito com custo zero; a soma prevista para cada preset difere no máximo 20% do quadro medido.

---

## Fase 3 — Interface

- [ ] **GLN-09 — Extrair `vox-desktop-ui` do Mod Studio**
  - **Depende de**: PR 4 na `main`
  - **Escopo**: mover tema e componentes genéricos de `theme.rs` e `controls.rs`; cores de grafo que dependem de `NoiseNodeKind` ficam no Mod Studio.
  - **Validação**: `vox test`; `vox-mod-studio --smoke-test` sai com `0`; captura das abas igual à anterior.

- [ ] **GLN-10 — Criar a janela do launcher e a tela de perfis**
  - **Depende de**: `GLN-08`, `GLN-09`
  - **Escopo**: `tools/vox-launcher`; `TopBar` com `Perfis` e `Mods`; lista de perfis com menu de contexto; resumo com estado do pacote; `Montar pacote` e `Jogar`; montagem fora da thread da interface; bloqueio enquanto o jogo roda; layout em `launcher.json`.
  - **Validação**: `vox-launcher --smoke-test` sai com `0`; roteiro manual de criar, duplicar, renomear, excluir e jogar.

- [x] **GLN-11 — Escolher e ordenar os mods do perfil**
  - **Depende de**: `GLN-10`
  - **Escopo**: `Mods do perfil` com checkbox, seletor de versão, aviso de versão mais nova, ordem, `core` fixo, dependências ativadas junto, avisos de dependência ausente e texto sobre quem prevalece.
  - **Validação**: roteiro manual com `core`, duas versões de `minecraft` e um mod dependente.

- [ ] **GLN-12 — Editar as configurações do perfil**
  - **Depende de**: `GLN-06`, `GLN-10`, `GLN-17`
  - **Escopo**: tela gerada do catálogo, com preset, grupos, opções avançadas recolhidas, restaurar padrão, erro no campo; medidor de 3 níveis em cada opção e barras de memória de vídeo, GPU e CPU no inspetor, com a diferença ao mudar um valor; memória da placa por DXGI; releitura do `vox.ini` ao fechar o jogo.
  - **Validação**: `vox test launcher_consumption` cobrindo níveis, opção sem custo e sem medição; mudar o preset no launcher aparece no jogo; mudar e salvar no jogo aparece no launcher.

- [x] **GLN-13 — Listar e inspecionar mods**
  - **Depende de**: `GLN-10`
  - **Escopo**: lista com filtro e aviso em arquivos ilegíveis; importar, substituir e remover; conteúdo por tipo com contagem; miniaturas de texturas com `window.drop_image` na troca; metadados, perfis que usam o mod e `Adicionar a um perfil…`; releitura ao voltar o foco.
  - **Validação**: roteiro manual com `core`, `minecraft` e um `.vmod` corrompido.

---

## Fase 4 — Integração

- [x] **GLN-14 — Criar e abrir mods no Mod Studio**
  - **Depende de**: `GLN-13`
  - **Escopo**: `--new` começa de `ModProject::new_starter`; `--library <pasta>` abre a exportação em `<pasta>/<id>-<versão>.vmod`; caminho que não abre mostra o erro em vez de carregar o `core`; botões `Criar mod` e `Abrir no Mod Studio`.
  - **Validação**: `vox test studio_arguments`; criar um mod pelo launcher, exportar e vê-lo na lista sem reiniciar.

- [ ] **GLN-15 — Adicionar o comando `vox launcher`**
  - **Depende de**: `GLN-10`
  - **Escopo**: `tools/vox_cli` compila shaders, conteúdo, engine, Mod Studio e launcher, publica os executáveis em `bin/` e abre o launcher; `vox run` sem mudança.
  - **Validação**: `python -m unittest discover -s tools/vox_cli/tests`; `vox launcher` duas vezes, a segunda sem recompilar.

- [ ] **GLN-16 — Validar no Windows e atualizar a documentação**
  - **Depende de**: `GLN-11`, `GLN-12`, `GLN-14`, `GLN-15`
  - **Escopo**: critérios de aceite do plano; captura Tracy comparada com a versão anterior; ADR do launcher como processo separado; `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md`, `manual-tecnico.md` e comandos no `AGENTS.md`.
  - **Validação**: `vox test`; `vox test --tracy`; `vox perf -OutputName game_launcher` com `0 VUIDs` e `untracked_frees = 0`.
