---
id: VS-24
titulo: Path tracing e iluminação global por ray casting software
tipo: especificacao
status_spec: aprovada
status_implementacao: concluida
status_validacao: em-validacao
depende_de: [VS-23]
bloqueada_por: [ADR-PT1]
requisitos: []
ultima_atualizacao: 2026-11-29
---

# VS-24 — Path tracing e iluminação global por ray casting software

## Objetivo

Adicionar iluminação global difusa de um rebatimento ao renderer híbrido da VS-23, usando path tracing software em compute sobre a hierarquia de ocupação já existente. A fatia deve produzir luz indireta do céu, do sol e de blocos emissivos, com uma amostra por pixel e jitter temporal, reprojeção, acumulação e denoise, sem criar uma representação geométrica ou estrutura de aceleração paralela do mundo. O G-buffer deferred passa a separar a geração dos dados de superfície do composite da iluminação direta e indireta.

## Rastreabilidade

- Decisão principal: [[ADR-PT1-path-tracing-dda-compute|ADR-PT1]], pendente de aceite pelo mantenedor.
- Fundação de iluminação e travessia: [[VS-23-iluminacao-gpu-raycast|VS-23]] e [[ADR-L1-iluminacao-gpu-raycast|ADR-L1]], cuja Fase 4 antecipa G-buffer, temporal e path tracing.
- Ciclo de vida de slots: [[ADR-B1-ciclo-vida-slots|ADR-B1]]; edição no mesmo frame: [[ADR-E1-edicao-bufferizada|ADR-E1]].
- Materiais e evolução futura: [[ADR-B7-pbr|ADR-B7]] e `docs/arquitetura.md`, seção 6.
- Observabilidade: `docs/arquitetura.md`, seção 11, e [[VS-16-instrumentacao-detalhada|VS-16]].
- Contratos de dados: `src/assets/shaders/common.slang`, incluindo `ChunkHeader`, `LightGlobals`, `OPAQUE_WORD_BASE`, `FACE_NORMALS`, `brick_index_from_coordinate`, `chunk_grid` no binding 26 e `light_globals` no binding 25.
- Travessia e shading atuais: `src/assets/shaders/lighting.slang`, especialmente `trace_occluded` e `shade_surface`; visibilidade primária atual em `src/assets/shaders/render.slang`.
- Requisitos: nenhum ID adicional vinculado; os critérios abaixo operacionalizam a ADR-PT1.

## Escopo

- **Fase 0 — simulação e contratos:** simular o DDA closest-hit, a amostragem cosseno, o jitter PCG, a reprojeção e a acumulação antes de integrar shaders; fixar formatos, limites e layouts compartilhados.
- **Fase 1 — travessia closest-hit:** generalizar a travessia hierárquica da VS-23 para `trace_ray`, preservando `trace_occluded` para sombras e retornando voxel, normal de face, distância, identificador do bloco e flag de hit.
- **Fase 2 — deferred:** substituir a cor final do fragment por três render targets de G-buffer e adicionar composite com a iluminação direta/ambiental existente mais a indireta multiplicada pelo albedo.
- **Fase 3 — path tracing:** executar `rt_trace` em resolução cheia, um spp e um bounce difuso por pixel não-céu, com hash PCG por pixel e `frame_index`, amostragem cosseno e alcance secundário inicial de 64 unidades.
- **Fase 4 — temporal e denoise:** reprojetar pela VP anterior, acumular em histórico RGBA16F com blend exponencial e aplicar atrous wavelet SVGF-lite antes do composite.
- Recriar recursos dependentes da tela, invalidar histórico em disocclusion e mudanças de mundo, instrumentar CPU/GPU com Tracy, validar edições E1 e comparar performance com a baseline da VS-23.

## Não escopo

- ReSTIR GI, RIS ou reservatórios de luz; ReSTIR é evolução possível sobre a Opção 3, sem alterar a interface `RayHit`.
- Hardware ray tracing, BLAS de triângulos ou AABBs e intersection shaders nesta fatia.
- Múltiplos bounces, path throughput geral, NEE, Russian roulette, sombras macias, reflexos, Fresnel/Schlick, Beer-Lambert, refração ou translucidez colorida.
- PBR completo (B7): roughness e metallic entram no G-buffer para viabilizar reflexões futuras, mas o composite mantém o modelo de shading da VS-23.
- Fallback distante por clipmap, heightmap, SVDAG ou LOD; ausência no `chunk_grid` permanece espaço aberto.
- Upsample bilateral e renderização em meia resolução como entrega obrigatória; são alternativas de otimização somente se a medição da resolução cheia não atingir o orçamento.
- Mudanças no mirror CPU C2, no journal E1, no mesh builder ou nos limites de 256 vértices/192 triângulos.

## Dependências

- VS-23 concluída e verificada: fornece `chunk_grid`, opacidade, `LightGlobals`, block light, `trace_occluded`, `shade_surface`, depth pre-pass e baseline de performance.
- ADR-PT1 aceita pelo mantenedor antes da aprovação desta spec; nenhuma implementação pode começar enquanto a spec ou a dependência estiver pendente.
- Toda mudança de shader deve ser precedida pela simulação Python correspondente em `tools/sim/`, com os mesmos casos de borda usados na validação integrada.

## Interfaces e recursos

| Contrato | Conteúdo | Invariante / orçamento |
| --- | --- | --- |
| `RayHit` | `voxel`, `face_normal`, `t`, `block_id`, `hit` | Closest-hit no primeiro voxel opaco; miss em `t_max`; identificador decodificado pela paleta do slot atingido |
| `trace_ray` | DDA chunk 32³ → coarse 8³ → brick 4×2×4 → voxel | Reutiliza `OPAQUE_WORD_BASE`, `chunk_slot_at` e helpers de `common.slang`; ausente/vazio é aberto; origem e `ignore_voxel` evitam auto-hit |
| `trace_occluded` | Consulta any-hit booleana da VS-23 | Interface e comportamento preservados para sol e luzes dinâmicas |
| G-buffer 0 | Posição mundo em RGB + `block_id` em A | RGBA32F; céu identificado por profundidade/validade, sem lançar bounce |
| G-buffer 1 | Normal mundo em RGB + metallic em A | RGBA16F; normal normalizada; metallic carrega `base_metallic`/textura quando disponível |
| G-buffer 2 | Albedo em RGB + roughness em A | RGBA8 UNORM; alpha-test já resolvido; roughness carrega `base_roughness`/textura quando disponível |
| `rt_trace` | Compute full-screen, 1 spp, 1 bounce difuso | PCG(pixel, `frame_index`), amostragem cosseno, `t_max = 64 u`; nenhum raio para céu |
| Radiância indireta | Miss → céu; hit → sol direto no ponto + emissão | Usa `trace_occluded` no hit; albedo do bloco atingido participa do transporte difuso |
| Histórico | Duas imagens RGBA16F em ping-pong | Leitura e escrita nunca usam a mesma imagem no mesmo dispatch; alpha 0,05 quando válido |
| `rt_accumulate` | Reprojeção por posição mundo e VP anterior | Rejeita histórico fora da tela, disocclusion por profundidade e divergência de superfície |
| `rt_denoise` | Atrous wavelet SVGF-lite | Usa posição/profundidade e normal como arestas; não mistura céu e superfície |
| Composite | Direto/ambiente/block light/dinâmicas da VS-23 + indireto × albedo + emissão | Substitui o `SV_Target` de cor do fragment; highlight da mira preservado |
| Descriptor set 1 | G-buffer, radiância, histórico ping-pong, saída e `RtGlobals` | Bindings próprios a partir de 0; nenhum binding novo no set 0, já ocupado em 0..33 |
| `RtGlobals` | VP anterior, `frame_index`, dimensões, alpha e parâmetros de GI | UBO por frame em voo; push constants permanecem em 92 B, pois +64 B excederia 128 B |
| Tracy | CPU nos dispatches e GPU `rt_trace`, `rt_accumulate`, `rt_denoise` e composite | Capturas em `bin/debug/<version>/tracy/VS-24_*.tracy` |

A declaração de referência, ajustada aos nomes do projeto, é:

```slang
struct RayHit {
    int3 voxel;
    float3 face_normal;
    float t;
    uint block_id;
    bool hit;
};
```

### Transporte de um bounce

- Para cada pixel de superfície, deslocar a origem ao longo da normal e escolher uma direção cosseno no hemisfério da normal. O estimador difuso usa o albedo do pixel no composite e não adiciona um segundo fator de cosseno ou divisão por PDF após a amostragem cosseno.
- Em miss, amostrar o gradiente `sky_horizon`/`sky_zenith` de `LightGlobals` pela direção do raio, não pela normal da superfície primária.
- Em hit, obter `block_id` por `read_block_identifier_fast`, reconstruir a normal pela face DDA cruzada e calcular no ponto atingido o sol direto com `N·L` e `trace_occluded`, mais `emission_color`. O albedo do hit modula somente a parcela de sol; a emissão é aditiva. O block light propagado da VS-23 não entra novamente no transporte desta fatia, evitando dupla contagem com o termo direto do composite.
- A opacidade para o path tracing é derivada do registry (`BlockDefinition.flags`/`MeshTemplate.flags`), não do bit de opacidade do occupancy: voxels cujo template é `VMESH && !FULL_CUBE` com triângulos (grass/planta, castle) ou `HEAVY` (meshlets LOD 0) são intersectados pelos triângulos reais transformados como no caminho primário (Möller–Trumbore), mesmo permanecendo `NON_SOLID` no occupancy — o bit de opacidade (`OPAQUE_WORD_BASE`) não muda, e o **mesmo desenho foi estendido ao `trace_occluded` da VS-23**, que agora projeta sombra (sol e luzes dinâmicas) por interseção de triângulos nesses voxels; AO (`voxel_ao`) e block light (seed/propagação via `opaque_at_world`) permanecem baseados em cubo/opacidade nesta fatia. O DDA só desce ao nível voxel em bricks com occupancy não vazio; voxel sem triângulo atingido (vãos de grass) é atravessado; templates `FULL_CUBE` mantêm o caminho rápido de face DDA. A normal do hit é a normal plana do triângulo orientada contra o raio; o albedo segue `albedo_faces` pelo eixo dominante da normal.
- O caminho é stateless: nenhuma BLAS, cache de geometria ou view materializada adicional do mundo é criada.

### Temporal, resolução e ciclo de vida

- O histórico rejeitado recebe a amostra corrente; o histórico válido usa `history = lerp(current, history, 0.95)`, equivalente a alpha 0,05 para a nova amostra. O alvo de convergência estacionária é de 64 frames.
- Reprojeção fora da viewport, diferença de profundidade além da tolerância relativa definida na sim ou mudança de `block_id`/normal causa reset local. Edição E1 aplicada, alteração do `chunk_grid`, teleporte/corte de câmera ou resize invalida o histórico inteiro, pois reprojeção de superfície não detecta iluminação indireta obsoleta fora da tela.
- Resize recria G-buffer, radiância, histórico e saída somente após garantir que frames em voo não os utilizam; descarregamento e recriação seguem os mesmos guards de timeline do renderer.
- O modo padrão é resolução cheia. Se o AC de performance falhar, a alternativa permitida é meia resolução com upsample bilateral guiado por profundidade/normal, precedida por sim e revalidação visual e temporal, sem reduzir silenciosamente o critério.

### Ordem e sincronização do frame

1. Gerar/pacotar chunks e aplicar `apply_voxel_edits`; concluir a publicação prevista do `chunk_grid`.
2. Executar o relight da VS-23 quando houver jobs.
3. Aplicar barreira das escritas de occupancy, paleta, headers e grid para leituras de compute/fragment dos consumidores do frame.
4. Construir/finalizar a work queue, executar depth pre-pass e preencher o G-buffer por MRT.
5. Executar `rt_trace`, `rt_accumulate` e `rt_denoise`, com barreiras entre cada produtor e consumidor de imagem e entre os dois buffers de histórico.
6. Executar o composite na swapchain, lendo o G-buffer e a radiância indireta filtrada.
7. Ao fim do frame, conservar a VP como VP anterior e alternar o histórico somente após a gravação completa dos comandos.

Um raio nunca mistura escritas E1 posteriores à barreira com o estado anterior dentro do mesmo dispatch. Edições pendentes para um flush futuro continuam aparecendo apenas no frame em que forem aplicadas, conforme E1.

## Cenários

### Cenário de sucesso — luz indireta

- **Dado** uma caverna ou sala com teto, abertura para o céu/sol e paredes de albedo conhecido, carregada no `chunk_grid`.
- **Quando** `rt_trace`, acumulação, denoise e composite executam por pelo menos 64 frames com câmera parada.
- **Então** superfícies que a VS-23 deixava apenas com ambiente local apresentam luz indireta coerente com a abertura e as cores vizinhas, sem acesso fora do grid e com ruído progressivamente reduzido.

### Cenário de sucesso — emissivo e edição

- **Dado** uma superfície próxima a um bloco emissivo e flush E1 imediato.
- **Quando** o emissivo é removido ou obstruído.
- **Então** `apply_voxel_edits` precede o trace, o histórico antigo é invalidado e a amostra do frame seguinte já não consulta o voxel removido; a GI converge para o novo estado sem fonte fantasma.

### Cenário de sucesso — câmera e resize

- **Dado** histórico convergido e movimento de câmera seguido de resize da janela.
- **Quando** os pixels são reprojetados e os recursos são recriados.
- **Então** pixels válidos conservam histórico, bordas recém-expostas e disocclusions reiniciam, e o resize não reutiliza imagens com dimensões antigas nem recursos ainda em voo.

### Falhas e concorrência

- Chunk fora do grid, sentinela `NEIGHBOR_SLOT_INVALID`, chunk vazio ou coarse/brick vazio: salto como espaço aberto; nenhum índice inválido. Atingir `t_max = 64 u` conta como miss de céu, tornando explícita a aproximação mesmo quando o raio de visão for maior.
- Slot em construção ou reciclado: nunca é publicado no grid; nenhuma estrutura adicional retém slot além do ciclo B1.
- Edição E1 no mesmo frame: somente o estado posterior a `apply_voxel_edits` e à barreira é visível ao `rt_trace`; histórico anterior é descartado. Edição rejeitada por chunk `CHUNK_FLAG_PALETTE_OVERFLOW` não invalida o mundo como se tivesse sido aplicada.
- Direção axial com componente próximo de zero, coordenadas negativas, origem sobre face e `ignore_voxel`: seguem os mesmos epsilon e regras validados pela VS-23; closest-hit adicionalmente registra a face cruzada sem NaN ou auto-interseção.
- Frame index em wraparound: a sequência PCG continua determinística para `(pixel, frame_index)` e não reutiliza endereço de histórico indevidamente após resize.
- Histórico inválido, céu, texel fora da tela ou divergência de profundidade: usa apenas a amostra atual; o denoiser não interpola através dessas descontinuidades.
- Warp divergence e cenas com muitos hits próximos podem exceder o orçamento; o fallback é meia resolução validada, não alteração do DDA ou leitura de dados não publicados.
- Pressão nos query pools do Tracy segue a política de omissão da VS-16 e nunca altera sincronização ou visibilidade dos passes.

## Critérios de aceitação

| ID | Critério verificável | Validação planejada | Evidência |
| --- | --- | --- | --- |
| VS-24-AC-01 | O DDA closest-hit concorda com referência voxel a voxel em hit/miss, voxel, `block_id`, normal e `t`, com erro absoluto de `t ≤ 1e-4`; cobre eixos, diagonais, negativos, ausentes, vidro, `ignore_voxel` e `t_max` | Sim Python em `tools/sim/` antes do shader, com pelo menos 1.000 raios determinísticos e casos dirigidos; mesmos casos no teste integrado | Pendente |
| VS-24-AC-02 | A amostragem cosseno tem distribuição e estimador sem viés dentro da tolerância estatística da sim; PCG é reproduzível por pixel/frame; reprojeção, alpha 0,05 e resets produzem os valores de referência | Sim Python com gabarito analítico/numérico, testes de disocclusion, histórico e resize | Pendente |
| VS-24-AC-03 | Teto/caverna apresenta GI difusa e emissiva visível e coerente; com GI desligada, direto, texturas, alpha-test, dinâmicas e highlight preservam a baseline VS-23 | Roteiro/replay de cena controlada e screenshots comparativos VS-23 × VS-24, incluindo composite direto isolado | Pendente |
| VS-24-AC-04 | Com câmera e mundo parados, a imagem converge em até 64 frames; entre os frames 64 e 128, a variação temporal RMS da região de GI fica `≤ 0,005` em radiância linear normalizada; disocclusion reinicia localmente | Replay estacionário, readback/frames numerados e cálculo da métrica em região fixa | Pendente |
| VS-24-AC-05 | Em 1920×1080 na GPU de referência RTX 3050 Laptop, a soma das médias de `rt_trace`, `rt_accumulate` e `rt_denoise` é `≤ 2,5 ms` na cena parada de referência, sem custos de geração no intervalo | `run_tracy.bat` + `tracy-capture`, captura `VS-24_*.tracy` e comparação por subagente coder K2.8 thinking low com `VS-23_baseline.tracy` | Pendente |
| VS-24-AC-06 | Após remoção/adição/obstrução com flush E1 no frame, o trace seguinte lê o estado pós-edição e nenhuma amostra histórica pré-edição é reutilizada; a GI do novo estado não deixa fonte ou oclusão fantasma | Replay com flush imediato, inspeção de frame seguinte, invalidação e comparação após reconvergência | Pendente |
| VS-24-AC-07 | Resize, descarregamento/recentalização e frames em voo não leem imagens/slots inválidos; ausente permanece aberto e o histórico é invalidado nas mudanças globais | Roteiro de resize/streaming/teleporte com validation layers e `--full-teardown` | Pendente |
| VS-24-AC-08 | Builds default e Tracy, Slang e `spirv-val` ficam limpos; nenhum VUID novo de descritor, layout, MRT, sincronização ou imagem aparece | `run.bat`, compilação/validação SPIR-V, smoke e replay com validation layers ativas | Pendente |
| VS-24-AC-09 | Zones CPU/GPU identificam `rt_trace`, `rt_accumulate`, `rt_denoise`, composite e dispatches, com custos separáveis e sem regressão na coleta Tracy | Inspeção da captura `bin/debug/<version>/tracy/VS-24_*.tracy` e das threads de fila gráfica/compute | Pendente |

## Tarefas da especificação

- [x] Vincular ADR, dependências, arquitetura e contratos de shader.
- [x] Definir escopo, não escopo, recursos e ordem do frame.
- [x] Cobrir sucesso, falhas, concorrência, E1 e ciclo de vida.
- [x] Definir validação para cada critério de aceitação.
- [x] Resolver questões críticas abertas.
- [ ] Submeter à revisão e obter aprovação do mantenedor, incluindo o aceite da ADR-PT1.

## Tarefas de implementação

Ver [[VS-24-path-tracing-gi-tasks]]. O arquivo detalha as fases, dependências entre etapas e validações, mas não autoriza execução antes da aprovação da spec, do aceite da ADR-PT1 e da conclusão verificada da VS-23.

## Questões abertas

- Nenhuma questão crítica. A proposta fixa resolução cheia, um bounce, alpha 0,05 e alcance secundário de 64 u; meia resolução bilateral somente será proposta se o AC-05 falhar, com nova evidência visual e temporal.
- O hardware RT com BLAS de AABBs por brick permanece caminho futuro possível, pois `RayHit` isola a travessia do transporte; sua avaliação não bloqueia esta fatia.

## Histórico

- 2026-11-25 — Spec completa criada em revisão, com TASKS derivadas e ADR-PT1 pendente de aceite. Nenhuma implementação ou evidência de validação produzida.
- 2026-11-25 — Fases T0.3–T5.1 implementadas em código (ver [[VS-24-path-tracing-gi-tasks]]): contratos e set 1 (`RayHit`, `RtGlobals`), `trace_ray`, G-buffer MRT, composite deferred, `rt_trace`, `rt_accumulate`, `rt_denoise`, invalidações (E1 aplicada, corte de câmera, resize) e instrumentação Tracy (zones CPU/GPU + plot). Simulações Python (T0.1/T0.2) dispensadas pelo mantenedor. **Builds, `spirv-val`, ACs funcionais/visuais, captura Tracy e comparação de performance (T5.2/T5.3) permanecem pendentes de validação manual do mantenedor, assim como o aceite da ADR-PT1; nada foi commitado.**
- 2026-11-25 — **Extensão aprovada pelo mantenedor (T3.3):** o raio secundário intersecta os triângulos reais de templates não cúbicos (leves por `template_triangles`, pesados pelos meshlets LOD 0 de `heavy_templates`/`template_meshlets`), com a mesma transformação do caminho primário (`rotate_vertex_yaw` por `def.rotation` + offset do voxel); `FULL_CUBE` mantém o caminho rápido e voxels sem interseção de triângulo (grass) deixam o raio continuar. Slang (9 entries) e build Odin limpos; validação visual/manual pendente.
- 2026-11-25 — **Ajuste aprovado pelo mantenedor (T3.3):** blocos vmesh `NON_SOLID` (grass/planta, castle) permanecem sem bit de opacidade no occupancy — a VS-23 (trace_occluded/AO, block light, culling de faces do vizinho) continua sem oclusão de vmesh e o terreno não ganha buracos; a opacidade para o RT passa a ser derivada do registry em `trace_ray` (candidato = `VMESH && !FULL_CUBE` com triângulos, ou `HEAVY`), com decodificação de `block_id` apenas para voxels não-opacos não-ar. Skip hierárquico: coarse bits já são occupancy-based (nível 8³ inalterado); no nível brick, `opaque_word == 0` consulta a occupancy word do brick — 0 mantém a poda rápida de AR puro, não-0 desce ao voxel. Slang (9 entries), render.slang e `odin build` limpos; validação visual manual pendente.
- 2026-11-25 — **Extensão aprovada pelo mantenedor (T3.3 → sombras VS-23):** vmesh NÃO-sólido passa a projetar sombra — helpers `intersect_triangle`/`intersect_voxel_mesh` movidos para `lighting.slang` (compartilhados com rt.slang via import) e `trace_occluded` espelha o desenho do `trace_ray` (brick: occupancy word quando opaca == 0; voxel não-opaco: candidato por registry, any-hit de triângulos retorna ocluído). AO e block light seguem `opaque_at_world` (cubo) — fora do escopo desta fatia. light.slang, rt.slang (9 entries), render.slang e `odin build` limpos; validação visual manual pendente.
- 2026-11-26 — **Mitigação de performance de vmesh no ray casting (itens 1–4 aprovados):** (1) nível voxel do DDA testa o bit de occupancy antes de decodificar `block_id` (AR não decodifica mais); (2) bit `HEAVY_BRICK_WORD` ganha semântica de "brick candidato a interseção de raio" (heavy OU leve `VMESH && !FULL_CUBE` com triângulos — setado no pack e no E1), e o skip de brick sem opacos volta a ser BRICK_SIZE para vidro/folhagem (o primário `heavy.slang` filtra por `HEAVY` e permanece correto); (3) early-out raio-esfera por meshlet em `intersect_voxel_mesh`; (4) parâmetro `any_hit` com retorno imediato no primeiro triângulo para `trace_occluded` (closest-hit de `trace_ray` inalterado). Slang de todos os módulos e `odin build` limpos; medição em `my_trace.tracy` pendente do mantenedor.
- 2026-11-26 — **Evolução aprovada pelo mantenedor:** [[VS-26-sparse-voxel-templates-rt|VS-26]] e [[ADR-PT2-sparse-voxel-templates-rt|ADR-PT2]] registram a migração dos raios de sombra/GI para templates sparse voxel 32³, mantendo o primário por meshlets. Quando a VS-26 for implementada, o caminho de triângulos T3.3 será substituído nos templates `SPARSE_PRESENT`; o fallback permanecerá para templates sem a seção. Nenhuma implementação da VS-26 foi feita neste registro.
- 2026-11-29 — **Raio configurável de path tracing (Etapa 1):** adicionada chave `lighting.path_tracing_radius` (default `4`, configurada em chunks) convertida para unidades de mundo em `RtGlobals.gi_parameters.w`; `voxel_rt_record_composite` atualiza `rt_push_constants` (`camera_position`) antes de `rt_trace`. `rt.slang` adiciona `rt_within_radius` nos passes `rt_trace`, `rt_accumulate` e `rt_denoise` com saída `float4(0)` para isolar a borda no filtro temporal/SVGF, e `render.slang` aplica rampa suave de atenuação no `composite_image` pulando a leitura de `filtered_output_image` quando `rt_weight == 0`. Simulado previamente em `tools/sim/rt_radius_sim.py`.
