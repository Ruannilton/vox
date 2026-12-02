# AGENTS.md — Motor de Voxels (Vulkan 1.4 / Odin / Slang)

## Contexto e mapa do projeto
Motor GPU-driven e data-driven em **Odin** + **Vulkan 1.4** + **Slang** (`VERSION_STRING` em `src/version.odin`).
- **Leitura obrigatória antes de alterar pipeline**: `docs/arquitetura.md` (pipeline v3.0) e `docs/manual-tecnico.md` (contratos, bindings e layouts).
- **Fonte única de verdade de constantes e layouts GPU**: `src/assets/shaders/common.slang`.
- **Estrutura do código (`src/`)**:
  - `src/main.odin`, `src/utils.odin`, `src/version.odin`: pacote `main` (loop principal, input via bus, versão).
  - `src/engine/`: motor Vulkan 1.4, streaming incremental + world ownership na worker (VS-17/18), LOD coarse 8³ (VS-27), oclusão Hi-Z em duas fases (VS-30), deferred G-buffer MRT + path tracing/GI software (VS-23/24), iluminação unificada por entidades/Aura + World-Space Light Grid + ReSTIR DI (VS-31), edição E1, mirror CPU C2 + física (VS-19) + gameplay (VS-20), eventos/replay (VS-07), config INI (VS-08), assets/biomas/mipmaps (VS-12/21/22/29), telemetria (VS-05), Tracy CPU/GPU/memória (VS-15/16/28) e adapter `ui_hud.odin`.
  - `src/ui/`: pacote desacoplado de UI GPU-driven (`vendor:microui` + `ui.slang`, VS-25).
  - `src/assets/shaders/`: bibliotecas compartilhadas (`common.slang`, `lighting.slang`, `worldgen.slang`, `lib/FastNoiseLite.slang`) e shaders compilados para `bin/*.spv` (`voxel`, `edit`, `render`, `heavy`, `lod`, `hiz`, `light`, `entity_light`, `rt` multi-entry, `ui`).
- **Dados e configuração**:
  - `assets/` (copiado para `bin/assets/` no build): `blocks.json`, `biomes.json`, `models/*.vmesh` (convertidos de `.vox` via `tools/vox2vmesh/`) e `textures/`.
  - `bin/vox.ini` (override via `--config`): seções `[streaming]`, `[compute]`, `[sync]`, `[lighting]`, `[lod]`, `[textures]`, `[occlusion]`.

## Regras inegociáveis
0. Não escrever comentários no código (apenas documentar máscara de bit).
1. Voxel = 1 unidade³ sempre. Objetos maiores = múltiplos voxels-parte.
2. Slot 0 da paleta é AR. Nunca reciclar.
3. 1 claim = 1 lote = 1 valor de timeline (B1). Anti-ABA por coord+geração — vale para streaming full e para LOD coarse (`coarse_timeline_semaphore`, VS-27).
4. Nunca liberar slot de ring em voo; só o handler de conclusão libera (C2).
5. Orçamento mesh shader 256v/192t garantido por construção (subdivisão no full, regiões 2³ no coarse LOD com máx. 192v/96t, meshlets 64v/126t no heavy) — não assumir culling direcional.
6. Chunk com `CHUNK_FLAG_PALETTE_OVERFLOW` é somente-leitura.
7. Layouts de grid: mirror CPU é y-contíguo (`y|z<<5|x<<10`), `ChunkPage.heights` é z-contíguo (`x|z<<5`), scratch GPU e grade coarse 8³ (`x|z<<3|y<<6`) são x-contíguos. Não misturar.
8. Ordem de organização do código: imports primeiro, depois constantes, depois structs, depois funções públicas e por último funções privadas.
9. Funções não utilizadas em outros módulos devem ser privadas (`@(private)`); funções usadas apenas no mesmo arquivo devem ser privadas ao arquivo (`@(private="file")`).
10. Nomes de variáveis sempre legíveis, nada de abreviações.
11. Ownership do mundo pertence exclusivamente à worker thread (VS-18): `active_chunks`, streaming, completions B1, mirror e visibilidade rodam nela; handoff worker→main via 3 `PublishSnapshotSlot`s sem bloqueio.
12. `src/ui/` é um pacote desacoplado (VS-25): nunca importar `engine` nem `vendor:glfw`; toda integração passa pelos structs e callbacks de `ui.Setup`/`Input`/`Render_Info`.
13. Toda alocação/liberação de VRAM (via `GpuBuffer` ou VMA direto) deve manter paridade com `tracing_vram_alloc`/`tracing_vram_free` (VS-28) — `untracked_frees` deve ser 0 em todos os pools (`RAM`, `VRAM`, `VRAM_Blocks`).
14. Callbacks GLFW são produtores puros no bus de eventos (`src/engine/events.odin`, VS-07): nunca executar física, câmera ou edição dentro de callbacks.

## Workflow
- **Criação de ADR e spec**: subagente com **Gemini 4 Neon (thinking high)**; a partir da spec criada, gerar também um **arquivo de TASKS** (`docs/obsidian/especificacoes/VS-XX-<slug>-tasks.md`) com todas as etapas de alteração necessárias e validações de cada etapa. O agente principal mantém a orquestração, a aprovação pelo mantenedor e o tracking.
- **Desenvolvimento (implementação)**: subagente coder **Gemini 4 Hydrogen (thinking low)**, executando as etapas do arquivo de TASKS da spec.
- **Debug**: subagente coder **Gemini 4 Hydrogen (thinking low)**.
- **Escalonamento**: escalar para **Gemini 4 Neon** (parâmetro `model` do Agent) quando o subagente estiver travado.
- **Shaders**: mudança de shader → escrever/estender simulação Python em `tools/sim/` antes de integrar e validar os `.spv` compilados com `spirv-val`.
- **Pendências no código**: quando houver integração pendente, marcar com `TODO(VS-XX)` ou `TODO(BLK-XX)` referenciando a spec/backlog correspondente.
- **Documentação Obsidian (`docs/obsidian/`)**:
  - Especificações e planejamento precedem o código; documentação de comportamento integrado (`docs/arquitetura.md`, `docs/manual-tecnico.md` e `docs/obsidian/docs/`) deve mudar junto com o código.
  - Registrar specs em `docs/obsidian/especificacoes/` usando `docs/obsidian/modelos/modelo-especificacao.md`.
  - Registrar ADRs em `docs/obsidian/decisoes/` usando `docs/obsidian/modelos/modelo-decisao.md` e indexá-las em `docs/obsidian/decisoes/00-indice.md`.
  - Manter o frontmatter da spec, `docs/obsidian/tracking/status.md`, `docs/obsidian/tracking/dependencias.md` e `docs/obsidian/tracking/backlog.md` sincronizados a cada mudança.
  - Só iniciar implementação com spec aprovada e dependências concluídas; só marcar validação como `verificada` com evidência reproduzível.
- **Instrumentação e performance (Tracy)**:
  - Toda spec implementada deve ser instrumentada com zones Tracy (CPU e, quando aplicável, GPU) nos caminhos novos/alterados com nomes ligados ao domínio da spec, além de paridade de memória (regra 13).
  - Todos os arquivos de debug, telemetria, gravações e capturas ficam em `./bin/debug/<version>/` (`version = VERSION_STRING`), nas subpastas `tracy/`, `events/`, `telemetry/` e `log.txt` (`src/engine/debug_paths.odin`).
  - Ao finalizar cada implementação: rodar captura Tracy (via skill `vox-performance-analysis` / `run_perf_capture.ps1` ou `run_tracy.bat` + `tools/tracy/tracy-capture.exe`), salvar em `bin/debug/<version>/tracy/VS-XX_<descricao>.tracy`, validar `0 VUIDs` e `untracked_frees=0` (`--full-teardown` quando aplicável), e despachar um subagente coder (**Gemini 4 Hydrogen, thinking low**) para comparar a performance com a versão anterior; o relatório entra nas evidências dos ACs da spec.
- **Commit**: ao fim de uma especificação, realizar o commit passando o nome da especificação na mensagem (`VS-XX — ...`). O hook `tools/git-hooks/pre-commit` incrementa `src/version.odin` e regenera `docs/reference/engine.txt` e `docs/reference/main.txt` automaticamente.

## Recursos, skills e documentação
- **Odin**: documentação em `docs/Odin-Documentation` — NUNCA tentar ler a documentação completa; procurar apenas pelo item específico.
- **Documentação de aprendizado**: `docs/obsidian/docs/00-indice-docs.md` (visões Alto nível, Sistemas e Referência) e `docs/reference/` (gerado via `odin doc`).
- **Tracy**: documentação local em `docs/tracy/` (usar a skill `tracy-docs` sob demanda); binários em `tools/tracy/`; client em `vendor/tracy/tracy.lib` (compilado com `-MD`, `TRACY_MANUAL_LIFETIME` e `TRACY_DELAYED_INIT` — não inicializar antes do Vulkan).
- **Skills do projeto (`.agents/skills/`)**:
  - `vox-performance-analysis`: captura headless automatizada com Tracy (`vox_profiling.ini` + `benchmark_replay.jsonl`) e extração de CSVs/métricas por fase.
  - `tracy-docs`: consulta sob demanda à documentação oficial do Tracy em `docs/tracy/`.

## Comandos
- **Build e execução**: `run.bat` (compila shaders Slang → `bin/*.spv`, incluindo `rt.slang`, copia `assets/` → `bin/assets/`, compila `odin build .\src\ -out:./bin/vox.exe` e executa em `bin/`).
- **Build e execução com Tracy**: `run_tracy.bat [args...]` (exige `vendor\tracy\tracy.lib`; compila com `-define:TRACY_ENABLE=true -define:TRACY_CALLSTACK=10`).
- **Compilar client Tracy + ferramentas MCP/CSV**: `tools\build_tracy_client.bat`.
- **Testes unitários Odin**: `odin test ./src/engine` (e `odin test ./src/engine -define:TRACY_ENABLE=true`).
- **Simulações e validadores Python**: `python tools/sim/<arquivo>.py` (ex.: `assets_check.py`, `events_check.py`, `entity_light_sim.py`, `hiz_sim.py`, `mipmap_sim.py`, `lod_coarse_sim.py`, `ui_sim.py`, `render_sim.py`, `pack_sim.py`, `edit_sim.py`, `mirror_sim.py`, `biomes_sim.py`, `physics_sim.py`, `light_sim.py`).
- **Captura headless de performance**: `powershell -ExecutionPolicy Bypass -File .agents/skills/vox-performance-analysis/scripts/run_perf_capture.ps1 -OutputName <nome> [-DisableValidation]` e `python .agents/skills/vox-performance-analysis/scripts/extract_tracy_data.py "<TRACE_PATH>"`.
- **Flags CLI do `vox.exe`** (`cwd = bin/`): `--config <caminho>`, `--replay <arquivo.jsonl>`, `--exit-after-replay`, `--record`, `--no-record`, `--full-teardown`.
- **Conversor MagicaVoxel (`.vox` → `.vmesh`)**: `tools\vox2vmesh\vox2vmesh.exe` (build: `tools\vox2vmesh\build.bat`; inspeção: `vmesh_inspect.exe`).
