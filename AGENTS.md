# AGENTS.md — Motor de Voxels (Vulkan 1.4 / Rust / Slang)


## Regras inegociáveis
0. Não escrever comentários no código (apenas documentar máscara de bit).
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

## Workflow
- **Migração para Rust**: por não introduzir novas features, o port segue exclusivamente `docs/port_rust/plan.md` e `docs/port_rust/tasks.md`, sem criação de novas ADRs ou specs em `docs/obsidian/`.
- **Criação de ADR e spec (novas features)**: subagente com **Gemini 4 Neon (thinking high)**; a partir da spec criada, gerar também um **arquivo de TASKS** (`docs/obsidian/especificacoes/VS-XX-<slug>-tasks.md`) com todas as etapas de alteração necessárias e validações de cada etapa. O agente principal mantém a orquestração, a aprovação pelo mantenedor e o tracking.
- **Desenvolvimento (implementação)**: subagente coder **Gemini 4 Hydrogen (thinking low)**, executando as etapas do arquivo de TASKS.
- **Debug**: subagente coder **Gemini 4 Hydrogen (thinking low)**.
- **Escalonamento**: escalar para **Gemini 4 Neon** (parâmetro `model` do Agent) quando o subagente estiver travado.
- **Shaders**: mudança de shader Slang → escrever/estender simulação Python em `tools/sim/` antes de integrar e validar os `.spv` compilados com `spirv-val --target-env vulkan1.4` (e reflexão `rspirv-reflect` no Frame Graph).
- **Pendências no código**: quando houver integração pendente, marcar com `TODO(VS-XX)` ou `TODO(BLK-XX)` referenciando a spec/backlog correspondente.
- **Documentação Obsidian (`docs/obsidian/`)**:
  - Para novas features, especificações e planejamento precedem o código; documentação de comportamento integrado (`docs/arquitetura.md`, `docs/manual-tecnico.md` e `docs/obsidian/docs/`) deve mudar junto com o código.
  - Registrar specs em `docs/obsidian/especificacoes/` usando `docs/obsidian/modelos/modelo-especificacao.md`.
  - Registrar ADRs em `docs/obsidian/decisoes/` usando `docs/obsidian/modelos/modelo-decisao.md` e indexá-las em `docs/obsidian/decisoes/00-indice.md`.
  - Manter o frontmatter da spec, `docs/obsidian/tracking/status.md`, `docs/obsidian/tracking/dependencias.md` e `docs/obsidian/tracking/backlog.md` sincronizados a cada mudança.
  - Só iniciar implementação de nova feature com spec aprovada e dependências concluídas; só marcar validação como `verificada` com evidência reproduzível.
- **Instrumentação e performance (Tracy)**:
  - Toda feature/etapa implementada deve ser instrumentada com zones Tracy (CPU e, quando aplicável, GPU) via crate oficial `tracy-client` (`--features tracy`, com `manual-lifetime` e `delayed-init` — nunca inicializar antes do Vulkan, `BLK-37`), além de paridade de memória (regra 14).
  - Todos os arquivos de debug, telemetria, gravações e capturas ficam em `./bin/debug/<version>/`, nas subpastas `tracy/`, `events/`, `telemetry/` e `log.txt` (`debug_paths.rs`).
  - Ao finalizar cada implementação: rodar captura Tracy (via skill `vox-performance-analysis` / `run_perf_capture.ps1` ou `run_tracy.bat` + `tools/tracy/tracy-capture.exe`), salvar em `bin/debug/<version>/tracy/<nome>.tracy`, validar `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees=0` (`--full-teardown` quando aplicável), e despachar um subagente coder (**Gemini 4 Hydrogen, thinking low**) para comparar a performance com a versão anterior.
- **Commit**: ao fim de uma especificação ou marco, realizar o commit referenciando o identificador na mensagem (`VS-XX — ...` ou `PR-XX — ...`). O hook `tools/git-hooks/pre-commit` automatiza o versionamento (em `Cargo.toml` após a transição do port; `src/version.odin` até `PR-35`).

## Recursos, skills e documentação
- **Stack Rust / Vulkan 1.4 da engine**: `ash` (Vulkan 1.4, `EXT_mesh_shader`, `EXT_shader_object`, `EXT_memory_budget`, `KHR_compute_shader_derivatives`), `ash-window`, `vk-mem`, `winit`, `raw-window-handle`, `bevy_ecs`, `glam`, `bytemuck`, `rspirv-reflect`, `egui`, `egui-winit`, `thiserror`, `tracing`, `tracing-subscriber`, `tracy-client` (feature `tracy`).
- **Ferramentas auxiliares e testes (mantidos nas linguagens originais)**:
  - `tools/vox_mod/` e `tools/vox_pack/` (Odin — empacotamento `.vmod` e `.vpack`).
  - `tools/vox2vmesh/` (C++ + `meshoptimizer` + `vmesh_inspect.odin`).
  - `tools/sim/` e `tests/e2e_vs34/` (Python — simuladores e suíte E2E Tiers 1–4).
- **Documentação de aprendizado**: `docs/obsidian/docs/00-indice-docs.md` (visões Alto nível, Sistemas e Referência) e `docs/port_rust/` (plano e tasks do port).
- **Tracy**: documentação local em `docs/tracy/` (usar a skill `tracy-docs` sob demanda); binários de captura/análise em `tools/tracy/`; integração na engine via crate oficial `tracy-client` (`--features tracy`).
- **Skills do projeto (`.agents/skills/`)**:
  - `vox-performance-analysis`: captura headless automatizada com Tracy (`vox_profiling.ini` + `benchmark_replay.jsonl`) e extração de CSVs/métricas por fase.
  - `tracy-docs`: consulta sob demanda à documentação oficial do Tracy em `docs/tracy/`.

## Comandos
- **Build e execução**: `run.bat` (compila shaders Slang → `bin/*.spv`, incluindo `rt.slang`, compila/executa `vox-mod` e `vox-pack` em Odin gerando `bin/game.vpack`, compila a engine Rust via `cargo build --bin vox`, copia para `bin/vox.exe` e executa em `bin/`).
- **Build e execução com Tracy**: `run_tracy.bat [args...]` (abre `tools\tracy\tracy-profiler.exe` se disponível, compila shaders + mods/pack, compila com `cargo build --bin vox --features tracy`, copia para `bin/vox.exe` e executa em `bin/`).
- **Testes unitários Rust**: `cargo test --workspace` (e `cargo test --workspace --features tracy`).
- **Suíte E2E Python**: `python tests/e2e_vs34/run_e2e.py`.
- **Simulações e validadores Python**: `python tools/sim/<arquivo>.py` (ex.: `assets_check.py`, `events_check.py`, `entity_light_sim.py`, `hiz_sim.py`, `mipmap_sim.py`, `lod_coarse_sim.py`, `ui_sim.py`, `render_sim.py`, `pack_sim.py`, `edit_sim.py`, `mirror_sim.py`, `biomes_sim.py`, `physics_sim.py`, `light_sim.py`).
- **Captura headless de performance**: `powershell -ExecutionPolicy Bypass -File .agents/skills/vox-performance-analysis/scripts/run_perf_capture.ps1 -OutputName <nome> [-BuildProfile dev|release] [-DisableValidation]` e `python .agents/skills/vox-performance-analysis/scripts/extract_tracy_data.py "<TRACE_PATH>"`.
- **Flags CLI do `vox.exe`** (`cwd = bin/`): `--config <caminho>`, `--replay <arquivo.jsonl>`, `--exit-after-replay`, `--record`, `--no-record`, `--full-teardown`.
- **Conversor MagicaVoxel (`.vox` → `.vmesh`)**: `tools\vox2vmesh\vox2vmesh.exe` (build: `tools\vox2vmesh\build.bat`; inspeção: `vmesh_inspect.exe`).
