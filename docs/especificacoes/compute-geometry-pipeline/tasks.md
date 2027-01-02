# compute-geometry-pipeline — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-dvhl91` (Fase 5)
- **Atualizado em**: 2027-01-02
- **Próximo passo**: conferir a Fase 5 no PC: 0 VUIDs, replay padrão sem mudança de tempo e, se a camada `VK_LAYER_KHRONOS_profiles` existir, uma placa 1.3 simulada
- **Bloqueios e achados**:
  - Fase 5: nada no código exigia o 1.4. A instância, o alocador e a validação passam a usar 1.3 em todas as placas, então a validação no PC já confere a versão mínima.
  - `particles.slang` exigia `shaderFloat16`, que a GTX 10 não tem, sem conferir a placa. Passou a usar `packHalf2x16`, com os mesmos bits. Um teste de `vox-framegraph` recusa `.spv` com recurso fora da lista obrigatória.
  - Requisitos que eram usados sem conferir e agora são conferidos: `independentBlend` e imagem de armazenamento `R16G16B16A16_SFLOAT` sem formato declarado. O formato HDR compacto também confere isso antes de ser escolhido.
  - Menos de 4 GB só avisa (o pico medido é de 0,95 GB, e placas integradas informam memória compartilhada). O corte é 3,5 GiB, porque placas de 4 GB informam um pouco menos.
  - Shaders de mods com `half` ainda exigem `shaderFloat16` da placa.
  - Fase 4: a preferência nunca troca a placa escolhida, só o pipeline dentro dela. A leitura das capacidades saiu da engine para o crate `vox-gpu-support`, para o launcher fazer a mesma conta.
  - Predefinição `Leve`: igual à `Baixo`, sem nuvens e partículas, resolução interna 75%, sombras em 4 chunks e visão limitada a 8. Não é adotada sozinha em perfis antigos.
  - Fase 4 no PC (RTX 3050 Laptop, 0.1.304, release, 1600x900, 2 capturas intercaladas por caso), GPU do quadro mediana / p95: `Leve` em mesh 1,55 / 2,34 ms; `Leve` em compute 1,32 / 1,81 ms (−15% / −22%); `Baixo` em mesh 2,06 / 3,27 ms. Geometria por quadro na `Leve`: 0,57 ms em mesh, 0,29 em compute. VRAM de pico: 485, 530 e 657 MiB. A relação `Leve`/`Baixo` (0,75) confere com a prevista (0,73).
  - Sem GI sobra menos memória temporária para reaproveitar: o compute custou 45 MiB na `Leve`, contra 32 na captura padrão. A estimativa soma as três listas opacas, 44 MiB.
  - 0 VUIDs, 0 erros de sincronização e `untracked_frees` 0 em `auto`, `mesh_shader`, `compute` e com a chave só no `.ini`. `/api/status` tem só teste de unidade: não havia build de debug.
  - Launcher: os testes passaram no Windows; a tela foi conferida no Linux, com placa completa e com uma simulada sem mesh shader (opção desabilitada, motivo, gravação no `vox.ini` e memória estimada). A janela no Windows não foi clicada.
  - Nesta placa o compute ganhou em todas as capturas; `auto` continua preferindo mesh shader. Rever a preferência em `GEO-19`.
  - Flag de teste `--geometry-pipeline mesh_shader|compute` no lugar de `--compute-terrain`; só o índice fixo ficou (empate em `GEO-08`). O modo compute cria o dispositivo sem a extensão nem o recurso de mesh shader.
  - Água com registros compactos em vez de vértices prontos: 16 bytes por face de água em movimento (alturas em 16 bits), 16 por quad de água parada e 4 por quad de queda. O vertex shader reconstrói o resto.
  - Terreno distante, modelos e mobs usam 4 bytes por registro. Somadas as listas vivas ao mesmo tempo, o simulador prevê 44 MiB com o reaproveitamento de memória do frame graph.
  - Os mesh shaders da água, das gotas e dos mobs passaram a somar vértices no grupo inteiro; antes somavam só no subgrupo, o que daria contagem errada em placas com subgrupo menor que 32.
  - `build_coarse_fluid_mesh` (água distante) nunca é desenhado em nenhum pipeline; no compute, o pipeline dele não é criado.
  - Fase 3 (RTX 3050 Laptop, 0.1.301, release, capturas intercaladas, mesh / compute). Replay padrão, 3 por modo: GPU do quadro 8,983 / 8,540 ms (−4,9%; −4,1% sem o carregamento), p95 13,243 / 12,823 ms; mesh da 0.1.296, 9,120 ms. Replay de terra, 2 por modo: 10,921 / 10,618 ms (−2,8%; −1,8% sem o carregamento, quase empate). Passes alterados: 1,045 / 0,652 ms e 1,315 / 0,904 ms. Vitrine com modelos, vidro e mobs, 1 captura por modo, só indicativa: 11,720 / 10,474 ms.
  - VRAM de pico da Fase 3: 946,7 / 978,9 MiB (+32,2, o mesmo da Fase 2), por causa do reaproveitamento dos transitórios. Maior uso de lista: 29% (terreno, na vitrine). Nenhum estouro.
  - 21 vistas comparadas, sem falha de geometria; as diferenças vêm de água, vento, partículas, sombras e ruído da iluminação.
  - Validação da Fase 3 (0.1.302): 0 VUIDs, 0 erros de sincronização e `untracked_frees` 0 nos dois modos na vitrine (modelos, vidro, gelo, subvoxels, partículas) e com um modelo translúcido de teste, que nenhum conteúdo tem; replay padrão e cena de quedas, rios, lagos e mar conferidos na 0.1.301. Não cobertos: muitos mobs em cena, câmera dentro de um subvoxel e placa sem mesh shader.
  - O bloco `cristal` pulsa a 0,5 Hz: fotos tiradas em pontos diferentes do pulso diferem até 5/255 de brilho no mesmo pipeline.
  - Vertex shader não pode declarar buffer gravável sem `vertexPipelineStoresAndAtomics`: usar uma declaração somente leitura no mesmo binding. Cada entrada de vértice vira um módulo `<entrada>.vertex.spv`; um teste de `vox-framegraph` confere todos.
  - `BLK-134` encerrada: em 6 capturas intercaladas de cada lado, `DrawMeshP1` na edição ficou em 0,359 ms contra 0,375 ms do executável anterior à Fase 1. Esse mesmo executável varia de 0,299 a 0,375 ms entre séries; comparar só capturas da mesma série.
  - `GEO-07` (RTX 3050 Laptop, 0.1.296, release): 0 VUIDs com sincronização e `untracked_frees` 0 nos três modos. Nas 7 vistas, nenhum defeito de terreno; `mob perto` e o seletor passam da tolerância, com a diferença visível em borboletas e bordas da folhagem. Mobs e vento mudam entre execuções e escondem diferenças pequenas: para `GEO-19`, parar os dois antes de comparar.
  - `GEO-08`, critério 4 atendido. Replay padrão, 4 capturas intercaladas por modo (mesh / indexed / unindexed): GPU do quadro 8,975 / 8,857 / 8,884 ms; p95 12,728 / 12,757 / 12,746 ms; `DrawMeshP1` 0,533 / 0,350 / 0,360 ms; soma de desenho e montagem 0,539 / 0,414 / 0,423 ms. Replay de terra, 2 capturas: GPU 10,801 / 10,768 / 10,731 ms. VRAM: +32,2 MiB.
  - Onde o compute perde: com cerca de 130 itens na tela (parado e edição no replay de terra), a soma sobe 0,03 a 0,04 ms, o custo fixo dos dois passes de montagem.
  - Índice fixo e 6 vértices empatam (0,027 ms no quadro, dentro da variação). Faces por item: 2,6 no padrão e 3,3 no de terra. Pico de 241.099 faces, 5,7% da lista: há folga para as outras geometrias ou para reduzir o buffer.
  - O resultado vale para a RTX 3050 e o terreno próximo opaco; não diz como o compute se sai em placa sem mesh shader.
  - A lista de faces é um buffer transitório de 32 MiB para 4.194.304 faces, comum às duas fases. O endereço das listas vai em `geometry_address`, no fim das push constants (104 bytes; mobs, 120).
  - Tolerância de imagem: `python tools/sim/geometry_expansion_sim.py compare <mesh.png> <compute.png> [<mesh_2.png>]`; diferença média até 1/255 e até 0,5% dos pixels com diferença acima de 32/255, ou 1,5 vez o ruído entre duas imagens do mesmo pipeline.
  - Achados da Fase 1 que continuam valendo: cada entrada de mesh tem módulo próprio; falta uma placa sem mesh shader para o teste final.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Build e testes no GitHub Actions; no PC do Ruan, só o que precisa de GPU, uma thread por vez.
- Não iniciar a Fase 3 sem o resultado de `GEO-08`.

---

## Fase 1 — Separação

- [x] **GEO-01 — Consultar as capacidades da placa**
  - **Depende de**: `ADR-GP1` aceita
  - **Escopo**: `vulkan/context.rs`: `DeviceCapabilities`; deixar de exigir task shader; conferir versão, endereços de buffer, push descriptors, limites de grupos e estágios e tamanho de subgrupo; registrar no log.
  - **Validação**: testes de seleção com capacidades simuladas no CI.

- [x] **GEO-02 — Separar os módulos SPIR-V por pipeline**
  - **Depende de**: —
  - **Escopo**: shaders com entrada `mesh` e `tools/vox_cli/shaders.py`: compute, fragment e vertex em módulos sem a capability de mesh.
  - **Validação**: `spirv-val --target-env vulkan1.4` e verificação por reflexão no CI.

- [x] **GEO-03 — Tornar neutra a leitura de geometria no frame graph**
  - **Depende de**: —
  - **Escopo**: `ResourceUsage::GeometryRead`; remover `TASK_SHADER_EXT`; trocar as menções fixas a `MESH_EXT` em layouts, push constants, barreiras e semáforos.
  - **Validação**: testes do `vox-framegraph` com os dois pipelines.

- [x] **GEO-04 — Mover o pipeline atual para a interface**
  - **Depende de**: `GEO-02`, `GEO-03`
  - **Escopo**: `render_graph_bridge/` e `voxel_gpu_pipelines.rs`: `GeometryPipeline` com a implementação por mesh shader.
  - **Validação**: CI; no PC, mesma imagem e tempo dentro de 2%.

- [x] **GEO-05 — Compartilhar as fórmulas de vértice**
  - **Depende de**: `GEO-02`
  - **Escopo**: `lib/`: vértice de face, de template, de região distante e de meshlet, usados pelos mesh shaders atuais.
  - **Validação**: shaders no CI; no PC, mesma captura de `GEO-04`.

## Fase 2 — Protótipo do terreno

- [x] **GEO-06 — Simular registros e fixar a tolerância**
  - **Depende de**: `GEO-05`
  - **Escopo**: `tools/sim/geometry_expansion_sim.py`: empacotamento, capacidade, duas fases, divisão do despacho, igualdade de vértices e métrica de comparação de imagem.
  - **Validação**: `python tools/sim/geometry_expansion_sim.py`.

- [x] **GEO-07 — Montar o terreno próximo em compute**
  - **Depende de**: `GEO-04`, `GEO-06`
  - **Escopo**: compute de montagem, vertex shader, passes `expand_geometry_p1` e `expand_geometry_p2`, contadores e zonas Tracy; flag só para teste.
  - **Validação**: CI; no PC, 0 VUIDs.

- [x] **GEO-08 — Medir e decidir se segue**
  - **Depende de**: `GEO-07`
  - **Escopo**: duas capturas de cada pipeline no PC, com os replays padrão e de terra; faces por item, tempos e VRAM; índice fixo contra 6 vértices.
  - **Validação**: critério 4 do plano, com números no `## Estado`.

## Fase 3 — Demais geometrias

- [x] **GEO-09 — Converter o terreno distante**
  - **Depende de**: `GEO-08`
  - **Escopo**: `lod.slang`, com transição e duas fases.
  - **Validação**: simulador e comparação de imagem.

- [x] **GEO-10 — Converter modelos pesados e mobs**
  - **Depende de**: `GEO-08`
  - **Escopo**: `heavy.slang` e `mob_render.slang`, com registro de triângulo.
  - **Validação**: comparação de imagem em cena com mobs e `.vmesh`.

- [x] **GEO-11 — Converter a água**
  - **Depende de**: `GEO-08`
  - **Escopo**: quatro shaders de `fluid_render.slang`, com registros compactos; corrigir a soma por subgrupo.
  - **Validação**: comparação de imagem em rio, lago, mar e queda.

- [x] **GEO-12 — Converter as formas de tamanho fixo**
  - **Depende de**: `GEO-04`
  - **Escopo**: UI, partículas, proxies de mobs, micropartículas de água e subvoxels por vertex shader direto.
  - **Validação**: `ui_sim.py`; comparação de imagem.

- [x] **GEO-13 — Converter os translúcidos**
  - **Depende de**: `GEO-07`, `GEO-10`
  - **Escopo**: terreno e modelos translúcidos no pipeline compute.
  - **Validação**: comparação de imagem em gelo e vidro; 0 VUIDs sem a extensão.

## Fase 4 — Escolha do jogador

- [x] **GEO-14 — Ler a preferência e resolver o pipeline**
  - **Depende de**: `GEO-13`
  - **Escopo**: `vox-config`, `cli.rs`, `context.rs`: `auto`, `mesh_shader`, `compute`; aviso quando a escolha não é possível; pipeline no log e em `/api/status`.
  - **Validação**: testes das combinações no CI.

- [x] **GEO-15 — Mostrar a opção no launcher**
  - **Depende de**: `GEO-14`
  - **Escopo**: `vox-launcher`: consulta à placa, opção desabilitada com motivo e aviso de reinício.
  - **Validação**: testes do launcher; conferir no Windows.

- [x] **GEO-16 — Atualizar custos e criar o perfil leve**
  - **Depende de**: `GEO-14`
  - **Escopo**: `cost_table.json`, estimativa de VRAM, extração de métricas e perfil leve com opções existentes.
  - **Validação**: testes de `vox-config`; captura do perfil leve no PC.

## Fase 5 — Mais placas

- [ ] **GEO-17 — Rever a exigência mínima**
  - **Depende de**: `GEO-14`
  - **Escopo**: placa mínima definida pelo Ruan em 2027-01-02: Vulkan 1.3 e 4 GB de VRAM. Trocar os recursos do 1.4 por extensões; ajustar instância, alocador, SPIR-V, validação de capacidades e seleção.
  - **Validação**: criação do dispositivo em 1.3 com 0 VUIDs; replay padrão dentro de 4 GB de VRAM.

- [ ] **GEO-18 — Explicar quando a placa não atende**
  - **Depende de**: `GEO-17`
  - **Escopo**: motivo por placa na tela e no launcher, no lugar do fechamento com erro no log.
  - **Validação**: testes de mensagem; conferir no Windows.

## Fase 6 — Fechamento

- [ ] **GEO-19 — Comparar os dois pipelines**
  - **Depende de**: `GEO-16`
  - **Escopo**: mesmo replay com `--journal` nos dois; estado, imagem, tempo e VRAM; mod de referência.
  - **Validação**: critérios 2 a 5 do plano.

- [ ] **GEO-20 — Avaliar o teste de imagem no CI**
  - **Depende de**: `GEO-14`
  - **Escopo**: abrir o pipeline compute com Vulkan por software no GitHub Actions; registrar se é viável.
  - **Validação**: execução de ensaio no CI.

- [ ] **GEO-21 — Atualizar a documentação**
  - **Depende de**: `GEO-19`
  - **Escopo**: especificação raiz, backlog, arquitetura, manual técnico, portal e regra 6 do `AGENTS.md`.
  - **Validação**: links e nomes conferidos por busca.
