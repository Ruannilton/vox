---
id: VS-29-TASKS
titulo: Tarefas — mipmaps e filtragem de minificação nas texturas de blocos
tipo: tarefas
spec: VS-29
status: concluida
ultima_atualizacao: 2026-11-29
---

# VS-29 — Tarefas de implementação

Plano de execução da [[VS-29-mipmaps-texturas-blocos|VS-29]]. **Nenhuma etapa está autorizada.** Só iniciar após [[ADR-T6-mipmaps-texturas-blocos|ADR-T6]] aceita e VS-29 aprovada. Executar F0–F6 em ordem; F1 (simulação) precede qualquer mudança Slang. Regras do projeto: zero comentários no código (exceto máscaras de bit), ordem imports → constantes → structs → públicas → privadas, funções não usadas fora do arquivo com `@(private="file")`, nomes descritivos sem abreviações. Desenvolvimento e debug por subagente coder K2.8 thinking low (escalar para K3.1 se travar). Se a ADR-T6 for aceita com opções diferentes das recomendadas, ajustar as etapas afetadas antes de iniciar.

## Progresso

- [x] F0 — Baseline e riscos (VS-29-IMPL-01..02)
- [x] F1 — Simulação Python (VS-29-IMPL-03)
- [x] F2 — Configuração, features e provisionamento (VS-29-IMPL-04..05)
- [x] F3 — Geração CPU, upload multi-nível, sampler e paridade (VS-29-IMPL-06..08)
- [x] F4 — Shaders (VS-29-IMPL-09..10)
- [x] F5 — Validação integrada e documentação (VS-29-IMPL-11..12)
- [ ] F6 — Captura Tracy, comparação e fechamento (VS-29-IMPL-13 — capturas, extração, comparação e tracking concluídos; aguardam apenas validação visual A/B do AC-06 e `git commit` final)

## Fase 0 — Baseline e riscos

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-29-IMPL-01 | **Baseline de performance e roteiro.** Definir/gravar um replay (`--replay`, VS-07) de pan lento sobre terreno distante + campo de plantas + edições + 2 teleportes, com visão 20 e coarse 24 (`bin/vox_profiling.ini`). Capturar com o binário atual `bin/debug/<version>/tracy/VS-29_baseline_pre.tracy` (`run_tracy.bat` + `tracy-capture` ou `run_perf_capture.ps1`). Registrar o caminho do replay no histórico da spec. | REQ-MIP-10; AC-08 | Captura íntegra (frames > 1.500, zones `draw_mesh`/`lod_draw_mesh`/`rt_trace` presentes); replay reproduzível 2× com o mesmo roteiro. |
| VS-29-IMPL-02 | **Riscos de shader e BLK-42.** (a) `spirv-dis` de `render.spv`: registrar o opcode emitido pelo `discard` (`OpKill`/`OpTerminateInvocation`/`OpDemoteToHelperInvocation`) e a ordem atual derivadas × discard. (b) Inventariar todo acesso a `block_albedo_textures` (`render.slang` 115-117/248, `rt.slang` 397-399) e confirmar a origem dos erros `ComputeDerivativeGroupQuadsKHR`. (c) Repro BLK-42: protótipo descartável local (não commitado) do built-in com cadeia de mips e `maxLod` cheio em visão 22 e minificação extrema, 5 execuções. | REQ-MIP-08/09; AC-05/09 | Relatório no histórico da spec com opcode, lista de sites e resultado 5/5 do repro; se houver `DEVICE_LOST`, parar e propor emenda (`max_mip_levels` padrão > 0) antes da F3. |

## Fase 1 — Simulação Python (antes de qualquer Slang)

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-29-IMPL-03 | **`tools/sim/mipmap_sim.py`.** (1) Referência do gerador: níveis `floor(log2(max(w,h)))+1` limitados por `max_mip_levels`, dimensões `max(1, d>>k)`, box filter com pegada REPEAT e pesos proporcionais para ímpares, aritmética inteira com arredondamento definido, buffer nível-major e offsets. (2) Alfa: RGB ponderado por alfa, busca binária de escala para cobertura no limiar 128, camadas opacas com alfa 255. (3) Hash FNV-1a por nível e modo `--assets` que lê `assets/blocks.json` + PNGs (reusar `png_min.py`, com flip igual ao loader) e o built-in 16×16×256. (4) Orçamento: bytes da cadeia e razão sobre o mip 0. (5) Modelo de LOD: `λ = log2(max(|∂uv/∂x|,|∂uv/∂y|)·dim) + lod_bias`, para UV por face e para as 3 projeções triplanares, e nível do `SampleLevel` de RT (`mip_levels−1`). (6) Métrica de shimmer: rasterizar plano texturizado distante em pan sub-pixel por N frames, amostrando NEAREST 1 nível vs `trilinear` sobre a cadeia; medir variação temporal média de luminância. | REQ-MIP-01/02/07/10; AC-01/02/03/06 | Fixtures verdes: POT 1×1/2×2/16×16/256×256, NPOT 24×24/17×9, camada opaca, camada com alfa (planta real), alfa nulo, determinismo (2 execuções → hashes iguais); `|Δcobertura| ≤ 0,02`; razão de VRAM 16×16 = 341/256; shimmer cai ≥ 50%. `render_sim.py` e demais sims antigas seguem verdes. |

## Fase 2 — Configuração, features e provisionamento

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-29-IMPL-04 | **Seção `[textures]`.** `src/engine/config.odin`: aceitar `textures` nas duas listas de seções válidas do `config_parse_ini`; campos novos em `Config` (`texture_mipmaps`, `texture_filter` enum, `texture_anisotropy`, `texture_lod_bias` f32, `texture_max_mip_levels`) com defaults `true/trilinear/8/0.0/0`; parse de bool/enum/float; validação fatal de intervalos (REQ-MIP-06); `config_log_effective` imprime a seção. Documentar as chaves em `bin/vox.ini` e `bin/vox_profiling.ini`. | REQ-MIP-06; AC-04 | Build limpo; bateria de INI (válido, ausente, `filter=bilinear`, `anisotropy=0/17`, `lod_bias=3`, `max_mip_levels=10`, `mipmaps=talvez`) com fatal específico por chave e exit ≠ 0 antes da janela; defaults aplicados sem o arquivo. |
| VS-29-IMPL-05 | **Anisotropia e orçamento.** `engine_vukan.odin`: habilitar `samplerAnisotropy` em `init_device_feature_chain` somente se `query_device_features` a reportar (sem `collect_missing_features`); guardar `maxSamplerAnisotropy` e `maxSamplerLodBias` dos limites para o sampler. `config_device_bytes_required`: somar a cadeia nos caminhos JSON e built-in conforme a config (helper compartilhado de bytes por nível). | REQ-MIP-05/07; AC-04/07 | Log mostra feature habilitada/ausente e limites; validação de máquina (`validação de máquina OK — … bytes`) cresce exatamente a diferença calculada pela sim; zero VUIDs de feature não habilitada. |

## Fase 3 — Geração CPU, upload multi-nível, sampler e paridade

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-29-IMPL-06 | **Gerador de mips CPU.** Novo arquivo `src/engine/texture_mips.odin` com a função pública do pacote (camadas RGBA8 → buffer nível-major + `mip_levels` + offsets/dimensões) e auxiliares `@(private="file")`, espelhando a sim (pegada REPEAT, ímpares, arredondamento, cor ponderada por alfa, cobertura por busca binária). Integrar em `voxel_assets.odin` após `flip_rows`/montagem (`texture_mip_pixels` + offsets retidos e liberados no teardown existente) e no built-in (pixels da paleta passam ao gerador; buffer retido para paridade). Zone CPU `assets_texture_mip_generate` com contadores de camadas, níveis e bytes; log de níveis, bytes, razão e cobertura por camada com alfa. Com `mipmaps=false`, saída = 1 nível idêntico ao atual. | REQ-MIP-01/02/07/10; AC-01/02/03 | Build default/Tracy limpo; log com `mip_levels` e razão; hashes por nível no log iguais aos de `mipmap_sim.py --assets` (JSON e built-in); cobertura no log dentro de ±0,02; `assets_texture_mip_generate` ≤ 5 ms. |
| VS-29-IMPL-07 | **Imagem, view, upload e sampler.** `voxel_gpu.odin`: `gpu_image_2d_array_create(..., mip_levels, ...)` e `gpu_image_2d_array_view_create(..., mip_levels)`; `upload_to_device_image` com uma `BufferImageCopy` por nível (`bufferOffset` do nível, `mipLevel = k`, todas as camadas) e barriers `levelCount = mip_levels` (corrigir de passagem o `dstStageMask` final para estágio de leitura de shader válido na fila compute, sem VUID). Unificar os dois `vk.CreateSampler` em uma função `@(private="file")` que lê a config (mag NEAREST; min/mip por preset; `maxLod`; `mipLodBias` com clamp; anisotropia com clamp/fallback). Zone CPU `assets_texture_mip_upload`. Dummy PBR permanece 1 nível. | REQ-MIP-03/04/05; AC-01/04 | Validation layers sem VUIDs no init (default e Tracy); inspeção/log dos `SamplerCreateInfo` para os 3 presets e anisotropia 1/8/16; `mipmaps=false` gera CreateInfo idênticos à VS-21; pool `"VRAM"` mostra `vram/albedo_palette` com razão 1,30–1,40. |
| VS-29-IMPL-08 | **Paridade por nível.** Estender `debug_texture_parity`: readback de todos os níveis (uma região por nível) para o buffer host, comparação byte a byte com o buffer CPU e hash FNV-1a por nível no log; cobrir também o built-in (remover o early-out). Barriers cobrindo todos os níveis. | REQ-MIP-10; AC-02 | `DEBUG TEXTURE PARITY OK` por nível (JSON e built-in) com 0 bytes divergentes; mip 0 igual à VS-21; zero VUIDs. |

## Fase 4 — Shaders

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-29-IMPL-09 | **Fragment com `SampleGrad`.** `render.slang`: em `shade_voxel` e `depth_prepass`, calcular no topo (antes de `lod_transition_discard`) `ddx/ddy` de `input.uv` e `input.world_position` e a normal por derivadas; passar a `resolve_albedo`/`fetch_albedo`/`sample_triplanar_albedo` uma struct de gradientes; trocar os 4 `Sample` por `SampleGrad` (UV: gradientes de `uv`; triplanar: de `zy`, `xz`, `xy`). Seleção de face, faceforward, alpha-test, highlight e dither inalterados. Estender `render_sim.py` com o modelo de seleção de LOD/gradiente da sim antes da integração. | REQ-MIP-08; AC-05 | Sims (`mipmap_sim.py`, `render_sim.py` e demais) verdes antes do shader; `slangc` + `spirv-val` limpos; `spirv-dis` mostra derivadas antes do opcode de discard; grep sem `block_albedo_textures.Sample(`; smoke com plantas/highlight/dither sem regressão. |
| VS-29-IMPL-10 | **Compute de GI com `SampleLevel`.** `rt.slang`: `rt_sample_triplanar_albedo` recebe o nível e usa `SampleLevel(…, mip_levels − 1)`; nível entregue por campo do UBO de RT (`rt_globals`) espelhado Odin/Slang com `#assert` de tamanho/offset (ou constante de especialização), 0 com `mipmaps=false`. | REQ-MIP-09; AC-05 | `spirv-val` limpo; grep sem `Sample(` implícito em `rt.slang`; validation sem os erros `ComputeDerivativeGroupQuadsKHR` (ou origem remanescente documentada); GI visualmente íntegra (debug view 2) no smoke. |

## Fase 5 — Validação integrada e documentação

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-29-IMPL-11 | **Matriz funcional, stress e A/B visual.** Executar: `mipmaps` on/off; presets `trilinear`/`nearest_mip_linear`/`nearest`; anisotropia 1/8/16; `lod_bias` −1/0/+1; `max_mip_levels` 0/3; JSON e built-in. Stress 5× por build (default/Tracy) com o replay da IMPL-01 e `--full-teardown`. Screenshots A/B (mesmo replay e timestamps) para o mantenedor: visão distante, plantas distantes, voxel próximo ampliado. Rodar `mipmap_sim.py --shimmer` e registrar a métrica. | AC-01..06/09 | 10/10 execuções sem VUIDs/threading novos e sem `DEVICE_LOST`; paridade por nível em todas as variantes; métrica de shimmer ≥ 50%; screenshots entregues ao mantenedor (AC-06 visual é manual). |
| VS-29-IMPL-12 | **Documentação e emendas.** Atualizar `docs/obsidian/docs/20-sistemas/sistema-suporte.md` (seção do sampler → mipmaps/filtragem/INI), `sistema-renderizacao.md` (amostragem), `docs/obsidian/docs/10-alto-nivel/visao-geral.md` (fragment), `docs/obsidian/docs/30-referencia/ref-voxel-gpu.md` (imagem/sampler/upload/paridade), `ref-shaders.md` (`SampleGrad`/`SampleLevel`), `ref-assets-config-events.md` (`[textures]`), `ref-voxel-types.md` se houver campo novo, `docs/arquitetura.md` e `docs/manual-tecnico.md`; notas de superseção parcial em VS-21 (REQ-TEX-03) e ADR-T5 (Filtro) e emenda VS-08 (`[textures]`); referência de zones em `.agents/skills/vox-performance-analysis/references/vox-tracy-zones.md`. | REQ-MIP-10 | Links Obsidian válidos; `git diff --check` limpo; docs descrevem o comportamento integrado real. |

## Fase 6 — Captura Tracy, comparação e fechamento

| ID | Etapa e alterações | Requisitos / ACs | Validação obrigatória |
| --- | --- | --- | --- |
| VS-29-IMPL-13 | **Captura, comparação e commit.** Com o binário final: `bin/debug/<version>/tracy/VS-29_baseline_mipmaps_off.tracy` (`mipmaps=false`) e `bin/debug/<version>/tracy/VS-29_mipmaps_texturas_blocos.tracy` (padrão), mesmo replay da IMPL-01 via `run_tracy.bat` + `tracy-capture`. Extrair com `extract_tracy_data.py`. Despachar subagente coder K2.8 thinking low para comparar (frame médio/p95, GPU `draw_mesh`/`lod_draw_mesh`/`rt_trace`, `assets_texture_mip_generate`/`_upload`, pool `"VRAM"` e `VRAM/vma_allocations`) contra a baseline `mipmaps=false` e contra `VS-29_baseline_pre.tracy`. Registrar o relatório nas evidências AC-07/AC-08, atualizar frontmatter da spec, `status.md`, `dependencias.md`, `backlog.md` (fechar BLK-14) e índice/frontmatter da ADR-T6. Commit com mensagem contendo `VS-29 — Mipmaps e filtragem de minificação nas texturas de blocos`. | AC-07/AC-08 (e fechamento de AC-01..09) | Capturas íntegras; frame sem regressão > 3%, GPU sem regressão > 5%, VRAM 1,30–1,40×; relatório registrado; tracking sincronizado; working tree limpo após o commit. |
