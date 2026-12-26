---
id: backlog
titulo: Backlog consolidado
tipo: tracking
ultima_atualizacao: 2026-12-25
---

# Backlog consolidado

Lista única do que ainda precisa ser implementado na Vox Engine. Itens saem daqui quando viram diretório de feature em `docs/obsidian/especificacoes/<slug>/` (com `plan.md` e `tasks.md`).

## Render e Shading

| ID | Item | Notas |
| --- | --- | --- |
| BLK-08 | **Rotação yaw × UV direcional** | Suportar unwraps simétricos à rotação ou templates por rotação para blocos com texturas direcionais |
| BLK-09 | **Normais e tangentes por atributo** | Substituir derivadas de tela nos templates/malhas `.vmesh`; pré-requisito de normal mapping |
| BLK-47 | **Fog de distância no horizonte coarse LOD** | Suavizar transição e flicker distante na borda do anel coarse (`r = 24`) |
| BLK-49 | **Visibility Buffer na passagem primária** | Evolução futura após `vram-gbuffer-wavefront-pt` (concluído); emitir VisID 64-bit (`R32G32_UINT`) para blocos opacos e resolver materiais em compute, justificado junto com `BLK-02`/`BLK-09` |

## Mundo e Streaming

| ID | Item | Notas |
| --- | --- | --- |
| BLK-12 | **Reconfigurar raios de streaming em runtime** | Alterar raios sem reiniciar a aplicação (drenar/recarregar mundo) |
| BLK-CPU-POST | **Pós-processamento 3D pós-voxels na CPU** | Etapa opcional `CpuPostProcessing` para regras que precisem inspecionar o volume 3D gerado antes da exposição ao render/física |

*`BLK-10` (chunk editado até ficar 100% ar → `EMPTY` com aposentadoria B1, `CHUNK_GEN_FLAG_CLEAR_EMPTY` e `COARSE_SOURCE_EMPTY_SLOT`) foi implementado em `docs/obsidian/especificacoes/edited-chunk-to-empty/` (`ECE-01`..`ECE-06` validados; captura Tracy `ECE-07` pendente).*
*`BLK-51` (pool de slots coarse LOD: `CoarseChunkState::Empty` virtual sem slot, cap `lod_radius_coarse` com banda de histerese real e recenter unload-first) foi concluído e validado em `docs/obsidian/especificacoes/coarse-lod-pool-recycling/` (`0` warnings de esgotamento, `slots_livres`: `0 → 46776`, `visíveis_publicados`: `46453 → 27585`).*

## Assets, Mods e Ferramentas

| ID | Item | Notas |
| --- | --- | --- |
| BLK-17 | **Hot-reload de assets e mods em runtime** | Recarregar `.vmod`/`.vpack`, texturas, rigs/mobs e módulos WASM sem reiniciar a engine |
| BLK-31 | **Probabilidade de spawn de plantas configurável** | Mover a constante `10%` (`hash_value % 1000u < 100u` em `worldgen_api.slang`) para configuração por bioma/`.vpack` |
| BLK-66 | **Instalador e distribuição do launcher** | Entregar launcher, jogo, `slangc` e ferramentas do Mod Studio a jogadores sem o repositório |
| BLK-67 | **Baixar e atualizar mods pela internet** | Origem de mods, verificação e atualização dentro do launcher |
| BLK-68 | **Consumo estimado no computador do jogador** | Corrigir a estimativa de GPU e CPU com medições feitas durante o jogo |
| BLK-69 | **Seed do mundo por perfil** | Hoje a seed vem do pacote |
| BLK-70 | **Erros estruturados do `vox-pack`** | Trocar o texto de `stderr` por um formato que aponte mod e arquivo |
| BLK-71 | **`random_tickers` em lista ignorado em `structures/` e `mobs/`** | O `vox-pack` grava o valor como veio e `flora_tickers.rs` só aceita objeto com `id`; aceitar a lista descrita em `modding-standard-suite/plan.md` ou recusar no pacote |
| BLK-72 | **ID da água instável com mais de um líquido** | O `builder.odin` percorre `resolved.fluids` (mapa sem ordem) ao numerar; `core:water` pode deixar de ser `GENERATED_WATER_FLUID_ID = 1`. Ordenar, fixar a água em 1 e guardar no idmap |
| BLK-73 | **Exportação do Mod Studio perde conteúdo** | `export_vmod_file` não grava `fluids/*.json` nem `random_tickers` de `structures/*.json`; o `vox-mod` grava os dois |
| BLK-74 | **Mod Studio não enxerga recursos das dependências** | `core:<textura>` válida aparece como "nao encontrada no mod" (`model.rs`), e arquivos de bloco em lista não abrem |
| BLK-75 | **Páginas do mirror refeitas sem parar com mobs longe do jogador** | Após um teleporte, `materialized_total` sobe de 39 a 234 a cada 2 s com `live_pages` estável. Hipótese: a física dos mobs fora do raio de simulação pede páginas que `mirror_update_bubble` descarta. Não medido na versão anterior à API de debug |
<<<<<<< HEAD
| BLK-80 | **`LookAt` do replay não vira o jogador** | `Camera::look_at` muda `direction`, mas não `transform.rotation` nem `camera.rotation`; depois de um `LookAt`, a tecla W anda na direção antiga. Achado com o journal de estado |
=======
| BLK-76 | **Relógios padrão de bloco, superfície e estrutura nunca disparam** | `chunk_ticker_step_system` roda no conjunto `Fast` (`tick % 3 == 1`), mas exige `tick % period_ticks == 0` com períodos 3 e 30, e as duas condições nunca coincidem. Mudas, cana, cacto e cobre do `core` não evoluem. Mods contornam com ticker próprio de `period_ticks: 1`; a correção é comparar com a fase do conjunto |
| BLK-77 | **`mean_interval_seconds` não é tempo médio nas regras em JSON** | `flora_tickers.rs::should_fire` usa `elapsed_ticks = 1` fora do catch-up, sem considerar a chance de o voxel ser sorteado; o intervalo real fica milhares de vezes maior. Passar o tempo esperado entre visitas (domínio, amostras, período e chunks carregados) |
| BLK-78 | **Chunk só com plantas é ignorado pelos tickers** | `is_chunk_all_air` olha a máscara de sólidos; plantas não sólidas sobre um chão que está no chunk de baixo nunca são sorteadas |
| BLK-79 | **Tickers de estrutura exigem componente ECS** | `spawn_or_hydrate_structure_entity` não cria entidade sem prefab, então `random_tickers` em estrutura sem `components` é ignorado sem aviso |
>>>>>>> origin/main

*`BLK-43`, `BLK-WG-STUDIO`, `BLK-44` e `BLK-46` (shaders Slang de worldgen por mod/bioma e editor visual no Vox Mod Studio) foram concluídos em `docs/obsidian/especificacoes/worldgen-slang-mods/` e `docs/obsidian/especificacoes/vmod-studio/`.*

## Gameplay, ECS e Física

| ID | Item | Notas |
| --- | --- | --- |
| BLK-18 | **Replay determinístico bit-exato** | Garantir determinismo estrito para regressão visual automatizada |
| BLK-19 | **Console interativo na UI (`vox-ui`)** | Executar comandos em runtime sobre o `EventBus` / `EcsWorld` (teleporte, spawn de mobs, debug); as consultas de leitura já existem em `debug-web-api` |
| BLK-20 | **Gamepad e coalescência de `MouseMove` em gravações** | Reduzir volume de eventos gravados e adicionar suporte a controle |
| BLK-21 | **Comandos de sensibilidade e velocidade** | `SetMouseSensitivity` e `SetMoveSpeed` configuráveis em runtime |
| BLK-22 | **Save/serialização persistente de mundo, estruturas e entidades** | Persistir edições E1, estruturas (`pending_chunk_mutations`), voxels dormentes (`DormantVoxelStore`) e mobs/entidades (`DormantEntityStore`) |
| BLK-45 | **Entidades voxel dinâmicas com queda livre e rotação 3D** | Instanciar corpos `rapier3d` dinâmicos e render para sub-estruturas desconectadas retornadas por `MultiblockRegistry::find_disconnected_bfs6` |
| BLK-60 | **Queda d'água entre patamares de rio** | Desenhar a água caindo de um patamar para o outro nos rios em encosta |
| BLK-61 | **Água além de 1024 blocos da origem** | Gerar, assentar e enviar à GPU novas regiões hidrológicas conforme o jogador se afasta |
| BLK-62 | **Nivelamento de lagos com mais de 32.768 células** | Plano de equilíbrio por coluna para corpos grandes, hoje recusados por tamanho |
| BLK-64 | **Ambientes fechados claros nos níveis sem luz indireta** | Low, Medium e High aplicam a luz ambiente do céu em salas e cavernas sem abertura; reduzir com uma oclusão do céu por voxel ou chunk |
| BLK-65 | **Granulação da luz indireta reduzida e manchas do Surface Cache** | Em sala fechada com luz indireta, `gi_quality = reduced` mostra granulação e `surface_cache` mostra manchas |
| BLK-63 | **Corrida em `realloc` no rastreio de RAM** | `TracingGlobalAllocator::realloc` registra a troca depois de liberar o ponteiro antigo, o que pode gerar `untracked_frees = 1` |

*As Etapas 1 (`mob-ai-core`), 2 (`mob-visual-pipeline`) e 3 (`mob-hybrid-animation` — animação híbrida TRS + stop-motion 3D, ponte IA→Animação, listagem e reprodução de animações + texturas Blockbench 5.0 no `Vox Mod Studio` e ABI WASM) de mobs foram concluídas e validadas em `docs/obsidian/especificacoes/mob-ai-core/`, `docs/obsidian/especificacoes/mob-visual-pipeline/` e `docs/obsidian/especificacoes/mob-hybrid-animation/`.*

## Especificações com tasks em aberto

- `lighting-feature-toggles` (`LFT-01`..`LFT-11` — especificada, não iniciada).
- `cull-vizinho-faces-internas` (`T7`..`T9` — validação final pendente).
- `wfc-structures` (`WFC-01`..`WFC-16` — solver, `.vpack` v12, geração no mundo, relevo por peça e editor no Mod Studio implementados e conferidos no jogo; falta o merge).
- `multiblock-events-ecs` (`MBE-10` — fechamento de validação final pendente).
- `dynamic-ecs-authoring` (`DEA-01`..`DEA-18` — implementada e validada nos testes; captura Tracy headless pendente).
- `water-resting-state` (`WRS-06` — documentação consolidada do sistema de fluidos pendente).
- `conservative-fluids` (`FLU-01`..`FLU-17` implementadas e validadas em build/testes/SPIR-V; `FLU-18` replay `--full-teardown` + captura Tracy pendente; `ADR-FL1`).

*`modding-standard-suite` (`MSS-01`..`MSS-24` — `.vpack` v10, regras stateless, guards síncronos, `ChunkTicker` de 5 domínios, mobs modulares/aéreos, explosões multi-tick ray-marched, `FuelBurner`/`LightAnimator`, 13 tickers padrão e migração de `mods/core`) foi concluída e validada em `docs/especificacoes/modding-standard-suite/`.*

## Observabilidade e Qualidade

*Todos os itens desta seção (`BLK-04`, `BLK-23`, `BLK-24`, `BLK-26`, `BLK-27`, `BLK-42`, `BLK-48`) foram concluídos em `docs/obsidian/especificacoes/observabilidade-e-qualidade/`.*

## Regras

1. Todo item futuro entra aqui com ID único `BLK-XX`.
2. Ao iniciar uma feature, mover o item para `docs/obsidian/especificacoes/<slug>/plan.md` + `tasks.md` e remover/atualizar a entrada aqui.
