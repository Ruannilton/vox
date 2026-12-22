---
id: backlog
titulo: Backlog consolidado
tipo: tracking
ultima_atualizacao: 2026-12-20
---

# Backlog consolidado

Lista única do que ainda precisa ser implementado na Vox Engine. Itens saem daqui quando viram diretório de feature em `docs/obsidian/especificacoes/<slug>/` (com `plan.md` e `tasks.md`).

## Render e Shading

| ID | Item | Notas |
| --- | --- | --- |
| BLK-02 | **PBR Cook-Torrance real** | Amostrar `roughness`/`metallic` reais no fragment (hoje Lambert + emissão com roughness dummy) |
| BLK-08 | **Rotação yaw × UV direcional** | Suportar unwraps simétricos à rotação ou templates por rotação para texturas direcionais |
| BLK-09 | **Normais e tangentes por atributo** | Substituir derivadas de tela nos templates; pré-requisito de normal mapping |
| BLK-29 | **Translucidez real (vidro, água)** | Blending com ordenação de transparência (OIT ou por chunk); hoje só cutout opaco |
| BLK-30 | **Alpha-to-coverage para folhagem** | Depende de MSAA na pipeline |
| BLK-47 | **Fog de distância no horizonte coarse LOD** | Suavizar transição e flicker distante no anel coarse |
| BLK-49 | **Visibility Buffer na passagem primária (Fase 3)** | Emitir VisID 64-bit (`R32G32_UINT`) na passagem primária para blocos opacos e resolver materiais em compute alimentando o G-Buffer mínimo de guias + Wavefront RayGen; depende de `vram-gbuffer-wavefront-pt` e justifica-se com `BLK-02`/`BLK-09` |

## Mundo e Streaming

| ID | Item | Notas |
| --- | --- | --- |
| BLK-03 | **Auditoria de overflow `i32` em distâncias** | Caminhos quentes já usam `i64`; auditar cálculos restantes |
| BLK-05 | **Plateaus longos do streaming entre execuções** | Investigar comportamento intermitente de cadência de streaming |
| BLK-10 | **Chunk editado até ficar 100% ar → `EMPTY`** | Transitar chunk esvaziado por edição para `EMPTY` e liberar o slot |
| BLK-11 | **Atalho CPU "provavelmente vazio" por teto de worldgen** | Complemento ao `EMPTY` empírico sem gerar na GPU |
| BLK-12 | **Reconfigurar raios de streaming em runtime** | Alterar raios sem reiniciar a aplicação (drenar/recarregar mundo) |
| BLK-32 | **Alinhar `heights` do mirror abaixo de `y = 0`** | Garantir consistência entre `heights` exportado e ocupação densa em chunks sub-zero |
| BLK-CPU-POST | **Pós-processamento 3D pós-voxels na CPU** | Etapa opcional `CpuPostProcessing` para regras que precisem inspecionar o volume 3D gerado antes da exposição ao render/física |

## Assets, Mods e Ferramentas

| ID | Item | Notas |
| --- | --- | --- |
| BLK-15 | **Atlas interno por face / texturas por face avançadas** | Depende de `BLK-08` |
| BLK-17 | **Hot-reload de assets e mods em runtime** | Recarregar `.vpack`/texturas/templates sem reiniciar |
| BLK-31 | **Probabilidade de spawn de plantas configurável** | Mover constante `10%` do shader para configuração por bioma/`.vpack` |

*`BLK-43`, `BLK-WG-STUDIO`, `BLK-44` e `BLK-46` (shaders Slang de worldgen por mod/bioma e editor visual no Vox Mod Studio) foram concluídos em `docs/obsidian/especificacoes/worldgen-slang-mods/` e `docs/obsidian/especificacoes/vmod-studio/`. A unificação dos eventos de runtime de estruturas/multiblocos no runtime ECS WASM (`multiblock-events-ecs`) foi implementada em `docs/obsidian/especificacoes/multiblock-events-ecs/` (validação final `MBE-10` pendente).*

## Gameplay, ECS e Física

| ID | Item | Notas |
| --- | --- | --- |
| BLK-18 | **Replay determinístico bit-exato** | Garantir determinismo estrito para regressão visual automatizada |
| BLK-19 | **Console interativo na UI (`vox-ui`)** | Executar comandos em runtime sobre o `EventBus` / `EcsWorld` |
| BLK-20 | **Gamepad e coalescência de `MouseMove` em gravações** | Reduzir volume de eventos gravados e adicionar suporte a controle |
| BLK-21 | **Comandos de sensibilidade e velocidade** | `SetMouseSensitivity` e `SetMoveSpeed` configuráveis em runtime |
| BLK-22 | **Save/serialização persistente de mundo e estruturas** | Persistir edições, estruturas e `pending_chunk_mutations` (`TODO(BLK-22)`) |
| BLK-45 | **Entidades voxel dinâmicas com queda livre e rotação 3D** | Corpos `rapier3d` dinâmicos para sub-estruturas desconectadas (`multiblock_find_disconnected_bfs6`) |
| BLK-50 | **Mobs Etapa 2: Pipeline visual, rig/malha no `.vmod`/`.vpack` e Asset Baker GPU (`mob-visual-pipeline`)** | Formato agnóstico (`rig.json` + peças `.vmesh`/cuboides com suporte a frames de stop-motion), Asset Baker adaptativo em Rust com cache em `bin/cache/mobs/`, meshlets `single_bone_id`, `BoneTransform` (32 B) / `PoseSSBO` em *rest pose*, compute culling frustum + Hi-Z de 1 fase e sombra de contato (*blob shadow*), evoluindo o passe proxy de `mob-ai-core` |
| BLK-51 | **Mobs Etapa 3: Animação híbrida, ponte IA→Animação e extensibilidade WASM (`mob-hybrid-animation`)** | Clipes TRS + stop-motion 3D (`packed_frames[2]`), avaliação de pose interpolada + camada procedural (*look-at*, 2-bone IK, *spring*), controlador reativo lendo `MobAnimationIntent`, exposição de componentes POD + `MobSensors` na `vox-mod-abi`/`vox-mod-sdk` com *staggering* no `wasm_ecs_runtime.rs`, e otimizações sob demanda via Tracy (`ActiveMicroPart`, proxies de sombra em `wf_shadow_traverse`); depende de `BLK-50` |

*A Etapa 1 de mobs (comportamental — física multi-mob, A\* 3D time-sliced, Utility AI nativa e proxy de cubos coloridos no Thin G-Buffer) está especificada em `docs/obsidian/especificacoes/mob-ai-core/`.*

## Observabilidade e Qualidade

*Todos os itens desta seção (`BLK-04`, `BLK-23`, `BLK-24`, `BLK-26`, `BLK-27`, `BLK-42`, `BLK-48`) foram concluídos em `docs/obsidian/especificacoes/observabilidade-e-qualidade/`.*

## Regras

1. Todo item futuro entra aqui com ID único `BLK-XX`.
2. Ao iniciar uma feature, mover o item para `docs/obsidian/especificacoes/<slug>/plan.md` + `tasks.md` e remover/atualizar a entrada aqui.
