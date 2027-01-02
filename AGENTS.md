# AGENTS.md — Motor de Voxels (Vulkan 1.4 / Rust / Slang)

Fonte única de regras do projeto, lida pelo Claude e pelo Antigravity. O que for específico de uma ferramenta fica em `CLAUDE.md` (Claude) ou `.agents/rules/antigravity.md` (Antigravity), nunca aqui.

## Regras inegociáveis
0. Não escrever comentários no código (exceções: documentar máscara de bit e comentários `// SAFETY:` em `unsafe`).
1. Ao implementar uma feature escreva código que seja extensível.
2. Voxel = 1 unidade³ sempre. Objetos maiores = múltiplos voxels-parte.
3. Slot 0 da paleta é AR. Nunca reciclar.
4. 1 claim = 1 lote = 1 valor de timeline (B1). Anti-ABA por coord+geração — vale para streaming full e para LOD coarse (`coarse_timeline_semaphore`, VS-27).
5. Nunca liberar slot de ring em voo; só o handler de conclusão libera (C2).
6. Orçamento mesh shader 256v/192t garantido por construção (subdivisão no full, regiões 2³ no coarse LOD com máx. 192v/96t, meshlets 64v/126t no heavy) — não assumir culling direcional.
7. Chunk com `CHUNK_FLAG_PALETTE_OVERFLOW` é somente-leitura.
8. Layouts de grid: mirror CPU é y-contíguo (`y|z<<5|x<<10`), `ChunkPage.heights` é z-contíguo (`x|z<<5`), scratch GPU e grade coarse 8³ (`x|z<<3|y<<6`) são x-contíguos. Não misturar.
9. Ordem de organização do código: imports (`use`) primeiro, depois constantes, depois structs/enums/traits, depois funções públicas (`pub` / `pub(crate)`) e por último funções privadas.
10. Visibilidade mínima em Rust: funções não utilizadas fora do crate devem ser `pub(crate)`; funções usadas apenas no mesmo módulo/arquivo devem ser privadas (sem `pub`).
11. Nomes de variáveis sempre legíveis, nada de abreviações.
12. Ownership do mundo pertence exclusivamente à worker thread (VS-18): `active_chunks`, streaming, completions B1, mirror e visibilidade rodam nela; handoff worker→main/ECS (`bevy_ecs`) via 3 `PublishSnapshotSlot`s sem bloqueio.
13. `crates/vox-ui` (módulo `ui`) é desacoplado (VS-25): nunca depender de `vox-engine`; toda integração passa pelos structs/traits de `Setup`/`Input`/`RenderInfo` (usando `egui` + backend Vulkan 1.4 GPU-driven).
14. Toda alocação/liberação de VRAM (via `GpuBuffer` ou `vk-mem` direto) e RAM (`#[global_allocator]`) deve manter paridade com os hooks do `tracy-client` (VS-28) — `untracked_frees` deve ser 0 em todos os pools (`RAM`, `VRAM`, `VRAM_Blocks`).
15. Eventos `winit` (`ApplicationHandler::window_event` / `device_event`) são produtores puros no bus de eventos (`events.rs`, VS-07): nunca executar física, câmera ou edição dentro de handlers de janela.
16. Toda criação ou alteração de interface no Vox Mod Studio (`tools/vox-mod-studio/`) deve ler e seguir integralmente `tools/vox-mod-studio/AGENTS.md` (tokens de tema, componentes padronizados e composição de layout).
17. Não executar build nem testes locais (`vox build`, `vox test`, `cargo build`, `cargo test`, etc.): o pipeline do GitHub Actions (`.github/workflows/ci.yml`) já realiza o build e executa os testes automaticamente. Só executar build ou testes localmente se o usuário pedir explicitamente.

## Trabalho compartilhado entre Claude e Antigravity
O repositório é a única memória comum: o que ficar só no chat ou na memória interna de uma ferramenta não existe para a outra.

- **Ao começar**: rodar `python tools/agent_sync/status.py` (features em aberto, responsável, branch e pastas com mudanças não commitadas) e ler `plan.md` e `tasks.md` da feature. Se o `tasks.md` estiver em outra branch: `git show <branch>:docs/especificacoes/<slug>/tasks.md`.
- **Assumir uma feature**: preencher a seção `## Estado` do `tasks.md` (responsável, branch, próximo passo) e commitar antes de alterar código. Uma feature tem um único responsável por vez; se for da outra ferramenta, não alterar os arquivos dela sem o Ruan pedir.
- **Branch**: uma por feature, criada a partir da `main` **somente após conferir que ela está atualizada com o remoto** (`git fetch origin` e garantir `main` sincronizada com `origin/main`, ou criar a branch direto de `origin/main`), como `claude/<slug>` ou `antigravity/<slug>`. Quando o ambiente impuser outro nome, registrar o nome real em `## Estado`. Ao assumir uma feature já iniciada, continuar na branch dela.
- **Pasta**: uma ferramenta por pasta de trabalho. Para trabalharem ao mesmo tempo, a segunda roda `git fetch origin` e usa `git worktree add ..\vox-<slug> -b <ferramenta>/<slug> origin/main`.
- **Trabalho alheio**: nunca executar `stash`, `reset`, `restore`, `clean`, troca de branch ou commit sobre mudanças não commitadas que você não fez.
- **Ao parar ou passar adiante**: commitar as alterações da feature, marcar as tasks validadas, atualizar `## Estado` (próximo passo, bloqueios e achados que a outra ferramenta precisaria redescobrir) e enviar a branch ao GitHub com `git push` (onde o GitHub Actions valida build e testes). Sem o push, o Claude na nuvem não enxerga o trabalho.
- **Onde registrar**: progresso em `tasks.md`; ideias e pendências em `docs/tracking/backlog.md`; decisões estruturais em ADR; regra permanente neste arquivo; procedimento reutilizável em `.agents/skills/`.
- **Conflito de versão**: o hook incrementa a versão em `crates/vox-app/VERSION` a cada commit (todos os `Cargo.toml` ficam em `0.1.0` e o `Cargo.lock` não é alterado); ao integrar branches, manter a maior versão em `crates/vox-app/VERSION`.

## Workflow
Os papéis **modelo forte** e **modelo rápido** são definidos no arquivo específico de cada ferramenta.

- **Planejamento de feature (`plan.md` + `tasks.md`)**: subagente com o **modelo forte**; cada feature é um diretório em `docs/especificacoes/<slug>/` contendo apenas `plan.md` (modelo `docs/modelos/modelo-plan.md`) e `tasks.md` (modelo `docs/modelos/modelo-tasks.md`), com somente o conteúdo necessário para implementar e validar cada task.
- **Desenvolvimento (implementação)**: subagente coder com o **modelo rápido**, executando as tasks de `docs/especificacoes/<slug>/tasks.md`.
- **Debug**: subagente coder com o **modelo rápido**. Em bug de estado do jogo (mundo, água, mobs, jogador, estruturas), reproduzir com replay e `--journal` antes de supor a causa (skill `vox-debug-journal`).
- **Escalonamento**: escalar para o **modelo forte** quando o subagente estiver travado.
- **Build e testes (CI/CD)**: não executar build nem testes localmente; enviar as alterações via `git push` e validar pelo pipeline do GitHub Actions (Windows e Linux). Só rodar build/testes locais quando o usuário pedir explicitamente.
- **Shaders**: mudança de shader Slang → escrever/estender simulação Python em `tools/sim/` antes de integrar e validar os `.spv` compilados com `spirv-val --target-env vulkan1.4` (e reflexão `rspirv-reflect` no Frame Graph).
- **Pendências no código**: quando houver integração pendente, marcar com `TODO(BLK-XX)` ou `TODO(<slug>)` referenciando o backlog/feature correspondente.
- **Documentação (`docs/`)**:
  - Estado atual da engine consolidado em `docs/especificacoes/00-especificacao-raiz.md` (sem justificativas históricas ou alternativas descartadas).
  - Novas features: criar `docs/especificacoes/<slug>/plan.md` e `tasks.md` antes do código; ao concluir, atualizar `00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - ADRs (`docs/decisoes/` usando `docs/modelos/modelo-decisao.md` e indexadas em `00-indice.md`) apenas quando houver decisão arquitetural estrutural.
  - Só marcar task como `[x]` com validação reproduzível (CI do GitHub Actions ou checagem aplicável sem build/teste local).
- **Instrumentação e performance (Tracy)**:
  - Toda feature/etapa implementada deve ser instrumentada com zones Tracy (CPU e, quando aplicável, GPU) via crate oficial `tracy-client` (`--features tracy`, com `manual-lifetime` e `delayed-init` — nunca inicializar antes do Vulkan), além de paridade de memória (regra 14).
  - Todos os arquivos de debug, telemetria, gravações e capturas ficam em `./bin/debug/<version>/`, nas subpastas `tracy/`, `events/`, `telemetry/`, `journal/` e `log.txt` (`debug_paths.rs`).
  - Quando o usuário solicitar validação local de performance/Tracy ao finalizar uma implementação: rodar captura Tracy (via skill `vox-performance-analysis` / `vox perf`, ou `vox tracy` + `tools/tracy/tracy-capture.exe`), salvar em `bin/debug/<version>/tracy/<nome>.tracy`, validar `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees=0` (`--full-teardown` quando aplicável), e despachar um subagente coder (**modelo rápido**) para comparar a performance com a versão anterior.
- **Commit**: ao fim de uma feature ou marco, realizar o commit referenciando o identificador na mensagem (`<slug> — ...` ou `<PREFIX>-XX — ...`). O hook `tools/git-hooks/pre-commit` automatiza o versionamento em `crates/vox-app/VERSION`.

## Recursos, skills e documentação
- **Stack Rust / Vulkan 1.4 da engine**: `ash` (Vulkan 1.4, `EXT_mesh_shader`, `EXT_memory_budget`; opcionais: `EXT_memory_priority`, `EXT_pageable_device_local_memory`), `ash-window`, `vk-mem`, `winit`, `raw-window-handle`, `bevy_ecs`, `rapier3d`, `glam`, `bytemuck`, `rspirv-reflect`, `egui`, `egui-winit`, `cpal`, `rtrb`, `lewton`, `thiserror`, `tracing`, `tracing-subscriber`, `tracy-client` (feature `tracy`).
- **Ferramentas auxiliares e testes (mantidos nas linguagens originais)**:
  - `tools/vox_mod/` e `tools/vox_pack/` (Odin — empacotamento `.vmod` e `.vpack`).
  - `tools/vox2vmesh/` (C++ + `meshoptimizer` + `vmesh_inspect.odin`).
  - `tools/sim/` e `tests/e2e_vs34/` (Python — simuladores e suíte E2E Tiers 1–4).
- **Documentação de aprendizado**: `docs/obsidian/00-indice-docs.md` (visões Alto nível, Sistemas e Referência).
- **Tracy**: documentação local em `docs/tracy/` (usar a skill `tracy-docs` sob demanda); binários de captura/análise em `tools/tracy/`; integração na engine via crate oficial `tracy-client` (`--features tracy`).
- **Skills do projeto (`.agents/skills/`, espelhadas em `.claude/skills/` por `python tools/agent_sync/sync_skills.py`; editar só a original)**:
  - `vox-performance-analysis`: captura headless automatizada com Tracy (`vox_profiling.ini` + `benchmark_replay.jsonl`) e extração de CSVs/métricas por fase.
  - `vox-debug-api`: consulta o jogo aberto em build de debug (chunks, blocos, estruturas, jogador, mobs, configuração) e espera por condições em testes.
  - `tracy-docs`: consulta sob demanda à documentação oficial do Tracy em `docs/tracy/`.
  - `vox-debug-journal`: gravar e ler o journal de estado (o que mudou, quando, em que ordem e por qual causa). Usar ao investigar bugs de estado do jogo, com replay.

## Comandos
- **Estado do trabalho entre ferramentas**: `python tools/agent_sync/status.py`.
- **Comando único `vox`** (`vox.bat` → `tools/vox_cli/`, Python): no `cmd`, `vox <comando>`; no PowerShell, `.\vox <comando>`; em outros shells, `python tools/vox_cli <comando>`. Argumentos extras de `run`, `tracy`, `studio`, `perf` e `test` são repassados ao programa executado.
  - `vox run [args do vox.exe]`: compila só o que mudou (shaders Slang em paralelo → `bin/*.spv`, `core.wasm`, ferramentas Odin, `bin/game.vpack`, engine Rust), atualiza `bin/vox.exe` e abre em `bin/`.
  - `vox tracy [--headless] [args do vox.exe]`: compila com a feature `tracy` e executa; sem `--headless` abre `tools/tracy/tracy-profiler.exe`, e com `--headless` captura sem janela salvando periodicamente e ao fechar.
  - `vox build [--tracy] [--output <nome>]`: só compila.
  - `vox package [--release]`: monta em `dist/` o pacote distribuível (jogo, launcher, Mod Studio, ferramentas, `slangc`, mod `core` e SDK); o workflow `packages.yml` roda isso em cada push na `main`.
  - `vox studio`: compila e abre o Vox Mod Studio.
  - `vox launcher`: compila tudo e abre o launcher (perfis, configurações e mods). Publica também `bin/vox-debug.exe`, a build de debug (compilada com a feature `tracy`) que o perfil pode escolher; com `--release`, `vox.exe` sai otimizado e `vox-debug.exe` continua de debug.
  - `vox perf -OutputName <nome> [-BuildProfile dev|release] [-DisableValidation]`: captura headless (`run_perf_capture.ps1`); depois, `python .agents/skills/vox-performance-analysis/scripts/extract_tracy_data.py "<TRACE_PATH>"`.
  - `vox test [--tracy] [filtro ou opções do cargo test]`: `cargo test --workspace`.
  - `vox journal list|text|timeline|state <pasta> [filtros]`: converte para texto uma gravação feita com `vox run --journal`; `separate <pasta>` cria um arquivo por sujeito se o jogo não fechou normalmente (guia: `docs/obsidian/journal-de-estado.md`).
  - `vox clean [--days <n>] [--keep-incremental <n>] [--all] [--yes]`: mostra o que sairia da `target` (versões antigas dos crates do Vox e de dependências externas, e caches incrementais excedentes ou sem uso há 7 dias, mantendo 2 sessões por crate por padrão) e pergunta antes de apagar. `vox build`/`vox run` também executam essa limpeza leve automaticamente ao final. `--yes` só com autorização do Ruan.
  - `run`, `tracy` e `build` aceitam `--release` e `--shader-debug` (ou `VOX_SHADER_DEBUG=1`).
- **Espaço em disco**: preferir `vox test <filtro>` a `cargo test -p <crate>`; `-p` muda as features das dependências e duplica artefatos na `target`.
- **Suíte E2E Python**: `python tests/e2e_vs34/run_e2e.py`.
- **Simulações e validadores Python**: `python tools/sim/<arquivo>.py` (ex.: `assets_check.py`, `events_check.py`, `entity_light_sim.py`, `hiz_sim.py`, `mipmap_sim.py`, `lod_coarse_sim.py`, `ui_sim.py`, `render_sim.py`, `pack_sim.py`, `edit_sim.py`, `mirror_sim.py`, `biomes_sim.py`, `physics_sim.py`, `light_sim.py`).
- **Flags CLI do `vox.exe`** (`cwd = bin/`): `--config <caminho>`, `--replay <arquivo.jsonl>`, `--exit-after-replay`, `--record`, `--no-record`, `--full-teardown`, `--pack <arquivo.vpack>`, `--time-of-day <0..1>` (hora inicial do mundo; 0,5 é meio-dia), `--save <pasta do mundo>` (abre e grava um mundo salvo; não combina com `--replay`), `--check-content` (confere configuração e conteúdo sem abrir janela), `--validation` (liga a validação do Vulkan, desligada por padrão; obrigatória ao conferir `0 VUIDs`), `--geometry-pipeline auto|mesh_shader|compute` (sobrescreve a opção do jogador), `--tracy` (ativa a inicialização do cliente Tracy quando compilado com a feature `tracy`), `--tracy-headless` (inicia `tracy-capture` sem janela conectado automaticamente, implicando `--tracy`), `--tracy-save-interval <1..3600>` (intervalo em segundos dos checkpoints periódicos, padrão 30), `--tracy-dir <pasta>` (pasta da captura sem janela), `--tracy-output <caminho>` (arquivo `.tracy` explícito), e só na build de debug `--debug-api-port <porta>`, `--no-debug-api`, `--journal`, `--journal-dir <pasta>`, `--journal-vram-mib <n>` (0 desliga a VRAM).
- **Consultar o jogo aberto (build de debug)**: `http://127.0.0.1:8690/` lista as rotas de leitura (chunks, bloco por posição, estruturas, jogador, mobs, configuração). Usar a skill `vox-debug-api`; guia em `docs/obsidian/api-de-debug.md`.
- **Conversor MagicaVoxel (`.vox` → `.vmesh`)**: `tools\vox2vmesh\vox2vmesh.exe` (build: `tools\vox2vmesh\build.bat`; inspeção: `vmesh_inspect.exe`).
