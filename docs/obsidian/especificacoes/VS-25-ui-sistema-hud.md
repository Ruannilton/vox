---
id: VS-25
titulo: Sistema de UI GPU-driven e HUD de estatísticas
tipo: especificacao
status_spec: aprovada
status_implementacao: concluida
status_validacao: em-validacao
depende_de: [VS-00, VS-05, VS-07, VS-16, VS-20]
bloqueada_por: []
requisitos: []
ultima_atualizacao: 2026-11-25
---

# VS-25 — Sistema de UI GPU-driven e HUD de estatísticas

## Objetivo

Criar um pacote `ui` desacoplado da engine, com layout e input em CPU por `vendor:microui` e apresentação GPU-driven por mesh shader, e entregar como primeiro consumidor um HUD sempre visível com seis estatísticas: FPS, tempo de frame CPU em ms, tempo de frame GPU em ms, chunks carregados, chunks renderizados e bloco selecionado. Cada primitiva do microui será traduzida para um `UI_Element` de 64 bytes; todos os elementos de um frame serão desenhados por no máximo um `vkCmdDrawMeshTasksEXT`, em passe próprio após o voxel e antes da transição para present.

As fontes dos dados são o `app.deltaTime` existente para FPS e tempo de frame CPU, `telemetry.last_times_us[TelemetryOperation.FrameTotal]` para GPU, um snapshot sincronizado de `len(voxel_engine.active_chunks)` para carregados, o `visible_count` retornado por `voxel_engine_wait_published` para renderizados e a variável global `selected_block` para o bloco atual. O HUD não criará uma segunda fonte de verdade para esses valores.

## Rastreabilidade

- Proposta de abordagem do mantenedor de 2026-11-25: microui → `UI_Element[]` → SSBO em ring → mesh/fragment shader, com código de referência ainda não compilado.
- Decisão principal: [[ADR-UI1-ui-gpu-driven-mesh|ADR-UI1]], aceita pelo mantenedor em 2026-11-25.
- Fundação Vulkan, mesh shaders e dynamic rendering: [[VS-00-fundacao-vulkan|VS-00]]; `MAX_FRAMES_IN_FLIGHT`, `VoxEngine`, `PresentationInfo` e `SwapChainFrameData`.
- Telemetria: [[VS-05-telemetria-profiling|VS-05]], `Telemetry`, `TelemetryOperation` e a série CSV existente.
- Input e replay: [[VS-07-eventos-input-replay|VS-07]]; a UI recebe estado por `ui.Input` e não adiciona comandos de mouse ao bus.
- Instrumentação: [[VS-16-instrumentacao-detalhada|VS-16]], `ZoneN`, `tracing_gpu_record_context`, `tracing_gpu_zone_begin` e `tracing_gpu_zone_end`.
- Gameplay: [[VS-20-gameplay-selecao-construcao-pulo|VS-20]], `selected_block`, `gameplay_mouse_press` e os handlers de câmera/edição em `src/main.odin`.
- Integração de frame: `src/main.odin`, entre `voxel_render_record` e `transition_present_barrier`; recriação em `recreate_swapchain`.
- Requisitos: nenhum ID adicional vinculado; os critérios abaixo operacionalizam a ADR-UI1.

## Escopo

- **Fase 0 — simulação:** criar simulação Python em `tools/sim/` antes do shader, cobrindo tradução elemento→quatro vértices/dois triângulos, índices, coordenadas NDC/UV, clip, ordenação, recorte, cantos SDF e overflow.
- **Fase 1 — pacote `ui`:** implementar `create`, `begin`, `end`, `render`, `destroy`, captura de input e tradução dos comandos do microui; implementar backend Vulkan, atlas, descriptors, pipeline e ciclo de vida.
- **Fase 2 — shader e build:** adicionar `src/assets/shaders/ui.slang` com `mesh_main` e `frag_main` no mesmo módulo, compilação automática de `ui.spv` no `run.bat` e validação SPIR-V; manter paridade no caminho Tracy.
- **Fase 3 — integração:** montar `Setup`, `Input` e `Render_Info` na engine, construir o HUD e gravar o passe depois de `voxel_render_record`, após a espera do frame em voo e antes do present.
- **Fase 4 — modo UI e estatísticas:** alternar o modo por F1, controlar cursor/captura e bloquear câmera/edição; publicar snapshots coerentes das seis estatísticas.
- **Fase 5 — observabilidade e validação:** zones Tracy CPU/GPU, plots de elementos/draws/overflow, testes integrados, captura e comparação de performance com a baseline anterior.

## Não escopo

- Entrada de texto, `glfw.SetCharCallback`, edição de campos e IME; `Input.text` permanece vazio nesta entrega.
- Fontes MSDF, HiDPI além da conversão window→framebuffer, fontes externas, múltiplos atlas ou internacionalização além do atlas ASCII existente.
- Bindless/descriptor indexing, `tex_index` ou `perprimitive`; o fragment lê o elemento por índice `nointerpolation`.
- Inventário e demais UIs de gameplay, menus, crosshair novo ou migração das interações existentes para widgets.
- Migração do draw da UI para dentro do passe do voxel, task shader, depth buffer ou mudanças no G-buffer/path tracing.
- Alteração dos limites de 256 vértices/192 triângulos dos meshlets do mundo ou dos contratos E1/B1/C2.

## Dependências

- VS-00 concluída e verificada: device, VMA, fila gráfica, dynamic rendering, mesh shader e swapchain.
- VS-05 concluída e verificada: timestamps GPU, último `FrameTotal` válido, mutex de resultados e arquivos CSV de comparação.
- VS-07 concluída e verificada: F1 e eventos de gameplay continuam no fluxo existente; o polling destinado ao microui não é inserido no replay.
- VS-16 concluída e verificada antes do início da implementação: contexto Tracy gráfico e política de omissão sob pressão são reutilizados, sem novo contexto.
- VS-20 concluída e verificada: seleção por TAB e edição existente fornecem o dado e os pontos de bloqueio de input.
- ADR-UI1 aceita pelo mantenedor antes da aprovação desta spec. O código anexo à proposta é referência, não evidência de compilação ou validação.
- Não há dependência funcional de VS-23/VS-24: a UI consome somente o alvo final produzido por `voxel_render_record`, qualquer que seja o shading vigente.

## Interfaces e recursos

| Contrato | Conteúdo | Invariante / orçamento |
| --- | --- | --- |
| `UI_Element` | `pos_size`, `uv_rect`, `clip_rect` (`float4` cada), `color: u32`, `corner_radius: f32`, `flags`, `reserved` | Exatamente 64 B, espelhado Odin↔Slang; `#assert(size_of(UI_Element) == 64)`; offsets e flags cobertos pela sim |
| Localização do layout | Declarações em `src/ui/ui.odin` e `src/assets/shaders/ui.slang` | `common.slang` continua sendo a fonte única dos contratos do mundo/renderer; o ABI local da UI não é importado por outros shaders e não deve acoplar todos eles ao microui |
| `ui.Setup` | device, physical device, VMA, fila/family gráfica, formato de cor, frames in flight, máximo de elementos e bytes de `ui.spv` | Handles emprestados, não pertencem ao pacote; `frames_in_flight = config.frames_in_flight ≤ MAX_FRAMES_IN_FLIGHT` |
| `ui.Input` | mouse em pixels do framebuffer, botões, scroll, teclas e texto | Texto vazio no MVP; fora do modo UI, posição fora da tela e botões/scroll neutros, sem hover ou cliques residuais |
| `ui.Render_Info` | command buffer, `frame_index`, `target_view`, extent, `load_existing`, `clear_color` | Alvo já em `COLOR_ATTACHMENT_OPTIMAL`; gravação após `WaitTimelineSemaphore`, portanto a fatia do ring está livre |
| SSBO em ring | Um buffer host-visible/coherent, uma fatia por frame, descriptor `STORAGE_BUFFER_DYNAMIC` | `DEFAULT_MAX_ELEMENTS = 16384`; 1 MiB por fatia; stride alinhado a `minStorageBufferOffsetAlignment`, range explícito e `overflowed` ao truncar |
| Descriptor da UI | Set 0 local: binding 0 SSBO dinâmico; binding 1 atlas/sampler | Pipeline layout próprio. Não colide com o set 0 da engine (bindings 0..33) nem com o set 1 de RT (0..7), usados por outros pipeline layouts |
| Push constants | `screen_size: float2`, `element_count: u32`, `target_srgb: u32` | 16 B; estágio mesh; o último word substitui padding e controla a conversão sRGB→linear conforme o formato real |
| Atlas | `mu.default_atlas_alpha`, 128×128, `R8_UNORM`, sampler NEAREST | Upload único no init via staging; layout final `SHADER_READ_ONLY_OPTIMAL`; `SampleLevel`, sem dependência de derivadas após `discard` |
| Pipeline | Mesh + fragment, sem vertex input/input assembly/task/depth; uma amostra; viewport/scissor dinâmicos | Blend alpha padrão não-premultiplicado; cull desligado; dynamic rendering no formato `app.presentation.format` |
| Expansão mesh | 1 thread = 1 elemento = 4 vértices/2 triângulos; workgroup de 32 threads | 128 vértices/64 triângulos por workgroup; draw `(element_count + 31)/32, 1, 1`; não altera o orçamento 256v/192t dos meshlets do mundo |
| Clip e ordem | `clip_rect` por elemento, descartado no fragment; SSBO preserva a ordem z do microui | Nenhum `vkCmdSetScissor` por widget; sobreposição entre elementos, inclusive em workgroups distintos, deve preservar a ordem de pintura |
| Aparência | Rects, glifos/ícones, cantos arredondados por SDF e `draw_frame` customizado | Borda é um rect expandido em 1 px atrás do fundo: dois quads por widget em vez de cinco |
| Passe de UI | Dynamic rendering após o voxel; `LOAD` se `visible_count > 0`, `CLEAR` caso contrário | Barreira `COLOR_ATTACHMENT_OUTPUT` antes de `LOAD`; sem depth; `STORE`; com elementos, exatamente um draw |
| FPS / CPU | Média móvel de 60 deltas positivos de `app.deltaTime`; FPS = `1/média`; CPU ms = `média × 1000` | Não existe FPS pré-calculado; a métrica é o intervalo de frame em wall clock, incluindo esperas, e não a soma das zones CPU |
| GPU | Snapshot de `telemetry.last_times_us[.FrameTotal] / 1000`, sob `telemetry.results_mutex` | Exibe último resultado válido e pode defasar do frame corrente; `n/d` se telemetria/timestamps estiverem indisponíveis, sem reutilizar valor desligado como atual |
| Chunks carregados | `len(ve.active_chunks)` publicado pela worker em novo campo de snapshot protegido por `frame_mutex` | Nenhuma leitura do mapa pela main sem sincronização; a contagem inclui os estados vivos do registry e não equivale a slots GPU ocupados |
| Chunks renderizados | `visible_count = voxel_engine_wait_published(...)`, originado em `voxel_engine_publish_visible` | Mesma métrica do plot `visible_chunks`: chunks renderizáveis submetidos ao builder, não readback dos sobreviventes do `finalize_work_queue` |
| Bloco selecionado | Valor atual de `engine.selected_block` | Exibido por ID; nenhuma duplicação de estado ou mudança no ciclo TAB |
| Tracy | Zones CPU no input/build/tradução/gravação; GPU `ui_pass`; plots `ui_elements`, `ui_draw_calls`, `ui_overflow` | Adapter na `engine` envolve o pacote para preservar seu desacoplamento; um único contexto gráfico por command buffer |

O swapchain prefere `B8G8R8A8_SRGB`, mas `select_surface_format` pode devolver `formats[0]`; portanto, a conversão sRGB→linear não pode ser incondicional. O backend deriva `target_srgb` de `Setup.color_format`. O pipeline não depende do extent; resize atualiza `Render_Info`, e mudança de formato recria somente os objetos dependentes de formato após o guard de device ocioso.

### Fluxo por frame

1. O handler F1 alterna o modo UI e o cursor; o adapter faz polling de mouse/teclas, acumula scroll e monta `ui.Input` já em pixels do framebuffer.
2. `ui.begin` alimenta o microui; o adapter constrói a janela de estatísticas; `ui.end` fecha o frame e traduz os comandos em ordem para `[]UI_Element`.
3. Depois de `WaitTimelineSemaphore` e da aquisição/publicação, o frame grava normalmente `voxel_render_prepare` e `voxel_render_record`.
4. O adapter chama `ui.render` com `load_existing = visible_count > 0`; o pacote copia somente a fatia livre do ring, aplica a barreira necessária, abre o passe e emite zero ou um draw.
5. A transição `COLOR_ATTACHMENT_OPTIMAL → PRESENT_SRC_KHR` permanece depois da UI. O timestamp VS-05 `FrameTotal`, iniciado antes do voxel e terminado após essa transição, passa a incluir a UI.

## Cenários

### Cenário de sucesso — HUD sobre o mundo

- **Dado** mundo com `visible_count > 0`, telemetria disponível e ao menos 60 deltas válidos.
- **Quando** o frame constrói e grava o HUD.
- **Então** os seis valores aparecem sobre a imagem existente, com alpha blend, texto legível e um único draw; pixels fora dos widgets permanecem equivalentes ao frame sem overlay.

### Cenário de sucesso — modo UI

- **Dado** câmera capturada e gameplay ativo.
- **Quando** F1 é pressionado e o cursor interage com uma janela.
- **Então** o cursor fica livre, a câmera não consome MouseMove e a edição não consome cliques capturados; ao sair do modo, o cursor volta a ser capturado e a UI perde hover/captura.

### Cenário de sucesso — mundo sem visíveis

- **Dado** `visible_count == 0`, caso em que `voxel_render_record` retorna sem abrir passe.
- **Quando** o HUD é renderizado com `load_existing = false`.
- **Então** a UI limpa o alvo com `clear_color`, desenha seus elementos e ainda apresenta uma imagem válida.

### Falhas e concorrência

- **Frame sem elementos:** com `load_existing = true`, nenhum passe ou draw é necessário e a imagem é preservada; com `false`, o passe de CLEAR ainda ocorre, sem draw.
- **Overflow:** ao atingir `max_elements`, novos elementos são descartados de forma determinística, `overflowed`/plot sinalizam o excesso e `element_count` nunca excede a capacidade; não há escrita fora da fatia nem workgroup extra.
- **Frames em voo:** `render` só copia após a espera que libera `frame_index`; uma fatia nunca é sobrescrita enquanto a GPU a utiliza. `frame_index` deve ser menor que `frames_in_flight`.
- **Resize/minimização:** aquisição recusada cancela a reserva sem gravar/copiar a UI; framebuffer zero não gera pass. Após recriação, view/extent/formato são os novos e recursos antigos não permanecem em uso.
- **Mudança de formato:** pipeline incompatível não é reutilizado; a recriação ocorre sob o mesmo guard de device ocioso do swapchain.
- **Telemetria desligada ou timestamp indisponível:** GPU mostra `n/d`; FPS/CPU e demais estatísticas continuam disponíveis. Ausência de publicação não produz leitura concorrente de `active_chunks`.
- **Input fora do modo UI:** posição fora da tela e entradas neutras evitam hover/clique; estados anteriores não geram transição de botão ou tecla ao alternar o modo.
- **Sobreposição e clip:** texto/ícone parcialmente recortado usa o `clip_rect` corrente; rects já recortados pelo microui usam o retângulo sem clip; elementos em diferentes workgroups são testados quanto à ordem.
- **Falha Vulkan ou limite de elementos inadequado:** falha é explícita no init/render; zero em `max_elements` seleciona o default. Nenhum fallback silencioso para múltiplos draws é permitido.

## Critérios de aceitação

| ID | Critério verificável | Validação planejada | Evidência |
| --- | --- | --- | --- |
| VS-25-AC-01 | A sim reproduz a expansão 1→4v/2t, índices, NDC/UV, clip, SDF e ordem do SSBO; workgroups parciais e overflow em 16384 não leem/escrevem fora do limite | `python3 tools/sim/ui_sim.py` antes de integrar o shader, com casos dirigidos e gabarito independente | Verificado em 2026-11-25: `python3 tools/sim/ui_sim.py` — 33/33 casos (layout 64 B/16 B, expansão, NDC sem inverter Y, workgroups 32 + parcial, clip com max exclusivo, ordem na fronteira de workgroup, overflow 16384/16385, SDF, atlas NEAREST) |
| VS-25-AC-02 | `UI_Element` tem 64 B e push constants 16 B; `ui.slang` gera `mesh_main`/`frag_main` no mesmo `ui.spv`, sem entrada explícita obrigatória; Slang e `spirv-val` ficam limpos | `#assert`, checagens de offset na sim, comando do `run.bat` e `spirv-val bin/ui.spv` | Verificado em 2026-11-25: `#assert(size_of(UI_Element) == 64)` e `#assert(size_of(Push_Constants) == 16)` compilados; `slangc src/assets/shaders/ui.slang -target spirv -o bin/ui.spv` com os flags padrão do `run.bat` (sem flags extras) e `spirv-val` limpo, dois entry points (`mesh_main` MeshEXT + `frag_main` Fragment) confirmados por `spirv-dis` |
| VS-25-AC-03 | Builds default e Tracy compilam e executam; validation e sync validation não apresentam VUIDs novos de descriptor, offset dinâmico, atlas, passe, sincronização ou teardown | `run.bat`, `run_tracy.bat`, smoke com validation e `--full-teardown` | Parcial em 2026-11-25: `odin build ./src` default e com `-define:TRACY_ENABLE=true -define:TRACY_CALLSTACK=10` compilam; smoke com validation layers por ~10 s (≈500 frames) sem nenhum erro/VUID novo após o início do main loop (2 erros pré-existentes de `SPV_KHR_compute_shader_derivatives` no `voxel.spv`, anteriores à VS-25); teardown completo (`--full-teardown`) e sync validation ainda não executados |
| VS-25-AC-04 | HUD apresenta FPS, CPU ms, GPU ms, carregados, renderizados e `selected_block`; FPS/CPU concordam com a média dos deltas, GPU concorda com `frame_total_us`/1000 no CSV na mesma sessão e contadores concordam com os plots/snapshots | Roteiro com cena estável, TAB, streaming e telemetria; comparar HUD, CSV e plots considerando a defasagem do último timestamp válido | Pendente (validação manual do mantenedor): fontes implementadas sem duplicação de estado (média móvel de 60 `deltaTime`, snapshot de `FrameTotal` sob `results_mutex`, `published_loaded_count` sob `frame_mutex`, `visible_count`, `selected_block`); coerência visual/CSV não conferida em sessão interativa |
| VS-25-AC-05 | Todo frame com elementos executa exatamente um `vkCmdDrawMeshTasksEXT`; frames sem elementos executam zero; `ui_draw_calls`, `ui_elements` e zones CPU/GPU aparecem na captura | Captura Tracy e inspeção dos plots/zones, incluindo HUD ativo e frame sem widgets | Parcial em 2026-11-25: captura `bin/debug/0.1.40/tracy/VS-25_ui_sistema_hud.tracy` (1070 frames) contém as zones CPU `ui_begin`/`ui_hud_build`/`ui_end_translate`/`ui_render_record` e a GPU `ui_pass` (confirmadas via `tracy-csvexport`); um draw por frame garantido por construção (`(count+31)/32` único, `last_draw_count`); frame sem elementos (zero draws) ainda não exercido em captura |
| VS-25-AC-06 | Texto, ícones, alpha, clip, cantos e sobreposição seguem a sim; a imagem do mundo fora da área dos widgets é equivalente com UI ligada/desligada | Screenshots/readback A/B e cena com widgets sobrepostos atravessando fronteira de workgroup; formato sRGB e fallback cobertos quando disponível | Pendente (validação manual do mantenedor): comportamento segue o gabarito da sim (T0.1) e o shader espelha a sim linha a linha; A/B visual de pixels e formato não-SRGB não executados |
| VS-25-AC-07 | F1 alterna cursor; no modo UI a câmera não move e cliques capturados não colocam/removem blocos; fora dele não há hover/captura e gameplay volta a funcionar | Roteiro/replay com F1, MouseMove, cliques dentro/fora do widget e TAB, conferindo logs E1 e estado do cursor | Pendente (validação manual do mantenedor): bloqueios implementados em `mouse_handler`/`key_handler` (`ui_hud_capture_mouse/keyboard` com mode + hover/focus do microui), cursor alternado por F1 com reset da referência de delta; roteiro interativo não executado |
| VS-25-AC-08 | Zero visíveis limpa e desenha; zero elementos preserva ou limpa conforme `load_existing`; overflow é sinalizado e truncado; resize, minimização e frames em voo não causam corrida, acesso inválido ou VUID | Casos dirigidos, stress de overflow, resize repetido, streaming e `--full-teardown` com validation | Parcial em 2026-11-25: caminhos implementados (LOAD/CLEAR, retorno sem passe quando zero elementos + LOAD, truncamento em `push_element` com `overflowed`, validação de `frame_index` no ring, recriação sob `DeviceWaitIdle` quando o formato muda); stress de overflow, resize repetido e minimização não exercidos em sessão |
| VS-25-AC-09 | Existe captura íntegra `bin/debug/<version>/tracy/VS-25_*.tracy` e relatório de custo CPU/GPU contra a baseline anterior, com cenário e limitações registrados | `run_tracy.bat` + `tracy-capture`; comparação por subagente coder K2.8 thinking low; regressões relevantes precisam de explicação antes do fechamento | Parcial em 2026-11-25: captura `bin/debug/0.1.40/tracy/VS-25_ui_sistema_hud.tracy` (8 s, 1070 frames, 45.854 zones) obtida via `tracy-capture` headless; comparação com baseline anterior pendente (não há captura pré-VS-25 equivalente no ambiente) |

## Tarefas da especificação

- [x] Vincular proposta, ADR, dependências e pontos reais de integração.
- [x] Definir escopo, não escopo, interfaces, recursos e orçamento.
- [x] Cobrir sucesso, falhas, concorrência, resize e frames em voo.
- [x] Definir validação para cada critério de aceitação.
- [x] Resolver divergências críticas de fontes de dados e formato do swapchain.
- [x] Submeter à revisão e obter aprovação do mantenedor, incluindo o aceite da ADR-UI1.

## Tarefas de implementação

Ver [[VS-25-ui-sistema-hud-tasks]]. O arquivo detalha as fases, dependências entre etapas e validações, mas não autoriza execução antes da aprovação da spec, do aceite da ADR-UI1 e da conclusão verificada das dependências.

## Questões abertas

- Nenhuma questão crítica de desenho. Compilação do Slang, API do `shared:vma`, ordenação entre workgroups e sincronização são riscos de implementação com validação explícita nos ACs; qualquer falha impede o fechamento até correção, sem trocar silenciosamente a arquitetura.

## Histórico

- 2026-11-25 — Implementação das fases T0.1–T4.1 e T5.1 parcial: sim `tools/sim/ui_sim.py` (33 casos verdes), `src/assets/shaders/ui.slang` (mesh+fragment, `target_srgb` condicional conforme o contrato de push constants — o rascunho anexo à proposta usava padding e conversão incondicional), pacote `src/ui/` (`ui.odin`, `translator.odin`, `backend.odin`), adapter `src/engine/ui_hud.odin`, integração em `src/main.odin` (build/end após `publish_visible`, render após `voxel_render_record`, F1, bloqueio de câmera/edição), `published_loaded_count` publicado pela worker sob `frame_mutex`, helper de snapshot `telemetry_last_frame_total_ms`, zones Tracy CPU/GPU e plots, captura `bin/debug/0.1.40/tracy/VS-25_ui_sistema_hud.tracy`. Builds default/Tracy limpos; smoke com validation layers sem VUIDs novos. AC-01/AC-02 verificados; AC-03/05/08/09 parciais; AC-04/06/07 e comparação de performance (T5.2) pendentes de validação manual do mantenedor.
- 2026-11-25 — Rascunho completo criado em revisão, com TASKS derivadas e ADR-UI1 pendente de aceite. Nenhuma implementação, build ou evidência de validação produzida.
