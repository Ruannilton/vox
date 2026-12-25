---
id: ADR-FL1
titulo: Sistema de fluidos conservadores 3D e hidrografia procedural
tipo: decisao
status: aceita
specs_afetadas: [conservative-fluids]
ultima_atualizacao: 2026-12-25
---

# ADR-FL1 — Sistema de fluidos conservadores 3D e hidrografia procedural

## Contexto

A Vox Engine ainda não possui um sistema de fluidos (oceanos, lagos e rios). A arquitetura atual impõe quatro restrições estruturais que precisam ser respeitadas:

- **Paleta e edição**: `ChunkHeader` limita a paleta a 255 blocos úteis (`CHUNK_FLAG_PALETTE_OVERFLOW` torna o chunk somente-leitura) e o journal E1 tem teto de `4.096` edições/flush.
- **Física e mirror CPU**: `MirrorChunkPage` armazena IDs de bloco e bitmask `solid`, alimentando colisores `rapier3d`, IA de mobs e mods WASM sem readback de GPU.
- **Render e LOD**: já existe passe WBOIT (`draw_translucent`) no anel full (`0..8`), mas o Coarse LOD `8³` (`8..24`) filtra apenas blocos opacos (`lod_block_is_coarse_solid`), o que ocultaria corpos d'água no horizonte se não for estendido.
- **Requisitos de domínio**: suporte unificado a **oceanos**, **lagos** e **rios**, com **conservação exata de massa**, determinismo na CPU para gameplay, pressão hidrostática / vasos comunicantes, hidrografia coerente (rios sempre descendentes e lagos planos), orçamento controlado de VRAM/RAM e extensibilidade data-driven via `.vmod`/`.vpack` e mods WASM.

## Requisitos relacionados

- Spec afetada: `docs/especificacoes/conservative-fluids/plan.md` e `tasks.md`.
- Regras inegociáveis do `AGENTS.md`:
  - Regra 2 (voxel = 1 u³), Regra 4 (1 claim = 1 lote = 1 timeline B1 + anti-ABA), Regra 5 (slot em voo só liberado no handler de conclusão), Regra 6 (orçamentos `256v/192t` full e `192v/96t` coarse), Regra 7 (`PALETTE_OVERFLOW` read-only), Regra 8 (layouts de grid), Regra 12 (ownership na `voxel_worker`), Regra 14 (paridade Tracy de memória).

## Opções

### 1. Arquitetura em 3 Camadas (Macro / Meso / Micro) + Dual-Layer Esparsa

- **Opção A (Escolhida) — Camada dual-layer esparsa em 3 escalas**:
  - **Macro**: oceanos e grandes lagos em repouso (`FluidChunkStorage::UniformStatic` / `WaterBodyState::{Sleeping, Reservoir}`) sem slot denso de simulação CPU nem slot denso GPU; renderizados por `MacroWaterChunkDesc` (32 B) + superfície analítica (Gerstner/normais animadas).
  - **Meso**: rios, cachoeiras, drenos, poças e bordas de eventos — autômato volumétrico conservador em inteiros com pool esparso de slots apenas para chunks com fluido ativo; ao estabilizar (`Sleeping`), devolve o slot ao pool.
  - **Micro**: partículas balísticas descartáveis (respingos e espuma na base de cachoeiras/corredeiras) em ring buffer fixo GPU (`65.536` partículas × 32 B = `2 MiB` VRAM), custo constante restrito ao frustum próximo, puramente visual (zero alteração de massa).
  - Vantagens: zero pressão na paleta de 255 blocos e no teto E1; zero rebuild de colisores sólidos `rapier3d`; waterlogging nativo; memória proporcional ao fluido **ativo**, não ao tamanho do mundo; múltiplos fluidos data-driven via `.vpack` v11 (`FluidDefinition`, 64 B, `fluid_id = 0` vazio).
- **Opção B — `block_id`s por nível de fluido via E1**:
  - Descartada: satura a paleta, explode o limite de `4.096` edições/flush, impede waterlogging genérico e dispara rebuilds contínuos de `VoxelColliderCache`.

### 2. Modelo físico Meso (CPU autoritativa) e fluxo simétrico por face

- **Opção A (Escolhida) — Solver conservador 3D em inteiros (2 fases) com fluxo simétrico por face + pressão hidrostática**:
  - Simulação autoritativa e determinística na CPU (taxa fixa `sim_hz = 20 Hz`); GPU recebe apenas deltas de estado e renderiza/interpola.
  - Massa em ponto fixo (`FLUID_MASS_UNIT = 1024u16`, `FLUID_MAX_COMPRESSION_PER_LAYER = 16u16`, `FLUID_MASS_HARD_CAP = 32768u16`).
  - **Fluxo simétrico por face**: um único dono por face calcula o fluxo uma única vez sobre o estado antigo (gravidade ↓, pressão/nivelamento lateral ↔, sobrepressão ↑), debitando da origem e creditando no destino → $\sum \Delta m = 0$ bit-exato em domínio fechado e sem viés direcional (±X/±Z).
  - Iteração guiada por `active_bricks: [u32; 32]` e `sleep_counter` (8 ticks sem fluxo → dorme e devolve slot ao pool).
  - Colocar bloco sólido dentro de fluido via E1 dispara deslocamento conservador por BFS curto (raio ≤ 4).
  - Condições de contorno explícitas:
    - **Lagos**: massa 100% fechada (drenar ou represar conserva integralmente o volume).
    - **Oceanos**: condição de Dirichlet em `y <= sea_level` aplicada **apenas** quando `is_open_ocean == true` na borda externa da bolha de simulação (`OCEAN_BOUNDARY`); baías isoladas por diques perdem `is_open_ocean`, conservam massa e secam de verdade.
    - **Rios**: nascentes piezométricas (`SPRING_SOURCE` com `discharge_per_tick` e `head_y` — represar alaga até `head_y` ou transborda, secando o trecho a jusante) e bordas `RIVER_INFLOW_BOUNDARY` / `SINK_OUTFLOW` quando um rio cruza o limite da bolha.
    - Persistência em sessão via `DormantFluidStore` no unload/reload de chunks.
- **Opção B — Cálculo independente de envio/recebimento ou simulação em compute shader GPU**:
  - Descartada: cálculo assimétrico gera deriva/duplicação de massa; compute shaders não são determinísticos entre fabricantes/drivers para gameplay autoritativo.

### 3. Camada de Identidade de Corpos d'Água (`WaterBody`) e Modo Reservatório

- **Opção A (Escolhida) — Componentes conexas 6-vizinhos + Union-Find + BFS alternada + Modo Reservatório**:
  - Cada corpo d'água é uma componente conexa de 6 vizinhos (faces, não diagonais): `WaterBody` (`id`, `fluid_id`, `total_volume: u64`, `surface_y`, `bounds`, `state: Sleeping | Reservoir | Active`, `is_open_ocean`, `touches_unloaded_boundary`, histograma `layer_areas` de área por camada Y).
  - **Carga inicial (*counting islands*)**: rotulagem 6-vizinhos por chunk + Union-Find nas 6 faces de fronteira. Cachoeiras e fios finos são tratados como fluxo Meso entre corpos e **não** fundem `body_A` com `body_B`.
  - **Fusão**: Union-Find preservando o `id` do corpo maior.
  - **Divisão (parede/dique)**: **BFS alternada passo-a-passo** a partir dos vizinhos de água afetados (enfileirada e executada em lote após o tick do autômato). Custo proporcional ao **lado menor**, preservando o `id` (e `is_open_ocean`) do lado maior e atribuindo novo `id` + volume exato ao lado menor.
  - **Modo Reservatório**: lagos grandes drenando/enchendo simulam apenas voxels na borda do evento (furo/vertedouro) com vazão proporcional à altura sobre o orifício × área; `total_volume` varia exatamente pelo fluxo escoado, `surface_y` atualiza pela curva volume→altura (resolvendo vasos comunicantes instantaneamente) e o volume é preservado ao entrar/sair do modo reservatório.
- **Opção B — Re-rotular tudo a cada edição**:
  - Descartada: custo O(tamanho do oceano/lago), inviável em runtime.

### 4. Worldgen, Renderização e Orçamento GPU

- **Opção A (Escolhida) — Macro-Rede Hidrográfica `512×512` (`HydroTile` BDA) + Render Full/Coarse/Micro**:
  - `HydrologyCache` (LRU na `voxel_worker`) avalia grade macro `65×65` (passo 8 voxels) + halo de 128 voxels via `worldgen_column_topographic_cpu`.
  - *Priority-Flood* (Barnes 2014) preenche depressões acima de `sea_level` gerando lagos com cota `lake_water_y` perfeitamente plana; D8 + acumulação de drenagem $A(x,z)$ extrai rios estritamente descendentes com largura/profundidade por leis de Leopold-Maddock ($w \propto A^{0.4}$, $d \propto A^{0.3}$) e `SpringSource`s explícitos.
  - Rasterização em `HydroTile` (`128×128×8 B`) exposto via BDA em `BiomeGlobals` para `worldgen_columns_2d`, `generate_voxels` e `lod_generate`.
  - Full (`0..8`): `fluid_render.slang` combina caminho Macro (superfície analítica Gerstner sem slot denso) e caminho Meso (`build_fluid_mesh` `256v/192t`, dispatch achatado/work-queue por item — nunca `group_id.z / 4` em dispatches 3D), `shade_fluid` no WBOIT (Beer-Lambert via `depth_image`, Fresnel Schlick `ior=1.333`, GGX solar, espuma) e pós-processamento subaquático em `composite_image`.
  - Coarse LOD (`8..24`): `coarse_fluid_occupancy_pool` (`16 words/slot`) + `coarse_fluid_id_pool` + `draw_coarse_fluid` (`192v/96t` por região `2³`, dither Bayer 250 ms complementar).
  - Física/ECS/WASM: `Arc<RwLock<FluidManager>>` alimentando empuxo, natação, correnteza, `LocalNavWindow` e syscalls WASM `host_fluid_get` / `host_fluid_add_mass`.

## Decisão

Aprovada a combinação das **Opções A** em todos os quatro eixos (arquitetura em 3 camadas Macro/Meso/Micro com camada dual-layer esparsa, solver conservador 3D em inteiros com fluxo simétrico por face na CPU, identidade `WaterBody` com Modo Reservatório + BFS alternada/Union-Find, e macro-rede hidrográfica `512×512` com render Full/Coarse/Micro e orçamento VRAM revisado), entregue na especificação `conservative-fluids`.

## Consequências

- **Positivas**:
  - Conservação bit-exata ($\sum \Delta m = 0$) sem viés direcional, verificável por simulador e testes unitários em domínio fechado, divisões, fusões e transições `Active ↔ Reservoir`.
  - Suporte real a diques, barragens, represas, canais e vasos comunicantes sem saturar paleta, E1 ou VRAM com água parada.
  - Redução significativa de VRAM no pool Meso: como a camada Macro não aloca slot denso na GPU, `gpu_fluid_slots` cai de `1024` (~132 MiB) para `512` (~66 MiB) + `2 MiB` do ring buffer Micro (`65.536` partículas × 32 B).
  - Oceanos, lagos planos e rios descendentes contínuos até o horizonte coarse (`r = 24`).
- **Custos e riscos**:
  - Memória CPU teto de `max_dense_pages = 256` (~64 MiB RAM incluindo `local_body_id: [u16; 32768]`) e GPU de `512` slots Meso (~66 MiB VRAM) + `2 MiB` Micro, contabilizada em `config_validate_machine`.
  - Complexidade adicional na manutenção da topologia `WaterBody` (enfileiramento pós-tick, BFS alternada e *counting islands* cross-chunk).
  - Invariante obrigatória de dispatch achatado/work-queue nos shaders (proibido derivar `slot_idx` de `group_id.z / 4`).
- **Trabalho decorrente**:
  - Executar `docs/especificacoes/conservative-fluids/tasks.md` (`FLU-01`..`FLU-18`).

## Histórico

- 2026-12-25 — Decisão aprovada durante o design de `conservative-fluids`.
- 2026-12-25 — Refinamento incorporando arquitetura em 3 camadas (Macro/Meso/Micro), identidade `WaterBody` + Modo Reservatório, BFS alternada/Union-Find, não-fusão em cachoeiras, fluxo simétrico por face, orçamento VRAM revisado (`gpu_fluid_slots = 512` + Micro `2 MiB`) e invariante de dispatch achatado.
