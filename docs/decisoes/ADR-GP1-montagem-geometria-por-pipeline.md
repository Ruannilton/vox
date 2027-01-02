---
id: ADR-GP1
titulo: Montagem de geometria selecionável, com mesh shader ou compute
tipo: decisao
status: aceita
specs_afetadas: [compute-geometry-pipeline]
ultima_atualizacao: 2027-01-02
---

# ADR-GP1 — Montagem de geometria selecionável, com mesh shader ou compute

## Contexto

A engine exige `VK_EXT_mesh_shader` e recusa placas sem a extensão. O objetivo é oferecer um segundo pipeline, com a malha montada em compute, escolhido pelo jogador e montado pelo render graph, sem diferença para o jogo e para os mods.

Desde a ADR-B10 não há estágio task: frustum, oclusão B2, Hi-Z em duas fases e LOD rodam em compute e terminam em filas. Os 13 mesh shaders, em 10 arquivos Slang, só transformam itens de fila em triângulos. Iluminação e sombras percorrem voxels em compute e não usam a malha.

## Requisitos relacionados

- `compute-geometry-pipeline`, `GEO-01` a `GEO-21`.
- ADR-B10 (filas), ADR-HIZ1 (duas fases), ADR-LOD1 (terreno distante), ADR-RG1 (frame graph), ADR-UI1 (UI), ADR-CAMINHO-B (templates).

## Opções

### Opção A — Mesma fila, registros compactos e vertex pulling

- Um compute lê a mesma fila e grava 8 B por face de cubo ou triângulo de template. O vertex shader reconstrói o `MeshVertex` pelo registro.
- Vantagens: preserva seleção, Hi-Z, LOD, edição e G-buffer; nenhum estado entre quadros; memória estimada de 7 a 21 MiB no pico medido da fila (116 mil itens, 8 a 24 faces por item).
- Desvantagens: uma passada a mais por quadro e decodificação por vértice.

### Opção B — Mesma fila, vértices e índices prontos em buffer

- Vantagens: tradução quase direta dos mesh shaders.
- Desvantagens: 216 B por face, de 192 a 575 MiB nas mesmas hipóteses.

### Opção C — Malha persistente por chunk

- Vantagens: geometria quase gratuita com a câmera parada.
- Desvantagens: mais VRAM e um segundo ciclo de vida, com invalidação por edição, streaming, LOD e vizinhos, além das regras B1 e C2.

### Opção D — Vertex shader com contagem fixa por item

- Vantagens: sem compute de montagem.
- Desvantagens: triângulos degenerados em quase todo item, exceto em formas de tamanho fixo.

### Opção E — Visibilidade primária por raio em compute

- Vantagens: sem rasterização.
- Desvantagens: templates, mobs e vento exigem outra solução, e o custo cresce na placa mais fraca.

## Decisão

Opção A, escolhida pelo Ruan: a malha é montada a cada quadro no terreno, nos modelos e nos mobs. Opção B só para a água (na Fase 3 ela também ficou com registros compactos, como na A, por gastar menos memória); Opção D só para formas de tamanho fixo (UI, partículas, proxies e subvoxels). `auto` prefere mesh shader. A Opção C fica para depois, no `BLK-132`.

## Consequências

- Toda geometria nova precisa dos dois montadores, com as fórmulas de vértice em funções Slang compartilhadas.
- O orçamento de 256 vértices e 192 triângulos continua valendo nos dois pipelines, para o conteúdo dos mods se comportar igual.
- Módulos SPIR-V passam a ser separados por pipeline; nenhum módulo com a capability de mesh é carregado no pipeline compute.
- O projeto para depois do protótipo do terreno se o custo passar do critério do plano.

## Histórico

- 2027-01-02 — Decisão registrada como pendente.
- 2027-01-02 — Opção A aceita pelo Ruan; Opção C enviada ao backlog (`BLK-132`).
