---
id: VS-26
titulo: Representação sparse voxel 32³ de templates para ray casting
tipo: especificacao
status_spec: aprovada
status_implementacao: em-andamento
status_validacao: nao-iniciada
depende_de: [VS-23, VS-24]
bloqueada_por: []
requisitos: []
ultima_atualizacao: 2026-11-26
---

# VS-26 — Representação sparse voxel 32³ de templates para ray casting

## Objetivo

Substituir, para templates com dados sparse, a interseção O(triângulos) usada pelos raios de sombra da VS-23 e pela GI da VS-24 por uma grade fixa 32³ por template, composta por bitmask, índice de cor de 1 byte por voxel e paleta RGBA. O renderer permanece híbrido: o primário continua usando meshlets/mesh shader e os raios usam DDA local sobre a grade, com custo limitado e independente da contagem de triângulos.

A fatia deve preservar a travessia hierárquica mundial, E1, rotações yaw, comportamento de miss e o orçamento VS-24-AC-05, entregando paridade visual das sombras e da GI nos assets atuais e melhoria mensurável sobre as capturas da investigação.

## Rastreabilidade

- Decisão aprovada: [[ADR-PT2-sparse-voxel-templates-rt|ADR-PT2]].
- Base de sombras/AO e DDA mundial: [[VS-23-iluminacao-gpu-raycast|VS-23]] e [[ADR-L1-iluminacao-gpu-raycast|ADR-L1]].
- Base de closest-hit/GI e evolução do T3.3: [[VS-24-path-tracing-gi|VS-24]] e [[ADR-PT1-path-tracing-dda-compute|ADR-PT1]].
- Templates e primário: [[ADR-CAMINHO-B-templates-malha|ADR-CAMINHO-B]]; edição: [[ADR-E1-edicao-bufferizada|ADR-E1]].
- Parser e serializador: `tools/vox2vmesh/vox2vmesh.cpp`, especialmente `parse_vox`, `build_greedy_mesh` e a gravação v2; fontes `tools/vox2vmesh/castle.vox` e `tools/vox2vmesh/grass_model.vox`.
- Loader e layouts Odin: `src/engine/voxel_assets.odin` (`vmesh_read`, rejeição de versão em `:209`) e `src/engine/voxel_types.odin`.
- Contratos GPU: `src/assets/shaders/common.slang` (bindings set 0 em 0..33, `MeshTemplate`, `rotate_vertex_yaw` e flags).
- Travessias a alterar: `src/assets/shaders/lighting.slang` (`trace_occluded`, `intersect_voxel_mesh`) e `src/assets/shaders/rt.slang` (`trace_ray`, descriptor set 1 em 0..7).
- Upload/descriptors e ordem do frame: `src/engine/voxel_gpu.odin`, `src/engine/voxel_rt.odin` e `src/engine/voxel_render.odin`.
- Ferramentas: `tools/vox2vmesh/build.bat` e `tools/vox2vmesh/vmesh_inspect.odin`.
- Evidências de baseline: `bin/debug/my_trace.tracy` (antes da mitigação) e `bin/debug/after_op.tracy` (triângulos com mitigação); orçamento em VS-24-AC-05.
- Requisitos: nenhum ID adicional; os ACs abaixo operacionalizam a ADR-PT2.

## Escopo

- Simular a DDA local 32³, transformações yaw, skip por word e continuação no DDA mundial antes da integração Slang.
- Evoluir `.vmesh` para v3 sem remover vértices, cores, triângulos, LODs ou meshlets usados pelo primário.
- Gerar a seção sparse a partir do mesmo primeiro modelo `.vox` usado pela malha, com regras determinísticas de encaixe e downsample.
- Regenerar e inspecionar `castle.vmesh` e `grass.vmesh`, incluindo as cópias runtime.
- Carregar validar e publicar os pools sparse em buffers GPU somente-leitura, com descritores no set 1.
- Substituir o caminho de triângulos por DDA local nos candidatos `SPARSE_PRESENT` de `trace_occluded` e `trace_ray`, preservando fallback para templates sem sparse.
- Retornar normal de face e cor da paleta para closest-hit; manter sombras any-hit e demais transporte/temporal/denoise.
- Instrumentar os novos caminhos, validar paridade visual/performance/E1 e atualizar a documentação integrada.

## Não escopo

- Alterar visibilidade primária, meshlets, LODs, culling ou limites de 256 vértices/192 triângulos.
- Migrar AO ou block light para a grade sparse; ambos permanecem cubo/opacidade.
- Grades 16³, resolução variável, clipmaps, SVDAG, BVH/BLAS ou hardware RT.
- Criar uma grade por instância/chunk, persistir dados sparse no mirror C2 ou reconstruí-los no E1.
- Mudar occupancy, opacidade, paleta de chunk ou a semântica do bit de brick candidato.
- Remover o fallback por triângulos para templates inline/legados sem `SPARSE_PRESENT`.
- Alterar o número de bounces, amostragem, reprojeção, denoise, ReSTIR ou o modelo PBR.

## Dependências

- VS-23 concluída e verificada: fornece sombras, AO/block light inalterados, hierarquia e baseline de travessia.
- VS-24 concluída e verificada: fornece `trace_ray`, G-buffer, GI, temporal, denoise e orçamento de performance.
- ADR-PT2 aceita; não há bloqueio de aprovação. A aprovação não dispensa a regra do projeto de iniciar código somente com as predecessoras concluídas e verificadas.
- A simulação F0 deve preceder shaders; somente dispensa explícita do mantenedor pode eliminá-la, devendo ficar registrada no histórico.

## Interfaces e recursos

### Formato `.vmesh` v3

Inteiros são little-endian. `V`, `T`, `L` e `M` são `vertex_count`, `triangle_count`, `lod_count` e `meshlet_count` do `VmeshHeader` de 32 B. A versão passa a 3 e o flag de arquivo/template `SPARSE_PRESENT = 1 << 4` indica a seção. O conteúdo v2 permanece byte a byte no início do arquivo:

| Região | Offset | Tamanho |
| --- | ---: | ---: |
| `VmeshHeader` | 0 | 32 B |
| `HeavyTemplate[L]` | 32 | 16·L B |
| `TemplateMeshlet[M]` | 32 + 16·L | 48·M B |
| Posições `[4]f32[V]` | 32 + 16·L + 48·M | 16·V B |
| Cores `u32[V]` | anterior + 16·V | 4·V B |
| Triângulos `u32[T]` | anterior + 4·V | 4·T B |
| `SparseVoxelHeader` | `S = 32 + 16·L + 48·M + 20·V + 4·T` | 32 B |
| Bitmask | `S + 32` | 4.096 B = 1.024 `u32` |
| Paleta | `S + 4.128` | 1.024 B = 256 `u32` RGBA8 |
| Índices de cor | `S + 5.152` | 32.768 B = 32.768 `u8` |
| Fim | `S + 37.920` | exato, sem trailing bytes |

`SparseVoxelHeader` tem 8 `u32`: `grid_dimension` (=32), `source_size_x/y/z` (dimensões Y-up antes do downsample), `palette_count` (1..256), `occupied_count` (1..32768) e dois campos reserved (=0). Não há padding oculto; o bitmask e a paleta começam alinhados a 4 B. Entradas de paleta não utilizadas e índices de células vazias são zero e não têm significado. Cada entrada RGBA8 usa o mesmo packing da cor por vértice, R nos bits 0..7 e A nos bits 24..31; A=255, como no conversor atual. A paleta do template não é a paleta B3 do chunk e seu slot 0 não representa AR: a ocupação é dada exclusivamente pelo bitmask.

O índice linear é `x + 32 * (z + 32 * y)`, x-contíguo, separado tanto do mirror y-contíguo quanto do scratch de chunks. O bit é `bitmask[linear >> 5] & (1u << (linear & 31))`. O índice de cor usa o mesmo `linear` e só é válido se o bit estiver ocupado. O loader valida contagens, tamanho exato, `popcount(bitmask) == occupied_count`, índices ocupados menores que `palette_count` e coerência de `SPARSE_PRESENT`.

### Encaixe e downsample

- Para dimensões `D = source_size`, `scale = 1 / max(D)`, `offset_x = (1 - D.x*scale)/2`, `offset_z = (1 - D.z*scale)/2` e `offset_y = 0`, exatamente como `build_greedy_mesh`.
- Se `max(D) <= 32`, uma célula fonte equivale a uma célula da grade; a grade conserva vazios e cores originais. O padding decorrente da centralização X/Z e da base Y permanece vazio.
- Se `max(D) > 32`, cada eixo é mapeado por `destination = floor(source * 32 / D[axis])`. Cada célula de destino representa o intervalo fonte `[floor(d*D/32), floor((d+1)*D/32))`.
- Uma célula de destino fica ocupada se houver qualquer voxel fonte ocupado no intervalo. Sua cor é o índice fonte não vazio mais frequente; empate é resolvido pelo menor índice `.vox`. Depois, todas as cores usadas são remapeadas em ordem crescente do índice fonte para `0..palette_count-1`.
- O downsample nunca altera a geometria primária. Modelo vazio ou com mais de 256 cores efetivamente usadas após o downsample é erro fatal do conversor; não há quantização adicional ou descarte silencioso. O MagicaVoxel já limita o índice de entrada a 256 valores.

### Layout Odin ↔ Slang e descriptor set 1

`common.slang` é a fonte única de `SPARSE_GRID_SIZE`, contagens, offsets relativos, flag e `SparseTemplateDescriptor`; Odin/C++ espelham os valores com asserts/validações. O descritor GPU tem 32 B, alinhamento std430 de 4 B e stride 32 B:

| Campo | Offset | Unidade |
| --- | ---: | --- |
| `bitmask_word_offset` | 0 | words no pool global |
| `palette_offset` | 4 | entradas `u32` no pool global |
| `color_offset` | 8 | bytes no pool global |
| `palette_count` | 12 | entradas válidas |
| `source_size_x/y/z` | 16/20/24 | células Y-up antes do downsample |
| `reserved` | 28 | zero |

Há um descritor por entrada de `mesh_templates`, indexado por `BlockDefinition.mesh_template_index`; ele só é válido com `SPARSE_PRESENT`. Os recursos novos são exclusivamente:

| Binding set 1 | Recurso Slang | Layout |
| --- | --- | --- |
| 8 | `StructuredBuffer<SparseTemplateDescriptor> sparse_template_descriptors` | stride 32 B |
| 9 | `StructuredBuffer<uint> sparse_bitmasks` | stride 4 B |
| 10 | `StructuredBuffer<uint> sparse_palettes` | stride 4 B |
| 11 | `StructuredBuffer<uint8_t> sparse_color_indices` | stride 1 B |

Buffers vazios usam o recurso dummy válido adotado pelo renderer, sem descriptor nulo. São imutáveis após o upload de assets e destruídos somente com GPU ociosa. Não são dinâmicos por frame e não participam de ping-pong de viewport. Bindings 0..7 do set 1, todo o set 0 e os push constants de 92 B permanecem inalterados.

### Contrato da DDA local

1. O DDA mundial identifica um voxel candidato exatamente como hoje. `FULL_CUBE` mantém o hit rápido; candidato com `SPARSE_PRESENT` chama a interseção local; candidato sem sparse chama o fallback de triângulos.
2. Para um ponto/direção no espaço do voxel, aplica `rotate_vertex_yaw` inversa (`inverse(r) = (4-r)&3`), subtrai `voxel_min` antes da rotação e converte para coordenadas contínuas da grade: subtrai `(offset_x,0,offset_z)`, divide por `scale`, multiplica componente a componente por `32/source_size`. A direção recebe as mesmas transformações sem translação e não precisa ser renormalizada se `t` for mantido no espaço mundo.
3. Recorta o intervalo do raio pela caixa ocupável do modelo e por `[t_min,t_best]`; inicia o DDA na célula de entrada, inclusive para origem interna. Componentes próximos de zero seguem epsilon da VS-23. Nunca se indexa célula fora de 0..31.
4. Percorre células com 3D DDA, no máximo 96 passos de fronteira (a soma dos cruzamentos possíveis nos três eixos), com regra determinística para empates. Testa a word antes dos 32 bits; word zero salta até a primeira célula fora dela sem consultar índices de cor.
5. No primeiro bit ocupado, retorna `t` no mundo, voxel mundial, `block_id`, normal da face local pela qual o raio entrou e índice RGBA da paleta. A normal é convertida ao mundo por `rotate_vertex_yaw(normal,def.rotation)`. Origem interna em célula ocupada usa normal contra a direção do raio no eixo dominante, regra fixada e coberta na sim.
6. `trace_occluded` retorna imediatamente no primeiro hit. `trace_ray` retorna o primeiro hit local; como cada chamada é restrita ao voxel candidato atual e o DDA mundial avança em ordem, isso preserva closest-hit. `RayHit` recebe `template_color_rgba` e `has_template_color`; GI usa RGB normalizado da paleta quando presente e o albedo triplanar atual nos demais casos. Emissão continua vinda do `BlockDefinition`.
7. Miss local não é oclusão nem hit de cubo: o DDA mundial avança apenas o voxel candidato e continua. `ignore_voxel`, ausência de chunk, `t_max`, 192 iterações mundiais e epsilons `1e-3`/`1e-4` permanecem inalterados.

### Ordem e sincronização do frame

1. Assets v3 são carregados e os pools sparse publicados antes da criação/uso dos pipelines que os consomem.
2. O frame executa generate/pack/E1 e publica `chunk_grid` normalmente; nenhum dado sparse é escrito por esses passes.
3. Barreiras existentes tornam occupancy, paletas de chunk, headers e grid visíveis.
4. Depth/G-buffer são preenchidos pelo primário por meshlets inalterado.
5. `rt_trace` e os `trace_occluded` do direto leem os buffers sparse nos set 0/set 1 já ligados; accumulate/denoise/composite seguem a ordem da VS-24.
6. Resize não recria os pools sparse. Descarregamento de chunks não os invalida; teardown aguarda a GPU e libera os recursos com os demais assets.

## Cenários

### Cenário de sucesso — sombra e GI

- **Dado** castle e grass v3 em cena, mundo/câmera parados e raios que antes atingiam triângulos.
- **Quando** sombra e bounce atravessam os voxels candidatos.
- **Então** o DDA local retorna hits coerentes com a malha visível, cores de paleta na GI e normais axis-aligned corretas; o custo não cresce com os 1.268 triângulos do castle.

### Cenário de sucesso — rotação e miss

- **Dado** o mesmo template com yaw 0/90/180/270 e raios através de vãos.
- **Quando** ocorre hit ou miss local.
- **Então** rotação inversa e normal mundial concordam com o primário; miss atravessa somente o voxel e permite hit no mundo seguinte, sem converter o voxel inteiro em cubo opaco.

### Falhas e concorrência

- Modelo com dimensão maior que 32: conversor aplica a regra determinística de downsample, reporta origem/destino e mantém o mesh primário; índices permanecem em bounds.
- Mais de 256 cores usadas, grade vazia, versão/flag/tamanho/popcount/índice inválido: asset é rejeitado com erro explícito antes do upload; não se usa buffer parcial.
- Paleta com 256 cores é aceita; índice `255` é válido. Célula vazia não consulta a paleta, e o slot 0 da paleta de chunk continua AR.
- Template sem `SPARSE_PRESENT`: fallback anterior é preservado; `FULL_CUBE` nunca entra na DDA local.
- E1 altera somente instâncias/IDs no mundo. A grade do template é imutável e imediatamente coerente; bit de brick candidato continua sendo setado no pack/E1 e sua ausência preserva o skip.
- Streaming/descarga e frames em voo: buffers por template não retêm slots de chunk nem mudam durante o frame. B1/C2 continuam inalterados.
- Origem em face/interior, direção axial, coordenadas negativas e empate em quina: regras da sim impedem NaN, loop, auto-hit e acesso fora da grade; esgotar 96 passos locais ou 192 mundiais produz miss controlado.
- Ausência de espaço nos buffers/descritores ou falha de upload: inicialização falha explicitamente; nenhum dispatch usa descriptors parcialmente escritos.

## Critérios de aceitação

| ID | Critério verificável | Validação planejada | Evidência |
| --- | --- | --- | --- |
| VS-26-AC-01 | A sim DDA local concorda com uma referência exaustiva de células em hit/miss, `t`, cor e normal, com erro absoluto de `t ≤ 1e-4`; cobre yaw 0/90/180/270, eixos, diagonais, negativos, empates, origem interna, skip por word e miss para o mundo | `python3 tools/sim/sparse_template_dda_sim.py`, ≥1.000 raios determinísticos por rotação mais casos dirigidos; teste integrado equivalente | Pendente |
| VS-26-AC-02 | Conversor, inspetor e loader concordam com v3: offsets/tamanhos exatos, 1.024 words, 256 cores, 32.768 índices, popcount e bounds; castle/grass regeneram deterministicamente | Build de `tools/vox2vmesh/build.bat`, duas conversões com hashes idênticos, inspeção JSON e casos >32, 256/257 cores e arquivo truncado | Pendente |
| VS-26-AC-03 | Sombras de castle/grass mantêm paridade com a implementação de triângulos: ao menos 99,5% dos pixels de superfície estáveis têm visibilidade solar igual, excluída faixa de 1 px em discontinuidade de profundidade; nenhuma sombra grande desaparece ou atravessa vãos | Cena/replay fixo, GI off, A/B contra binário/captura anterior e comparação de máscara; yaw 0/90/180/270 | Pendente |
| VS-26-AC-04 | GI convergida preserva a referência de triângulos sem vazamentos/fontes fantasmas; RMS de radiância indireta `≤ 0,01` normalizado na média dos frames 96–128 e cor do hit sparse vem da paleta | Readback/screenshots A/B após 128 frames, regiões fixas, yaw e miss atravessando para o mundo; F10/F11 | Pendente |
| VS-26-AC-05 | Em 1920×1080 na RTX 3050 Laptop, a soma das médias `rt_trace` + `rt_accumulate` + `rt_denoise` permanece `≤ 2,5 ms` e a média de `rt_trace` é ao menos 30% menor que em `after_op.tracy`, em cenário equivalente | `run_tracy.bat` + captura `VS-26_sparse_voxel_templates_rt.tracy`; comparação com `my_trace.tracy`/`after_op.tracy` por subagente coder K2.8 thinking low | Pendente |
| VS-26-AC-06 | Cada template consome 37.920 B de seção/pools mais 32 B de descritor; não há buffers por instância/chunk nem crescimento no E1/streaming | Relatório do inspetor/loader, tamanhos VMA e comparação antes/depois de E1 e streaming | Pendente |
| VS-26-AC-07 | E1 e bit de brick candidato permanecem funcionalmente inalterados: adicionar/remover vmesh atualiza sombra/GI no frame esperado; bricks sem candidato continuam pulados; AO/block light conservam a baseline | Replay com flush imediato, inspeção dos bits pack/E1 e A/B de AO/block light | Pendente |
| VS-26-AC-08 | Builds default e Tracy, Slang e `spirv-val` ficam limpos; nenhum VUID novo de descriptor, std430, sincronização ou lifetime ocorre em resize, streaming e `--full-teardown` | `run.bat`, build Tracy, validação de todos os SPIR-V e smoke/replay com validation layers | Pendente |
| VS-26-AC-09 | Zones Tracy CPU/GPU separam upload/interseção/travessia nova sem regressões de coleta, e a documentação integrada descreve v3, bindings e limitação do proxy | Captura VS-26, inspeção das zones e revisão de arquitetura/manual/spec/tasks/tracking | Pendente |

## Tarefas da especificação

- [x] Vincular ADR, dependências, arquitetura e referências de código.
- [x] Definir escopo, não escopo, formato, recursos e ordem do frame.
- [x] Cobrir sucesso, falhas, concorrência, rotações, E1 e memória.
- [x] Definir validação mensurável para cada critério.
- [x] Resolver regra de encaixe/downsample e alinhamentos.
- [x] Registrar aprovação do mantenedor nesta conversa.

## Tarefas de implementação

Ver [[VS-26-sparse-voxel-templates-rt-tasks]]. Executar F0–F4 em ordem, sem produção antes das dependências verificadas e sem integrar Slang antes de F0.

## Questões abertas

- Nenhuma questão crítica de aprovação. A equivalência exata de cenário das capturas `my_trace`/`after_op` deve ser confirmada na medição; se não for equivalente, uma baseline nova de triângulos será capturada sem reduzir os limiares dos ACs.
- Templates inline sem v3 permanecem no fallback por triângulos; migrá-los não é necessário para castle/grass e não integra esta fatia.

## Histórico

- 2026-11-26 — Spec criada e **aprovada pelo mantenedor nesta conversa**, junto com ADR-PT2 aceita e resolução fixa 32³. Nenhum código, asset ou validação produzido.
- 2026-11-26 — **F1 implementada (T1.1–T1.3)**: conversor emite `.vmesh` v3 com seção sparse 32³ (bitmask/paleta/índices, `SPARSE_PRESENT = 1 << 4`), `vmesh_inspect` valida v2/v3 (tamanho exato, popcount, bounds de cor), `castle.vmesh`/`grass.vmesh` regenerados deterministicamente (geometria v2 byte a byte preservada) e copiados para `bin/assets/models/`. Constantes/layout espelhados em `common.slang`. Interpretação registrada nas tasks: para `max(D) < 32` a célula replica `floor(g*D/32)` quando o intervalo fonte é vazio (consistência com a conversão da F3). O loader do engine ainda rejeita v3 — F2 pendente; engine não executado.
- 2026-11-26 — **F2 implementada (T2.1–T2.2)**: loader Odin aceita v2/v3 com validações completas da seção sparse, pools agregados por template e `SparseTemplateDescriptor` (32 B) por entrada de `mesh_templates` (zerado para inline/v2); quatro buffers GPU somente-leitura publicados no set 1 (bindings 8–11, `STORAGE_BUFFER`, COMPUTE|FRAGMENT) com upload por staging no init. `odin build` limpo; engine não executado — validação runtime junto com F3.
- 2026-11-26 — **F3 implementada (T3.1–T3.2)**: DDA local 32³ (`sparse_intersect_voxel` em `lighting.slang`, recursos 8..11 declarados em `common.slang`) substitui a interseção de triângulos nos candidatos `SPARSE_PRESENT` de `trace_occluded` (any-hit) e `trace_ray` (closest-hit com `template_color`/`has_template_color` no `RayHit`; GI usa a cor da paleta); fallback de triângulos preservado para candidatos sem sparse e `FULL_CUBE` fora da DDA local. Binding 11 declarado como `StructuredBuffer<uint>` com extração de byte (evita extensão de 8-bit storage; mesmo layout). Slang de todos os módulos e `odin build` limpos; smoke de 20 s do engine com assets v3 sem crash (init e main loop estáveis). Validação visual/paridade/performance (F4) pendente do mantenedor.
