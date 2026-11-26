---
id: VS-24-TASKS
titulo: Tarefas — path tracing e iluminação global por ray casting software
tipo: tarefas
spec: VS-24
status: em-andamento
ultima_atualizacao: 2026-11-25
---

# VS-24 — Tarefas de implementação

Spec em revisão, bloqueada pelo aceite da ADR-PT1 e pela conclusão verificada da VS-23. Nenhuma etapa deve ser iniciada antes dessas liberações. Executar as fases em ordem e não integrar mudança de shader antes da simulação Python correspondente. Cada etapa deve adaptar os contratos ao código vigente, preservando `common.slang` como fonte única de constantes e layouts.

## Progresso (2026-11-25)

- Fases T0.3, T1.1, T2.1 e T2.2 implementadas em código (sem build/validação ainda): contratos `RayHit`/`RtGlobals` e set 1 em `rt.slang` (bindings 0..6 imagens de tela + 7 UBO RtGlobals); `trace_ray` closest-hit hierárquico com face de entrada; G-buffer MRT (RGBA32F posição+block_id / RGBA16F normal+metallic / RGBA8 albedo+roughness); composite na swapchain (`composite_vertex`/`composite_image` em render.slang), com flag GI (F10) e debug direto/indireto (F11). Simulações Python (T0.1/T0.2) dispensadas pelo mantenedor para estas fases.
- Fases T3.1 e T3.2 implementadas em código (sem build/validação): kernel compute `rt_trace` (8×8, full-screen pela viewport do RtGlobals, céu `block_id == 0` ignorado, PCG stateless por pixel/frame, bounce cosseno com origem deslocada e `ignore_voxel`, `t_max` de `gi_parameters`), transporte de um bounce (miss = gradiente de céu pela direção; hit = sol N·L × albedo triplanar da face + emissão, sem block light), pipeline/dispatch em `voxel_rt.odin` com zone Tracy `rt_trace`.
- Fases T4.1, T4.2 e T4.3 implementadas em código (sem build/validação): `rt_accumulate` (reprojeção pela VP anterior, validação alpha>0 + profundidade relativa 5% pela `previous_camera_position` + block_id/normal, lerp alpha 0.05 de `gi_parameters.x`, saída em histórico oposto), `rt_denoise` atrous SVGF-lite (3 passes, passos 1/2/4, pesos de posição/normal, sem misturar céu/blocos distintos) escrevendo `filtered_output_image` consumida de volta pelo composite; invalidação global de histórico por edição E1 efetivamente aplicada (`edit_collect_feedback`, applied>0), corte de câmera (>16 u entre frames) e resize; ping-pong alternado após a gravação do frame.
- Fase T5.1 implementada em código (sem captura): zones CPU `rt_trace_record`/`rt_accumulate_record`/`rt_denoise_record`/`composite_record` na gravação, zones GPU `rt_trace`/`rt_accumulate`/`rt_denoise`/`composite` já presentes no contexto gráfico VS-16 (invariante do `record_context` por command buffer preservado em todos os caminhos) e plot `gi_history_valid`. T5.2 (validação integrada dos ACs) e T5.3 (captura Tracy, comparação de performance com baseline VS-23, commit) permanecem pendentes do mantenedor — nenhum build/captura foi executado.
- Extensão T3.3 (aprovada pelo mantenedor, com ajuste de opacidade e extensão às sombras) implementada e compilada: interseção raio×triângulos reais para vmesh — helpers `intersect_triangle`/`intersect_voxel_mesh` compartilhados em `lighting.slang`; `trace_ray` (closest-hit) e `trace_occluded` (any-hit, sol + dinâmicas) usam o mesmo desenho (brick com `opaque_word == 0` consulta occupancy word; voxel não-opaco decodifica registry — candidato `VMESH && !FULL_CUBE` com triângulos ou `HEAVY`). Blocos vmesh permanecem NON_SOLID no occupancy; AO e block light seguem `opaque_at_world` (cubo). light.slang, Slang (9 entries), render.slang e `odin build` limpos; validação visual manual pendente.
- [ ] T0.1 — Simulação do DDA closest-hit.
- [ ] T0.2 — Simulação de sampling, reprojeção e acumulação.
- [x] T0.3 — Contratos, formatos e provisionamento do set 1.
- [x] T1.1 — `RayHit` e `trace_ray` sem alterar `trace_occluded`.
- [ ] T1.2 — Paridade integrada da travessia e casos de borda.
- [x] T2.1 — Recursos dependentes de tela e G-buffer MRT.
- [x] T2.2 — Composite deferred e paridade direta com VS-23.
- [x] T3.1 — Kernel `rt_trace` com PCG e um bounce cosseno.
- [x] T3.2 — Céu, sol direto e emissão no closest-hit.
- [x] T3.3 — Interseção de triângulos reais em vmesh (grass/castle); validação visual manual pendente.
- [x] T4.1 — Reprojeção, histórico ping-pong e `rt_accumulate`.
- [x] T4.2 — Denoise atrous SVGF-lite.
- [x] T4.3 — Invalidações, resize e sincronização de frames em voo.
- [x] T5.1 — Instrumentação Tracy dos caminhos novos.
- [ ] T5.2 — Validação integrada dos ACs funcionais e visuais.
- [ ] T5.3 — Performance, documentação e fechamento da VS-24.

Nenhuma implementação ou validação foi produzida.

## Fase 0 — Simulações e fundação

### T0.1 — Simulação do DDA closest-hit

- **Descrição:** criar um gabarito executável da travessia hierárquica antes de alterar `lighting.slang`.
- **Arquivos afetados:** novo `tools/sim/path_trace_sim.py` ou sim separado de travessia, seguindo os nomes do módulo escolhido.
- **Passos:**
  1. Modelar `chunk_grid`, coarse 8³, bricks 4×2×4, `OPAQUE_WORD_BASE`, material planes e paleta com os mesmos índices de `common.slang`.
  2. Implementar uma referência voxel a voxel independente e a travessia otimizada closest-hit.
  3. Comparar hit/miss, voxel, `block_id`, `face_normal` e `t` em pelo menos 1.000 raios determinísticos, mais casos dirigidos axiais, diagonais, negativos e de fronteira.
  4. Cobrir chunk ausente/vazio, coarse/brick vazio, vidro, ar, origem na face, componente de direção quase zero, `ignore_voxel`, `t_max = 64 u` e limite de iterações.
- **Validação da etapa:** todos os resultados concordam com a referência e o erro absoluto de `t` é `≤ 1e-4`; nenhum acesso inválido ou falso hit ocorre. AC-01.

### T0.2 — Simulação de sampling, reprojeção e acumulação

- **Descrição:** validar o estimador e o comportamento temporal antes dos kernels.
- **Arquivos afetados:** novo `tools/sim/path_sampling_sim.py` e, se necessário, utilitários compartilhados apenas entre sims.
- **Passos:**
  1. Implementar PCG(pixel, `frame_index`), construção de base ortonormal e amostragem cosseno com identificadores completos.
  2. Comparar distribuição e integração difusa com gabarito analítico/numérico e definir tolerância estatística reproduzível.
  3. Simular VP anterior, reprojeção, rejeição fora da tela, profundidade relativa, mudança de normal/`block_id`, alpha 0,05 e histórico inválido.
  4. Medir a sequência estacionária usada como referência do limiar RMS `≤ 0,005` entre frames 64 e 128.
  5. Simular o filtro atrous com pesos de profundidade/normal e impedir mistura entre céu e superfície.
- **Validação da etapa:** estimador sem viés dentro da tolerância documentada, PCG reproduzível, resets corretos e métrica temporal atingida no modelo. AC-02 e fundação de AC-04.

### T0.3 — Contratos, formatos e provisionamento do set 1

- **Descrição:** fixar recursos e layouts sem ocupar novos bindings do set 0.
- **Arquivos afetados:** `src/assets/shaders/common.slang` ou novo módulo compartilhado de RT; módulos Odin de descriptors, imagens, pipelines e configuração de render.
- **Passos:**
  1. Declarar `RayHit` e `RtGlobals` com VP anterior, `frame_index`, viewport, alpha e parâmetros de GI; espelhar alinhamento e tamanho no Odin.
  2. Manter `PushConstants` em 92 B e colocar a VP anterior no UBO por frame em voo.
  3. Definir bindings do set 1 para G-buffer 0/1/2, radiância, histórico A/B, saída filtrada e `RtGlobals`.
  4. Planejar formatos RGBA32F, RGBA16F e RGBA8 UNORM, usages de color attachment/sampled/storage e limites suportados pelo device.
  5. Dimensionar duas histórias RGBA16F e demais imagens pela viewport, sem reter slots de chunks ou criar estrutura de aceleração.
- **Validação da etapa:** layouts host/shader têm tamanhos e offsets idênticos; device suporta formatos/usages; descriptors não conflitam com 0..33 do set 0; builds default/Tracy e validation sem VUIDs. Fundação de AC-07/08.

## Fase 1 — Travessia closest-hit

### T1.1 — `RayHit` e `trace_ray`

- **Descrição:** generalizar o DDA da VS-23 sem regressão nas sombras.
- **Arquivos afetados:** `src/assets/shaders/lighting.slang` ou novo `src/assets/shaders/rt.slang` importando `common` e `lighting`; `common.slang` somente para contratos compartilhados.
- **Passos:**
  1. Reutilizar os saltos de chunk, coarse, brick e voxel e conservar epsilons/limite de iterações validados na sim.
  2. No primeiro opaco diferente de `ignore_voxel`, preencher todos os campos de `RayHit`, usando `read_block_identifier_fast` e a face de entrada na ordem de `FACE_NORMALS`.
  3. Retornar miss estruturado em `t_max`, fora do grid ou esgotamento seguro do laço.
  4. Preservar `trace_occluded` como caminho any-hit para `shade_surface`, sem duplicar regras divergentes de opacidade.
- **Validação da etapa:** T0.1 verde antes da integração; Slang e `spirv-val` limpos; sombra e luzes dinâmicas da VS-23 sem mudança visual. AC-01 e AC-08.

### T1.2 — Paridade integrada da travessia

- **Descrição:** comprovar que a GPU reproduz os casos da sim.
- **Arquivos afetados:** caminho de debug/readback de RT e replay em `docs/examples/`, somente se necessário para expor resultados.
- **Passos:**
  1. Executar raios dirigidos e o lote determinístico na GPU, registrando `RayHit` em buffer de debug.
  2. Comparar todos os campos com T0.1, incluindo chunks descarregados e coordenadas negativas.
  3. Testar origem em template parcial e confirmar que `ignore_voxel` evita auto-hit.
- **Validação da etapa:** paridade integral de hit/miss/voxel/bloco/normal e `t ≤ 1e-4`; zero VUIDs e nenhum acesso inválido. AC-01.

## Fase 2 — G-buffer e composite

### T2.1 — Recursos dependentes de tela e G-buffer MRT

- **Descrição:** converter o pass principal para escrever dados de superfície no lugar da cor final.
- **Arquivos afetados:** `src/assets/shaders/render.slang`; criação de attachments, pipelines, render pass/dynamic rendering e descriptors no Odin.
- **Passos:**
  1. Criar os três attachments e layouts do G-buffer, além da radiância e das imagens temporais previstas em T0.3.
  2. Alterar `shade_voxel` para retornar posição/`block_id`, normal/metallic e albedo/roughness após o alpha-test.
  3. Preservar UV, fallback triplanar, `template_colors`, normais por derivadas, depth pre-pass e comparação `LESS_OR_EQUAL`.
  4. Consultar `base_roughness`/`base_metallic` e a textura PBR apenas para preencher dados, sem introduzir BRDF especular.
  5. Marcar céu por profundidade/validade e configurar transições de layout entre escrita gráfica e leitura compute.
- **Validação da etapa:** readback/screenshot dos targets confirma cada canal; alpha-test não deixa dados de fragmentos descartados; mesh/depth inalterados; validation sem VUIDs de MRT/layout. AC-03, AC-07 e AC-08.

### T2.2 — Composite deferred

- **Descrição:** reconstruir a imagem direta da VS-23 e somar a GI filtrada no ponto único de saída.
- **Arquivos afetados:** novo shader de composite ou entry point apropriado; `lighting.slang`; gravação do pass no Odin.
- **Passos:**
  1. Calcular no composite o direto, ambiente/AO, block light e dinâmicas com `shade_surface`, lendo os dados do G-buffer.
  2. Adicionar emissão uma única vez e somar `indirect_radiance * albedo`; preservar o highlight da mira.
  3. Oferecer debug de GI ligada/desligada e visualização isolada de direto/indireto sem alterar os recursos da work queue.
  4. Escrever céu/fundo de forma equivalente à baseline e executar o composite após `rt_denoise`.
- **Validação da etapa:** com GI desligada, screenshots/readbacks são equivalentes à baseline VS-23 dentro de tolerância de formato; texturas, dinâmicas, alpha-test e highlight não regredem. AC-03 e AC-08.

## Fase 3 — Path tracing de um bounce

### T3.1 — Kernel `rt_trace`

- **Descrição:** gerar uma amostra indireta por pixel de superfície em resolução cheia.
- **Arquivos afetados:** novo `src/assets/shaders/rt.slang` ou módulo escolhido em T1.1; pipeline e dispatch compute no Odin.
- **Passos:**
  1. Criar dispatch full-screen e ignorar céu/pixels inválidos.
  2. Gerar jitter temporal com PCG(pixel, `frame_index`), montar hemisfério da normal e amostrar direção cosseno.
  3. Deslocar a origem pela normal, definir `ignore_voxel`, chamar `trace_ray` com `t_max = 64 u` e gravar radiância indireta.
  4. Não aplicar fator de cosseno/PDF adicional ao estimador já amostrado por cosseno.
- **Validação da etapa:** T0.1/T0.2 verdes antes do shader; sequência PCG e direções conferem com a sim; um pixel executa no máximo um closest-hit de bounce; Slang/`spirv-val` limpos. AC-01/02/08.

### T3.2 — Céu, sol direto e emissão no hit

- **Descrição:** completar o transporte difuso de um bounce.
- **Arquivos afetados:** módulo RT, `lighting.slang` e helpers de albedo necessários.
- **Passos:**
  1. Em miss, avaliar o gradiente de céu pela direção do raio com `sky_horizon`/`sky_zenith`.
  2. Em hit, deslocar o ponto pela `face_normal`, calcular `N·L` e visibilidade do sol via `trace_occluded`.
  3. Amostrar o albedo da face atingida de forma coerente com `albedo_faces` e o fallback de mundo.
  4. Multiplicar o sol pelo albedo do hit e somar `emission_color`, sem reintroduzir block light propagada no transporte.
  5. Tratar vidro/não-sólidos conforme a opacidade existente e ausentes como abertos.
- **Validação da etapa:** cena controlada apresenta bounce de céu/sol e emissivo; miss além de 64 u usa céu; não há dupla contagem de emissão ou block light. AC-03.

### T3.3 — Interseção de triângulos reais em vmesh (extensão aprovada pelo mantenedor, com ajuste de opacidade)

- **Descrição:** o raio secundário intersecta a geometria real de voxels com malha customizada (grass/planta leve, castle pesado) em vez do cubo unitário; voxels sem triângulo atingido deixam o raio continuar o DDA. Blocos vmesh permanecem `NON_SOLID` no occupancy (culling de faces do vizinho e VS-23 inalterados) — a opacidade para o RT é derivada do registry, não do bit de opacidade.
- **Arquivos afetados:** `src/assets/shaders/rt.slang` (`rt_intersect_triangle`, `rt_intersect_voxel_mesh`, laço de `trace_ray`); `src/engine/voxel_gpu.odin` (flag `FULL_CUBE` no template cubo built-in); spec e docs.
- **Passos:**
  1. Candidato a interseção real: voxel cujo template é `VMESH && !FULL_CUBE` com triângulos, ou `HEAVY` (meshlets LOD 0 via `heavy_templates`/`template_meshlets`), independentemente do bit opaco do occupancy.
  2. Transformar os vértices para o mundo como o caminho primário (`voxel_min + rotate_vertex_yaw(v, def.rotation)`) e aplicar Möller–Trumbore sem backface culling, mantendo o menor `t < t_max` e a normal plana do triângulo orientada contra o raio.
  3. Skip hierárquico: coarse bits já são occupancy-based (nível 8³ inalterado); no nível brick, `opaque_word == 0` consulta a occupancy word do brick — 0 mantém a poda rápida de AR puro, não-0 desce ao voxel. `block_id` só é decodificado em voxels não-opacos não-ar; vidro/folhagem não-vmesh permanecem totalmente abertos; `ignore_voxel`, `t_max = 64 u` e limite de iterações preservados.
  4. Albedo do hit por `albedo_faces` no eixo dominante da normal do triângulo (fallback triplanar dos cubos inalterado).
- **Validação da etapa:** Slang dos 9 entries, light.slang, render.slang e build Odin limpos; bounce atravessa vãos de grass e atinge interior/solo atrás; castle pesado (LOD 0) oclui e sombreia coerentemente; vmesh projeta sombra direta (sol + dinâmicas) por triângulos; AO e block light permanecem cubo/opacidade (sem oclusão de vmesh). **Validação visual manual pendente do mantenedor** (sem sim Python — dispensadas).

## Fase 4 — Acumulação temporal e denoise

### T4.1 — Reprojeção, histórico ping-pong e `rt_accumulate`

- **Descrição:** reduzir ruído sem arrastar amostras inválidas.
- **Arquivos afetados:** módulo RT ou novo shader temporal; `RtGlobals`, imagens e dispatch no Odin.
- **Passos:**
  1. Reprojetar a posição mundo com a VP anterior e rejeitar coordenadas fora da viewport.
  2. Validar profundidade relativa, `block_id` e normal contra a superfície histórica, com tolerâncias da sim.
  3. Ler histórico anterior e escrever o atual em RGBA16F distinto, usando alpha 0,05 somente quando válido.
  4. Atualizar VP anterior e `frame_index` uma vez por frame e alternar o ping-pong no ponto correto.
- **Validação da etapa:** casos de T0.2 coincidem com readback; disocclusion usa somente a amostra atual; nenhuma imagem é lida e escrita no mesmo dispatch; zero VUIDs de sincronização. AC-02/04/07/08.

### T4.2 — Denoise atrous SVGF-lite

- **Descrição:** filtrar a radiância acumulada preservando arestas geométricas.
- **Arquivos afetados:** módulo RT/denoise e passes compute no Odin.
- **Passos:**
  1. Implementar passes atrous com espaçamento crescente e pesos de profundidade/posição e normal.
  2. Impedir mistura de céu, superfícies descontínuas e texels fora da imagem.
  3. Encadear `rt_trace` → `rt_accumulate` → `rt_denoise` com barreiras e layouts explícitos.
- **Validação da etapa:** arestas permanecem nítidas, ruído estacionário diminui e o RMS entre frames 64 e 128 atende `≤ 0,005`; sim T0.2 verde antes do shader. AC-04 e AC-08.

### T4.3 — Invalidações, resize e sincronização

- **Descrição:** garantir que mudanças de mundo, câmera e viewport não reutilizem estado obsoleto.
- **Arquivos afetados:** fluxo E1, streaming/publicação, câmera, swapchain e render no Odin.
- **Passos:**
  1. Invalidar histórico local em disocclusion e global após edição E1 efetivamente aplicada, alteração do grid, teleporte/corte de câmera e resize.
  2. Ordenar `apply_voxel_edits`/pack/publicação → barreira → G-buffer/`rt_trace`, incluindo acesso a occupancy, material planes, headers e grid.
  3. Não invalidar por edição rejeitada/no-op sem mudança de mundo.
  4. Recriar imagens após os guards de timeline e destruir recursos antigos somente quando nenhum frame em voo os referenciar.
  5. Testar ausência/recentralização, direção axial e wrap de `frame_index`.
- **Validação da etapa:** replay de E1 mostra trace pós-edição no frame seguinte e zero histórico anterior; resize/streaming/teleporte e `--full-teardown` ficam sem VUIDs ou acesso a recursos inválidos. AC-06/07/08.

## Fechamento

### T5.1 — Instrumentação Tracy

- **Descrição:** instrumentar os caminhos novos sem alterar o comportamento do pipeline.
- **Arquivos afetados:** módulos Odin de render/dispatch e wrappers `src/engine/tracing.odin`/`tracing_gpu.odin` apenas se necessário.
- **Passos:**
  1. Adicionar zones CPU na preparação de recursos e nos pontos de dispatch de trace, acumulação, denoise e composite.
  2. Adicionar GPU zones `rt_trace`, `rt_accumulate`, `rt_denoise` e composite na fila que executa cada passe.
  3. Registrar viewport, resolução, quantidade de pixels ativos e invalidações com plots/contadores quando suportado.
  4. Garantir `tracing_gpu_record_context` e resets em todos os caminhos, inclusive frames sem E1/relight, preservando a correção da VS-23.
- **Validação da etapa:** captura íntegra mostra todas as zones separadamente e as threads GPU continuam presentes em frames estacionários; pressão de query pool degrada por omissão. AC-05/09.

### T5.2 — Validação integrada dos ACs

- **Descrição:** executar cenários reproduzíveis e anexar evidências.
- **Arquivos afetados:** VS-24, sims, replays em `docs/examples/` e saídas em `bin/debug/<version>/`.
- **Passos:**
  1. Rodar builds default/Tracy, Slang, `spirv-val` e smoke com validation e `--full-teardown`.
  2. Executar paridade DDA, cena de teto/caverna, emissivo, GI ligada/desligada e comparação direta com VS-23.
  3. Medir convergência de 128 frames, disocclusion e movimento de câmera.
  4. Executar E1 com remoção/adição/obstrução, resize, descarregamento, recentalização e teleporte.
  5. Preencher AC-01..04 e AC-06..09 com comandos, resultados e caminhos; não marcar evidência sem reprodução.
- **Validação da etapa:** todos os ACs funcionais/visuais têm evidência reproduzível e nenhum VUID novo; falhas são registradas sem promover status. AC-01..04 e AC-06..09.

### T5.3 — Performance, documentação e fechamento

- **Descrição:** medir o custo, comparar com a baseline e concluir a especificação.
- **Arquivos afetados:** `bin/debug/<version>/tracy/VS-24_*.tracy`; VS-24, tracking, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
- **Passos:**
  1. Executar `run_tracy.bat` e `tracy-capture` em 1920×1080 na RTX 3050 Laptop de referência, na cena parada definida.
  2. Medir a soma das médias de `rt_trace`, `rt_accumulate` e `rt_denoise` e comparar frame/passes com `VS-23_baseline.tracy`.
  3. Despachar subagente coder K2.8 thinking low para a comparação e registrar cenário, resultado e limitações no AC-05/histórico.
  4. Se o orçamento de 2,5 ms falhar, submeter ao mantenedor a alternativa de meia resolução bilateral; criar sim e repetir ACs visuais/temporais antes de integrá-la.
  5. Atualizar documentação integrada, ACs, frontmatter, tracking e dependências conforme os resultados.
  6. Commitar com o nome da especificação na mensagem.
- **Validação da etapa:** AC-05 atendido ou falha explicitamente registrada; captura e relatório presentes; `git diff --check` limpo; commit contém somente artefatos pretendidos. AC-05 e fechamento de todos.

## Checklist tasks → critérios de aceitação

| Tasks | ACs cobertos | Verificação de fechamento |
| --- | --- | --- |
| T0.1, T1.1, T1.2 | AC-01 | Paridade DDA/GPU com referência e tolerância de `t` |
| T0.2, T3.1, T4.1 | AC-02 | PCG, cosseno, reprojeção e blend conferem com gabarito |
| T2.1, T2.2, T3.2 | AC-03 | GI visível e composite direto equivalente à VS-23 |
| T0.2, T4.1, T4.2 | AC-04 | Convergência em 64 frames e RMS `≤ 0,005` entre 64–128 |
| T5.1, T5.3 | AC-05 | Soma dos passes `≤ 2,5 ms` em 1080p na GPU de referência |
| T4.3, T5.2 | AC-06 | Barreira E1 e invalidação eliminam GI pré-edição |
| T0.3, T4.1, T4.3, T5.2 | AC-07 | Resize, streaming e frames em voo sem recursos obsoletos |
| T0.3, T1.1, T2.1, T2.2, T3.1, T4.1, T4.2, T4.3, T5.2 | AC-08 | Builds, SPIR-V e Vulkan validation limpos |
| T5.1, T5.2 | AC-09 | Zones e contadores presentes na captura Tracy |
