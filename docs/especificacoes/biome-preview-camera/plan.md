# biome-preview-camera — Plano

## 1. Objetivo

Na aba `Biomas` do Vox Mod Studio, o recorte 3D aparece inteiro dentro da caixa em qualquer altura, a seed da visualização pode ser trocada na barra e o foco da câmera pode ser movido.

## 2. Escopo

- Caixa do recorte ajustada à faixa de altura do terreno e das estruturas.
- Campo `Seed` e sorteio na barra da aba, sem alterar a seed gravada no mod.
- Mover o foco com botão direito, botão do meio ou `Shift` + arrastar; duplo clique foca no ponto do terreno.
- Recorte 3D desenhado no tamanho do painel.

### Não escopo

- Estruturas procedurais e WFC no recorte 3D.
- Preview 3D da aba `Grafos`, que já normaliza a altura.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `tools/vox-mod-studio/src/noise_preview.rs`, `gl_renderer.rs`, `main.rs`, `ui/app_shell.rs`, `ui/biomes_tab.rs`, `ui/manifest_tab.rs`.
- **Estruturas, componentes e interfaces**:
  - `BiomeColumnSampler::sample([f32; 2]) -> (f32, usize)`: única fonte de altura e bioma do mapa 2D e do recorte 3D.
  - `BiomeChunkFrame { floor_y, height }`: altitude da base e altura da caixa, em múltiplos de `16`, com mínimo de `64`.
  - `GlSceneRenderer::pick_biome_chunk(origin, direction) -> Option<Vec3>`: ponto do terreno sob o raio.
- **Invariantes e limites**: malha em coordenadas locais (`0..128`, `0..height`, `0..128`); `window.drop_image` a cada troca de imagem; lado da imagem limitado a `1280` pixels.

## 4. Fases

- **Fase 1 — Visualização (`BPC-01`..`BPC-04`)**: caixa, seed, foco da câmera e conferência na tela.

## 5. Critérios de Aceite

1. Nenhum vértice fora da caixa nos biomas de `mods/core`, nos dois escopos.
2. Trocar a seed muda o mapa 2D, o corte e o recorte 3D.
3. O foco anda nos três eixos, paralelo à tela.
