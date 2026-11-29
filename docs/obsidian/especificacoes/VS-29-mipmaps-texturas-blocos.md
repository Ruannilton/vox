---
id: VS-29
titulo: Mipmaps e filtragem de minificação nas texturas de blocos
tipo: especificacao
status_spec: em-revisao
status_implementacao: nao-iniciada
status_validacao: nao-iniciada
depende_de: [VS-08, VS-14, VS-21]
bloqueada_por: [ADR-T6]
requisitos: [REQ-MIP-01, REQ-MIP-02, REQ-MIP-03, REQ-MIP-04, REQ-MIP-05, REQ-MIP-06, REQ-MIP-07, REQ-MIP-08, REQ-MIP-09, REQ-MIP-10]
ultima_atualizacao: 2026-11-29
---

# VS-29 — Mipmaps e filtragem de minificação nas texturas de blocos

## Objetivo

Eliminar o aliasing e o shimmer das texturas de blocos em visão distante (anel full e coarse) com uma cadeia de mipmaps gerada deterministicamente na CPU, filtragem de minificação configurável (padrão trilinear + anisotropia) e amostragem com derivadas bem definidas no fragment e LOD explícito no compute de GI — preservando a magnificação NEAREST (estética pixelada), a cobertura do alpha-test das plantas e o caminho built-in, com custo de VRAM ≈ +33% medido e sem regressão de frame.

## Rastreabilidade

- Backlog: fecha [[backlog|BLK-14]] (*Mipmaps e filtragem trilinear nas texturas de blocos*, não-escopo da VS-12/VS-21).
- Decisão: [[ADR-T6-mipmaps-texturas-blocos|ADR-T6]] (`proposta`; bloqueia a aprovação desta spec).
- Supersede parcialmente: REQ-TEX-03 da [[VS-21-texturas-nearest-flip-stb-faces|VS-21]] e o ponto Filtro da [[ADR-T5-texturas-stb-face|ADR-T5]] (somente minificação; mag NEAREST permanece).
- Fundação: [[VS-21-texturas-nearest-flip-stb-faces|VS-21]] (stb/flip/sampler/faces), [[VS-08-config-ini-provisionamento|VS-08]] (INI e provisionamento), [[VS-14-plantas-alpha-test-spawn|VS-14]] (alpha-test 0,5).
- Interações: [[VS-27-lod-renderizacao-voxels|VS-27]] (dither `lod_transition_discard` antes da amostragem; anel coarse sempre triplanar), [[VS-24-path-tracing-gi|VS-24]] (`rt_sample_triplanar_albedo` em compute), [[VS-28-tracy-memory-ram-vram|VS-28]] (pool `"VRAM"` e plots `VRAM/*`), BLK-42 (DEVICE_LOST com texels pequenos em minificação extrema).
- Referências de código: `src/engine/voxel_assets.odin` (`flip_rows`, `texture_pixels`, `MAX_ASSET_TEXTURE_DIM`), `src/engine/voxel_gpu.odin` (`upload_asset_textures`, `upload_palette_textures`, `gpu_image_2d_array_create`, `gpu_image_2d_array_view_create`, `upload_to_device_image`, `debug_texture_parity`, `texture_sampler`), `src/engine/config.odin` (`config_parse_ini`, `config_device_bytes_required`), `src/engine/engine_vukan.odin` (`init_device_feature_chain`, limites do device), `src/assets/shaders/render.slang` (`sample_triplanar_albedo`, `fetch_albedo`, `resolve_albedo`, `shade_voxel`, `depth_prepass`), `src/assets/shaders/rt.slang` (`rt_sample_triplanar_albedo`, `rt_trace`), `tools/sim/render_sim.py`, `tools/sim/png_min.py`.

## Requisitos

- **REQ-MIP-01 — Cadeia de mips gerada na CPU.** Para cada camada, após decode/flip, gerar níveis `k = 1..L−1` com `L = floor(log2(max(w,h))) + 1` (limitado por `textures.max_mip_levels` quando > 0) e dimensões `max(1, floor(d/2^k))`. Redução por box filter sobre a pegada do texel-fonte com **endereçamento REPEAT** e pesos proporcionais em dimensões ímpares (não exige potência de 2); aritmética inteira com arredondamento definido (determinística, bit a bit reproduzível pela sim). Média no espaço armazenado UNORM (ADR-T6 D8-A). O mesmo código atende o caminho JSON e a paleta built-in. Buffer de saída contíguo **nível-major** (nível → camadas → linhas), com offsets por nível.
- **REQ-MIP-02 — Alfa e cobertura.** Camadas com algum texel `a < 255`: RGB ponderado por alfa (média simples se Σa = 0) e alfa do nível escalado por busca binária para que a fração de texels com `a ≥ 128` (limiar 0,5 do alpha-test) iguale a do mip 0, com tolerância `|Δcobertura| ≤ 0,02` por nível com ao menos 4 texels. Camadas totalmente opacas mantêm alfa 255 em todos os níveis.
- **REQ-MIP-03 — Imagem, view e upload multi-nível.** `gpu_image_2d_array_create` e `gpu_image_2d_array_view_create` recebem `mip_levels`; `upload_to_device_image` copia uma `BufferImageCopy` por nível (todas as camadas) e as barriers usam `levelCount = mip_levels`. A imagem segue `R8G8B8A8_UNORM`, `SAMPLED | TRANSFER_DST | TRANSFER_SRC`, fila de upload inalterada (compute). Dummy PBR permanece 1×1, 1 nível.
- **REQ-MIP-04 — Sampler único configurável.** Os dois `vk.CreateSampler` duplicados viram uma função privada única que lê a config: `magFilter = NEAREST` sempre; `filter` → (`trilinear`: min LINEAR/mipmap LINEAR; `nearest_mip_linear`: min NEAREST/mipmap LINEAR; `nearest`: min NEAREST/mipmap NEAREST); `maxLod = mip_levels − 1` (ou `VK_LOD_CLAMP_NONE` equivalente); `mipLodBias = lod_bias` com clamp em `maxSamplerLodBias`; `anisotropyEnable`/`maxAnisotropy` conforme REQ-MIP-05; REPEAT nos 3 eixos. Com `mipmaps = false`: 1 nível, `maxLod = 0`, min/mip NEAREST, sem anisotropia — **idêntico à VS-21**.
- **REQ-MIP-05 — Anisotropia opcional.** `samplerAnisotropy` é habilitada na cadeia de features quando o device a reporta, sem entrar em `collect_missing_features`. `maxAnisotropy = clamp(anisotropy, 1, limits.maxSamplerAnisotropy)`; `anisotropy = 1` ou feature ausente → `anisotropyEnable = false` (ausência com warning único no log).
- **REQ-MIP-06 — Configuração `[textures]`.** Nova seção no INI (VS-08) aceita pelo parser: `mipmaps` (`true|false`, padrão `true`), `filter` (`trilinear|nearest_mip_linear|nearest`, padrão `trilinear`), `anisotropy` (`1..16`, padrão `8`), `lod_bias` (`-2.0..2.0`, padrão `0.0`), `max_mip_levels` (`0..9`, padrão `0` = cadeia completa). Valor malformado/fora do intervalo é fatal com mensagem citando seção/chave; `config_log_effective` imprime a seção; `bin/vox.ini` e `bin/vox_profiling.ini` documentam as chaves.
- **REQ-MIP-07 — Provisionamento e telemetria de VRAM.** `config_device_bytes_required` soma `Σ_k w_k·h_k·camadas·4` (JSON e built-in) conforme a config efetiva; o log de upload publica níveis, bytes da cadeia e razão sobre o mip 0; o pool `"VRAM"` (VS-28) passa a refletir a alocação maior sem mudança na instrumentação.
- **REQ-MIP-08 — Derivadas e amostragem no fragment.** `shade_voxel` e `depth_prepass` calculam no topo, em fluxo uniforme e **antes** de `lod_transition_discard` e de qualquer branch, `ddx/ddy` de `input.uv` e `input.world_position` (e a normal por derivadas); `fetch_albedo`/`sample_triplanar_albedo` recebem os gradientes e usam `SampleGrad` (UV: gradientes de `uv`; triplanar: de `zy`, `xz`, `xy`). Seleção de face (REQ-TEX-06), faceforward, alpha-test 0,5, highlight e dither permanecem com o mesmo comportamento. Nenhum `Sample` implícito em `block_albedo_textures` permanece em `render.slang`. O opcode do `discard` emitido pelo `slangc` é registrado (inspeção `spirv-dis`).
- **REQ-MIP-09 — LOD explícito em compute.** `rt_sample_triplanar_albedo` usa `SampleLevel` no último nível (`mip_levels − 1`, média da camada — ADR-T6 D7-B), lido de campo do UBO de RT (ou constante derivada no upload); com `mipmaps = false` o nível é 0. Nenhum `Sample` implícito permanece em `rt.slang`; os erros pré-existentes de capability `ComputeDerivativeGroupQuadsKHR` devem desaparecer ou ter a origem remanescente documentada.
- **REQ-MIP-10 — Simulação, paridade, instrumentação e evidência.** `tools/sim/mipmap_sim.py` (antes de qualquer mudança Slang) é a referência do REQ-MIP-01/02, do modelo de LOD por gradiente (UV, triplanar, RT) e da métrica de shimmer; `debug_texture_parity` compara **todos os níveis** com o buffer CPU nos caminhos JSON e built-in e publica hash FNV-1a por nível, que a sim reproduz a partir das PNGs reais. Zones Tracy CPU `assets_texture_mip_generate` (contagem de camadas/níveis/bytes) e `assets_texture_mip_upload`; o custo de render é medido pelas zones GPU existentes (`draw_mesh`, `lod_draw_mesh`, zones de `rt_trace`). Fechamento com `bin/debug/<version>/tracy/VS-29_mipmaps_texturas_blocos.tracy` e baseline `VS-29_baseline_mipmaps_off.tracy` (mesmo binário, `mipmaps=false`, mesmo roteiro), comparação por subagente coder K2.8 thinking low.

## Escopo

- Geração CPU da cadeia (cor ponderada por alfa, cobertura preservada) nos caminhos JSON e built-in.
- Imagem/view/upload multi-nível, sampler único configurável, anisotropia opcional.
- Seção `[textures]` no INI, provisionamento e logs.
- `SampleGrad` no fragment e `SampleLevel` no compute de GI.
- Sim Python, paridade por nível, zones Tracy, stress, capturas comparativas e documentação.

## Não escopo

- Atlas da UI (`ui.slang`, `SampleLevel(..., 0)` próprio) e imagens de RT/G-buffer.
- Formatos `*_SRGB`, compressão BC/ASTC, texturas HDR/16-bit, mips autorados em arquivo, hot-reload.
- Sampler por bloco/material, PBR real (binding 9 continua dummy 1×1).
- Ray cones na GI (evolução da ADR-T6 D7-C), otimização triplanar de amostra única, filtragem/mips para o anel coarse além do que o sampler fornece.
- Ferramenta nova de captura de frame (screenshots A/B ficam com o mantenedor; ver Questões abertas).

## Dependências

- [[VS-08-config-ini-provisionamento|VS-08]], [[VS-14-plantas-alpha-test-spawn|VS-14]] e [[VS-21-texturas-nearest-flip-stb-faces|VS-21]] concluídas e verificadas.
- [[ADR-T6-mipmaps-texturas-blocos|ADR-T6]] `proposta` — bloqueia a aprovação.
- Transversais (código presente na árvore; não bloqueiam, mas não podem regredir): VS-24 (`rt.slang`, em validação), VS-27 (dither/coarse, em validação), VS-28 (pool `"VRAM"`, em validação). Evidências da VS-29 devem mostrar GI, dither e plots de VRAM íntegros.
- Pré-condição técnica: repro do BLK-42 com cadeia de mips (F0 das TASKS) limpo antes de ativar `mipmaps=true` como padrão.

## Interfaces e recursos

| Contrato | Conteúdo | Observação |
| --- | --- | --- |
| Gerador de mips (CPU) | camadas RGBA8 `w×h×N` → buffer nível-major + `mip_levels` + offsets/tamanhos por nível | Função pura privada; mesma saída que `mipmap_sim.py` (hash por nível) |
| `voxel_assets` | passa a reter a cadeia completa (`texture_mip_pixels`/offsets) | RAM extra ≈ +33% do buffer de pixels, liberada no teardown existente |
| `gpu_image_2d_array_create(w, h, camadas, mip_levels, nome)` | `mipLevels = mip_levels` | Dummy PBR com 1 |
| `gpu_image_2d_array_view_create(imagem, camadas, mip_levels)` | `levelCount = mip_levels` | Binding 8 inalterado |
| `upload_to_device_image` | 1 região por nível, barriers em todos os níveis | Fila compute (blit não é usado) |
| Sampler único | mag NEAREST; min/mip por `filter`; `maxLod`, `mipLodBias`, anisotropia | Uma função, chamada pelos dois caminhos |
| `[textures]` INI | `mipmaps`, `filter`, `anisotropy`, `lod_bias`, `max_mip_levels` | Startup apenas; fatal em valor inválido |
| `config_device_bytes_required` | soma da cadeia | ≈ 4/3 do mip 0 em POT quadrado |
| `render.slang` | gradientes no topo → `SampleGrad` | Antes do dither/discard |
| `rt.slang` | `SampleLevel(último nível)` | Nível via UBO de RT |
| `debug_texture_parity` | readback de todos os níveis × buffer CPU; hash por nível | JSON e built-in |

Invariantes e orçamentos: `L ≤ 9` (256 → 1); mip 0 bit a bit idêntico à VS-21; VRAM do albedo entre 1,30× e 1,40× do mip 0 (alinhamento VMA incluído); custo CPU de geração ≤ 5 ms para o conjunto de assets atual (16×16); nenhum binding, layout de `BlockDefinition` ou constante de `common.slang` alterado (exceto campo de UBO de RT, se necessário, espelhado Odin/Slang).

## Cenários

### Visão distante sem shimmer

- **Dado** visão 20, anel coarse até 24, `filter = trilinear`, `anisotropy = 8` e câmera em pan lento sobre terreno de grama/pedra.
- **Quando** o mesmo roteiro roda com `mipmaps=false` e `mipmaps=true`.
- **Então** faces distantes exibem cor média estável em vez de texels aleatórios por frame; a métrica de shimmer (sim) cai pelo menos 50% e as capturas do mantenedor confirmam; voxels próximos continuam pixel-perfect (mag NEAREST).

### Plantas a distância

- **Dado** campo de plantas (TRANSPARENT, alpha-test 0,5).
- **Quando** a câmera se afasta até que as plantas usem níveis ≥ 2.
- **Então** a cobertura por nível se mantém dentro de ±0,02 da do mip 0 (sim e log) e as plantas não desaparecem nem incham; sem halo escuro nas bordas.

### Rota de retorno e built-in

- **Dado** `mipmaps=false` ou ausência de `assets/blocks.json`.
- **Quando** a engine inicializa.
- **Então** `mipmaps=false` reproduz a VS-21 (1 nível, sampler NEAREST `maxLod=0`, `DEBUG TEXTURE PARITY OK`), e o built-in 16×16×256 recebe 5 níveis com paridade por nível.

### Falhas e limites

- INI com `filter=bilinear`, `anisotropy=0`/`17`, `lod_bias=3` ou `max_mip_levels=10` → erro fatal antes da janela citando a chave.
- Device sem `samplerAnisotropy` → anisotropia 1 com warning; sem falha.
- Textura 256×256 ou NPOT (ex.: 24×24) → `L` correto e paridade com a sim; dimensões ímpares cobertas por pesos proporcionais.
- Minificação extrema com níveis 2×2/1×1 (cenário BLK-42) → zero `DEVICE_LOST` no stress; caso contrário, `max_mip_levels` limita e o achado vira emenda.
- Edição, streaming e teleportes não tocam as texturas (upload único no init); nada é recriado em voo.

## Critérios de aceitação

| ID | Critério verificável | Validação planejada | Evidência |
| --- | --- | --- | --- |
| VS-29-AC-01 | `mip_levels = floor(log2(max(w,h))) + 1` (ou `min` com `max_mip_levels`), dimensões por nível corretas, `ImageCreateInfo.mipLevels`/view `levelCount` coerentes nos caminhos JSON e built-in | Sim (casos POT/NPOT/1×1/256) + log de upload + inspeção dos CreateInfo | Pendente |
| VS-29-AC-02 | Readback de todos os níveis == buffer CPU (0 bytes divergentes); hash FNV-1a por nível do log == hash da sim sobre as PNGs reais; mip 0 idêntico à VS-21 | `debug_texture_parity` estendido + `mipmap_sim.py --assets` | Pendente |
| VS-29-AC-03 | Camadas com alfa: `|cobertura_k − cobertura_0| ≤ 0,02` em todo nível com ≥ 4 texels; RGB ponderado sem halo; camadas opacas com alfa 255 em todos os níveis | Sim (fixtures + PNG da planta) + log de cobertura por camada | Pendente |
| VS-29-AC-04 | Sampler segue a config (3 presets, anisotropia 1/8/16 com clamp, `lod_bias`, fallback sem feature); `mipmaps=false` reproduz a VS-21 bit a bit; INI inválido é fatal com mensagem específica | Matriz de execuções + inspeção dos CreateInfo + bateria de INI | Pendente |
| VS-29-AC-05 | Nenhum `Sample` implícito em `block_albedo_textures` em `render.slang`/`rt.slang`; gradientes calculados antes do discard (ordem verificada no `spirv-dis`); `spirv-val` limpo; erros `ComputeDerivativeGroupQuadsKHR` eliminados ou origem documentada; sims antigas e novas verdes antes do shader | grep + `spirv-dis`/`spirv-val` + `render_sim.py`/`mipmap_sim.py` | Pendente |
| VS-29-AC-06 | Redução de aliasing: métrica de shimmer da sim (variação temporal média de luminância em plano distante com pan) cai ≥ 50% com `trilinear` vs `mipmaps=false`; capturas A/B do mantenedor no mesmo roteiro confirmam visão distante estável e magnificação pixelada intacta | `mipmap_sim.py --shimmer` + replay fixo com screenshots manuais | Pendente |
| VS-29-AC-07 | VRAM do albedo entre 1,30× e 1,40× do mip 0 no pool `"VRAM"` e no log; `config_device_bytes_required` inclui a cadeia | Captura Tracy (pool `"VRAM"`, plot `VRAM/vma_allocations`) + log | Pendente |
| VS-29-AC-08 | Performance: frame médio e p95 sem regressão > 3% e GPU `draw_mesh`/`lod_draw_mesh`/`rt_trace` sem regressão > 5% vs baseline `mipmaps=false` no mesmo roteiro; `assets_texture_mip_generate` ≤ 5 ms | `run_tracy.bat` + `tracy-capture`; comparação por subagente coder K2.8 thinking low | Pendente |
| VS-29-AC-09 | Estabilidade: stress 5× em cada build (default/Tracy) com replay de pan distante, edições e teleportes, visão 20/coarse 24, `--full-teardown`: zero VUIDs/threading novos, zero `DEVICE_LOST`; repro BLK-42 com mips limpo | Stress scriptado + repro F0 | Pendente |

## Tarefas da especificação

- [x] Vincular BLK-14, ADR-T6, VS-21/ADR-T5 (superseção parcial) e interações VS-24/VS-27/VS-28/BLK-42.
- [x] Definir requisitos, contratos, cenários e ACs mensuráveis.
- [x] Cobrir rota de retorno (`mipmaps=false`), built-in, falhas de INI e device sem anisotropia.
- [x] Gerar [[VS-29-mipmaps-texturas-blocos-tasks|arquivo de TASKS]] com validação por etapa.
- [ ] Decidir a ADR-T6 e aprovar a spec.

## Tarefas de implementação

Ver [[VS-29-mipmaps-texturas-blocos-tasks]]. Nenhuma implementação pode iniciar antes da aceitação da ADR-T6 e da aprovação desta spec.

## Emendas previstas (aplicar na implementação)

- **VS-21 / ADR-T5:** REQ-TEX-03 e o ponto Filtro passam a valer apenas para magnificação e para `mipmaps=false`; nota de superseção parcial com link para ADR-T6/VS-29.
- **VS-08:** nova seção `[textures]` no contrato do INI.

## Questões abertas

- Decisões D1–D8 da ADR-T6 (recomendações registradas lá) — responsável: mantenedor.
- Captura visual A/B: screenshots manuais do mantenedor no mesmo replay (recomendado) ou nova flag de captura de frame (fora de escopo; vira backlog se pedida).
- Se o repro do BLK-42 falhar com níveis pequenos: adotar `max_mip_levels` padrão > 0 (ex.: parar em 4×4) por emenda.

## Histórico

- 2026-11-29 — Spec criada em revisão a partir do BLK-14, com ADR-T6 proposta (bloqueante) e TASKS F0–F6; nenhuma implementação iniciada.
