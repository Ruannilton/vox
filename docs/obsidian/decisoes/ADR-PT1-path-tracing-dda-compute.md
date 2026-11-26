---
id: ADR-PT1
titulo: Path tracing software em compute com DDA hierárquico
tipo: aprovada
status: pendente
specs_afetadas: [VS-24]
ultima_atualizacao: 2026-11-25
---

# ADR-PT1 — Path tracing software em compute com DDA hierárquico

## Contexto

A VS-23 estabeleceu iluminação híbrida com shadow rays, AO determinístico, block light RGB e uma travessia hierárquica stateless sobre `occupancy_pool` e `chunk_grid`. A Fase 4 prevista pela ADR-L1 precisa agora definir como adicionar iluminação global por path tracing sem comprometer os pilares GPU-driven e data-driven nem a edição E1 no mesmo frame.

A geometria visível é efêmera: mesh shaders a fabricam a cada frame a partir de templates, paleta e ocupação. O mundo também pode ser consultado sem malha por uma hierarquia chunk 32³ → coarse 8³ → brick 4×2×4 → voxel, com opacidade atualizada por pack e edição. A decisão deve escolher a representação atravessada pelos raios secundários, considerando memória, custo de atualização, coerência com edições, complexidade e possibilidade de evolução.

## Requisitos relacionados

- [[VS-24-path-tracing-gi|VS-24]] — G-buffer, path tracing de um bounce, temporal e denoise.
- [[VS-23-iluminacao-gpu-raycast|VS-23]] e [[ADR-L1-iluminacao-gpu-raycast|ADR-L1]] — travessia, opacidade, grid global, shading e contrato da Fase 4.
- [[ADR-B1-ciclo-vida-slots|ADR-B1]] — publicação e aposentadoria segura dos slots consultados.
- [[ADR-E1-edicao-bufferizada|ADR-E1]] — edições aplicadas por compute antes do render.
- [[ADR-B7-pbr|ADR-B7]] — roughness/metallic disponíveis, com PBR completo adiado.
- `docs/arquitetura.md`, seções 6 e 11 — dados de materiais e instrumentação Tracy.

## Opções

### Opção 1 — Hardware RT com BLAS de triângulos por chunk

- Materializar triângulos por chunk em bottom-level acceleration structures e usar ray tracing de hardware para closest-hit.
- Vantagens: travessia acelerada dedicada e suporte natural a templates geométricos arbitrários.
- Desvantagens: contradiz o pilar GPU-driven ao exigir geometria persistente adicional; aumenta VRAM com triângulos e BLAS; exige rebuild/refit e sincronização a cada edição E1; cria uma terceira view materializada do mundo, além das views packed GPU e mirror C2, que precisa ser mantida coerente.
- Impacto: rejeitada, pois o custo estrutural e a dupla autoridade geométrica são incompatíveis com a arquitetura atual.

### Opção 2 — Hardware RT com BLAS de AABBs por brick e intersection shader

- Construir AABBs de bricks e executar DDA/interseção de voxels em intersection shaders, evitando triangulos persistentes.
- Vantagens: aproveita traversal hardware até os bricks e não materializa a malha dos templates; a interface closest-hit pode ser equivalente à software.
- Desvantagens: os intersection shaders retornam trabalho ao SM; sobre a hierarquia de três níveis já existente, o ganho esperado é marginal e precisa ser medido; BLAS/build por brick, barriers e shaders de interseção ampliam bastante a complexidade e ainda introduzem uma estrutura derivada a invalidar em E1/streaming.
- Impacto: rejeitada por ora. Permanece caminho futuro possível porque a interface `RayHit` isola o transporte da implementação da travessia.

### Opção 3 — Path tracing software em compute com DDA hierárquico

- Generalizar `trace_occluded` para closest-hit e executar `rt_trace` em compute sobre `occupancy_pool`, `chunk_grid`, coarse cells, bricks e bits de opacidade da VS-23.
- Vantagens: zero estrutura de aceleração nova; edição E1 refletida no mesmo frame após a barreira; coerência arquitetural total com geração, streaming e geometria efêmera; reprojeto e transporte independentes de hardware RT; menor risco de memória e ciclo de vida.
- Desvantagens: custo de ALU/memória e warp divergence no SM; throughput depende de tuning de resolução, alcance e denoise; raios secundários aproximam voxels opacos como unidade³ e não intersectam triângulos arbitrários.
- Impacto: opção proposta para a VS-24, com resolução cheia como alvo e meia resolução bilateral como otimização condicionada a medição.

### Opção 4 — Híbrida com fallback distante por clipmap ou heightmap

- Usar a Opção 3 perto da câmera e uma representação simplificada para raios além dos chunks carregados.
- Vantagens: reduz misses artificiais no horizonte e amplia o alcance aparente da GI.
- Desvantagens: exige nova representação, regras de transição e validação de costuras; heightmap não representa interiores e clipmap adiciona atualização e memória; mistura duas semânticas de hit.
- Impacto: evolução futura, fora da VS-24. Nesta fatia, fora do grid e `t_max` permanecem miss/aberto.

### Opção 5 — ReSTIR GI sobre a Opção 3

- Acrescentar reservatórios espaciais/temporais e reamostragem ao path tracing software.
- Vantagens: potencial de melhorar qualidade com poucas amostras e aproveitar melhor luzes importantes.
- Desvantagens: adiciona estado por pixel, validação de reservatórios, viés espacial/temporal e grande complexidade antes de existir uma base temporal/denoise verificada.
- Impacto: evolução futura explícita; não integra a VS-24 e não altera a escolha da travessia.

## Decisão

**Proposta: adotar a Opção 3 — path tracing 100% software em compute, com DDA sobre a hierarquia de ocupação existente.** A decisão permanece `pendente` até o aceite do mantenedor e bloqueia a aprovação da VS-24.

A VS-24 deverá introduzir `RayHit` e `trace_ray` closest-hit sem remover `trace_occluded`, preservar o G-buffer e o transporte independentes da travessia e usar descriptor set 1 para recursos de tela. O histórico, a reprojeção, o denoise e o composite não criam autoridade sobre o mundo: todos os raios continuam lendo os mesmos dados packed publicados pelo ciclo B1 e atualizados por E1.

O alcance secundário inicial é de 64 unidades e chunks ausentes são abertos. A ausência de uma BLAS significa que nenhuma invalidação geométrica adicional é necessária; a ordenação `apply_voxel_edits` → barreira → `rt_trace` continua obrigatória.

## Consequências

- Nenhuma BLAS, vertex/index buffer persistente ou terceira representação materializada do mundo será criada; memória adicional concentra-se em G-buffer, radiância, histórico e saída dependentes da viewport.
- O custo de path tracing compete com os demais kernels no SM e pode sofrer warp divergence; o orçamento inicial de `rt_trace` + acumulação + denoise é 2,5 ms em 1080p na GPU de referência, verificado por Tracy.
- O closest-hit precisa decodificar `block_id` pela paleta e registrar a normal da face DDA; templates arbitrários permanecem exatos somente na visibilidade primária nesta fatia.
- Edição E1 não exige rebuild de aceleração, mas exige invalidação do histórico para evitar GI antiga e barreiras entre escritas e leituras. Slots continuam publicados e reciclados exclusivamente pelas regras B1.
- O set 0 permanece com bindings 0..33; recursos novos usam set 1. A VP anterior vai para UBO, pois os 92 B atuais de push constants não comportam mais 64 B sob o limite típico de 128 B.
- O G-buffer já carrega roughness/metallic, sem implementar PBR ou reflexos; ReSTIR, fallback distante e hardware RT com AABBs ficam disponíveis como decisões futuras.
- Todas as mudanças de shader serão precedidas por simulações Python e todos os passes novos receberão zones Tracy de CPU/GPU, com capturas `bin/debug/<version>/tracy/VS-24_*.tracy`.
- Se hardware RT com AABBs for reavaliado, `RayHit` permite substituir a travessia sem reescrever o transporte, o temporal ou o composite.

## Histórico

- 2026-11-25 — Decisão registrada como pendente, com Opção 3 proposta e alternativas comparadas; aguardando aceite do mantenedor.
