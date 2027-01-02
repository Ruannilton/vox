---
name: vox-performance-analysis
description: >-
  Executa análise automatizada de performance do Vox Engine compilando com Tracy
  Profiler, rodando captura headless com os parâmetros de vox_profiling.ini e um
  replay roteirizado de comportamentos (caminhada, rotação de câmera, edição de
  blocos e teleporte distante), e analisando o trace pela skill tracy-profiling.
  Use quando o usuário pedir para analisar, medir, perfilar ou comparar a
  performance da aplicação.
---

# Análise de Performance do Vox Engine

Workflow reproduzível para compilar, capturar via Tracy headless com a configuração `vox_profiling.ini`, simular comportamentos pelo sistema de replay (`VS-07`) e diagnosticar os dados usando a skill `tracy-profiling`.

## Visão Geral do Cenário Padrão

- **Configuração (`vox_profiling.ini`)**: usa `bin/vox_profiling.ini` se existir, com fallback para [resources/vox_profiling.ini](./resources/vox_profiling.ini) (`vision=16`, `generation=22`, `unload=24`, `simulation=3`, `shadow_distance=6`, `chunks_per_batch=32`, `batches_in_flight=1`, `frames_in_flight=2`, `max_jobs_per_frame=32`, `lod.radius_full=8`, `lod.radius_coarse=24`, `lod.radius_coarse_unload=26`).
- **Replay ([resources/benchmark_replay.jsonl](./resources/benchmark_replay.jsonl))**: ~30 s em 5 fases contínuas validadas por `tools/sim/events_check.py`:
  1. `warmup_streaming` (`0.0–5.0 s`): espera inicial para streaming, LOD coarse e aterrissagem.
  2. `look_around` (`5.0–10.0 s`): rotação completa de câmera (~360° yaw + varredura vertical).
  3. `walk_sprint` (`10.0–16.5 s`): corrida com `W` + `LEFT_SHIFT`, movimento diagonal `W` + `D` e pulo (`SPACE`).
  4. `block_edits` (`16.5–22.0 s`): teleporte para `[32, 73, 50]`, 12× `AddBlock` e 12× `RemoveBlock` + `Wait` para flush/relight. Até a 0.1.272 o destino era `[32, 56, 50]`, dentro da rocha: capturas dessas versões não são comparáveis nesta fase.
  5. `distant_teleport` (`22.0–30.0 s`): teleporte para `[2048, 170, 2048]` (fora do raio `unload`/`radius_coarse_unload`), pan de câmera, caminhada com `W` e `CloseRequested`.

## Passo 1 — Pré-requisitos e Verificação Rápida

1. Confirme que `vendor/tracy/tracy.lib` e `tools/tracy/tracy-capture.exe` existem (se `tracy.lib` faltar, instrua o usuário a rodar `tools/build_tracy_client.bat`).
2. Se `tools/tracy/tracy-capture.exe` for conectado a uma instância errada ou travar na porta `8086`, passe `-KillExisting` ao script de captura ou encerre processos `vox.exe`/`vox_tracy.exe` antes de iniciar.

## Passo 2 — Compilar, Capturar e Executar o Replay

Execute `vox perf` a partir da raiz do repositório; ele compila o que mudou e repassa os parâmetros a [scripts/run_perf_capture.ps1](./scripts/run_perf_capture.ps1):

```powershell
.\vox perf
```

Parâmetros úteis:
- `-OutputName <nome>`: nome da captura (salva em `bin/debug/<VERSION_STRING>/tracy/<nome>.tracy`; padrão `perf_YYYYMMDD_HHMMSS.tracy`).
- `-BuildProfile dev|release`: perfil do Cargo (padrão `release`).
- `-WithValidation`: ativa `--validation` (desligada por padrão no modo benchmark para isolar o custo real da GPU/CPU).
- `-DisableValidation`: mantida por compatibilidade (já é o padrão).
- `-Sampling`: compila com `tracy-sampling` (`sampling`, `system-tracing`, `context-switch-tracing`, `callstack-inlines`).
- `-ShaderDebug`: compila os shaders com `-g2 -O0`.
- `-SkipBuild`: reutiliza `bin/vox_tracy.exe` já compilado.
- `-KillExisting`: encerra processo ouvindo na porta TCP `8086` antes da captura.
- `-ReplayPath <caminho>` / `-ConfigPath <caminho>`: sobrescreve o replay ou o `.ini`.
- `-GeometryPipeline auto|mesh_shader|compute`: sobrescreve a opção do `.ini`. O modo usado e o tempo de montagem e desenho saem em `geometry`, no `metrics.json`.
- `-TimeoutSeconds <n>`: tempo limite aguardando o app encerrar (padrão `90`; usar `180` na primeira captura de uma pasta nova, sem cache de pipelines do driver).

## Arquitetura em 4 Camadas

1. **Camada 0 (Nativa sem Tracy)**: `vox.exe --bench --replay <arq.jsonl> --bench-warmup-frames 120 --bench-frames 600 --bench-out bench_summary.json` (opcional `--fixed-dt 0.0166667`).
2. **Camada 1 (Gate Tracy)**: `vox perf` (`release`, sem validation) → `extract_tracy_data.py` gera `metrics.json` → `vox perf compare <baseline.json> <atual.json>` retorna código não zero em regressão e alerta *thermal throttling* via `nvidia-smi`.
3. **Camada 2 (Host & Sync)**: `gungraun` no job `bench-linux` do CI (`benches/`), `vox sys-capture` (`nsys.exe`, timeline CPU↔GPU/WDDM) e `samply` opcional.
4. **Camada 3 (GPU & Shaders)**: `vox gpu-capture` (`ngfx-capture.exe`) com `--shader-debug` para inspecionar SOL %, SM occupancy e *warp stalls* por linha Slang (com labels `VK_EXT_debug_utils` automáticos nos passes e objetos). A instalação local do Nsight Graphics também inclui `ngfx-mcp.exe` para inspeção assistida. **Nota**: o RenderDoc não suporta Vulkan Ray Tracing — utilize-o apenas com RT desativado.

### Validação da Captura

Verifique na saída do script:
1. `events_check.py` retornou `OK: schema válido, 't' monotônico`.
2. O log da engine (`bin/debug/<VERSION_STRING>/log.txt`) mostra `Tracy IsConnected()=true`, `REPLAY SUMMARY: ... ignorados(aguardando)=0` e a config efetiva esperada de `vox_profiling.ini`.
3. `TRACE_PATH=...` foi impresso e possui tamanho `> 0`.

## Passo 3 — Extrair CSVs e Métricas por Fase

Execute [scripts/extract_tracy_data.py](./scripts/extract_tracy_data.py) apontando para o `.tracy` gerado:

```powershell
python .agents/skills/vox-performance-analysis/scripts/extract_tracy_data.py "<TRACE_PATH>"
```

O script cria `<trace_dir>/<trace_stem>_exports/` com:
- `zones_inclusive.csv` (estatísticas agregadas inclusivas)
- `zones_self.csv` (tempo exclusivo via `-e`)
- `frames_unwrapped.csv` (`-u -f frame`)
- `gpu_zones_unwrapped.csv` (`-g -u`)
- `plots_unwrapped.csv` (`-p -u`)
- `messages.csv` (`-m`)
- `summary.md` (tabela de frame pacing global, métricas por fase do replay, top CPU self/inclusive, top GPU zones e resumo dos plots).

> [!NOTE]
> O binário `tracy-csvexport.exe` v0.14.1 deste repositório não possui as flags `-F`/`-S`; por isso `extract_tracy_data.py` calcula os percentis (`P50`/`P75`/`P90`/`P95`/`P99`/`P99.9`/`max`/`cv_perc`) e a quebra por fase diretamente a partir de `frames_unwrapped.csv` e `gpu_zones_unwrapped.csv`.

## Passo 4 — Analisar com a Skill `tracy-profiling`

1. Leia obrigatoriamente a skill `tracy-profiling` existente em `C:\Users\ruann\.gemini\config\plugins\tracy-profiler\skills\tracy-profiling\SKILL.md` (e, quando necessário para métricas/armadilhas, `references/metrics-and-cli.md` e `references/pitfalls-and-hardware.md` na mesma pasta).
2. Leia [references/vox-tracy-zones.md](./references/vox-tracy-zones.md) para mapear zonas CPU/GPU, plots e locks específicos do Vox Engine.
3. Siga integralmente o workflow de triagem da `tracy-profiling`:
   - Verificar integridade da captura e ambiente (build `-OdinOptimization`, `VK_LAYER_KHRONOS_validation`, `TRACY_CALLSTACK=10`, resolução de timer).
   - Avaliar frame pacing global e por fase do replay (`warmup_streaming`, `look_around`, `walk_sprint`, `block_edits`, `distant_teleport`).
   - Separar tempo inclusivo vs. exclusivo (`zones_self.csv`), CPU vs. espera (`wait_timeline_us`, `wait_published_cond_us`, `in_flight_frames`) e GPU (`graphics` vs. `compute`).
   - Correlacionar picos de GPU (`light_relight`, `generate`, `draw_mesh`, `lod_draw_mesh`, `rt_trace`) com plots (`full_pending_tasks`, `lod_pending_tasks`, `light_jobs_pending`, `VRAM/device_local_used`).
4. **Análise interativa opcional (MCP / Subagente)**:
   - Para investigar histogramas, locks, context switches ou amostras detalhadas no `.tracy`, suba o Tracy MCP Server (`C:\Users\ruann\.gemini\config\plugins\tracy-profiler\skills\tracy-profiling\scripts\start_tracy_mcp.bat`) e use `load_capture` + `eval`, ou delegue a interpretação para o subagente `tracy-analyst` passando os arquivos em `<trace_stem>_exports/` e o caminho do `.tracy`.

## Passo 5 — Formato do Relatório Final

Apresente os achados seguindo a estrutura da skill `tracy-profiling`, complementada pela tabela de fases:
1. **Resumo da Captura e Validade**: versão (`VERSION_STRING`), modo de build (`-o:speed` ou padrão, `TRACY_CALLSTACK=10`), status de validation layers, duração, total de frames/zonas GPU e limitações observadas.
2. **Desempenho por Fase do Replay**: tabela comparando `warmup_streaming`, `look_around`, `walk_sprint`, `block_edits` e `distant_teleport` (`mean_ms`, `median_ms`, `p95_ms`, `max_ms`, `%>16.67ms`, `%>33.33ms` e gargalo GPU dominante).
3. **Principais Gargalos Ranqueados por Impacto**: separados entre CPU self time, CPU wait/sync e GPU (`graphics`/`compute`).
4. **Evidências de Causa Raiz**: nomes exatos de zonas, `arquivo:linha`, percentis e valores dos plots.
5. **Comparação Histórica (se houver captura anterior em `bin/debug/*/tracy/`)** e **Recomendações Acionáveis**.
