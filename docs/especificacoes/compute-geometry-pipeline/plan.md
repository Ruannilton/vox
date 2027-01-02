# compute-geometry-pipeline — Plano

## 1. Objetivo

Permitir que o jogo rode sem `VK_EXT_mesh_shader`, com a malha montada em compute, e que o jogador escolha o pipeline quando a placa suportar os dois. Jogo, engine e mods se comportam igual nos dois.

Decisão de arquitetura: [ADR-GP1](../../decisoes/ADR-GP1-montagem-geometria-por-pipeline.md) (malha montada a cada quadro). Estudo completo, com fontes e alternativas: <https://claude.ai/artifact/3M8T2BhVU886ZfPAwQs6ob>.

## 2. Escopo

- Checagem de capacidades da placa e mesh shader opcional.
- Pipeline compute para todas as geometrias desenhadas hoje.
- Escolha em `vox.ini`, launcher e linha de comando, com alternativa automática.
- Comparação dos dois pipelines com o mesmo replay.

### Não escopo

- Trocar de pipeline com o jogo aberto.
- Malha persistente por chunk (`BLK-132`), Visibility Buffer (`BLK-49`) e rasterização por software.
- Aumentar os limites de geometria dos mods.
- Mudar iluminação, geração de mundo ou formato `.vpack`.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `crates/vox-framegraph/src/{types,barriers}.rs`.
  - `crates/vox-engine/src/vulkan/context.rs`, `voxel_gpu_pipelines.rs`, `render_graph_bridge/`, `voxel_queue_usage.rs`, `voxel_biome_map.rs`, `subvoxel_pool.rs`, `voxel_fluid_gpu.rs`.
  - `crates/vox-app/src/voxapp.rs`, `crates/vox-ui/src/{backend,types}.rs`, `crates/vox-config/src/`, `tools/vox-launcher/src/`.
  - `src/assets/shaders/`: `render`, `heavy`, `lod`, `mob_render`, `mob_proxy`, `subvoxel`, `fluid_render`, `fluid_particles`, `particles`, `ui`; `tools/vox_cli/shaders.py`.
- **Fronteira**: a entrada é a fila de trabalho já cortada; a saída são os anexos atuais (`guide_normal_block`, `albedo_roughness`, profundidade e OIT). Nenhum passe fora dessa fronteira conhece o pipeline.
- **Estruturas, componentes e interfaces**:
  - `GeometryPipelineKind { MeshShader, ComputeExpansion }`, resolvido uma vez na inicialização.
  - `GeometryPipelinePreference { Auto, MeshShader, Compute }`, chave `[graphics] geometry_pipeline`, flag `--geometry-pipeline`.
  - `DeviceCapabilities`: versão, extensões, features, limites de grupos, estágios e tamanho de subgrupo.
  - Interface `GeometryPipeline`: declara no grafo os passes de montagem de uma família de geometria e grava o desenho. `vox-ui` recebe o tipo por `UiSetup`, sem depender da engine.
  - `ResourceUsage::GeometryRead` no lugar de `MeshShaderRead`, com o estágio definido pelo pipeline.
  - Registro de face, 8 B: palavra 0 com índice visível (16 bits), brick (10), voxel (5) e tipo (1); palavra 1 com bloco (16), primitiva (8) e sinalizadores (8).
  - Registro de triângulo de meshlet, 4 B: item da fila pesada (17 bits) e triângulo (7).
  - Faces desenhadas com um buffer fixo de índices de 16 bits e deslocamento de vértice por lote de 16.384 faces. Comparar na medição com 6 vértices sem índice.
- **Invariantes e limites**:
  - Orçamento de 256 vértices e 192 triângulos por grupo nos dois pipelines.
  - Fórmulas de posição, vento, folhagem, UV e cor em funções compartilhadas de `lib/`.
  - Cada fase do Hi-Z anexa e desenha só os próprios registros.
  - Despachos divididos em duas dimensões quando os itens passam do limite da placa; o pico medido no terreno próximo é de 116 mil itens.
  - Lista cheia perde geometria: contador por quadro, plot no Tracy e aviso único no log.
  - Buffers de registros são transitórios do frame graph e entram na paridade de VRAM (regra 14).
  - Nenhum estágio, módulo ou layout de mesh é criado com `ComputeExpansion`.
  - O nome do pipeline não entra na ABI dos mods nem no journal de estado do jogo.

## 4. Fases

- **Fase 1 — Separação (`GEO-01`..`GEO-05`)**: pipeline atual atrás da interface, sem mudança visível. Gate: mesma imagem, 0 VUIDs, tempo de GPU dentro de 2%.
- **Fase 2 — Protótipo do terreno (`GEO-06`..`GEO-08`)**: terreno próximo nos dois pipelines. Gate: critério 4. Se falhar, parar e levar os números ao Ruan.
- **Fase 3 — Demais geometrias (`GEO-09`..`GEO-13`)**: gate de 0 VUIDs sem criar o dispositivo com mesh shader.
- **Fase 4 — Escolha do jogador (`GEO-14`..`GEO-16`)**: configuração, launcher e custos.
- **Fase 5 — Mais placas (`GEO-17`..`GEO-18`)**: exigência mínima de Vulkan 1.3 e 4 GB de VRAM (decisão do Ruan, 2027-01-02).
- **Fase 6 — Fechamento (`GEO-19`..`GEO-21`)**: paridade e documentação.

## 5. Critérios de Aceite

1. CI verde no Windows e no Linux.
2. Mesmo replay nos dois pipelines: journal de estado igual e imagem dentro da tolerância fixada em `GEO-06`.
3. `0 VUIDs` com validação de sincronização e `untracked_frees = 0`, nos dois pipelines.
4. Na RTX 3050, quadro de GPU em compute até 10% acima do mesh shader e até 64 MiB a mais de VRAM.
5. Mod de referência carregado sem alteração nos dois pipelines.
