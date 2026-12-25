---
id: ADR-T6
titulo: Mipmaps e filtragem de minificação nas texturas de blocos
tipo: decisao
status: aceita
specs_afetadas: [VS-21, VS-29]
ultima_atualizacao: 2026-11-29
---

# ADR-T6 — Mipmaps e filtragem de minificação nas texturas de blocos

## Contexto

Desde a [[VS-21-texturas-nearest-flip-stb-faces|VS-21]] ([[ADR-T5-texturas-stb-face|ADR-T5]], REQ-TEX-03) o albedo dos blocos é um `Texture2DArray` `R8G8B8A8_UNORM` com **um único mip** (`gpu_image_2d_array_create`, `mipLevels = 1`) lido por um sampler único `voxel_gpu.texture_sampler` `NEAREST/NEAREST`, `mipmapMode NEAREST`, `REPEAT`, `maxLod = 0`. Com visão 20 e anel coarse até 24 chunks ([[VS-27-lod-renderizacao-voxels|VS-27]]), uma face de voxel a distância ocupa menos de um pixel e cada pixel escolhe um texel arbitrário entre 256 (16×16): o resultado é aliasing espacial e **shimmer temporal** em qualquer movimento de câmera (BLK-14). O mesmo acesso sem filtragem desperdiça banda de textura (cache misses em minificação extrema).

Estado verificado no código (2026-11-29):

- **Imagem e upload.** `upload_asset_textures` (caminho JSON) e `upload_palette_textures` (fallback built-in, paleta procedural 16×16 × `ALBEDO_PALETTE_LAYERS = 256`) criam imagem, view (`levelCount = 1`) e **duplicam** o `vk.CreateSampler`. `upload_to_device_image` copia uma região (mip 0, todas as camadas) na **fila compute**, com barriers de `levelCount = 1`. Dimensão uniforme ≤ `MAX_ASSET_TEXTURE_DIM = 256`, sem exigência de potência de 2.
- **Shaders.** `render.slang`: `sample_triplanar_albedo` (3 × `Sample` com coordenadas `world_pos`) e `fetch_albedo` (`Sample` UV dentro de um ternário `input.uv.x >= 0`), ambos chamados por `resolve_albedo` (outro ternário em `input.color`) **depois** de `lod_transition_discard` (dither Bayer da VS-27) em `shade_voxel` e `depth_prepass`. `rt.slang`: `rt_sample_triplanar_albedo` usa `Sample` implícito **em compute** (`rt_trace`, albedo do hit do bounce de GI). Hoje `maxLod = 0` mascara a ausência de derivadas válidas; com mips, LOD implícito em fluxo não uniforme, após `discard`, ou em compute é indefinido. Os dois erros pré-existentes de capability `ComputeDerivativeGroupQuadsKHR` registrados na VS-27 vêm desse `Sample` implícito em compute.
- **Alpha-test.** Plantas (`BLOCK_DEFINITION_FLAG_TRANSPARENT`, [[ADR-P1-plantas-alpha-test-spawn|ADR-P1]]/[[ADR-B6-culling-alpha-test|ADR-B6]]) descartam `albedo.a < 0,5`. Mips por média simples encolhem a cobertura alfa a cada nível: folhagem distante "some".
- **Orçamento.** `config_device_bytes_required` (`config.odin`) soma `albedo_bytes = w·h·camadas·4` (somente mip 0). O pool `"VRAM"` do Tracy ([[VS-28-tracy-memory-ram-vram|VS-28]]) registra `allocation_info.size` e reflete o crescimento automaticamente.
- **Device.** `samplerAnisotropy` não é habilitada em `init_device_feature_chain` nem exigida em `collect_missing_features`; `shaderDemoteToHelperInvocation` e `computeDerivativeGroupQuads` já são exigidas.
- **Risco conhecido.** BLK-42: `ERROR_DEVICE_LOST` reproduzível com paleta 4×4 + NEAREST + UV por face em minificação extrema, mitigado na VS-21 subindo a paleta para 16×16. Uma cadeia de mips reintroduz níveis 4×4, 2×2 e 1×1 exatamente nesse regime.

## Requisitos relacionados

- REQ-MIP-01..10 da [[VS-29-mipmaps-texturas-blocos|VS-29]].
- Supersede parcialmente REQ-TEX-03 da [[VS-21-texturas-nearest-flip-stb-faces|VS-21]] e o ponto **Filtro** da [[ADR-T5-texturas-stb-face|ADR-T5]] (mag NEAREST permanece).
- Interage com [[VS-08-config-ini-provisionamento|VS-08]] (INI e provisionamento), [[VS-14-plantas-alpha-test-spawn|VS-14]] (alpha-test), [[VS-24-path-tracing-gi|VS-24]] (GI em `rt.slang`), [[VS-27-lod-renderizacao-voxels|VS-27]] (dither e anel coarse triplanar) e [[VS-28-tracy-memory-ram-vram|VS-28]] (pool `"VRAM"`).

## Opções

### D1 — Onde gerar a cadeia de mips

- **Opção A — CPU no carregamento (recomendada).** Após decode/flip (`voxel_assets`), uma função pura reduz cada camada nível a nível com box filter sobre a pegada do texel-fonte, **endereçamento REPEAT** (borda envolve, coerente com o sampler e com a repetição triplanar) e suporte a dimensões ímpares (pesos proporcionais à pegada, sem exigir potência de 2). Determinística (aritmética inteira com arredondamento definido), testável bit a bit contra `tools/sim/mipmap_sim.py`, sem pipeline nem fila nova; o mesmo código atende o built-in. Custo: ~1,33× bytes da camada processados uma vez no startup (16×16×N é desprezível; pior caso 256×256×255 ≈ 89 MB de trabalho linear, sem impacto por frame). Permite preservação de cobertura alfa e cor ponderada por alfa.
- **Opção B — `vkCmdBlitImage` com filtro LINEAR na GPU.** Pouco código, mas: exige **fila gráfica** (o upload atual é na fila compute, que não suporta blit), `FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR`, resultado dependente do driver (paridade bit a bit impossível), borda CLAMP implícita (quebra a continuidade REPEAT), sem preservação de cobertura alfa e com média que escurece bordas de plantas (RGB de texels transparentes).
- **Opção C — Compute shader de redução.** Flexível e na GPU, mas acrescenta pipeline, uso `STORAGE` na imagem (ou staging), barriers por nível, nova simulação de shader e manutenção para um trabalho que roda uma vez por sessão com volume de dados irrisório.

### D2 — Tratamento de alfa nos níveis reduzidos

- **Opção A — Média simples RGBA.** Trivial; cobertura alfa diminui por nível e o RGB de texels transparentes (frequentemente preto) vaza nas bordas.
- **Opção B — Cor ponderada por alfa + preservação de cobertura (recomendada).** RGB = Σ(rgb·a)/Σa (média simples quando Σa = 0); alfa do nível escalado por busca binária para que a fração de texels com `a ≥ 0,5` (limiar do alpha-test) iguale a do mip 0 (técnica de Castaño). Aplicado somente a camadas que contenham algum texel com alfa < 255; camadas opacas seguem média simples com alfa 255 garantido.
- **Opção C — Alfa por máximo.** Mantém a planta visível, porém infla a silhueta a cada nível ("bolhas") e não conserva área.

### D3 — Filtros do sampler

`magFilter = NEAREST` é invariável (estética pixelada, REQ-TEX-03 preservado na magnificação). Varia apenas a minificação:

- **Opção A — `trilinear` (recomendada como padrão).** `minFilter = LINEAR`, `mipmapMode = LINEAR`: menor shimmer e sem linhas de transição entre níveis; o borrão só ocorre onde um texel já é menor que um pixel. Corresponde ao título do BLK-14.
- **Opção B — `nearest_mip_linear`.** `minFilter = NEAREST`, `mipmapMode = LINEAR`: texel nítido dentro do nível com blend entre níveis; shimmer residual moderado.
- **Opção C — `nearest`.** `minFilter = NEAREST`, `mipmapMode = NEAREST`: cada nível é pixel puro; reduz o aliasing, mas mostra faixas de troca de nível ("popping").

As três ficam disponíveis via INI (D6); a ADR fixa o padrão.

### D4 — Filtragem anisotrópica

- **Opção A — Opcional, habilitada quando suportada, padrão 8 (recomendada).** `samplerAnisotropy` passa a ser habilitada se o device a reportar (não vira requisito de seleção de device); `maxAnisotropy = clamp(textures.anisotropy, 1, limits.maxSamplerAnisotropy)`; `anisotropy = 1` desliga (`anisotropyEnable = false`). Device sem suporte → 1 com warning. Melhora chão/paredes em ângulo rasante; custo baixo com camadas de 16×16 residentes em cache.
- **Opção B — Sem anisotropia.** Mais simples; chão distante fica borrado no eixo de profundidade com `trilinear`.
- **Opção C — Anisotropia obrigatória.** Rejeitaria devices sem a feature sem ganho que justifique.

### D5 — Derivadas no fragment

- **Opção A — `SampleGrad` com gradientes calculados em fluxo uniforme, antes de qualquer `discard` (recomendada).** No topo de `shade_voxel`/`depth_prepass`, antes de `lod_transition_discard`, calcular `ddx/ddy` de `input.uv` e de `input.world_position` (e a normal por derivadas, que já depende do mesmo cuidado). As funções de amostragem recebem os gradientes e usam `SampleGrad` (UV: gradientes de `uv`; triplanar: gradientes de `zy`, `xz`, `xy`). Remove a dependência de fluxo de controle (ternários, branch por `input.color`, discard/dither) e é verificável no SPIR-V.
- **Opção B — `Sample` implícito reestruturado.** Hoistar as amostragens para fora dos ternários. Frágil: o compilador pode reintroduzir branches e o dither descarta pixels individuais do quad antes da amostragem.
- **Opção C — Trocar `discard` por demote.** Necessário apenas se a Opção A não puder ordenar o cálculo; a VS-29 deve inspecionar o opcode emitido pelo `slangc` (`OpKill`/`OpTerminateInvocation`/`OpDemoteToHelperInvocation`) e registrar.

### D6 — Configuração

- **Opção A — Seção `[textures]` no INI (recomendada).** Chaves: `mipmaps` (`true|false`, padrão `true`; `false` reproduz exatamente a VS-21: 1 nível, `maxLod = 0`), `filter` (`trilinear|nearest_mip_linear|nearest`, padrão `trilinear`), `anisotropy` (`1..16`, padrão `8`), `lod_bias` (`-2.0..2.0`, padrão `0.0`, clamp em `maxSamplerLodBias`) e `max_mip_levels` (`0` = cadeia completa; `N ≥ 1` limita os níveis — botão de mitigação do BLK-42). Valor inválido é fatal, como na VS-08; chaves só têm efeito no startup.
- **Opção B — Constantes de compilação.** Sem iteração rápida nem A/B sem recompilar; dificulta a captura comparativa exigida.

### D7 — Amostragem em compute (`rt.slang`, GI)

- **Opção A — `SampleLevel` com LOD 0.** Comportamento atual explícito; mantém o ruído de textura no bounce e o custo de cache em hits distantes.
- **Opção B — `SampleLevel` no último nível (média da camada) (recomendada).** O albedo do hit secundário de GI é de baixa frequência e passa por acumulação/denoise; a média da camada (nível 1×1, já com alfa ponderado) reduz variância e banda, sem ALU nem derivadas. Elimina a dependência de `ComputeDerivativeGroupQuads` nesse ponto. O nível é `mip_levels − 1`, passado por campo existente/novo do UBO de RT.
- **Opção C — Ray cones.** LOD por largura do cone (distância × espalhamento / cos). Mais fiel em hits próximos, porém exige estado de cone por raio e calibração; fica como evolução futura se a GI exibir perda de detalhe.

### D8 — Espaço de cor da redução

- **Opção A — Média no espaço armazenado UNORM (recomendada).** Consistente com o formato `R8G8B8A8_UNORM`, com a filtragem de hardware (`LINEAR` mistura valores armazenados) e com o shading atual, que trata os valores como albedo direto.
- **Opção B — Linearizar sRGB, reduzir e reconverter.** Brilho perceptual mais correto nos níveis, mas incoerente com o restante do pipeline enquanto as imagens não forem `*_SRGB`; migração de espaço de cor fica para backlog.

## Decisão

Aceita pelo mantenedor em 2026-11-29: **D1-A** (CPU no carregamento, box filter REPEAT com suporte a ímpares, mesmo código nos caminhos JSON e built-in), **D2-B** (cor ponderada por alfa + preservação de cobertura no limiar 0,5 para camadas com alfa), **D3-A** (padrão `trilinear`, mag `NEAREST` fixo), **D4-A** (anisotropia opcional, padrão 8 com clamp e fallback 1), **D5-A** (`SampleGrad` com gradientes antes do `discard`), **D6-A** (seção `[textures]`), **D7-B** (`SampleLevel` no último nível em `rt.slang`) e **D8-A** (média no espaço UNORM). A cadeia vai até 1×1 (`floor(log2(max(w,h))) + 1` níveis), limitada por `max_mip_levels`, e só é ativada no padrão após o repro do BLK-42 com mips sair limpo (F0 da VS-29).

## Consequências

- `gpu_image_2d_array_create`, a view e `upload_to_device_image` passam a receber `mip_levels`; o upload copia uma região por nível a partir de um buffer contíguo nível-major (nível → camadas) e as barriers cobrem todos os níveis. Os dois `vk.CreateSampler` duplicados são unificados numa função que lê a config.
- VRAM do albedo cresce ≈ +33% (16×16: 341/256 texels = +33,2%); `config_device_bytes_required` soma a cadeia; o pool `"VRAM"` do Tracy deve mostrar o aumento correspondente.
- `debug_texture_parity` passa a comparar todos os níveis com a referência CPU (e a cobrir o built-in); o log publica um hash por nível para paridade com a simulação Python.
- Fragment troca `Sample` por `SampleGrad` (gradientes calculados uma vez); `rt.slang` troca por `SampleLevel`. Não resta `Sample` implícito em `block_albedo_textures`.
- REQ-TEX-03 da VS-21 e o ponto Filtro da ADR-T5 ficam supersedidos na minificação; mag NEAREST, REPEAT e sampler único compartilhado com o dummy PBR permanecem.
- `samplerAnisotropy` entra na cadeia de features como opcional; nenhuma mudança de bindings, layout do `BlockDefinition` ou `common.slang` além de eventuais campos de UBO de RT.
- Risco BLK-42: níveis pequenos em minificação extrema; mitigado por repro dedicado antes de ligar o padrão, `max_mip_levels` e `mipmaps=false` como rota de retorno.
- Folhagem distante preserva área visível (cobertura ±2%); plantas próximas não mudam (mip 0 inalterado).

## Histórico

- 2026-11-29 — ADR registrada como `proposta` junto da VS-29 (BLK-14); bloqueia a aprovação da VS-29.
- 2026-11-29 — ADR aceita pelo mantenedor com as opções recomendadas (D1-A..D8-A); VS-29 desbloqueada.
