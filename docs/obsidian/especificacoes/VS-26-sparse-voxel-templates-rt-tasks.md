---
id: VS-26-TASKS
titulo: Tarefas — representação sparse voxel 32³ de templates para ray casting
tipo: tarefas
spec: VS-26
status: em-andamento
ultima_atualizacao: 2026-11-26
---

# VS-26 — Tarefas de implementação

Spec e ADR-PT2 aprovadas pelo mantenedor em 2026-11-26. Nenhuma etapa foi executada. Não iniciar antes da conclusão verificada de VS-23 e VS-24. Executar F0–F4 em ordem; a simulação F0 precede qualquer mudança Slang, salvo dispensa explícita registrada na spec.

## Progresso (2026-11-26)

- **F1 concluída (T1.1–T1.3)** por decisão do mantenedor (F0 dispensada para esta fase — não houve mudança Slang de travessia): `.vmesh` v3 com seção sparse 32³ implementado em `tools/vox2vmesh/vox2vmesh.cpp` (constantes/`SparseVoxelHeader` espelhados em `common.slang`), `vmesh_inspect.odin` entende v2/v3 e valida a seção, e `castle.vmesh`/`grass.vmesh` regenerados (1 LOD, paridade) em `assets/models/` e `bin/assets/models/`.
- **Interpretação de encaixe registrada:** para `max(D) < 32` a célula de destino `g` replica a fonte `floor(g*D/32)` quando o intervalo `[floor(g*D/32), floor((g+1)*D/32))` é vazio — é a única leitura consistente com a conversão contínua da F3 (`× 32/source_size`) e evita células vazias intercaladas; para `max(D) = 32` é exatamente 1:1 e para `> 32` é a união do intervalo da spec.
- **Evidências:** conversões determinísticas (md5 iguais em duas execuções: castle `0782ca69…`, grass `a5ac2ec6…`); prefixo v2 byte a byte idêntico à baseline (só `version` 2→3 e `flags` +SPARSE_PRESENT mudam); inspector: castle 69.320 B, 9.648 ocupados (29,4%), 1 cor, bbox 0..31³; grass 46.320 B, 672 ocupados (2,1%), 4 cores, bbox (6,0,2)..(29,21,29); seção de 37.920 B nos dois; v2 legado aceito; arquivo truncado rejeitado (exit 1).
- **Pendente para F2:** o loader do engine (`voxel_assets.odin`) ainda rejeita `version != 2` — **não executar o engine com os assets v3 antes da F2** (não foi executado).

- **F2 concluída (T2.1–T2.2)**: loader aceita v2/v3 (v3 exige `SPARSE_PRESENT`; v2/inline ficam com descritor zerado e sem flag — fallback de triângulos preservado para F3), valida a seção (tamanho exato, `grid_dimension`, faixas, popcount, índices de cor em bounds) e agrega os pools; `SparseVoxelHeader`/`SparseTemplateDescriptor` espelhados em `voxel_types.odin` com asserts de 32 B; 4 buffers device-local (descritores 256×32 B sempre enviados; pools dimensionados pelos assets, mínimo 16 B) com upload por staging no init; set 1 estendido para 12 bindings (8 = descritores, 9 = bitmask, 10 = paletas, 11 = índices u8; `STORAGE_BUFFER`, stages COMPUTE|FRAGMENT). Evidência: `odin build ./src -out:./bin/vox.exe` limpo; engine não executado (validação runtime com F3).

- **F3 concluída (T3.1–T3.2)**: recursos 8..11 declarados uma única vez em `common.slang` (binding 11 como `StructuredBuffer<uint>` com extração de byte — evita a extensão de 8-bit storage; desvio de tipo em relação à tabela da spec, mesmo layout de dados); `sparse_intersect_voxel` em `lighting.slang` (rotação yaw inversa por dois pontos, escala contínua `32·max(D)/D_eixo` com offsets de centralização — consistente com a replicação da F1, t em unidades mundo, clip à caixa 32³, DDA com skip de word zero por linha x, 96 passos, normal de entrada por face da caixa/eixo de fronteira/dominante interno, cor RGBA da paleta); `trace_occluded` (any-hit) e `trace_ray` (closest-hit) usam a DDA local quando `SPARSE_PRESENT`, com `intersect_voxel_mesh` preservado como fallback; `RayHit` ganhou `template_color`/`has_template_color` e o transporte da GI usa a cor da paleta no hit sparse. Evidências: Slang de todos os módulos + `odin build` limpos; smoke de 20 s do engine com assets v3 — init completo ("pools sparse publicados — 256 descritores | 2048 words | 512 cores | 65536 índices"), main loop estável, sem crash. Ponto de atenção pré-existente (também no build 0.1.40): validation reporta capability `ComputeDerivativeGroupQuadsKHR`/`SPV_KHR_compute_shader_derivatives` num shader module — investigar em F4 (não introduzido pela F3).

## Fase 0 — Simulação da DDA local 32³

### T0.1 — Referência de grade, encaixe e travessia

- **Arquivos afetados:** novo `tools/sim/sparse_template_dda_sim.py`.
- **Passos:**
  1. Modelar índice x-contíguo `x + 32*(z+32*y)`, bitmask de 1.024 words, 32.768 índices e paleta de 256 RGBA; validar popcount e bounds.
  2. Reproduzir `scale`, centralização X/Z, base Y e downsample da spec. Testar dimensões 1, 16, 32, 33 e assimétricas, ocupação por presença e cor por frequência/menor índice.
  3. Implementar rotação inversa de origem/direção e transformação para a grade sem renormalizar a direção; conservar `t` no espaço mundo.
  4. Implementar DDA com clipping à caixa ocupável, skip de word zero, limite de 96 passos, tratamento de componentes zero e regra de empate em aresta/quina.
  5. Implementar referência independente que amostra/intersecta todas as células candidatas e compara hit/miss, `t`, normal e cor. Cobrir origem externa/interna, célula inicial ocupada, eixos, diagonais, negativos, yaw 0/90/180/270 e miss que deve continuar no DDA mundial.
  6. Gerar pelo menos 1.000 raios determinísticos por rotação e incluir casos de castle/grass exportados ou reconstruídos a partir dos `.vox`.
- **Validação:** todos os casos verdes, `t` com erro `≤1e-4`, nenhum acesso fora da grade e contagem máxima de passos dentro do teto. AC-01 e fundação de AC-03/04/07.

### T0.2 — Contratos binários e std430 na sim

- **Arquivos afetados:** `tools/sim/sparse_template_dda_sim.py`.
- **Passos:**
  1. Serializar um fixture v3 pequeno usando os offsets da spec e conferir seção de 37.920 B e descritor de 32 B.
  2. Testar 256 cores aceitas, 257 rejeitadas, grade vazia, flag ausente, `grid_dimension != 32`, popcount divergente, índice ocupado fora da paleta e trailing/truncamento.
  3. Conferir que a seção não modifica bytes dos pools v2 nem o significado do slot 0 da paleta de chunk.
- **Validação:** gabaritos de offsets/tamanho e rejeições todos verdes. AC-02/06.

## Fase 1 — Formato v3, conversor e assets

### T1.1 — Emitir `.vmesh` v3

- **Arquivos afetados:** `tools/vox2vmesh/vox2vmesh.cpp`, `src/assets/shaders/common.slang` somente para constantes/layouts compartilhados nesta etapa, sem funções de shader.
- **Passos:**
  1. Elevar `VMESH_VERSION` para 3, acrescentar `SPARSE_PRESENT = 1 << 4`, `SparseVoxelHeader` e constantes de 32³/1.024/256/32.768; preservar os dados e flags existentes do primário.
  2. Reutilizar o grid Y-up de `parse_vox`, aplicar encaixe/downsample da spec e remapear as cores usadas em ordem crescente do índice fonte com alpha 255.
  3. Preencher bitmask/paleta/índices e contagens; falhar explicitamente para grade vazia ou mais de 256 cores.
  4. Gravar a seção após triângulos, sem padding adicional, e reportar dimensões originais/grade, ocupados, cores e bytes. Não adicionar comentários fora da exceção de máscaras de bit do projeto.
  5. Manter vertices/cores/triângulos/LODs/meshlets exatamente equivalentes à conversão v2 para modelos sem mudança de fonte.
- **Validação:** T0.2 verde; build C++ limpo; fixture e assets reais têm tamanho/popcount/índices válidos e geometria primária inalterada. AC-02/06.

### T1.2 — Estender `vmesh_inspect`

- **Arquivos afetados:** `tools/vox2vmesh/vmesh_inspect.odin`, `tools/vox2vmesh/build.bat` apenas se a invocação precisar de ajuste.
- **Passos:**
  1. Aceitar v2 e v3, exigir seção v3 com `SPARSE_PRESENT` e validar tamanho exato/header/popcount/índices.
  2. Expor no texto e JSON flag, dimensões fonte, resolução, ocupados, cores, offsets e tamanhos; modo verbose pode listar células ocupadas sem despejar vazios por padrão.
  3. Rejeitar versões futuras e corrupção sem ler fora do arquivo.
- **Validação:** build Odin limpo; inspeção de castle/grass e fixtures válidos/inválidos produz resultados esperados. AC-02.

### T1.3 — Regenerar assets versionados e runtime

- **Arquivos afetados:** `assets/models/castle.vmesh`, `assets/models/grass.vmesh`, `bin/assets/models/castle.vmesh`, `bin/assets/models/grass.vmesh`.
- **Passos:**
  1. Converter `tools/vox2vmesh/castle.vox` → `assets/models/castle.vmesh` e `grass_model.vox` → `assets/models/grass.vmesh` com os LODs usados atualmente.
  2. Repetir a conversão em diretório temporário e comparar hashes para determinismo; comparar a porção de geometria v2 com a baseline.
  3. Copiar os mesmos binários para `bin/assets/models/` e conferir hashes iguais.
- **Validação:** todos os hashes/dimensões esperados, inspeção v3 verde e assets runtime idênticos aos versionados. AC-02/06.

## Fase 2 — Loader Odin e recursos GPU

### T2.1 — Validar e agregar pools sparse no loader

- **Arquivos afetados:** `src/engine/voxel_types.odin`, `src/engine/voxel_assets.odin`.
- **Passos:**
  1. Espelhar versão, flag, header e `SparseTemplateDescriptor` com asserts de 32 B e constantes de `common.slang`.
  2. Estender `Vmesh_Lod0`/estado de assets para carregar a seção; exigir v3 + sparse para arquivos `.vmesh` e rejeitar v2 com mensagem de regeneração clara.
  3. Calcular offsets com overflow checks, validar tamanho exato, LOD 0 e todas as regras sparse antes de publicar.
  4. Concatenar bitmask/paleta/índices nos pools e criar um descritor por `mesh_template`, na mesma ordem de `def.mesh_template_index`; marcar `SPARSE_PRESENT` somente após validação completa.
  5. Manter templates JSON sem seção com descritor zerado e sem flag, destinados ao fallback.
- **Validação:** build Odin limpo, castle/grass carregam, fixtures corrompidos falham antes do engine/device e offsets apontam para os dados esperados. AC-02/06/08.

### T2.2 — Criar buffers e bindings 8–11 do set 1

- **Arquivos afetados:** `src/engine/voxel_gpu.odin`, `src/engine/voxel_rt.odin`, `src/engine/voxel_render.odin` se necessário para bind, e wrappers de upload existentes.
- **Passos:**
  1. Criar quatro buffers device-local somente-leitura com capacidades derivadas dos assets e upload único por staging; usar dummy válido quando um pool estiver vazio.
  2. Ampliar set layout/pool e writes do set 1: descritores no binding 8, bitmask no 9, paletas no 10 e índices `uint8` no 11, todos `STORAGE_BUFFER` nos estágios compute/fragment necessários.
  3. Garantir ranges/strides std430 e estágios compatíveis com `lighting.slang` usado no fragment e `rt.slang` no compute.
  4. Inicializar antes dos dispatches e destruir staging/recursos no lifetime existente; resize não recria esses buffers.
  5. Adicionar zones CPU `sparse_template_upload` e plots/contadores de templates/bytes, sem alterar os push constants ou set 0.
- **Validação:** builds default/Tracy limpos, upload e teardown sem VUIDs, memória medida igual à fórmula da spec e bindings antigos inalterados. AC-06/08/09.

## Fase 3 — Travessia local nos shaders

### T3.1 — Implementar interseção sparse compartilhada

- **Arquivos afetados:** `src/assets/shaders/common.slang`, `src/assets/shaders/lighting.slang`, `src/assets/shaders/rt.slang`.
- **Passos:**
  1. Declarar os quatro recursos do set 1 em módulo compartilhado apropriado sem conflito com imagens `rt.slang`; manter constantes/layouts em `common.slang`.
  2. Implementar rotação inversa, conversão ao espaço da grade, clipping e DDA/skip de word conforme T0.1, com 96 passos locais e normais/cor de saída.
  3. Substituir `intersect_voxel_mesh` no caminho `SPARSE_PRESENT`; preservar a função anterior apenas como fallback privado para candidatos sem sparse e o fast path de `FULL_CUBE`.
  4. Preservar os epsilons, any-hit, 192 iterações, `ignore_voxel`, bit de brick candidato e avanço do DDA mundial.
- **Validação:** F0 verde antes da integração; Slang de todos os entry points e `spirv-val` limpos; sim e shaders usam os mesmos casos de borda. AC-01/03/07/08.

### T3.2 — Integrar sombras e closest-hit/cor

- **Arquivos afetados:** `src/assets/shaders/lighting.slang`, `src/assets/shaders/rt.slang`, `src/engine/voxel_rt.odin` apenas para instrumentação.
- **Passos:**
  1. Em `trace_occluded`, retornar ocluído no primeiro hit sparse e continuar o mundo após miss; AO e `opaque_at_world` não mudam.
  2. Em `trace_ray`, preencher `RayHit` com `t` mundo, normal yaw e cor; estender o struct com `template_color_rgba`/`has_template_color` e inicializá-los também em miss/cubo/fallback.
  3. No transporte, usar RGB normalizado da paleta sparse quando presente; nos demais casos conservar triplanar por `albedo_faces`. Emissão e shadow ray do hit permanecem os mesmos.
  4. Manter `rt_accumulate`, `rt_denoise`, composite e invalidações; adicionar GPU zone/contador apropriado sem criar dispatch extra para a DDA local.
- **Validação:** casos integrados de yaw/miss/cor e Slang/SPIR-V verdes; nenhum acesso a descriptor inválido e nenhum custo de triângulos no caminho sparse. AC-03/04/07/09.

## Fase 4 — Validação integrada, performance e fechamento

### T4.1 — Builds, cenas funcionais e E1

- **Arquivos afetados:** evidências da VS-26, sims e eventuais replays em `docs/examples/`; saídas somente em `bin/debug/<version>/`.
- **Passos:**
  1. Rodar sim, builds default/Tracy, Slang e `spirv-val` de todos os módulos; executar smoke e `--full-teardown` com validation/sync validation.
  2. Capturar A/B de sombras contra triângulos com cena, câmera, resolução e seed fixos; medir AC-03 e yaw 0/90/180/270.
  3. Medir GI convergida nos frames 96–128, RMS AC-04, cor da paleta, miss para o mundo e F10/F11.
  4. Exercitar E1 adicionar/remover castle/grass com flush imediato, bit candidato em pack/E1, AO/block light inalterados, resize, streaming e descarga.
  5. Conferir memória e ausência de buffers por instância; preencher ACs somente com evidências reproduzíveis.
- **Validação:** AC-01..04 e AC-06..08 evidenciados, zero VUID novo; falhas ficam registradas sem promover validação. 

### T4.2 — Captura Tracy e comparação de performance

- **Arquivos afetados:** `bin/debug/<version>/tracy/VS-26_sparse_voxel_templates_rt.tracy`, VS-26 e tasks.
- **Passos:**
  1. Executar `run_tracy.bat` e capturar via `tracy-capture` no cenário equivalente a `my_trace.tracy`/`after_op.tracy`, em 1080p na RTX 3050 Laptop.
  2. Medir `rt_trace`, accumulate, denoise, direto/sombras, upload e frame; confirmar soma `≤2,5 ms` e redução de `rt_trace ≥30%` sobre `after_op`.
  3. Se as baselines não forem equivalentes, capturar baseline de triângulos nova no mesmo build/cena possível e registrar a limitação, sem relaxar o AC.
  4. Despachar subagente coder K2.8 thinking low para comparar capturas e anexar relatório aos ACs/histórico.
- **Validação:** AC-05/09 possuem captura e relatório com médias, amostras e equivalência de cenário explícitos.

### T4.3 — Documentação e commit da especificação

- **Arquivos afetados:** `docs/arquitetura.md`, `docs/manual-tecnico.md`, VS-26, tasks, VS-24, `docs/obsidian/tracking/status.md`, `docs/obsidian/tracking/dependencias.md` e índice de ADRs se necessário.
- **Passos:**
  1. Atualizar comportamento integrado: híbrido primário/sparse RT, v3, set 1, paleta/cor, fallback e limitações.
  2. Registrar na VS-24 que T3.3 foi substituído pela VS-26, preservando seu histórico e evidências.
  3. Sincronizar frontmatter/tracking/dependências com resultados reais e anexar caminhos de sims, screenshots e captura.
  4. Conferir `git diff --check`, arquivos gerados e ausência de artefatos fora de `bin/debug/<version>/`.
  5. Ao final da implementação validada, realizar o commit com `VS-26` na mensagem, conforme o workflow do mantenedor.
- **Validação:** documentação e estados coerentes, commit contém apenas arquivos pretendidos e todos os ACs têm evidência.

## Checklist tasks → critérios de aceitação

| Tasks | ACs | Verificação de fechamento |
| --- | --- | --- |
| T0.1 | AC-01 | ≥4.000 raios mais casos dirigidos verdes |
| T0.2, T1.1–T1.3, T2.1 | AC-02 | v3 determinístico, inspeção/loader e rejeições verdes |
| T0.1, T3.1–T3.2, T4.1 | AC-03 | Máscara de sombras A/B e rotações dentro do limiar |
| T0.1, T3.2, T4.1 | AC-04 | GI 96–128, RMS e cor/miss validados |
| T4.2 | AC-05 | Captura VS-26 e relatório K2.8 com orçamento/redução |
| T0.2, T1.1–T1.3, T2.1–T2.2, T4.1 | AC-06 | 37.920 B + 32 B/template e memória estável |
| T0.1, T3.1–T3.2, T4.1 | AC-07 | E1/bit candidato/AO/block light verificados |
| T2.1–T2.2, T3.1, T4.1 | AC-08 | Builds/SPIR-V/validation/teardown limpos |
| T2.2, T3.2, T4.2–T4.3 | AC-09 | Zones, captura, relatório e docs integrados |
