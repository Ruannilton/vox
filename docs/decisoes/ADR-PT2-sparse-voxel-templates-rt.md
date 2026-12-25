---
id: ADR-PT2
titulo: Templates sparse voxel 32³ para raios de sombra e GI
tipo: decisao
status: aceita
specs_afetadas: [VS-23, VS-24, VS-26]
ultima_atualizacao: 2026-11-26
---

# ADR-PT2 — Templates sparse voxel 32³ para raios de sombra e GI

## Contexto

A VS-24 estendeu a travessia da VS-23 para intersectar os triângulos reais de templates vmesh em `trace_ray` e `trace_occluded`. Isso corrigiu a ausência de sombra e de hits de GI em geometria não cúbica, mas tornou o custo de cada voxel candidato proporcional ao número de triângulos do template. O castle tem 1.268 triângulos no LOD 0; early-out raio-esfera por meshlet e any-hit nas sombras reduzem o trabalho, mas não eliminam a varredura de meshlets e triângulos nos casos atingidos.

As capturas `bin/debug/my_trace.tracy` e `bin/debug/after_op.tracy`, produzidas durante a investigação da mitigação T3.3 da VS-24, motivaram a escolha de uma representação de interseção com custo limitado pela resolução espacial, e não pela complexidade da malha. A visibilidade primária já atende ao requisito visual com meshlets/mesh shader e não é o gargalo desta decisão.

A decisão precisa preservar a travessia hierárquica mundial, a edição E1, o bit de brick candidato, as rotações yaw e o orçamento de 2,5 ms para `rt_trace` + `rt_accumulate` + `rt_denoise` em 1080p na RTX 3050 Laptop.

## Requisitos relacionados

- [[VS-26-sparse-voxel-templates-rt|VS-26]] — representação sparse por template e DDA local para raios.
- [[VS-24-path-tracing-gi|VS-24]] — substituição futura do caminho T3.3 baseado em triângulos, mantendo transporte, temporal e denoise.
- [[VS-23-iluminacao-gpu-raycast|VS-23]] — shadow rays, epsilons, limites de iteração e hierarquia de ocupação.
- [[ADR-PT1-path-tracing-dda-compute|ADR-PT1]] — path tracing software sobre o DDA mundial existente.
- [[ADR-CAMINHO-B-templates-malha|ADR-CAMINHO-B]] — templates data-driven e primário por mesh shader.
- [[ADR-E1-edicao-bufferizada|ADR-E1]] — aplicação e publicação das edições antes dos raios.

## Opções

### Opção 1 — Triângulos reais com bounds por meshlet

- Mantém `intersect_voxel_mesh`, Möller–Trumbore, esfera por meshlet e any-hit para sombras.
- Vantagens: implementação existente, interseção exata do LOD 0 e nenhum dado de template adicional.
- Desvantagens: custo O(triângulos candidatos) por voxel por raio, divergência e muitos acessos indiretos; os bounds não impõem um teto pequeno e uniforme de trabalho.
- Impacto: rejeitada como caminho principal dos raios; permanece fallback transitório para templates sem seção sparse.

### Opção 2 — BVH/BLAS por template ou por chunk

- Construir uma aceleração sobre triângulos ou AABBs e atravessá-la em software ou por hardware RT.
- Vantagens: complexidade logarítmica esperada e suporte a geometria arbitrária.
- Desvantagens: memória e build adicionais, novas regras de lifetime/sincronização, mais indireções e maior complexidade para uma dúzia de templates pequenos; BLAS por chunk também cria trabalho de atualização em streaming/E1.
- Impacto: rejeitada nesta escala. Não há evidência de que o custo estrutural se justifique frente a uma grade fixa de 32³.

### Opção 3 — Sparse voxel 16³ por template

- Bitmask de 4.096 células, índices de 4 KiB e DDA local mais curto.
- Vantagens: aproximadamente 5,1 KiB por template e menos passos por raio.
- Desvantagens: reduz a resolução dos modelos atuais de aproximadamente 12–16 voxels quando houver crescimento ou detalhes finos, oferece pouco headroom e amplia a diferença entre primário e raios.
- Impacto: rejeitada; a economia é irrelevante para o número atual de templates.

### Opção 4 — Sparse voxel 32³ por template

- Bitmask de 32.768 células, 1 byte de índice de cor por voxel e paleta RGBA de até 256 entradas; DDA local com skip por word.
- Vantagens: teto de 96 passos em uma travessia diagonal de 32 células por eixo, custo independente dos 1.268 triângulos, dados contíguos e memória de aproximadamente 37 KiB por template; comporta os modelos atuais sem redução.
- Desvantagens: proxy voxelizado não reproduz superfícies sub-voxel exatas, exige formato v3/upload/bindings e adiciona uma segunda representação derivada do mesmo asset.
- Impacto: opção escolhida para sombras e GI.

## Decisão

**Aceita: adotar renderer híbrido — visibilidade primária inalterada por meshlets/mesh shader; shadow rays e closest-hit de GI passam a usar sparse voxel 32³ por template.**

Cada `.vmesh` v3 conserva toda a geometria do primário e acrescenta bitmask, paleta e índices derivados do mesmo `.vox`. Ao entrar em um voxel candidato com `SPARSE_PRESENT`, o raio é transformado para o espaço local do template pela rotação yaw inversa, percorre a grade local e retorna à travessia mundial em caso de miss. Em hit, a normal da face local e a cor da paleta são transformadas/consumidas pelo transporte. A travessia mundial, seus epsilons e seus limites permanecem os da VS-23/VS-24.

Templates sem `SPARSE_PRESENT` conservam temporariamente o fallback por triângulos; cubos cheios conservam o caminho rápido de face. AO e block light continuam baseados em cubo/opacidade. Nenhum bit de occupancy/opacidade é alterado para representar a grade, e o bit `HEAVY_BRICK_WORD` mantém a semântica de brick candidato.

A resolução é fixa em 32³. Modelos que excedam 32 células em qualquer dimensão serão reduzidos deterministicamente pelo conversor; essa perda de resolução afeta somente a representação dos raios, nunca a malha primária.

## Consequências

- `tools/vox2vmesh/vox2vmesh.cpp` passa a emitir `.vmesh` v3; `src/engine/voxel_types.odin`, `src/engine/voxel_assets.odin` e `tools/vox2vmesh/vmesh_inspect.odin` precisam compartilhar o novo contrato.
- `assets/models/castle.vmesh`, `assets/models/grass.vmesh` e suas cópias em `bin/assets/models/` serão regenerados na implementação.
- São necessários pools GPU para descritores, bitmask, paleta e índices, usando bindings 8–11 do descriptor set 1. O set 0 permanece em 0..33.
- O DDA local tem trabalho limitado e dados densos por template; o DDA mundial continua responsável por streaming, E1 e espaço aberto.
- Cada seção serializada ocupa 37.920 B, além de 32 B de descritor GPU por template. O custo é trivial para a dúzia de templates prevista.
- A normal deixa de ser a normal plana de um triângulo e passa a ser uma das seis normais de face da grade. Hits de GI usam a cor do voxel atingido; templates sem cor sparse seguem o albedo atual do registry.
- Modelos maiores que 32³ e geometria sub-voxel podem produzir diferenças de silhueta/sombra entre primário e raios. Essa limitação é aceita e deve ser coberta por validação visual.
- AO, block light, culling primário, LODs, meshlets e os orçamentos de 256 vértices/192 triângulos não mudam.
- A implementação exige simulação Python da DDA local antes dos shaders, instrumentação Tracy e comparação com as capturas da investigação.

## Histórico

- 2026-11-26 — Decisão registrada como **aceita pelo mantenedor nesta conversa**, após investigação de performance com `my_trace.tracy` e `after_op.tracy`; resolução 32³ e arquitetura híbrida explicitamente escolhidas.
