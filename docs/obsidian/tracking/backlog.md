---
id: backlog
titulo: Backlog consolidado
tipo: tracking
ultima_atualizacao: 2026-12-03
---

# Backlog consolidado

Índice único dos itens futuros do motor. Itens entram aqui a partir dos **não-escopos das specs**, **consequências de ADRs** e **bugs deixados para depois**; saem quando viram spec aprovada (ou são explicitamente descartados pelo mantenedor). Bugs ativos da tabela de registros da arquitetura (B6–B8) permanecem lá e são espelhados aqui.

Legenda de origem: `VS-xx não-escopo` · `ADR-xx consequência` · `arquitetura §9` · `ressalva de validação`.

## Bugs e débitos técnicos

| ID | Item | Origem | Notas |
| --- | --- | --- | --- |
| BLK-01 | ~~**B6 — Plantas sem alpha-test**~~ **FECHADO pela VS-14** (Opção A da ADR-P1): alpha-test cutout no fragment + bloco planta id 4 com spawn determinístico | arquitetura §9 | Fechado em 2026-11-07; translucidez real/A2C viraram BLK-29/BLK-30 |
| BLK-02 | **B7 — PBR não amostrado** (roughness/metallic chegam à GPU; fragment só Lambert + emissão) | arquitetura §9 | Cook-Torrance; roughness vem do dummy até texturas PBR reais |
| BLK-03 | **B8 — Overflow int32 em `calculate_squared_distance`** | arquitetura §9 | Distâncias já usam i64 nos caminhos quentes; auditar restantes |
| BLK-04 | `debug_readback_validate` sempre valida chunk subsuperfície (100% sólido) — forçar chunk de **superfície** (com ar) | ressalva VS-04 (correção 2026-11-06) | Decode/comparação idênticos ao `debug_mirror_parity`; baixo risco |
| BLK-05 | Plateaus longos do streaming entre execuções | ressalva VS-06 | Comportamento pré-existente; investigar se incomodar |

## Render e shading

| ID | Item | Origem | Notas |
| --- | --- | --- | --- |
| BLK-06 | ~~Oclusão por Hi-Z~~ **FECHADO pela [[VS-30-oclusao-hiz|VS-30]]** ([[ADR-HIZ1-oclusao-hiz-two-phase|ADR-HIZ1]] aceita): Two-Phase Occlusion Culling com pirâmide `R32_SFLOAT` (`MAX`), builder/prepass P1+P2 nas 3 filas e G-buffer único | VS-06 não-escopo | Fechado em 2026-11-29 (`VS-30_oclusao_hiz.tracy` vs `VS-30_baseline_hiz_off.tracy`: -20,5% frame médio, +29,1% fps); inspeção visual A/B manual (AC-04) pendente |
| BLK-07 | LOD de bricks/chunks | VS-06 não-escopo | **Implementado na VS-27** (mesh coarse 4×, anel 8–24, dither+histerese) — fechar somente após a validação do mantenedor (ACs/captura/commit); fog para flicker distante da VS-18 permanece como item futuro |
| BLK-08 | **Rotação yaw × UV** — texturas direcionais (atlas por face) exigem unwraps simétricos à rotação ou templates por rotação | VS-11 questão aberta | Nulo com a paleta atual; desbloqueia mods com grão direcional |
| BLK-09 | Normais/tangentes por atributo (hoje: derivadas de tela) | VS-11 não-escopo | Pré-requisito de normal mapping |

## Mundo e streaming

| ID | Item | Origem | Notas |
| --- | --- | --- | --- |
| BLK-10 | Chunk que **vira** ar por edição transitar para `EMPTY` e liberar o slot | VS-10 não-escopo | Mesma máquina do EMPTY; feedback via refcount do header |
| BLK-11 | Atalho CPU "provavelmente vazio" por teto de worldgen (sem gerar) | ADR-V1 Opção C | Acoplado ao gerador; complemento, nunca substituto do EMPTY empírico |
| BLK-12 | Reconfigurar raios em runtime (sem reiniciar) | VS-08 não-escopo | Exige drenar/descarregar o mundo |

## Assets e mods

| ID | Item | Origem | Notas |
| --- | --- | --- | --- |
| BLK-13 | Emissão/PBR via JSON e **blending** de transparência (cutout na VS-14; emissão/luz data-driven em `assets/blocks.json` fechada na [[VS-31-emissores-entidades-luz|VS-31]] / [[ADR-L2-emissores-entidades-luz|ADR-L2]]; PBR real fica em B7/BLK-02 e blending em BLK-29) | VS-12 não-escopo + BLK-01 | Parcelas de alpha cutout (VS-14) e emissão unificada (`Point`/`Spot`/`Directional`/`Aura` via `"emitters"`, `"emission"`, `"light"`, `"cast_shadows"` na VS-31) concluídas; blending real é BLK-29 e PBR é BLK-02 |
| BLK-14 | Mipmaps e filtragem trilinear nas texturas de blocos | VS-12 não-escopo | **Implementado na [[VS-29-mipmaps-texturas-blocos|VS-29]]** ([[ADR-T6-mipmaps-texturas-blocos|ADR-T6]] aceita); aguarda validação visual A/B manual (AC-06) e fechamento/commit pelo mantenedor |
| BLK-15 | Atlas interno por face / texturas por face | VS-12 não-escopo | Depende de BLK-08 (rotação) |
| BLK-16 | ~~**Worldgen data-driven** — desacoplar o contrato ids 1–4 do `generate` (grama/terra/pedra/planta)~~ **FECHADO pela [[VS-33-sistema-mods-vmod-vpack|VS-33]]** (`plant_block_id` em `BiomeDefinition`) | VS-12 não-escopo + VS-14 (ids 1–4) | `worldgen.slang` lê `biome.plant_block_id` resolvido no `.vpack` (48 B preservados) |
| BLK-17 | Hot-reload de assets, ~~pacotes/mods com dependências, formato binário~~ (pacotes `.vmod`/`.vpack` com dependências e namespaces cobertos pela [[VS-33-sistema-mods-vmod-vpack|VS-33]]; hot-reload permanece em aberto) | VS-12 não-escopo | Parcela de mods/dependências/binário movida para `VS-33` (`ADR-A2`) |
| BLK-43 | **Shaders customizáveis de geração de terreno por bioma/mod** (ex.: algoritmo de geração específico para um bioma) | VS-33 não-escopo (mantenedor 2026-12-02) | Permitir que um `.vmod` forneça ou selecione lógica Slang customizada por bioma, compilada/ligada na geração do `.vpack` |
| BLK-44 | **Ferramenta gráfica (GUI) para criação e edição de blocos de um `.vmod`** | VS-33 não-escopo (mantenedor 2026-12-02) | Editor visual de blocos/texturas/física/luz que lê e exporta diretamente o formato `.vmod` (ou diretório-fonte) |
| BLK-46 | **Ferramenta visual (GUI) de montagem de estruturas estáticas para `.vmod`** | VS-34 não-escopo (ADR-MB1 / mantenedor 2026-12-03) | Editor visual para montar e exportar descritores `structures/*.json` (`layers_y` / esparso `voxels`) diretamente em pacotes `.vmod` (complementar a `BLK-44`) |

## Gameplay e input

| ID | Item | Origem | Notas |
| --- | --- | --- | --- |
| BLK-18 | **Replay determinístico** (timestep fixo, bit-exato) | ADR-I1 Opção C | Reestrutura o loop; habilita regressão visual automatizada |
| BLK-19 | Console interativo na janela (comandos em runtime) | VS-07 não-escopo | O bus de eventos já é o ponto de entrada |
| BLK-20 | Gamepad e scroll de mouse; coalescência/compressão de MouseMove | VS-07 não-escopo | Volume de gravação cresce rápido com mouse livre |
| BLK-21 | Comandos de sensibilidade (`SetMouseSensitivity`, `SetMoveSpeed`) | VS-07 questão aberta | Hoje hardcoded (0.07 / 10 u/s) |
| BLK-22 | **Save/serialização** — mundo, edições; chunks `EMPTY` tratados como "sem dados" | VS-10 não-escopo | Sistema inexistente hoje; journal append-only é a base; inclui persistência futura de estruturas e `pending_chunk_mutations` no unload da [[VS-34-sistema-multiblocos-estruturas|VS-34]] (`TODO(BLK-22)`) |
| BLK-45 | **Entidades Voxel Dinâmicas com queda livre e rotação 3D** | VS-34 não-escopo (ADR-MB1 / mantenedor 2026-12-03) | Corpos físicos desacoplados da grade alinhada aos chunks (ex.: sub-estruturas desconectadas via `multiblock_find_disconnected_bfs6` com queda livre, colisão e rotação 3D) |

## Telemetria e observabilidade

| ID | Item | Origem | Notas |
| --- | --- | --- | --- |
| BLK-23 | `VK_KHR_performance_query` (contadores de hardware) | ADR-T1 Opção B | — |
| BLK-24 | Nsight Aftermath (crash dumps GPU) | ADR-T1 Opção D | — |
| BLK-25 | ~~SDK externo (Tracy etc.) sobre os pontos de instrumentação~~ **FECHADO pela VS-15** (ADR-T3 Opção A): Tracy CPU zones opt-in via `-define:TRACY_ENABLE=true` (`run_tracy.bat`); HUD/GUI de telemetria segue em aberto | ADR-T1 / VS-05 não-escopo | Fechado em 2026-11-07; não-escopos da VS-15 viraram BLK-33..36 |
| BLK-26 | Contadores da VS-10 (empties ativos, slots economizados) no CSV de telemetria | VS-10 questão aberta | — |
| BLK-27 | Guard permanente "replay ativo ignora input live" (capturas/smokes automatizados movem a câmera ao focar a janela) | ressalva VS-13 | Hoje é contorno manual por roteiro; afeta qualquer smoke com captura |
| BLK-28 | ~~Corrida de desligamento worker × main~~ **FECHADO (2026-11-08)** — stop/join agora precedem queue/device wait idle e qualquer destroy; zero warnings nos replays default/Tracy pós-fix | ressalva VS-13 / VS-01 | Corrigido pela ordem explícita de teardown em `main.odin`/`voxel_engine.odin` |
| BLK-29 | **Blending/translucidez real** (vidro, água) com ordenação de transparência | VS-14 não-escopo + ADR-P1 Opção B | Pipeline muda (OIT ou ordenação por chunk); hoje só cutout opaco |
| BLK-30 | **Alpha-to-coverage** para suavizar o recorte da folhagem | VS-14 não-escopo | Depende de MSAA na pipeline |
| BLK-31 | **Probabilidade de spawn da planta configurável** (hoje constante 10% no shader) | VS-14 não-escopo | Via `vox.ini`/push constant; exige caminho de config até o generate |
| BLK-32 | **Heights do mirror vs denso em chunks abaixo de y=0**: o comparador `int`×`uint` do generate faz esses chunks serem ar no denso, mas o export do heightmap grava `min(altura-base, 31)` — coluna reporta topo 31 onde o denso é ar | ressalva VS-14 (achado na validação) | Artefato pré-existente da VS-13; sem impacto em plantas/ACs; alinhar semântica (export replica o comparador) quando o mirror ganhar consumidor de gameplay |
| BLK-34 | **Memory profiling Tracy** (mapeamento completo RAM e VRAM em 3 pools) | VS-15/VS-16 não-escopo | Em implementação pela [[VS-28-tracy-memory-ram-vram|VS-28]] (allocator Odin + pools `"VRAM"` e `"VRAM_Blocks"` + plots `RAM/*` e `VRAM/*`); manter aberto até a validação final ser concluída |
| BLK-37 | ~~Build Tracy trava após `voxel_gpu_init`~~ **FECHADO (2026-11-07)** — fix: lib com `TRACY_MANUAL_LIFETIME` + `TRACY_DELAYED_INIT`, startup manual do profiler após o init Vulkan (`engine.TracingStartup`/`TracingShutdown`); ver histórico da VS-15 | ressalva do fix de sincronização 2026-11-07 | Fechado em 2026-11-07; 8/8 verdes pós-fix vs 5/5 hangs no HEAD |
| BLK-38 | ~~**THREADING ERROR `vkQueueSubmit2` × `vkDeviceWaitIdle` em threads distintas** durante tempestade de resize/minimize (recreate de swapchain em loop)~~ **FECHADO (2026-12-02): `GpuQueueManager` thread-safe na VS-32** | ressalva do fix de sincronização 2026-11-07 | Fechado na [[VS-32-arquitetura-render-graph|VS-32]] (`RG-08`, `src/engine/gpu_queues.odin`): mutex dedicado por fila em `gpu_queue_submit2`, `gpu_queue_present`, `gpu_device_wait_idle` e `gpu_submit_one_time_commands`. |
| BLK-39 | ~~**`vkDestroyDevice` leva ~31–60 s no teardown**~~ **FECHADO por decisão do mantenedor (2026-11-08): fast-exit default + `--full-teardown`** | ressalva BLK-37 + VS-15 | Defeito do driver NVIDIA permanece documentado; fast-exit faz flush Tracy CPU e SO reclaim. Smokes/CI usam teardown completo para cobrir VUIDs nos destroys |
| BLK-40 | ~~VS-18 planejada — migração do ownership do mundo para a worker thread~~ **VIROU SPEC** ([[VS-18-mundo-na-worker|VS-18]], aprovada 2026-11-08) | análise `tracy_view_22.tracy` + decisão do mantenedor 2026-11-07 | — |
| BLK-42 | **DEVICE_LOST no caminho built-in com paleta 4×4×256 + sampler NEAREST + UV por face em minificação extrema** (visão 22; 5/5 reproduzível) — mitigado com paleta procedural 16×16 (VS-21 correção 2026-11-09; estável 3/3) | validação da correção VS-21 | Sem VUID — GPU fault; causa raiz no driver não isolada; reavaliar com repro mínima (NEAREST/maxLod 0 + imagem 1-mip 4×4 + minificação extrema) antes de reintroduzir texels pequenos no built-in |
| BLK-41 | **Contenção de `mirror.mutex` nas consultas da física (VS-19)** — o solver consulta voxel a voxel sob o mutex da página e a worker detém o mutex pelo update inteiro (VS-18): o `engine_update` ganhou ~1,9 ms/frame de lock-wait (máximos de 151 ms na travessia de bolha) | comparação de performance do fechamento da VS-19 (2026-11-08) | Otimização candidata: batch de consultas sob um único lock por corpo/passo, snapshot de página para o passo, ou diminuição da região crítica do worker; o custo CPU do solver em si é mínimo (µs) |

## Regras

1. Item novo só entra aqui (não fica espalhado em specs fechadas) — mas a origem deve ser citada.
2. Item sai do backlog quando uma spec que o cobre é aprovada; referenciar a spec no histórico.
3. B6–B8 permanecem na tabela de registros da arquitetura até serem corrigidos; este arquivo é o índice consolidado.
4. Ordem dentro de cada seção é livre; prioridade é decisão do mantenedor na escolha da próxima spec.
