---
id: ADR-UI1
titulo: UI GPU-driven com microui e mesh shader em pacote desacoplado
tipo: decisao
status: pendente
specs_afetadas: [VS-25]
ultima_atualizacao: 2026-11-25
---

# ADR-UI1 — UI GPU-driven com microui e mesh shader em pacote desacoplado

## Contexto

O motor precisa de uma interface de diagnóstico e, posteriormente, de widgets interativos sem introduzir um renderer CPU-centric nem fragmentar o frame em draws por widget. A primeira entrega é um HUD de estatísticas, mas a decisão estabelece a fronteira do sistema reutilizável: layout/input, representação das primitivas, sincronização por frame e integração com Vulkan.

A engine mantém helpers como `vk_check`, `gpu_buffer_create_host` e `load_shader_module` privados. O bus da VS-07 tem gravação e replay orientados a eventos de gameplay, enquanto o microui consome um estado completo de input por frame. A proposta do mantenedor fornece código Odin/Slang de referência, ainda não compilado, no qual a CPU traduz comandos do microui para um SSBO e a GPU expande cada elemento em um quad.

## Requisitos relacionados

- [[VS-25-ui-sistema-hud|VS-25]] — sistema de UI e HUD inicial de seis estatísticas.
- [[VS-00-fundacao-vulkan|VS-00]] — mesh shader, dynamic rendering, swapchain e frames em voo.
- [[VS-07-eventos-input-replay|VS-07]] e [[ADR-I1-bus-eventos-input-replay|ADR-I1]] — separação entre input de gameplay/replay e polling da UI.
- [[VS-16-instrumentacao-detalhada|VS-16]] e [[ADR-T4-instrumentacao-detalhada|ADR-T4]] — instrumentação reutilizada no passe novo.
- `src/assets/shaders/common.slang` — fonte única dos contratos compartilhados do mundo/renderer; o layout privado da UI permanece em `ui.odin`/`ui.slang`.

## Opções

### Opção A — Dear ImGui, clay ou nanoVG com backend gráfico convencional

- Dear ImGui oferece widgets maduros e backend Vulkan conhecido; clay oferece layout declarativo leve; nanoVG oferece desenho vetorial e texto.
- Vantagens: ecossistema e recursos prontos, especialmente em Dear ImGui; nanoVG facilita formas vetoriais e clay separa bem layout da renderização.
- Desvantagens: exigem integrar/adaptar backend, vértices, texturas e fontes; o caminho usual produz comandos/draws por textura ou clip; nanoVG adiciona tesselação/estado vetorial desnecessário ao HUD; clay não resolve sozinho input/widgets nem renderer; nenhuma opção entrega diretamente o modelo de um elemento/quad e draw único proposto.
- Impacto: rejeitadas para o MVP por ampliarem dependência e adaptação sem vantagem arquitetural sobre o microui já disponível em `vendor:microui`.

### Opção B — Microui + `UI_Element` em SSBO + mesh shader, pacote desacoplado e draw único

- O microui executa layout, janelas, texto ASCII e input na CPU. O translator gera elementos de 64 B em ordem z; um SSBO em ring alimenta mesh shader com 32 elementos por workgroup, quatro vértices/dois triângulos por elemento, e o fragment aplica atlas, clip, SDF e alpha blend.
- O pacote `ui` não importa `engine` nem GLFW. `Setup`, `Input` e `Render_Info` carregam handles e estado; o adapter da engine integra bus/polling, HUD e Tracy.
- Vantagens: um draw por frame com elementos; nenhum vertex/index buffer ou task shader; nenhum scissor por widget; atlas ASCII sem dependência externa; geometria mínima; fronteira testável; mesma direção GPU-driven do motor.
- Desvantagens: layout continua na CPU; texto gasta um elemento por glifo; ring exige sincronização; overdraw e blend dependem da ordem; código de referência ainda não compilado e a API do VMA/Slang precisa ser comprovada.
- Impacto: opção proposta para a VS-25. O limite inicial é 16384 elementos por frame em voo, com overflow explícito.

### Opção C — Integrar a UI ao passe do voxel

- Gravar os comandos de UI dentro do dynamic rendering do mundo/composite, reutilizando o attachment já aberto.
- Vantagens: elimina um begin/end de passe e a barreira entre passes.
- Desvantagens: acopla o pacote ao fluxo de shading, depth e visibilidade; o caminho `visible_count == 0` não abre passe; mudanças no G-buffer/composite contaminam a fronteira da UI; reduz a independência do backend.
- Impacto: rejeitada no MVP. A UI usa passe próprio com LOAD após o voxel ou CLEAR quando ele não desenhou. Migração futura exigiria nova decisão e medição.

### Opção D — Atributos `perprimitive` entre mesh e fragment

- Transmitir cor, clip, raio e demais atributos diretamente pela saída do mesh shader com interface `PerPrimitiveEXT`.
- Vantagens: evita uma segunda leitura do SSBO no fragment e deixa os atributos explícitos na interface entre estágios.
- Desvantagens: amplia a interface e o orçamento de atributos; a sintaxe/validação Slang necessária não foi confirmada na proposta; não melhora o número de draws ou a tradução.
- Impacto: rejeitada no MVP. O fragment recebe somente o índice `nointerpolation` e lê o elemento no SSBO; `perprimitive` é otimização futura condicionada a compilação e perfil.

### Opção E — Bindless e `tex_index` por elemento

- Habilitar descriptor indexing e permitir que cada elemento escolha uma textura em um array/bindless.
- Vantagens: suporta múltiplas fontes/ícones sem separar draws e facilita crescimento visual.
- Desvantagens: a engine não habilita descriptor indexing; aumenta requisitos de device, descriptors e validação; o HUD necessita apenas do atlas ASCII fixo.
- Impacto: rejeitada no MVP. O binding 1 contém um atlas R8 fixo e o campo `reserved` permanece disponível para evolução de layout, sem promessa de compatibilidade automática.

## Decisão

**Proposta: adotar a Opção B — UI GPU-driven com microui, `UI_Element` de 64 B, SSBO em ring, mesh shader, pacote desacoplado e um único draw por frame com elementos.** A decisão permanece `pendente` até o aceite do mantenedor e bloqueia a aprovação da VS-25.

Cada workgroup terá 32 threads e produzirá no máximo 128 vértices/64 triângulos, sem task shader e sem depth. O microui determinará a ordem dos comandos, o SSBO conservará essa ordem e a validação deverá cobrir sobreposição entre workgroups. Clip será feito por `clip_rect` no fragment, o `draw_frame` customizado usará dois quads por widget e cantos serão avaliados por SDF.

O passe próprio usará `loadOp LOAD` depois do voxel e `CLEAR` quando `visible_count == 0`. O SSBO terá uma fatia por frame em voo, offset dinâmico alinhado a `minStorageBufferOffsetAlignment`, e a cópia ocorrerá somente após a espera que libera a fatia. A UI terá descriptor set/pipeline layout próprios, sem alterar os bindings do mundo.

O atlas será `R8_UNORM` 128×128 com NEAREST e upload único. Como `select_surface_format` prefere `B8G8R8A8_SRGB`, mas permite fallback, a conversão sRGB→linear será condicionada ao formato real por `target_srgb` nos 16 B de push constants, em vez de assumir sRGB em todos os devices.

## Consequências

- Será criado `src/ui/` com API, translator e backend; `src/engine/` conterá o adapter/HUD e continuará sendo o único ponto acoplado a GLFW, telemetria, gameplay e Tracy.
- `UI_Element` será espelhado somente entre `ui.odin` e `ui.slang`, com `#assert` de 64 B e sim de offsets. `common.slang` não será inflado com um ABI que nenhum shader do mundo consome.
- O custo de memória padrão do SSBO será 1 MiB por frame em voo, mais staging temporário e 16 KiB de atlas. Overflow não poderá aumentar draws nem estender o buffer silenciosamente.
- F1 alternará cursor/modo; fora dele a UI recebe input neutro. `want_capture_mouse`/`want_capture_keyboard` protegerão câmera/edição sem transformar polling de mouse/scroll em eventos do replay.
- O HUD consumirá `app.deltaTime`, `FrameTotal` da VS-05, snapshots sincronizados de chunks e `selected_block`; nenhuma dessas fontes será reimplementada com semântica divergente.
- O frame terá barreira e passe adicionais. Zones CPU/GPU e plots medirão esse custo; a captura VS-25 será comparada com a baseline anterior por subagente coder K2.8 thinking low.
- Compilação Slang/SPIR-V, API VMA, ordenação de primitivas, LOAD/CLEAR sem voxel, resize e sincronização do ring são riscos obrigatórios de validação. O código anexo à proposta não será tratado como implementação verificada.
- Entrada de texto, MSDF/HiDPI avançado, bindless, `perprimitive` e fusão com o passe do voxel ficam fora da entrega inicial.

## Histórico

- 2026-11-25 — Decisão registrada como pendente, com Opção B proposta e alternativas comparadas; aguardando aceite do mantenedor.
