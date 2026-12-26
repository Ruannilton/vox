# lighting-quality-levels — Plano

## 1. Objetivo

Permitir que a Vox rode em mais placas de vídeo: cada nível de qualidade passa a definir também resolução interna, distância e qualidade da luz indireta, e a engine escolhe o nível inicial conforme a placa. Medições de origem: RTX 3050 Laptop, 1280×720, versão `a9f84c3` (Low 1,25 ms; High 3,0 ms; Surface Cache 4,2 ms; Ultra 6,0 ms de GPU por quadro).

## 2. Escopo

- Remover as exigências sem uso `VK_EXT_shader_object` e `VK_KHR_compute_shader_derivatives`.
- Novo nível entre High e Ultra, com luz indireta pelo Surface Cache.
- Escala de resolução interna de 50% a 100%, com a interface sempre na resolução da janela.
- Qualidade da luz indireta por path tracing: completa ou reduzida (metade dos raios, sem reuso espacial).
- Limite de distância por nível e ajuste automático da distância quando a memória da placa não comporta a configuração.
- Prioridade de memória para os recursos de tela, quando a placa oferecer.
- Escolha automática do nível na primeira abertura.

### Não escopo

- Desenho do terreno sem mesh shaders.
- Reconstrução temporal de imagem (upscaler); a escala usa filtro linear.
- Tela de configurações do launcher, que lê e grava as mesmas chaves do `vox.ini`.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `crates/vox-engine/src/{config.rs,ui_hud.rs,render_graph_bridge.rs,voxel_light.rs,voxel_rt.rs}`, `crates/vox-engine/src/vulkan/{context.rs,swapchain.rs,buffer.rs}`, `crates/vox-framegraph/src/transient_pool.rs`, `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/{engine_state.rs,events.rs,vox_app_config.rs}`, `src/assets/shaders/{wavefront_pt.slang,lib/constants.slang}`, `tools/sim/`.
- **Estruturas, componentes e interfaces**:

| Nível | Iluminação | `render_scale` | `shadow_distance` | `vision_limit` |
| --- | --- | --- | --- | --- |
| Unlit | sem luz | 75 | 4 | 10 |
| Low | sem sombras, `grid_direct` | 100 | 4 | 10 |
| Medium | sombra do sol, `grid_direct` | 100 | 4 | 12 |
| High | sombras completas, `restir_di` | 100 | 6 | 0 |
| HighGi | High + `surface_cache` | 100 | 6 | 0 |
| Ultra | High + `wavefront_pt` | 100 | 6 | 0 |

  - `RenderQualityPreset::HighGi`, rótulo "Alto + GI leve".
  - `RenderQualityProfile { features, render_scale_percent, shadow_distance, vision_limit }`: o que um nível define. `Config::apply_quality_preset` aplica e `Config::detect_quality_preset` reconhece.
  - `GiQuality { Full, Reduced }` em `RenderFeatureSettings`; em `Reduced`, o bit `RT_FLAG_GI_REDUCED` chega ao `wavefront_pt.slang` por `viewport_and_flags.w`.
  - `vox.ini`: `[lighting] render_scale` (50 a 100, padrão 100), `[lighting] gi_quality` (`full` ou `reduced`, padrão `full`), `[streaming] vision_limit` (0 = sem limite, ou 4 a 25; padrão 0), `[streaming] auto_fit_memory` (padrão `true`).
  - `vision_limit` reduz os raios efetivos na derivação (visão, geração, descarga, LOD, sombra e path tracing) e nunca altera os valores gravados pelo jogador.
  - Escala: os passes do mundo desenham em `scene_color` na resolução interna; o passe `upscale_scene` copia para a swapchain com `vkCmdBlitImage2` linear; a interface vem depois. Com 100%, o grafo não muda.
- **Invariantes e limites**:
  - Um `vox.ini` sem as chaves novas mantém imagem e raios atuais, exceto quando a memória não comporta a configuração, caso em que hoje a engine não abre.
  - A escala volta a 100% quando a superfície não aceita `TRANSFER_DST` ou o formato não aceita blit linear.
  - `vision_limit` só vale na próxima abertura, porque os pools são reservados no início; o painel avisa.
  - Trocar escala em jogo recria alvos, Hi-Z, luz e históricos pelo mesmo caminho do redimensionamento, depois de a GPU terminar.
  - Mods não veem mudança: ABI WASM, `.vmod`, `.vpack` e contrato de worldgen iguais.
  - Nível automático só quando o `vox.ini` não define `[lighting]`; nunca sobrescreve escolha do jogador.

## 4. Fases

- **Fase 1 — Compatibilidade e contratos (`LQL-01`..`LQL-03`)**: exigências, configuração, níveis e ajuste de memória.
- **Fase 2 — Renderização (`LQL-04`..`LQL-06`)**: qualidade da luz indireta, escala interna e prioridade de memória.
- **Fase 3 — Interface e escolha automática (`LQL-07`..`LQL-08`)**: painel e primeira abertura.
- **Fase 4 — Validação e documentação (`LQL-09`..`LQL-10`)**: medições, imagens e documentos.

## 5. Critérios de Aceite

1. `cargo test --workspace` (com e sem `--features tracy`) verde com 0 warnings novos.
2. `spirv-val --target-env vulkan1.4` nos shaders alterados e simulador Python do modo reduzido passando.
3. `0 VUIDs` com validação ligada em cada nível, na troca de nível em jogo e com escala 50% e 75%; `untracked_frees = 0` com `--full-teardown`.
4. Custo de GPU de cada nível medido em 1280×720 e 1920×1080, sem regressão nos níveis atuais com escala 100%.
5. Imagens dos níveis comparadas ao ar livre e em local fechado com luzes.
