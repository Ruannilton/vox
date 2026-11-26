---
id: VS-25-TASKS
titulo: Tarefas — sistema de UI GPU-driven e HUD de estatísticas
tipo: tarefas
spec: VS-25
status: em-validacao
ultima_atualizacao: 2026-11-25
---

# VS-25 — Tarefas de implementação

Spec em revisão, bloqueada pelo aceite da ADR-UI1. Nenhuma etapa deve ser iniciada antes da aprovação da spec e da conclusão verificada de VS-00, VS-05, VS-07, VS-16 e VS-20. Executar as fases em ordem e não integrar `ui.slang` antes da simulação Python. O pacote `src/ui/` não importa `engine` nem GLFW; toda instrumentação e integração com o loop fica no adapter da engine.

## Progresso (2026-11-25)

- [x] T0.1 — Simulação de tradução, expansão, clip, ordenação e overflow. (`tools/sim/ui_sim.py`, 33 casos verdes)
- [x] T0.2 — Spike de compilação e validação do shader. (flags padrão do `run.bat` bastam; `spirv-val` limpo, dois entry points)
- [x] T1.1 — API pública, microui e translator.
- [x] T1.2 — SSBO em ring, descriptors e atlas.
- [x] T1.3 — Pipeline e passe de rendering da UI.
- [x] T2.1 — Adapter e integração no ciclo de frame.
- [x] T2.2 — Modo UI, polling e captura de input.
- [x] T3.1 — HUD e snapshots das seis estatísticas.
- [x] T4.1 — Instrumentação Tracy CPU/GPU e plots. (zones confirmadas na captura; plots emitidos sob `TracingIsConnected`)
- [~] T5.1 — Validação integrada dos ACs. (builds/sim/smoke/captura executados; ACs 04/06/07 e casos dirigidos pendentes do mantenedor)
- [ ] T5.2 — Performance, documentação e fechamento da VS-25. (comparação com baseline e commit pendentes do mantenedor)

Nenhuma implementação ou validação foi produzida.

## Fase 0 — Simulação e shader

### T0.1 — Simulação de tradução, expansão, clip, ordenação e overflow

- **Descrição:** criar um gabarito executável do formato e da expansão antes de escrever o shader.
- **Arquivos afetados:** novo `tools/sim/ui_sim.py`.
- **Passos:**
  1. Modelar `UI_Element` com offsets 0/16/32/48/52/56/60 e tamanho 64 B, além dos push constants de 16 B.
  2. Gerar quatro cantos `(0,0)`, `(1,0)`, `(0,1)`, `(1,1)`, UV interpolada e triângulos `(0,1,2)` e `(1,3,2)` por elemento; conferir NDC sem inverter Y.
  3. Simular workgroups de 32 elementos, último grupo parcial, `SetMeshOutputCounts` e ausência de trabalho para `count == 0`.
  4. Cobrir clip com semiplano `x/y >= max` exclusivo, rects sem clip, glifos recortados, atlas NEAREST e cantos SDF.
  5. Verificar que a tradução conserva a ordem z do microui e que o blend de sobreposição segue essa ordem, inclusive na fronteira entre workgroups.
  6. Exercitar exatamente 16384 elementos e o elemento 16385: truncamento determinístico, `overflowed = true` e nenhum acesso fora da fatia.
- **Validação da etapa:** todos os gabaritos passam, offsets/tamanhos conferem e os mesmos casos ficam identificados para a validação integrada. AC-01 e fundação de AC-02/06/08.

### T0.2 — Spike de compilação e validação do shader

- **Descrição:** compilar a referência mínima de mesh/fragment antes de integrar o backend.
- **Arquivos afetados:** novo `src/assets/shaders/ui.slang`; `run.bat`; `run_tracy.bat` somente se for necessário manter flags equivalentes.
- **Passos:**
  1. Declarar `UIElement`, push constants com `target_srgb`, SSBO/atlas no set 0 local, `VertexOut` com índice `nointerpolation` e os entry points `mesh_main`/`frag_main`.
  2. Implementar expansão, clip, atlas R8, SDF, unpack RGBA8 e conversão sRGB→linear condicionada ao formato real.
  3. Compilar inicialmente com o padrão do projeto, `slangc ui.slang -target spirv -o bin/ui.spv`, sem `-entry`; se o compilador exigir `-capability spvMeshShadingEXT` ou `-fvk-use-scalar-layout`, registrar e aplicar os mesmos flags nos dois scripts.
  4. Confirmar que o laço genérico do `run.bat` produz `ui.spv` com os dois entry points e não tenta compilar bibliotecas como executáveis.
  5. Validar o SPIR-V e só então prosseguir para o pipeline Vulkan.
- **Validação da etapa:** T0.1 verde antes da integração; Slang e `spirv-val` limpos; módulo contém mesh e fragment; nenhum flag novo fica restrito a apenas um build. AC-02 e fundação de AC-03.

## Fase 1 — Pacote `ui` e backend Vulkan

### T1.1 — API pública, microui e translator

- **Descrição:** implementar a fronteira desacoplada e a produção CPU dos elementos.
- **Arquivos afetados:** novos `src/ui/ui.odin` e `src/ui/translator.odin`.
- **Passos:**
  1. Declarar `DEFAULT_MAX_ELEMENTS`, `Setup`, `Input`, `Render_Info`, `UI_Element`, `UI` e `#assert(size_of(UI_Element) == 64)` conforme a spec.
  2. Implementar `create`/`destroy`, inicialização heap do `mu.Context`, atlas de texto, `draw_frame` customizado e `corner_radius`.
  3. Implementar `begin` com detecção de bordas de botões/teclas, scroll e posição; manter `text` vazio no MVP e neutralizar transições ao entrar/sair do modo UI.
  4. Implementar `end` e tradução de Jump/Clip/Rect/Text/Icon, preservando ordem, UV, clip e IDs de flags.
  5. Implementar `want_capture_mouse`/`want_capture_keyboard`, limite por `max_elements`, `overflowed` e contador de draws da última gravação.
  6. Manter funções internas privadas e identificadores legíveis; não importar `engine`, GLFW ou wrappers Tracy.
- **Validação da etapa:** build Odin do pacote/consumidor limpo; asserts e casos de tradução concordam com T0.1; overflow e reset de input reproduzem a sim. AC-01/02/07/08.

### T1.2 — SSBO em ring, descriptors e atlas

- **Descrição:** provisionar memória e recursos de GPU com propriedade e alinhamento explícitos.
- **Arquivos afetados:** novo `src/ui/backend.odin` e, se necessário, separação privada de recursos dentro de `src/ui/`.
- **Passos:**
  1. Criar buffer host-visible com `HOST_ACCESS_SEQUENTIAL_WRITE`, `MAPPED` e `requiredFlags = HOST_COHERENT`; conferir a API vigente do `shared:vma`.
  2. Calcular `range = max_elements × 64` e `slot_stride` alinhado a `minStorageBufferOffsetAlignment`; alocar uma fatia por `frames_in_flight` e range descriptor explícito.
  3. Criar set layout/pool/set próprios com binding 0 `STORAGE_BUFFER_DYNAMIC` nos estágios mesh/fragment e binding 1 combined image sampler no fragment.
  4. Criar atlas 128×128 `R8_UNORM`, view e sampler NEAREST; fazer upload único por staging e transições `UNDEFINED → TRANSFER_DST_OPTIMAL → SHADER_READ_ONLY_OPTIMAL`.
  5. Destruir staging/command pool após o upload e todos os recursos na ordem correta em `destroy`, somente com GPU ociosa garantida pelo chamador.
- **Validação da etapa:** writes de descriptor têm range/tipos corretos; offsets das fatias respeitam o limite do device; upload e teardown não geram VUIDs; memória default é 1 MiB por fatia. AC-02/03/08.

### T1.3 — Pipeline e passe de rendering da UI

- **Descrição:** expandir e apresentar todos os elementos com no máximo um draw.
- **Arquivos afetados:** `src/ui/backend.odin`, `src/ui/ui.odin` e `src/assets/shaders/ui.slang`.
- **Passos:**
  1. Criar shader module a partir de `Setup.spirv` e pipeline mesh sem vertex input, input assembly, task ou depth; configurar cull none, uma amostra e blend alpha.
  2. Criar pipeline layout próprio com set 0 da UI e push constants de 16 B no mesh; usar dynamic rendering com `Setup.color_format`.
  3. Em `render`, validar `frame_index`, truncar pela capacidade, copiar somente após a liberação da fatia e calcular offset dinâmico por `slot_stride`.
  4. Para `load_existing = true`, inserir barreira `COLOR_ATTACHMENT_OUTPUT` write→read/write; usar LOAD e preservar o mundo. Para `false`, usar CLEAR com `clear_color` mesmo quando não houver elementos.
  5. Configurar viewport/scissor do framebuffer inteiro, bind, push constants e exatamente `CmdDrawMeshTasksEXT((count+31)/32,1,1)` quando `count > 0`; não criar scissor por widget.
  6. Atualizar `last_draw_count` em todos os caminhos e sinalizar overflow sem aumentar draws.
  7. Recriar pipeline se o formato do swapchain mudar; resize sem mudança de formato altera apenas `Render_Info`.
- **Validação da etapa:** smoke de quad sólido, texto e SDF; zero/um draw conforme contagem; LOAD/CLEAR e barreira sem VUIDs; pixels fora do quad preservados. AC-03/05/06/08.

## Fase 2 — Integração no frame e input

### T2.1 — Adapter e integração no ciclo de frame

- **Descrição:** ligar o pacote à engine sem transferir dependências para `src/ui/`.
- **Arquivos afetados:** novo `src/engine/ui_hud.odin`; `src/main.odin`; `src/engine/engine.odin` apenas se o ponto de resize exigir hook adicional.
- **Passos:**
  1. Criar adapter da engine que carrega `ui.spv`, monta `Setup` com `app.vkDevice`, `app.vkPhysicalDevice`, `app.vmaAllocator`, fila/family gráfica, `app.presentation.format` e `config.frames_in_flight`.
  2. Inicializar depois de device/Tracy estarem prontos e destruir antes dos handles Vulkan, com `DeviceWaitIdle` já garantido no teardown completo.
  3. Construir `Render_Info` com `frame_resource.vkCommandBuffer`, `app.frameIndex`, `swapchain_frame.image_view`, extent atual, `visible_count > 0` e clear color documentado.
  4. Chamar a gravação depois de `voxel_render_record` e antes de `transition_present_barrier`; a cópia deve ocorrer depois de `WaitTimelineSemaphore` e nunca em aquisição recusada.
  5. Garantir `tracing_gpu_record_context` no caminho de frame mesmo quando o voxel não o abrir, sem duplicar o anúncio existente.
  6. Atualizar view/extent após `recreate_swapchain` e tratar eventual mudança de formato sob o guard de device ocioso.
- **Validação da etapa:** HUD aparece após o composite/voxel, `visible_count == 0` ainda limpa/apresenta, resize/minimização não grava alvo obsoleto e teardown é limpo. AC-03/05/08.

### T2.2 — Modo UI, polling e captura de input

- **Descrição:** integrar mouse/teclas por structs sem criar um segundo bus de eventos.
- **Arquivos afetados:** `src/engine/ui_hud.odin`, `src/engine/glfw_callbacks.odin`, `src/main.odin` e `src/engine/events.odin` somente se for necessário consultar estado já mantido.
- **Passos:**
  1. Tratar F1 como ação global no `key_handler`, alternar `CURSOR_NORMAL`/`CURSOR_DISABLED` e reinicializar a referência de delta do cursor para evitar salto de câmera.
  2. Em modo UI, obter posição por `glfw.GetCursorPos`, converter de window coordinates para pixels usando `GetWindowSize` e `GetFramebufferSize`, e preencher botões/teclas por polling.
  3. Acumular scroll por callback GLFW em estado do adapter e consumi-lo uma vez por frame; não publicar esses eventos no bus/replay.
  4. Fora do modo, fornecer mouse fora da tela e botões/scroll/teclas neutros, limpando estados anteriores sem gerar press/release espúrio na reentrada.
  5. No modo UI, impedir `player_on_mouse_move`; bloquear `gameplay_mouse_press` quando `want_capture_mouse` e ações de teclado de gameplay quando `want_capture_keyboard`; F1/ESC continuam globais.
  6. Manter o handler existente de gameplay e o ciclo TAB fora da captura; não implementar SetCharCallback.
- **Validação da etapa:** roteiro F1/hover/clique/TAB mostra câmera e E1 bloqueados somente nas condições previstas, sem salto de cursor ou clique residual na alternância. AC-07.

## Fase 3 — HUD de estatísticas

### T3.1 — HUD e snapshots das seis estatísticas

- **Descrição:** construir uma janela microui simples e sem estado duplicado.
- **Arquivos afetados:** `src/engine/ui_hud.odin`, `src/engine/telemetry.odin`, `src/engine/voxel_engine.odin` e `src/engine/voxel_worker.odin`.
- **Passos:**
  1. Criar média móvel de 60 `app.deltaTime` positivos, sem usar o delta limitado da física; derivar FPS e CPU ms da mesma média e definir apresentação durante o aquecimento.
  2. Adicionar helper de snapshot da telemetria que copie `last_times_us` sob `results_mutex`; converter `FrameTotal` de µs para ms e mostrar `n/d` se `enabled`/`times_available` não permitirem leitura atual.
  3. Adicionar `published_loaded_count` ao domínio protegido por `frame_mutex`; a worker grava `len(active_chunks)` enquanto detém `mirror.mutex` no ponto de publicação, e a main lê somente o snapshot.
  4. Reutilizar o `visible_count` retornado por `voxel_engine_wait_published` para renderizados, com a mesma semântica do plot `visible_chunks`.
  5. Ler `selected_block` no frame e exibir seu ID; não alterar inicialização nem o ciclo TAB existente.
  6. Construir labels FPS, CPU ms, GPU ms, chunks carregados, chunks renderizados e bloco selecionado em uma única janela sempre visível.
- **Validação da etapa:** comparação na mesma sessão mostra GPU = `frame_total_us/1000` dentro da defasagem de coleta, FPS/CPU = média dos deltas, contadores = snapshots/plots e TAB altera o ID exibido; nenhuma leitura concorrente do mapa ocorre. AC-04.

## Fase 4 — Observabilidade

### T4.1 — Instrumentação Tracy CPU/GPU e plots

- **Descrição:** medir os caminhos novos sem criar dependência de Tracy no pacote `ui`.
- **Arquivos afetados:** `src/engine/ui_hud.odin` e wrappers `src/engine/tracing.odin`/`tracing_gpu.odin` apenas se necessário.
- **Passos:**
  1. Adicionar zones CPU `ui_begin`, `ui_hud_build`, `ui_end_translate` e `ui_render_record` no adapter, com escopos que não cruzam threads.
  2. Envolver o passe com GPU zone `ui_pass` no contexto gráfico existente, mantendo a política de omissão sob pressão.
  3. Publicar plots `ui_elements`, `ui_draw_calls` e `ui_overflow` em todos os frames, inclusive zero elementos e overflow.
  4. Verificar que o timestamp VS-05 `FrameTotal` inclui a UI e que a coleta permanece não bloqueante.
- **Validação da etapa:** captura mostra as quatro zones CPU, a zone GPU e os plots; um frame com HUD tem `ui_draw_calls = 1`, e zero elementos tem zero. AC-05 e fundação de AC-09.

## Fechamento

### T5.1 — Validação integrada dos ACs

- **Descrição:** executar cenários reproduzíveis e anexar evidências reais.
- **Arquivos afetados:** VS-25, sims, eventuais replays em `docs/examples/` e saídas em `bin/debug/<version>/`.
- **Passos:**
  1. Rodar sim, builds default/Tracy, Slang, `spirv-val` e smoke com validation/sync validation e `--full-teardown`.
  2. Conferir as seis estatísticas contra CSV, deltas e snapshots; exercitar TAB, streaming e telemetria desligada.
  3. Validar quad/texto/ícone/SDF/clip/ordem, A/B de pixels fora dos widgets e sobreposição na fronteira de workgroup.
  4. Exercitar F1, cursor, câmera, cliques capturados/não capturados e retorno ao gameplay.
  5. Testar `visible_count == 0`, zero elementos com LOAD/CLEAR, 16384/16385 elementos, resize repetido, minimização, frames em voo e mudança de formato quando reproduzível.
  6. Preencher AC-01..08 com comandos, resultados e caminhos; não promover status sem evidência.
- **Validação da etapa:** AC-01..08 possuem evidência reproduzível e nenhum VUID novo; falhas permanecem registradas sem marcar a validação como verificada. AC-01..08.

### T5.2 — Performance, documentação e fechamento

- **Descrição:** medir o custo, comparar com a versão anterior e concluir a especificação.
- **Arquivos afetados:** `bin/debug/<version>/tracy/VS-25_*.tracy`; VS-25, tracking, dependências, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
- **Passos:**
  1. Executar `run_tracy.bat` e capturar via `tracy-capture`, usando cenário equivalente ao baseline e nome `VS-25_ui_sistema_hud.tracy`.
  2. Medir `ui_begin`, `ui_hud_build`, `ui_end_translate`, `ui_render_record`, `ui_pass`, frame CPU/GPU e draws/elementos.
  3. Despachar subagente coder K2.8 thinking low para comparar com a captura anterior e registrar custos, diferenças, equivalência de cenário e limitações no AC-09/histórico.
  4. Investigar qualquer regressão relevante antes do fechamento; não reduzir widgets ou criar draws extras para ocultar custo.
  5. Atualizar documentação integrada, ACs, frontmatter, tracking e grafo conforme os resultados.
  6. Conferir `git diff --check` e os artefatos; ao final da implementação validada, o mantenedor realiza o commit com `VS-25` na mensagem.
- **Validação da etapa:** captura e relatório existem, AC-09 está evidenciado, documentação está sincronizada e o commit final contém somente arquivos pretendidos. AC-09 e fechamento de todos.

## Checklist tasks → critérios de aceitação

| Tasks | ACs cobertos | Verificação de fechamento |
| --- | --- | --- |
| T0.1 | AC-01 | Sim com gabarito de expansão, clip, ordem, SDF e overflow verde |
| T0.2, T1.1, T1.2 | AC-02 | Layout 64/16 B, Slang, entry points e SPIR-V válidos |
| T0.2, T1.2, T1.3, T2.1, T5.1 | AC-03 | Builds e execução default/Tracy sem VUIDs novos |
| T3.1, T5.1 | AC-04 | Seis dados coerentes com delta, CSV e snapshots |
| T1.3, T2.1, T4.1, T5.1 | AC-05 | Um draw com elementos, zero sem elementos, zones/plots presentes |
| T0.1, T1.3, T5.1 | AC-06 | Aparência/ordem/clip corretos e mundo fora dos widgets preservado |
| T1.1, T2.2, T5.1 | AC-07 | F1 e captura bloqueiam câmera/edição sem input residual |
| T0.1, T1.1, T1.2, T1.3, T2.1, T5.1 | AC-08 | Zero, overflow, resize e frames em voo seguros |
| T4.1, T5.2 | AC-09 | Captura VS-25 e comparação K2.8 registradas |
