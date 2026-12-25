# fluid-system-hardening — Plano

## 1. Objetivo

Corrigir os defeitos estruturais do sistema de fluidos identificados no diagnóstico de auditoria: eliminar criação e perda de água entre chunks e na borda do oceano, unificar o modelo de pressão hidrostática entre solver/hidratação/oceano/equilíbrio, eliminar ciclos do D8 e resíduos de `flow_xz`, integrar corretamente worker/física/corpos/nascentes/hidrologia deslizante, adicionar o solver de equilíbrio fatiado para lagos e vasos comunicantes, e substituir o shading de debug por um passe dedicado de água alinhado ao Macro.

## 2. Escopo

- **Baseline e proteção**: commit do estado atual em branch própria e atualização do assert de `RtGlobals` (`384` → `400` B).
- **Conservação entre chunks**: estado `FluidChunkStorage::Drained`, restauração do `DormantFluidStore` dentro de `ensure_dense_page` com `boundary_flags`/`body_id`, retenção de entradas vazias para chunks drenados, `FluidCommand::RehydrateChunk`, hidratação prévia em `AddMass`, backpressure de slots GPU (sem descarte de uploads) e validação de IDs em `add_mass`.
- **Modelo único de pressão**: `hydrostatic_mass` e `stable_bottom_mass` em `i64` (compressão corrigida), relaxação vertical `(flux / 2).max(1)` em água submersa e borda do oceano bidirecional (completa e retira excesso).
- **Correnteza, mistura e hidrologia D8**: teto do DMP liberado perto de drenos (`drain_dist < 16`), decaimento de `flow_xz` marcando páginas sujas, bloqueio de mistura de `fluid_id` distintos, `priority_flood` com `(drain_parent, visit_order)`, ponderação diagonal `10/7` no D8 e `classify_lakes` com 8 vizinhos.
- **Integração do worker e física**: snapshot de leitura publicado por `Arc` atômico (sem `try_read` falhando por contenção), fallback Macro em `sample_at`, hidrologia por janela deslizante ao redor da câmera, injeção de nascentes em `head_y - 1` apenas em chunks já simulados, integração segura de `WaterBodyRegistry` e uso de `aquatic_step_cost` nos mobs.
- **Solver de equilíbrio (`voxel_fluid_equilibrium.rs`)**: plano de repouso fatiado com compressão por camada, aceitando água conexa/apoiada acima do nível final, gatilho para corpos dormentes fora do nível e cancelamento em caso de alteração de massa.
- **Macro e shading dedicado**: supressão do Macro por `(cx, cy, cz)` incluindo `Drained` e dormentes, função única de onda Macro/Meso, `FluidShadingParams` separado na GPU (preservando `FluidDefinition` 64 B do `.vpack`) e ordem de renderização `opacos → translúcidos submersos → água → translúcidos à frente` com amostragem pontual de `depth`.
- **Higiene de documentação**: alinhar `docs/especificacoes/conservative-fluids/tasks.md` removendo `[x]` de itens não despachados (`FLU-12`..`FLU-14` e partes de `FLU-08`, `FLU-09`, `FLU-15`).

### Não escopo

- Persistência em disco entre sessões (`BLK-22`).
- Reações químicas entre fluidos distintos (ex.: água + lava → obsidiana).
- Refração screen-space por ray-march e cáusticas volumétricas completas.
- Despacho ativo de Coarse LOD de fluidos e partículas balísticas Micro (ficam fora desta entrega de estabilização; apenas corrigir o status em `conservative-fluids/tasks.md`).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - **Engine CPU**: `crates/vox-engine/src/{voxel_fluid.rs,voxel_fluid_equilibrium.rs,voxel_fluid_worker.rs,voxel_fluid_bodies.rs,voxel_fluid_gpu.rs,voxel_hydrology.rs,voxel_worker.rs,voxel_types.rs,voxel_gpu.rs,voxel_gpu_pipelines.rs,voxel_gpu_uploads.rs,render_graph_bridge.rs,ecs.rs,mob_nav.rs,wasm_ecs_runtime.rs,config.rs}`.
  - **Shaders Slang**: `src/assets/shaders/{fluid_render.slang,render.slang}` e `src/assets/shaders/lib/gpu_types.slang`.
  - **Simuladores Python**: `tools/sim/{fluid_sim.py,hydrology_sim.py}`.
- **Estruturas, componentes e interfaces**:
  - `FluidChunkStorage`: `{ Empty, Drained, UniformStatic { ... }, Dense(usize) }`.
  - `DormantFluidRun`: adicionar `boundary_flags: u8` e `body_id: u32`; `DormantFluidStore` mantém entrada vazia (`Vec::new()`) para chunks `Drained`.
  - `FluidCommand`: adicionar `RehydrateChunk { coord: ChunkCoordinate }`.
  - `FluidBridge`: substituir `RwLock<FluidReadSnapshot>` por publicação de `Arc<FluidReadSnapshot>` imutável (ou `arc_swap`/mutex de troca de ponteiro apenas na escrita) + fallback Macro em `sample_at`.
  - `hydrostatic_mass(head_mass: i32) -> i32` e `stable_bottom_mass(total: i32) -> i32` (aritmética `i64` sem overflow).
  - `FluidEquilibriumPlan` em `voxel_fluid_equilibrium.rs`: cálculo fatiado e aplicação com orçamento de `128` unidades por célula de superfície (mínimo `256`).
  - `priority_flood` retornando `(filled, drain_parent, visit_order)`; D8 ponderado (`10` cardinal, `7` diagonal).
  - `FluidShadingParams` (GPU-only): absorção, espalhamento e rugosidade; `FluidDefinition` (64 B em `crates/vox-vpack/src/types.rs`) permanece inalterada.
  - `RtGlobals`: assert de tamanho atualizado para `400` B.
  - `FLUID_GPU_SLOTS_DEFAULT`: elevar de `128` para `256` (~+17 MiB VRAM), equiparando a `max_dense_pages = 256`.
  - Supressão Macro: chave `(cx, cy, cz)` contendo `Dense`, `Drained` e chunks no `DormantFluidStore`.
- **Invariantes e limites**:
  - Conservação exata de massa ($\sum \Delta m = 0$) em drenagem, unload/reload, toque em vizinho e aplicação do plano de repouso.
  - Zero mistura de `fluid_id` distintos em fluxos verticais/horizontais.
  - `add_mass`: remover com `fluid_id = 0` preserva o ID existente; somar fluido diferente retorna `0`; ABI WASM `world_fluid_add_mass` documentada como "pedido aceito na fila".
  - Um toque no oceano aberto dorme em `<= 16` substeps ocupando `1` página; nível do mar nunca sobe.
  - `0` ciclos no D8 nas 4 orientações espelhadas; `0` células dormindo com `flow_xz != [0, 0]`.
  - Orçamento alvo de simulação: `<= 12,5 ms` por substep (4 substeps a 20 Hz).
  - `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`), `untracked_frees = 0` (`--full-teardown`) e zero comentários no código exceto documentação de máscara de bit (`AGENTS.md`).

## 4. Fases

- **Fase 0 — Baseline e Proteção do Estado Atual (`FLH-01`)**: salvar o trabalho local em branch própria, ajustar assert de `RtGlobals` para `400` B e corrigir status em `conservative-fluids/tasks.md`.
- **Fase 1 — Conservação entre Chunks e Integridade de API (`FLH-02`..`FLH-05`)**: `FluidChunkStorage::Drained`, `DormantFluidStore` completo, `RehydrateChunk`, `AddMass` com hidratação prévia, backpressure de slots GPU (`256` slots) e guarda de `fluid_id` em `add_mass`.
- **Fase 2 — Modelo Único de Pressão Hidrostática (`FLH-06`..`FLH-08`)**: `hydrostatic_mass`/`stable_bottom_mass` em `i64`, relaxação vertical em água submersa e borda do oceano bidirecional.
- **Fase 3 — Correnteza, Mistura de Fluidos e Hidrologia D8 Sem Ciclos (`FLH-09`..`FLH-11`)**: teto DMP perto de drenos, decaimento de `flow_xz` marcando página suja, bloqueio de mistura de IDs, `priority_flood` com `drain_parent`/`visit_order`, D8 ponderado `10/7` e `classify_lakes` 8-vizinhos.
- **Fase 4 — Integração do Worker, Física Aquática, Hidrologia Deslizante e Corpos d'Água (`FLH-12`..`FLH-15`)**: `Arc<FluidReadSnapshot>` + fallback Macro, hidrologia por janela deslizante, nascentes em `head_y - 1`, `WaterBodyRegistry` cross-chunk e `aquatic_step_cost` nos mobs.
- **Fase 5 — Solver de Equilíbrio para Lagos e Vasos Comunicantes (`FLH-16`..`FLH-17`)**: `voxel_fluid_equilibrium.rs` fatiado com compressão por camada e atualização do simulador `tools/sim/fluid_sim.py`.
- **Fase 6 — Alinhamento Macro/Meso, Shading Dedicado e Gate Final (`FLH-18`..`FLH-20`)**: supressão Macro por `(cx, cy, cz)`, onda contínua, `FluidShadingParams` + passe dedicado de água com amostragem pontual de `depth`, validação `spirv-val`, `0 VUIDs`, `untracked_frees = 0` e captura Tracy.

## 5. Critérios de Aceite

1. Lago de `3.072` blocos drenado + `1` bloco no chunk vizinho permanece com `1` bloco; sair e voltar restaura exatamente a mesma massa (incluindo `boundary_flags` e `body_id` de oceano).
2. Um toque no oceano aberto dorme em `<= 16` substeps com `1` página; buraco `3×3×3` no fundo do mar dorme em `1` página sem bombear água acima de `sea_level`.
3. `0` ciclos no D8 nas 4 orientações espelhadas do terreno de teste (`9.409` células com saída válida); `0` células dormindo com `flow_xz` residual.
4. Tubo em U (`20` blocos) nivela em `~7,27 / 7,27`; lago `64×64` fecha com desnível `0` e massa exata sem brigar com o autômato.
5. Lago drenado desaparece visualmente no Macro e no Meso; `fluid_render.spv` e `render.spv` passam em `spirv-val --target-env vulkan1.4`.
6. `cargo test -p vox-engine --lib` (incluindo `test_gpu_struct_abi_layouts` com `RtGlobals == 400`), `python tools/sim/fluid_sim.py` e `python tools/sim/hydrology_sim.py` passam 100%.
7. Replay `--full-teardown` registra `0 VUIDs` e `untracked_frees = 0`; captura Tracy comparada com o baseline anterior.
