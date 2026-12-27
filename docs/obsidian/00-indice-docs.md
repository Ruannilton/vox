---
id: DOCS-INDEX
titulo: Índice da documentação do motor
tipo: docs
ultima_atualizacao: 2026-11-09
---

# Documentação do Motor de Voxels — Índice

Documentação de aprendizado: para quem nunca teve contato com o projeto. Três visões, do macro ao detalhe:

| Visão | O que responde | Onde |
| --- | --- | --- |
| **Alto nível** | Como as coisas funcionam de forma macro — o que o motor faz, o pipeline de um frame, os fluxos de dados | `10-alto-nivel/` |
| **Sistema** | Como cada subsistema funciona, **por que** existe, e como se coordena com os demais | `20-sistemas/` |
| **Referência** | Cada struct e procedure: o que é, o papel no sistema, contratos e invariantes | `30-referencia/` |

## Guia de estilo (vale para todos os documentos)

- Formato Obsidian (wiki-links `[[...]]`); PT-BR; frontmatter mínimo (`id`, `titulo`, `tipo`, `ultima_atualizacao`).
- **Tom: tutorial guiado.** O leitor nunca viu o projeto. Você está guiando a primeira visita, não resumindo para quem já conhece.
- **Regra de ouro — introduza antes de usar:** na primeira menção de qualquer conceito interno, diga o que é, onde vive (`` `proc` `` em `arquivo.odin`) e por que existe — antes de usá-lo no raciocínio. Nunca "o handler de conclusão libera o slot" sem antes: "a rotina `voxel_engine_service_completions` (em `voxel_engine.odin`), que a worker executa a cada frame para processar os lotes que a GPU terminou — é ela quem libera o slot". Se o conceito foi definido no documento anterior da ordem de leitura, basta linkar.
- **Âncoras de código sempre:** todo nome interno (proc, struct, buffer, binding) aparece com crase e arquivo — o leitor pode ir ver com um clique.
- **Ritmo de explicação:** frases completas, um parágrafo por ideia, números reais do projeto (6 ms, 16 chunks, 32³) para concretizar. Evite telegrafês de referência nas visões Alto nível e Sistema.
- **Referência** mantém tabelas e concisão, mas cada entrada abre com uma frase de contexto (quem chama, quando, por quê) e nenhum termo interno aparece sem âncora ou link para onde foi definido.
- Decisões de desenho apontam para a **ADR** e a **spec** correspondentes (`decisoes/`, `especificacoes/`) — a documentação explica o estado atual; specs/ADRs explicam a história.
- Invariantes do AGENTS.md (regras 1–7) são citados onde pertinentes — não repetidos.
- **Aprofundamentos no fim de cada seção** (links "para ir mais fundo"), não espalhados pelo texto.
- Nada de markdown gerado por reflexo: cada documento parte da leitura do código atual (não da memória).

## Mapa

### 10 — Alto nível
- [[visao-geral|Visão geral]] — o que é o motor, pipeline de um frame, os dois mundos (CPU/GPU) e as três threads.

### 20 — Sistemas
- [[sistema-engine-fundacao|Engine e fundação Vulkan]] — init, janela, swapchain, sincronização de frames.
- [[sistema-streaming-mundo|Streaming e mundo]] — chunks, worker dona do mundo, cursor incremental, ciclo de vida dos slots.
- [[sistema-renderizacao|Renderização]] — fila de trabalho, mesh shader, fragment, culling, texturas.
- [[sistema-iluminacao-path-tracing|Iluminação e Path Tracing]] — G-Buffer mínimo de guias, ReSTIR DI, Wavefront Path Tracing, ReSTIR GI 1/2 res e denoise.
- [[sistema-frame-graph|Frame Graph]] — DAG declarativo por frame, barreiras Sync2 automáticas, aliasing transiente VMA, Async Compute e camada opt-in Vulkan 1.4.
- [[sistema-mirror-fisica|Mirror e física]] — o mundo na RAM, edições convergentes, solver de corpos.
- [[sistema-edicao-eventos|Edição e eventos]] — journal E1, bus de input/comandos, gravação e replay.
- [[sistema-suporte|Suporte]] — config INI, assets JSON, telemetria, Tracy, versionamento.

### 30 — Referência (um documento por módulo)
- [[ref-main|main, camera, utils]] (package main) · [[ref-engine|engine, engine_vulkan]] · [[ref-voxel-types|voxel_types]] (structs/contratos) · [[ref-voxel-gpu|voxel_gpu]] (recursos e init — inclui gpu_buffer) · [[ref-voxel-engine-worker|voxel_engine + voxel_worker]] · [[ref-voxel-render|voxel_render]] · [[ref-gameplay|gameplay]] (mira/construção/pulo) · [[ref-edit-mirror|voxel_edit + voxel_mirror]] · [[ref-assets-config-events|voxel_assets + config + events]] · [[ref-physics-tracing|physics + tracing(+gpu) + telemetry]] · [[ref-shaders|shaders]] (Slang: bindings, structs, entry points)

### Conteúdo do jogo
- [[conteudo-do-core|Conteúdo do mod core]] — biomas, animais, estruturas, tags, ciclo de vida e como gerar de novo.
- [[texturas-do-core|Paleta e texturas do core]] — cores, texturas originais e as de origem não confirmada.

### Guias de depuração
- [[api-de-debug|API de consulta em debug]] — perguntar ao jogo aberto sobre chunks, blocos, árvores, jogador e configuração.
- [[journal-de-estado|Journal de estado]] — gravar toda mudança de estado do jogo em debug e ler depois com `vox journal`.

## Como ler na primeira vez

1. [[visao-geral|Visão geral]] (15 min).
2. Os seis documentos de **Sistema** (por interesse ou na ordem acima).
3. **Referência** como consulta — um por módulo, no ritmo do trabalho.
4. `docs/arquitetura.md` e `docs/manual-tecnico.md` continuam existindo (visão histórica e contratos); specs e ADRs são a genealogia das decisões.
