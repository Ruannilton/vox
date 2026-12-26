# closed-space-lighting — Plano

## 1. Objetivo

Salas e cavernas sem abertura ficam escuras em todos os níveis com luz (`BLK-64`), e a luz indireta em sala fechada deixa de mostrar granulação com `gi_quality = reduced` e manchas com `surface_cache` (`BLK-65`), sem encarecer os níveis baixos.

## 2. Escopo

- Volume de exposição ao céu em volta da câmera, por voxel, calculado na GPU.
- Luz ambiente, reflexo do céu e sol sem sombra traçada multiplicados pela exposição.
- Raios de luz indireta que terminam sem acertar nada deixam de receber céu quando o fim do raio não vê o céu.
- Bloco com luz própria (`emitter_def_index` diferente de 0) não soma a própria emissão de novo quando um raio o acerta.
- Direções dos raios em sequência de baixa discrepância no Surface Cache e no path tracing reduzido; histórico mais longo no reduzido.

### Não escopo

- Reflexo do céu na água dentro de cavernas.
- Cor da luz que atravessa vidro ou água.
- Terreno além do volume, que continua com exposição total.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `crates/vox-engine/src/{voxel_sky_exposure.rs,voxel_light.rs,voxel_rt.rs,voxel_types.rs,render_graph_bridge.rs}`, `crates/vox-config/src/config.rs`, `crates/vox-app/src/voxapp.rs`, `crates/vox-app/src/voxapp/engine_state.rs`, `src/assets/shaders/{sky_exposure,lighting,render,surface_cache,wavefront_pt}.slang`, `src/assets/shaders/lib/{sky_exposure_common,constants,gpu_types}.slang`, `tools/sim/{sky_exposure_sim,closed_room_gi_sim}.py`.
- **Volume**: 256×128×256 voxels, 4 bits por voxel (4 MiB), endereço toroidal, em blocos de 8³. Nível 15 desce sem perda por ar; para os lados e para baixo de coberturas perde 1 por voxel. Voxel opaco tem nível 0.
- **Atualização**: cada bloco 8³ é recalculado a partir da borda dos vizinhos até estabilizar, então o resultado não depende do valor anterior e uma abertura fechada escurece sem lista de remoção. Uma camada de 8 voxels por quadro, de cima para baixo; volta completa em 16 quadros. Depois de 16 voltas sem mudança no mundo ou na janela, uma camada a cada 8 quadros. No primeiro uso, ou quando a janela salta 4 blocos ou mais, a primeira volta ignora as bordas laterais, que ainda guardam o lugar anterior.
- **Interfaces**: `RtGlobals.sky_exposure_address` (antes `fluid_reserved`), `RENDER_FLAG_SKY_EXPOSURE` (bit 13 de `LightGlobals.counts.z`), `RenderFeatureSettings::sky_exposure_active()` = com luz e `ao = voxel_corner`.
- **Invariantes e limites**:
  - `RtGlobals` mantém tamanho e deslocamentos.
  - Fora do volume a exposição é 1, com transição de 16 voxels.
  - Buffer alocado só com o recurso ativo; troca em jogo pelo caminho de `topology_signature`.
  - Mods não veem mudança.

## 4. Fases

- **Fase 1 — Simulação (`CSL-01`..`CSL-02`)**: propagação do volume e ruído da luz indireta.
- **Fase 2 — Exposição ao céu (`CSL-03`..`CSL-05`)**: shader, recursos, passe e uso na iluminação.
- **Fase 3 — Luz indireta (`CSL-06`)**: Surface Cache e path tracing.
- **Fase 4 — Validação (`CSL-07`..`CSL-08`)**: PC e documentação.

## 5. Critérios de Aceite

1. Testes unitários com e sem `--features tracy` verdes, simuladores passando e `spirv-val --target-env vulkan1.4` nos shaders alterados.
2. Em sala fechada: Low, Medium e High sem luz do céu; reduzido sem granulação visível e Surface Cache sem manchas visíveis.
3. `0 VUIDs` com validação de sincronização e `untracked_frees = 0` com `--full-teardown`.
4. Low em 1280×720 no máximo 0,2 ms de GPU acima da `main`; HighGi e Ultra reduzido sem aumento além desse.
