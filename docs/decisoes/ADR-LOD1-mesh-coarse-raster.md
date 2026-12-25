---
id: ADR-LOD1
titulo: LOD do raster primário por mesh coarse 4× por chunk
tipo: decisao
status: aceita
specs_afetadas: [VS-27]
ultima_atualizacao: 2026-11-27
---

# ADR-LOD1 — LOD do raster primário por mesh coarse 4× por chunk

## Contexto

O mundo primário é reconstruído por mesh shader a cada frame. Hoje `build_work_queue` pode produzir até 1.024 itens por chunk e `build_brick_mesh` instancia templates por voxel; não existe greedy meshing de chunks. A configuração efetiva de `bin/vox.ini` é visão 12, geração 16 e descarga 18. Assim, ampliar o horizonte simplesmente aumentando os raios elevaria simultaneamente geração, slots packed, itens de fila e raster.

Os objetivos aprovados pelo mantenedor são cumulativos: estender o horizonte além do streaming atual **e** reduzir o custo de raster dos chunks médios/distantes. Somente o raster primário atravessa níveis de LOD. Sombras, AO, block light e GI das VS-23/VS-24 continuam limitados ao `chunk_grid` e ao raio de streaming atuais. O LOD visual não altera o voxel unitário, worldgen, física, mirror C2 ou a autoridade do journal E1.

A hierarquia coarse atual de 64 bits é apenas uma aceleração de occupancy para 64 células 8³; ela não contém materiais nem representa uma malha 8³. Os `lod_info` de templates heavy escolhem meshlets dentro de um asset e não resolvem LOD do mundo.

## Requisitos relacionados

- [[VS-27-lod-renderizacao-voxels|VS-27]] — horizonte de 24 chunks, raster coarse no anel médio/distante, transições e invalidação.
- [[ADR-B1-ciclo-vida-slots|ADR-B1]] — claim, geração anti-ABA e aposentadoria por timeline também para slots coarse.
- [[ADR-E1-edicao-bufferizada|ADR-E1]] — edição autoritativa inalterada; a view coarse é invalidada e regenerada.
- [[ADR-C2-mirror-cpu|ADR-C2]] — nenhuma página ou semântica de gameplay distante nova.
- [[ADR-PT1-path-tracing-dda-compute|ADR-PT1]] — fallback distante para raios permanece fora desta fatia.
- BLK-07 — LOD de bricks/chunks; BLK-14 — mipmaps continua fora do escopo.
- Orçamento inegociável de 256 vértices/192 triângulos por mesh group.

## Opções

### Opção A — Mesh coarse por chunk, reamostragem 4× e greedy

Gerar uma grade visual 8³ por chunk 32³, em que cada célula agrega 4³ voxels, e construir greedy mesh on-the-fly. Chunks próximos conservam o pipeline packed/templates; chunks médios e distantes usam a grade coarse. Chunks além da geração full podem gerar somente essa view compacta.

- **Vantagens:** preserva volume, cavernas e overhangs de forma aproximada; usa a mesma seleção por chunk, frustum, shading e mesh-only indirect draw; 4× reduz a dimensão linear e o particionamento garante o orçamento por construção; uma única topologia evita costuras entre representações 3D e 2.5D; slots coarse evitam materializar o pool packed completo no horizonte.
- **Desvantagens:** perde detalhes, pequenos vãos, plantas e templates não cúbicos; requer novo pool, geração/agregação, fila e builder; greedy por meshlet tem custo de compute e cria limites artificiais de fusão; gerar por agregação exata ainda avalia 32.768 voxels por chunk, embora economize residência e raster; o nível 4× único não escala indefinidamente.
- **Impacto:** melhor equilíbrio entre os dois objetivos, coerência visual e risco de integração. É a opção proposta.

### Opção B — Heightmap 2.5D por chunk distante

Gerar uma altura e um material dominante por coluna e extrudar superfície/laterais distantes.

- **Vantagens:** dados muito pequenos, geração e malha baratas; adequado a terreno aberto e horizonte muito longo; orçamento de geometria simples.
- **Desvantagens:** não representa cavernas, overhangs, pontes, interiores ou múltiplas superfícies; uma altura por coluna cria furos/feitios falsos em terreno atual; costura heightmap↔voxel exige saias ou regras especiais; não reduz sozinha o custo dos chunks médios com estruturas 3D.
- **Impacto:** rejeitada como representação única do MVP. Pode ser reavaliada para um anel de horizonte extremo, depois de medida a Opção A.

### Opção C — Híbrido: coarse no anel intermediário e heightmap no horizonte

Combinar A perto e B além de um segundo raio.

- **Vantagens:** menor custo no horizonte extremo e qualidade volumétrica no anel médio.
- **Desvantagens:** duas representações novas, três transições, costuras 3D↔2.5D e mais validação; a economia adicional não justifica começar com duas semânticas visuais antes de existir baseline coarse.
- **Impacto:** rejeitada para o MVP; extensão futura possível sem alterar o contrato full/coarse.

### Opção D — Clipmap ou SVDAG multirresolução

Manter clipmaps centrados na câmera ou uma árvore/DAG esparsa com níveis progressivos.

- **Vantagens:** escalabilidade além de 2×, níveis sucessivos e boa compactação de grandes volumes; clipmap tem orçamento previsível e SVDAG pode compartilhar subvolumes.
- **Desvantagens:** recenter/wrap, ponteiros ou páginas, construção bottom-up e invalidação E1 são substancialmente mais complexos; SVDAG não reaproveita diretamente o layout denso e o fluxo por chunks; o custo inicial é desproporcional ao alvo de 24 chunks.
- **Impacto:** rejeitada nesta fatia. Uma futura VS poderá introduzir níveis 8×/16× ou clipmap se o nível 4× não atingir escala/performance.

### Opção E — Somente selecionar LOD de templates por distância

Usar `HeavyTemplate.lod_info` e simplificar assets heavy, mantendo chunks e occupancy atuais.

- **Vantagens:** estruturas e conversor já existentes; mudança localizada.
- **Desvantagens:** não reduz bricks de cubos nem estende o streaming; não atende ao objetivo de LOD do mundo.
- **Impacto:** rejeitada como solução desta ADR e explicitamente fora da VS-27.

## Decisão

**Proposta: adotar a Opção A — um nível coarse visual 4×, com grade 8³ por chunk 32³, geração GPU e greedy mesh particionado.** A decisão permanece `proposta` até ratificação do mantenedor e bloqueia a aprovação da VS-27.

O raio full inicial é 8 chunks; o raio coarse é 24, duas vezes a visão atual de 12. O anel 8–16 mantém dados full e coarse para transição; além de 16 até 24 existem apenas dados coarse. A seleção tem histerese de 1 chunk e transição complementar por dither de 250 ms. Nenhuma troca publica um nível ainda não concluído.

A grade coarse contém occupancy e `block_id` direto por célula, sem reutilizar nem sobrecarregar os 64 bits da coarse cell atual. O builder divide 8³ em 64 regiões independentes 2³. O pior caso sem nenhuma fusão é 8 células × 6 faces = 48 quads = 96 triângulos e 192 vértices por região, portanto dentro de 256/192; o greedy apenas reduz esses limites. Faces entre regiões são testadas contra a occupancy global, mas quads não são fundidos através das regiões.

## Consequências

- O mundo e o voxel de gameplay continuam 1 u³; uma célula coarse de 4 u³ é exclusivamente uma aproximação visual.
- Um pool e uma máquina de slots coarse próprios repetem B1: 1 claim = 1 lote = 1 valor de timeline, anti-ABA por coordenada+geração e liberação somente no handler de conclusão/aposentadoria.
- A fila coarse é separada das filas de bricks e heavy, evitando alterar o packing 16|10|2|2 do item atual.
- E1 não ganha uma segunda autoridade. Edição em chunk full residente segue o fluxo atual e marca a view coarse como dirty; sua regeneração usa worldgen+journal. Edição dirigida a chunk coarse-only permanece pendente conforme E1 e a limitação deve ser explícita, sem alteração silenciosa do mirror/journal.
- A memória preliminar com horizonte 24, descarga coarse 26, 4 frames em voo, 1.104 B por slot coarse, filas de 64 itens e descritores de 48 B é aproximadamente **148,3 MiB**, antes de jobs/scratch e margens. A VS-27 deve medir e provisionar por configuração, não fixar esse total como constante de shader.
- O nível coarse simplifica blocos para cubos de 4 u e omite templates não cúbicos; essa perda é intencional no horizonte e deve ser medida nas transições.
- VS-23/VS-24 não consultam o pool coarse e não ganham alcance novo. O G-buffer pode receber superfícies coarse, mas os raios continuam sobre os dados full existentes.
- Novas simulações Python, zones Tracy CPU/GPU, captura A/B e documentação integrada são obrigatórias na implementação.
- Se os ACs de qualidade/performance falharem, as alternativas C ou D devem ser reavaliadas com evidência; não se deve esconder overflow ou cortar o orçamento de mesh shader.

## Histórico

- 2026-11-26 — Proposta criada com comparação de mesh coarse, heightmap, híbrido, clipmap/SVDAG e LOD de templates; aguardando ratificação do mantenedor.
