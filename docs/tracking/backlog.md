---
id: backlog
titulo: Backlog consolidado
tipo: tracking
ultima_atualizacao: 2026-12-29
---

# Backlog consolidado

Lista única do que ainda precisa ser implementado na Vox Engine. Itens saem daqui quando viram diretório de feature em `docs/especificacoes/<slug>/` (com `plan.md` e `tasks.md`).

## Render e Shading

### Correção

| ID | Item | Notas |
| --- | --- | --- |
| BLK-89 | **Linha fina na água vista do alto** | No lago `(1728, 576)` aparece uma linha branca de 1 pixel e pontos alinhados; conferir se é a emenda entre a malha distante e a dos chunks simulados |
| BLK-124 | **`--validation` não liga a validação de sincronização** | `crates/vox-engine/src/vulkan/context.rs` procura `VK_EXT_validation_features` só nas extensões do loader, mas quem a oferece é a camada de validação; o pedido é descartado sem aviso. Contorno: `VK_LAYER_VALIDATE_SYNC=1` |

### Otimização

| ID | Item | Notas |
| --- | --- | --- |
| BLK-49 | **Visibility Buffer na passagem primária** | Emitir VisID 64-bit (`R32G32_UINT`) para blocos opacos e resolver materiais em compute, justificado junto com `BLK-09`. Adiado em 2026-12-27: a passagem primária custa 0,30 de 4,02 ms de GPU; reavaliar acima de 1 ms, de 20% do quadro ou com normal mapping |

### Feature

| ID | Item | Notas |
| --- | --- | --- |
| BLK-09 | **Normais e tangentes por atributo** | Substituir derivadas de tela nos templates/malhas `.vmesh`; pré-requisito de normal mapping |

## Mundo e Streaming

### Correção

| ID | Item | Notas |
| --- | --- | --- |
| BLK-95 | **Chunks sem gerar por causa das exportações do mirror** | Em `voxel_worker.rs`, as exportações passam na frente da geração; a 51 mil blocos da origem, 9 chunks ficaram em `generating`, com e sem mundo salvo. Só visto na nuvem, com placa simulada; conferir no PC |

### Otimização

| ID | Item | Notas |
| --- | --- | --- |
| BLK-120 | **Migrar sistemas CPU restantes para o `JobSystem`** | Evoluções internas pendentes após `environment-jobs-migration`: solver de fluidos (`step_simulation_with_seeder`) em 2 fases (*map* → *reduce* ordenado), `audit_sleeping_frontiers`, `solid_sources.snapshot`, `chunk_ticker`, `flora_tickers`, `voxel_sky_exposure`/`voxel_light` e `voxel_entity_light` |
| BLK-121 | **Padronização PT→EN cross-layer de `BiomeGlobals`, `BiomeDefinition` e `BiomeNoiseLayer`** | Renomear campos em português (`semente`, `num_biomas`, `forca_distorcao`, etc.) em `crates/vox-vpack/src/types.rs` em conjunto com shaders Slang (`mods/core/worldgen/*.slang`), ferramentas Odin (`tools/vpack/*.odin`) e simuladores Python (`tools/sim/*.py`) |
| BLK-122 | **Endurecimento incremental pós-`rust-code-quality`** | Aprofundar a subdivisão de passes de `record_world_and_ui_frame` em `crates/vox-engine/src/render_graph_bridge/`, agrupar parâmetros restantes com `#[allow(clippy::too_many_arguments)]` (incluindo `render_graph_bridge/commands.rs`), formatar o workspace completo e endurecer `cargo fmt --check` e `cargo clippy -- -D warnings` no CI |

### Feature

| ID | Item | Notas |
| --- | --- | --- |
| BLK-CPU-POST | **Pós-processamento 3D pós-voxels na CPU** | Etapa opcional `CpuPostProcessing` para regras que precisem inspecionar o volume 3D gerado antes da exposição ao render/física |

## Assets, Mods e Ferramentas

### Correção

| ID | Item | Notas |
| --- | --- | --- |
| BLK-90 | ~~`extract_tracy_data.py` falha com `-nan(ind)`~~ | Resolvido em `profiling-suite` (`PRF-02`): `parse_finite_float` trata `nan`/`inf` como zero |

### Otimização

| ID | Item | Notas |
| --- | --- | --- |
| BLK-94 | **Colisão lenta com o jogador preso na rocha** | Dentro de rocha sólida, cada passo do controlador do jogador custa de 1 a 10 ms na thread principal, contra cerca de 0,01 ms no chão. Aparece em teleporte para dentro do terreno. Ideia: tirar o jogador da rocha, como já acontece ao carregar um save (`RestoredPlayerUnstuck`) |

### Feature

| ID | Item | Notas |
| --- | --- | --- |
| BLK-17 | **Hot-reload de assets e mods em runtime** | Recarregar `.vmod`/`.vpack`, texturas, rigs/mobs e módulos WASM sem reiniciar a engine |
| BLK-123 | **Aviso ao fechar o Mod Studio** | A janela fecha sem perguntar quando há alterações não salvas (visto em 2026-12-31) |
| BLK-66 | **Instalador e distribuição do launcher** | Entregar launcher, jogo, `slangc` e ferramentas do Mod Studio a jogadores sem o repositório |
| BLK-67 | **Baixar e atualizar mods pela internet** | Origem de mods, verificação e atualização dentro do launcher |
| BLK-70 | **Erros estruturados do `vox-pack`** | Trocar o texto de `stderr` por um formato que aponte mod e arquivo |
| BLK-72 | **Mais ações para mundos salvos** | Renomear, duplicar, exportar e mostrar miniatura no launcher |

## Gameplay, ECS e Física

### Correção

| ID | Item | Notas |
| --- | --- | --- |
| BLK-92 | **Resto de luz no Surface Cache ao apagar a tocha** | Em sala fechada, apagar a tocha do jogador deixa um brilho avermelhado fraco (4 de 255) que não some; investigar faces fora da tela, lidas pelos raios sem serem recalculadas |
| BLK-93 | **Ajustes finos de luz em ambientes fechados** | `gi_quality = reduced` ainda mostra granulação fina e pontos claros em alguns tijolos; a água em cavernas ainda reflete o céu |

### Feature

| ID | Item | Notas |
| --- | --- | --- |
| BLK-18 | **Replay determinístico bit-exato** | Garantir determinismo estrito para regressão visual automatizada |
| BLK-19 | **Console interativo na UI (`vox-ui`)** | Executar comandos em runtime sobre o `EventBus` / `EcsWorld` (teleporte, spawn de mobs, debug); as consultas de leitura já existem em `debug-web-api` |
| BLK-20 | **Gamepad e coalescência de `MouseMove` em gravações** | Reduzir volume de eventos gravados e adicionar suporte a controle |
| BLK-21 | **Comandos de sensibilidade e velocidade** | `SetMouseSensitivity` e `SetMoveSpeed` configuráveis em runtime |
| BLK-45 | **Entidades voxel dinâmicas com queda livre e rotação 3D** | Instanciar corpos `rapier3d` dinâmicos e render para sub-estruturas desconectadas retornadas por `MultiblockRegistry::find_disconnected_bfs6` |
| BLK-60 | **Queda d'água entre patamares de rio** | Desenhar a água caindo de um patamar para o outro nos rios em encosta |
| BLK-115 | **Animais selvagens que se aproximam de quem anda devagar** | Parte que faltou da interação INT-12 do [core-living-world](../especificacoes/core-living-world/plan.md): hoje só os domésticos chegam perto |
| BLK-116 | **Estruturas pequenas que podem se sobrepor** | Duas estruturas comuns em células vizinhas de 16 blocos podem ocupar o mesmo lugar |
| BLK-117 | **Texturas do `core` de origem não confirmada** | Refazer as listadas em [texturas-do-core](../obsidian/texturas-do-core.md) antes de distribuir o jogo |
| BLK-118 | **Subir por escadas de mão e cipós** | A engine não tem escalada; as casas na árvore usam degraus |

## evolucao

O que a engine precisa ganhar para o [mod `core` planejado](../especificacoes/00-requisitos-mod-core.md) ser possível. O conteúdo do mod é feito em [core-living-world](../especificacoes/core-living-world/plan.md), sem esperar os itens adiados. Cada item já tem `plan.md` e `tasks.md`; o andamento está no `## Estado` do `tasks.md`. A ordem dos grupos é a sugerida.

### Atmosfera

| ID | Item | Plano | Depende de | Notas |
| --- | --- | --- | --- | --- |
| BLK-102 | **Som do jogo** | [game-audio](../especificacoes/game-audio/plan.md) | `BLK-105`, `BLK-96`, `cpu-job-system` | Áudio híbrido CPU-side (procedural + `.ogg`), orientado a eventos e triggers por bounding box, acústica espacial no `JobSystem` e autoria no `Vox Mod Studio` |
| BLK-100 | **Estações do ano** | [seasons](../especificacoes/seasons/plan.md) | `BLK-96`, `BLK-99`, `BLK-109` | 4 estações mudando cores, floradas e crescimento. **Adiado pelo Ruan em 2026-12-27** |

### Jogador

| ID | Item | Plano | Depende de | Notas |
| --- | --- | --- | --- | --- |
| BLK-104 | **Ponto inicial do jogador** | [player-start-location](../especificacoes/player-start-location/plan.md) | `BLK-105` | Mundo novo começa em bioma acolhedor e chão seco. Hoje é sempre a coluna `(0, 0)`. **Adiado pelo Ruan em 2026-12-27** |
| BLK-112 | **Usar blocos** | [block-interaction](../especificacoes/block-interaction/plan.md) | `BLK-08` | Ação de usar: portas, portões, lanternas e interações de mods. **Adiado pelo Ruan em 2026-12-27** |
| BLK-113 | **Vida e perigos do jogador** | [player-vitals](../especificacoes/player-vitals/plan.md) | `BLK-107`, `BLK-104` | Vida, dano, renascimento e modo pacífico. **Adiado pelo Ruan em 2026-12-27** |
| BLK-114 | **Itens, coleta e inventário** | [inventory-items](../especificacoes/inventory-items/plan.md) | `BLK-112` | Itens, coleta, inventário, baús e recompensas. **Adiado pelo Ruan em 2026-12-27** |

Cuidados comuns:

- Vários itens mudam o `.vpack` (hoje na versão 15), a ABI dos mods, `LightGlobals` e o save. Quem implementar usa a próxima versão ou seção livre na `main`, e só um item por vez mexe em cada formato.

## Especificações com tasks em aberto

O que falta em features já iniciadas, quase sempre validação e documentação.

- `rotated-block-textures` (`BLK-08` — implementada; falta validar no jogo, medir e atualizar `tasks.md` / documentação).
- `terrain-adaptation` (`BLK-103` — implementada; falta validar no jogo, medir e atualizar `tasks.md` / documentação).
- `growth-conditions` (`BLK-109` — implementada; falta validar no jogo, medir e atualizar `tasks.md` / documentação).
- `block-provenance` (`BLK-110` — implementada; falta validar no jogo, medir e atualizar `tasks.md` / documentação).
- `day-night-cycle` (`BLK-96` — código na `main`; falta `DNC-08`: captura visual/Tracy, `--validation --full-teardown` e documentação).
- `mob-biome-spawning` (`BLK-105` — código na `main`; falta validar no jogo, abrir o formulário no Mod Studio `MBS-06` e medir `MBS-07`).
- `mob-lifecycle` (`BLK-106` — código na `main`; falta validar no jogo e medir `MLC-07`).
- `mob-behavior-actions` (`BLK-107` — código na `main`; falta validar no jogo e medir `MBA-08`; no Mod Studio, os componentes novos usam o editor genérico e o simulador não trata `SPAWN_MOB`).
- `mob-aquatic-locomotion` (`BLK-108` — código na `main`; falta validar no jogo e medir `MAQ-06`).
- `underground-life` (`BLK-111` — código na `main`; falta validar no jogo e medir `UGL-07`; o terreno distante não mostra as entradas).
- `biome-tint` (`BLK-99` — código na `main`; falta validar no jogo e medir `BTN-08`).
- `sky-clouds` (`BLK-97` — código na `main`; falta validar no jogo e medir `SKC-07`).
- `ground-fog` (`BLK-98` — código na `main`; falta validar no jogo e medir `GFG-07`).
- `ambient-particles` (`BLK-101` — código na `main`; falta validar no jogo e medir `APT-07`).
- `wind-simulation` (`BLK-119` — código na `main`; falta validar no jogo e medir `WND-13`, e decidir o ventilador `WND-12`).
- `game-audio` (`BLK-102` — runtime e sons do `core` implementados; falta ouvir no PC `AUD-16` e conferir no Windows as telas do Mod Studio `AUD-11` a `AUD-13`; os sons atuais são provisórios e darão lugar a faixas autorais).
- `core-living-world` (build feito; falta o teste no jogo pelo Ruan e marcar as tasks de conferência).
- `conservative-fluids` (o passo das partículas, `FLU-12`, e a água no LOD coarse, `FLU-13` e `FLU-14`, têm pipelines criados que o frame graph não grava; o Modo Reservatório de `FLU-08` não é chamado pelo jogo; corpos `rapier3d` não têm empuxo, `FLU-15`; conferir `FLU-09`; replay `--full-teardown` e captura Tracy, `FLU-18`).
- `game-launcher` (`GLN-05`, `GLN-07`..`GLN-10`, `GLN-12`, `GLN-15`..`GLN-17` — validações no PC e medições).
- `world-saves` (`WSV-07` — conferir o clique em `Salvar mundo` no jogo).
- `debug-web-api` (`DWA-09` — diferença de tempo de quadro e memória).
- `cull-vizinho-faces-internas` (`T7`..`T9` — validação final).
- `edited-chunk-to-empty` (`ECE-07` — replay `--full-teardown`, captura Tracy e documentação).
- `event-routing` (`EVR-10` — gates finais e documentação).
- `multiblock-events-ecs` (`MBE-10` — validação final).
- `surface-cache-gi` (`SCGI-14` — benchmark Tracy comparativo e documentação).
- `fluid-system-hardening` (`FLH-20` — validação final, captura Tracy e documentação).
- `fluid-visual-smoothness` (`FVS-05` — documentação).
- `water-resting-state` (`WRS-06` — documentação consolidada dos fluidos).
- `volumetric-translucent-opacity` (`VTO-06`, `VTO-07` — validação final e documentação).
- `runtime-streaming-reconfig` (`RSR-05`..`RSR-07` — testes, validação com captura Tracy e documentação).

## Regras

1. Todo item futuro entra aqui com ID único `BLK-XX`, na subseção `Correção`, `Otimização` ou `Feature` da sua categoria.
2. Ao iniciar uma feature, mover o item para `docs/especificacoes/<slug>/plan.md` + `tasks.md` e remover/atualizar a entrada aqui. Exceção: os itens da seção `evolucao` são planejados antes e ficam aqui até a conclusão.
3. Item concluído sai da lista; o registro fica na especificação da feature.
