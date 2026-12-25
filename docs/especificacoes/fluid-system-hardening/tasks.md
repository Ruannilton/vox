# fluid-system-hardening — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Cada fase deve fechar em um commit independente que compila e passa nos testes sozinho.
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 0 — Baseline e Proteção do Estado Atual

- [x] **FLH-01 — Salvar estado atual em branch dedicada e atualizar assert de `RtGlobals`**
  - **Depende de**: —
  - **Escopo**: criar branch para proteger o trabalho local de fluidos; atualizar o assert de `size_of::<RtGlobals>()` em `crates/vox-engine/src/voxel_types.rs` de `384` para `400` (decorrente dos dois campos `fluid_globals_address` e `fluid_reserved`); ajustar os checkboxes falsamente marcados como `[x]` em `docs/especificacoes/conservative-fluids/tasks.md` (`FLU-12`..`FLU-14` e partes pendentes de `FLU-08`, `FLU-09`, `FLU-15`).
  - **Validação**: `cargo test -p vox-engine --lib -- voxel_types` passa sem falhas e branch contém commit de baseline.

## Fase 1 — Conservação entre Chunks e Integridade de API

- [x] **FLH-02 — Introduzir `FluidChunkStorage::Drained` e estender `DormantFluidStore`**
  - **Depende de**: `FLH-01`
  - **Escopo**: em `crates/vox-engine/src/voxel_fluid.rs`, adicionar variante `FluidChunkStorage::Drained`; alterar `step_simulation_with_seeder` para liberar páginas vazias para `Drained` (nunca `Empty`); fazer `hydrate_chunk_from_hydrology` retornar `false` para `Drained`; estender `DormantFluidRun` com `boundary_flags: u8` e `body_id: u32`; manter entradas vazias em `DormantFluidStore` para chunks `Drained` (não remover a chave quando `runs.is_empty()`).
  - **Validação**: teste unitário drenando lago de `3.072` blocos, colocando `1` bloco no chunk vizinho e verificando que a massa total permanece `1`.

- [x] **FLH-03 — Restaurar runs dormentes em `ensure_dense_page` sem perda com pool cheio**
  - **Depende de**: `FLH-02`
  - **Escopo**: em `crates/vox-engine/src/voxel_fluid.rs`, criar `restore_dormant_runs(coord, page_index)` chamado dentro de `ensure_dense_page` nos braços `Empty | Drained | None` somente **após** alocar a página do pool (`free_pages.pop()?`). Remover a remoção prematura do store em `hydrate_chunk` quando o pool está cheio.
  - **Validação**: teste unitário com `max_dense_pages = 1` comprovando que falha de alocação preserva os runs no `DormantFluidStore` e que `add_mass` após reload restaura os runs e `boundary_flags`.

- [x] **FLH-04 — Ligar `RehydrateChunk`, hidratação em `AddMass` e backpressure de slots GPU**
  - **Depende de**: `FLH-03`
  - **Escopo**: adicionar `FluidCommand::RehydrateChunk { coord }` em `crates/vox-engine/src/voxel_fluid_worker.rs` e enviá-lo de `crates/vox-engine/src/voxel_worker.rs` quando o chunk ficar `MirrorPageState::Materialized`; hidratar pela hidrologia antes de somar em `FluidCommand::AddMass`; em `crates/vox-engine/src/voxel_fluid_gpu.rs`, devolver `Upsert` à fila quando faltar slot (sem sobrescrever delta mais novo do mesmo chunk) e elevar `FLUID_GPU_SLOTS_DEFAULT` para `256` em `crates/vox-engine/src/config.rs`.
  - **Validação**: teste unitário de backpressure de `gpu_deltas` sem descarte e `cargo test -p vox-engine --lib -- config voxel_fluid`.

- [x] **FLH-05 — Endurecer `add_mass` e contrato WASM `world_fluid_add_mass`**
  - **Depende de**: `FLH-02`
  - **Escopo**: em `crates/vox-engine/src/voxel_fluid.rs`, ao remover massa com `fluid_id == 0` preservar o `fluid_id` existente da célula; ao somar fluido diferente do já presente retornar `0` sem misturar nem criar célula com `mass > 0 && fluid_id == 0`. Em `crates/vox-engine/src/wasm_ecs_runtime.rs`, documentar/alinhar retorno de `world_fluid_add_mass` como indicação de pedido enfileirado (não massa aplicada).
  - **Validação**: teste unitário cobrindo remoção com `fluid_id = 0` e adição conflitante de ID.

## Fase 2 — Modelo Único de Pressão Hidrostática

- [x] **FLH-06 — Unificar `hydrostatic_mass` e corrigir `stable_bottom_mass`**
  - **Depende de**: `FLH-05`
  - **Escopo**: em `crates/vox-engine/src/voxel_fluid.rs`, expor `pub(crate) fn hydrostatic_mass(head_mass: i32) -> i32` e reescrever `stable_bottom_mass(total: i32) -> i32` em aritmética `i64` (sem inversão de compressão: `total = 4096` deve dar fundo `2056` e topo `2040`).
  - **Validação**: teste unitário verificando `stable_bottom_mass(4096) == 2056`, monotonicidade e consistência com `hydrostatic_mass`.

- [x] **FLH-07 — Aplicar relaxação vertical em água submersa**
  - **Depende de**: `FLH-06`
  - **Escopo**: em `push_vertical_flux` (`crates/vox-engine/src/voxel_fluid.rs`), aplicar `let relaxed_flux = if bottom_mass >= FLUID_MASS_UNIT as i32 && top_mass > 0 { (flux / 2).max(1) } else { flux };`, mantendo queda livre com fluxo inteiro.
  - **Validação**: teste unitário de buraco `3×3×3` no fundo do mar dormindo em `1` página (sem oscilação infinita por 6.000 substeps).

- [x] **FLH-08 — Alinhar hidratação e borda bidirecional do oceano à mesma curva de pressão**
  - **Depende de**: `FLH-06`, `FLH-07`
  - **Escopo**: em `hydrate_chunk_from_hydrology`, inicializar cada célula com `hydrostatic_mass` da coluna acima em vez de `1024` fixo. Em `apply_boundary_conditions`, ajustar a borda oceânica para `hydrostatic_mass((sea_level - 1 - world_y) * 1024)` nos dois sentidos (completando e retirando excesso) e acordar o brick apenas se `abs(diff) > FLUID_VERTICAL_COMPRESSION_THRESHOLD`.
  - **Validação**: teste unitário: toque único no oceano aberto dorme em `<= 16` substeps ocupando `1` página; bacia fechada `32×32` com mar em `y = 20` mantém massa constante.

## Fase 3 — Correnteza, Mistura de Fluidos e Hidrologia D8 Sem Ciclos

- [x] **FLH-09 — Ajustar teto do DMP perto de drenos e decaimento de `flow_xz`**
  - **Depende de**: `FLH-08`
  - **Escopo**: em `step_simulation_with_seeder` (`crates/vox-engine/src/voxel_fluid.rs`), quando `dst_drain < FLUID_CURRENT_PULL_RANGE`, definir o teto do DMP como `max(max_lat_src, FLUID_MASS_UNIT)`. Antes de aplicar fluxos, decair `flow_xz` por `3/4` nas células dos bricks agendados marcando a página como suja quando houver alteração, e somar `1/4` do fluxo novo na origem e no destino.
  - **Validação**: teste unitário verificando `0` células dormindo com `flow_xz != [0, 0]` e tempo de drenagem de 90% reduzido.

- [x] **FLH-10 — Bloquear troca de massa entre `fluid_id` distintos**
  - **Depende de**: `FLH-09`
  - **Escopo**: em `push_vertical_flux` e `push_lateral_flux` (`crates/vox-engine/src/voxel_fluid.rs`), retornar imediatamente quando ambas as células tiverem fluido (`!= 0`) e `fluid_a != fluid_b`.
  - **Validação**: teste unitário com dois fluidos adjacentes mantendo separação estrita e conservação de cada ID.

- [x] **FLH-11 — Eliminar ciclos no D8 e viés diagonal em `voxel_hydrology.rs`**
  - **Depende de**: `FLH-01`
  - **Escopo**: em `crates/vox-engine/src/voxel_hydrology.rs`, alterar `priority_flood` para retornar `(filled, drain_parent, visit_order)`; em `compute_d8_and_accumulation`, usar `drain_parent[index]` em empates planos, ordenar acumulação por `(filled desc, visit_order asc)` e ponderar queda por distância (`10` cardinal / `7` diagonal); alterar `classify_lakes` para 8 vizinhos.
  - **Validação**: teste unitário nas 4 orientações espelhadas do terreno sintético comprovando `0` ciclos no D8 e todas as células alcançando saída; `python tools/sim/hydrology_sim.py` passa.

## Fase 4 — Integração do Worker, Física Aquática, Hidrologia Deslizante e Corpos d'Água

- [x] **FLH-12 — Publicar `Arc<FluidReadSnapshot>` imutável e fallback Macro em `sample_at`**
  - **Depende de**: `FLH-04`, `FLH-08`
  - **Escopo**: em `crates/vox-engine/src/voxel_fluid_worker.rs`, trocar `RwLock<FluidReadSnapshot>` por publicação de snapshot imutável via `Arc` (leitura nunca falha por contenção) e adicionar fallback na hidrologia quando o chunk não está no Meso, exceto se `Drained` ou presente no `DormantFluidStore`.
  - **Validação**: teste unitário de concorrência verificando que `sample_at` nunca retorna vazio durante empacotamento e respeita `Drained`.

- [x] **FLH-13 — Hidrologia por janela deslizante e remoção de oceano falso fora de `[-1024, 1024)`**
  - **Depende de**: `FLH-11`
  - **Escopo**: atualizar `crates/vox-engine/src/voxel_gpu_uploads.rs` e `crates/vox-engine/src/voxel_fluid_worker.rs` para carregar/evictar regiões de hidrologia ao redor da câmera em vez de fixar `[-2..=1]`. Em `fluid_render.slang`, retornar "sem dado" (não oceano) quando a região não estiver carregada.
  - **Validação**: teste unitário de carregamento/evicção fora de `[-1024, 1024)`.

- [x] **FLH-14 — Integrar nascentes seguras e corrigir `WaterBodyRegistry` antes de ligar**
  - **Depende de**: `FLH-08`, `FLH-12`
  - **Escopo**: injetar `SpringSource`s em `head_y - 1` apenas em chunks já simulados (sem alocar páginas densas longe do jogador). Em `crates/vox-engine/src/voxel_fluid_bodies.rs`, corrigir `label_chunk_and_merge` para unir corpos nas faces entre chunks, reaproveitar IDs e drenar `pending_events` em `voxel_fluid_worker.rs`.
  - **Validação**: testes unitários de fusão cross-chunk sem vazamento de IDs nem crescimento ilimitado de `pending_events`.

- [x] **FLH-15 — Ligar `aquatic_step_cost` no pathfinding de mobs**
  - **Depende de**: `FLH-12`
  - **Escopo**: integrar `aquatic_step_cost` (`crates/vox-engine/src/mob_nav.rs`) no cálculo de custo de rota dos mobs usando `FluidBridge::sample_at`.
  - **Validação**: teste unitário de `mob_nav` comprovando que mobs evitam água profunda quando há caminho seco equivalente.

## Fase 5 — Solver de Equilíbrio para Lagos e Vasos Comunicantes

- [x] **FLH-16 — Implementar `voxel_fluid_equilibrium.rs` fatiado com compressão por camada**
  - **Depende de**: `FLH-08`, `FLH-14`
  - **Escopo**: criar `crates/vox-engine/src/voxel_fluid_equilibrium.rs` implementando plano de repouso disparado quando um corpo dorme fora do nível: (1) coletar água conexa somando volume; (2) recusar apenas ar embaixo, mistura de fluidos, transbordo ou limite de células (aceitar água alta conexa e apoiada); (3) hidratar bacia incompleta antes de decidir; (4) buscar por binária a massa da camada superior usando `hydrostatic_mass` nas camadas abaixo e distribuindo resto inteiro exato; (5) aplicar com orçamento de `128` unidades/célula de superfície (mínimo `256`) fatiando o cálculo entre ticks; (6) cancelar se a massa total mudar. Para oceano aberto, usar alvo fixo em `sea_level` via `boundary_flags`.
  - **Validação**: testes unitários do tubo em U (`20` blocos → `~7,27 / 7,27`), lago `32×32` e lago `64×64` (desnível `0`, massa exata, reacordar dorme em `8` substeps sem mover).

- [x] **FLH-17 — Atualizar `tools/sim/fluid_sim.py` para exigir equilíbrio real no tubo em U**
  - **Depende de**: `FLH-16`
  - **Escopo**: ajustar o simulador Python `tools/sim/fluid_sim.py` para usar a mesma curva de pressão e exigir os dois lados do tubo em U nivelados dentro da tolerância.
  - **Validação**: `python tools/sim/fluid_sim.py` sai com código 0.

## Fase 6 — Alinhamento Macro/Meso, Shading Dedicado e Gate Final

- [x] **FLH-18 — Corrigir supressão Macro por `(cx, cy, cz)` e unificar onda Macro/Meso**
  - **Depende de**: `FLH-02`, `FLH-13`
  - **Escopo**: em `crates/vox-engine/src/voxel_fluid_gpu.rs` e `src/assets/shaders/fluid_render.slang`, suprimir o Macro pela chave `(cx, cy, cz)` do chunk que contém a superfície, incluindo chunks `Drained` e presentes no `DormantFluidStore`. Unificar a função de onda entre Macro e Meso com amplitude atenuando para `0` na fronteira.
  - **Validação**: lago drenado desaparece visualmente tanto no Macro quanto no Meso; sem costura na transição de ondas.

- [x] **FLH-19 — Implementar `FluidShadingParams` e passe dedicado de água**
  - **Depende de**: `FLH-18`
  - **Escopo**: manter `FluidDefinition` (64 B) intacta no `.vpack` e criar `FluidShadingParams` apenas na GPU; reordenar passes em `crates/vox-engine/src/render_graph_bridge.rs` para `opacos → translúcidos submersos → água (lendo cópia de cor e amostragem pontual de depth) → translúcidos à frente`; substituir o debug opaco em `shade_fluid` por absorção Beer-Lambert, Fresnel Schlick (`ior = 1.333`) e reflexo solar usando `camera_fluid_state.z` como tempo. Estender simulador em `tools/sim/` antes de alterar o Slang.
  - **Validação**: compilação `slangc -O3` + `spirv-val --target-env vulkan1.4` em `fluid_render.spv` e `render.spv`.

- [ ] **FLH-20 — Validação final `--full-teardown`, captura Tracy e documentação**
  - **Depende de**: `FLH-17`, `FLH-19`
  - **Escopo**: rodar `cargo test --workspace` e `cargo test --workspace --features tracy`; executar replay headless com `--full-teardown` validando `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0`; capturar Tracy em `bin/debug/<version>/tracy/fluid_hardening.tracy` e comparar com baseline; atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: `0` erros, `0 VUIDs`, `untracked_frees = 0` e relatório comparativo Tracy registrado.
