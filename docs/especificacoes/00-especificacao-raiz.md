# Especificação Raiz — Vox Engine (v0.1.62)

Documento de referência do estado atual da engine. Consolida os contratos, layouts, orçamentos e invariantes em vigor a partir das ADRs em `docs/obsidian/decisoes/` e da arquitetura atual em Rust (`Vulkan 1.4` / `Slang` / `bevy_ecs` / `rapier3d`).

---

## 1. Workspace, Stack e Ferramentas

- **Runtime (Rust, edition 2024, `rustc 1.100.1`)**:
  - `crates/vox-app` (`bin/vox.exe`): CLI, `winit::ApplicationHandler`, wiring dos subsistemas e loop principal.
  - `crates/vox-engine`: Vulkan 1.4 (`ash`, `ash-window`, `vk-mem`), streaming/worker, mirror C2, edição E1, `bevy_ecs 0.20`, `rapier3d 0.36`, LOD coarse 8³, Hi-Z two-phase, iluminação/ReSTIR/Aura, RT/GI software, multiblocos e telemetria.
  - `crates/vox-config`: `Config`, leitura, validação e gravação do `vox.ini`, catálogo de configurações e estimativa de consumo; reexportado por `vox-engine` como `config`.
  - `crates/vox-save`: formato, gravação segura e recuperação dos mundos salvos, sem dependência da engine.
  - `crates/vox-launcher-core`: biblioteca de mods, perfis, dependências, montagem do `.vpack` e abertura do jogo, sem interface nem Vulkan.
  - `crates/vox-framegraph`: Render Graph declarativo Vulkan 1.4 (`sync2`, `TransientResourcePool` `CAN_ALIAS`, `.AsyncCompute`, reflexão SPIR-V via `rspirv-reflect`).
  - `crates/vox-ui`: UI GPU-driven desacoplada (`egui` + `egui-winit` → mesh shader `ui.spv`).
  - `crates/vox-vpack`: leitura runtime `.vpack` v2 (CRC32) e `worldgen_cpu`.
  - `crates/vox-tracy`: wrapper sobre `tracy-client` (`--features tracy`, `manual-lifetime`, `delayed-init`, `#[global_allocator]` + hooks VRAM).
  - `crates/vox-journal`: formato, escritor, leitor e conversor do journal de estado, sem dependência da engine (binário `vox-journal`, usado por `vox journal`).
- **Shaders**: Slang em `src/assets/shaders/` compilados via `slangc` → `bin/*.spv` (SPIR-V 1.6 / Vulkan 1.4).
- **Ferramentas auxiliares e testes**:
  - `tools/vox_mod/`, `tools/vox_pack/`, `tools/vpack/` (Odin — empacotamento `.vmod` e `.vpack` v4).
  - `tools/vox-mod-studio/` (Rust/GPUI — editor visual de mods: blocos, biomas, estruturas, scripts Wasm e shaders Slang de worldgen `worldgen/*.slang` com validação `slangc`, `generator` e `custom_params` BDA por bioma).
  - `tools/vox-launcher/` (Rust/GPUI — perfis, configurações, biblioteca de mods e abertura do jogo).
  - `tools/vox-desktop-ui/` (tema e componentes compartilhados pelo launcher e pelo Mod Studio).
  - `tools/vox2vmesh/` (C++ + `meshoptimizer` + `vmesh_inspect.odin` — `.vox` → `.vmesh` v3).
  - `tools/tracy/` (`tracy-capture.exe`, `tracy-csvexport.exe`, `tracy-profiler.exe`).
  - `tools/sim/` e `tests/e2e_vs34/` (Python — simuladores e suíte E2E Tiers 1–4).
- **Governança de qualidade Rust (`rust-code-quality`)**: `[workspace.lints]` em `Cargo.toml` (`unreachable_pub`, `unsafe_op_in_unsafe_fn`, `clippy::all`, `dbg_macro`, `todo`) herdado pelos 13 crates em `crates/`, `rustfmt.toml` (`newline_style = "Native"`), `clippy.toml`, comentários `// SAFETY:` obrigatórios em blocos/impls `unsafe`, erros tipados `EngineInitError` (`vox-app`) e `VoxelGpuError` (`vox-engine`), `#[must_use]` e `debug_assert!` em handles SSA do `vox-framegraph`, `SdkCell<T>` com guarda atômica `AtomicBool` em `vox-mod-sdk`, canais `mpsc` com backpressure (`sync_channel` + `try_send`) e etapas `cargo fmt --check` + `cargo clippy --workspace --all-targets` no CI.

---

## 2. Configuração e Provisionamento Runtime

- Arquivo `vox.ini` flat com defaults; capacidades de streaming, visibilidade e buffers GPU derivadas dos raios configurados.
- Limite de formato: `vision ≤ 25` (`visible_index` de 16 bits no item da fila de trabalho).
- Validação de orçamento de memória no startup via `VK_EXT_memory_budget` contra VRAM provisionada. Com `[streaming] auto_fit_memory = true` (padrão), a distância efetiva é reduzida até caber em 90% do orçamento, até o mínimo de 4 chunks; os valores do jogador no `vox.ini` não mudam.
- Níveis gráficos (`RenderQualityProfile`): `Unlit`, `Low`, `Medium`, `High`, `HighGi` ("Alto + GI leve") e `Ultra` definem iluminação, `render_scale`, `shadow_distance` e `vision_limit`. Sem escolha gráfica no `vox.ini` e fora de `--replay`, o nível é escolhido pelo tipo da placa e pela memória disponível e gravado no arquivo.
- Flags CLI (`cwd = bin/`): `--config <caminho>`, `--replay <arquivo.jsonl>`, `--exit-after-replay`, `--record`, `--no-record`, `--full-teardown`, `--validation`, `--pack <arquivo.vpack>`, `--save <pasta do mundo>` (abre e grava um mundo salvo; não combina com `--replay`), `--check-content` (carrega configuração e conteúdo sem janela nem GPU e sai com `0` ou `1`).

---

## 3. Assets, Mods e Compilação AOT

- **Pipeline AOT em 2 estágios**: diretórios de mod (`mods/<id>/`) → `.vmod` (`vox-mod`, incluindo `worldgen/graphs/*.vgraph.json` como `WorldgenGraph = 12`) → `bin/game.vpack` v5 (33 seções, retrocompatível v2/v3/v4) com `payload_crc32` (`vox-pack`).
- **Namespaces e IDs**: recursos endereçados como `mod_id:recurso`, overrides explícitos entre mods e atribuição dinâmica de IDs numéricos no `.vpack` (slot `0` sempre reservado para AR).
- **Texturas**: `Texture2DArray` RGBA8 com `albedo_faces[6]` (`top/bottom/front/back/left/right`), flip Y no carregamento, mipmaps gerados em CPU (box filter `REPEAT` com suporte a dimensões ímpares, cor ponderada por alfa e preservação de cobertura no limiar `0.5`), filtragem `trilinear` + mag `NEAREST` + anisotropia configurável e `SampleGrad` antes do `discard`.
- **Templates de malha (Caminho B)**:
  - Todo voxel ocupa `1` unidade³; vértices de template contidos em `[0, 1]³`. Objetos maiores são múltiplos voxels-parte.
  - Máximo `32` vértices e `24` triângulos por template (bindings `10`, `11`, `12` e UVs no binding `19` com sentinela `(-1, -1)` para fallback triplanar).
  - `.vmesh` v3 inclui geometria primária (meshlets 64v/126t no caminho heavy) e grade sparse voxel `32³` (`SPARSE_PRESENT`) para shadow rays e GI.

---

## 4. Mundo, Streaming, Slots e Worker Thread

- **Ownership na `voxel_worker`**: `active_chunks`, streaming incremental com histerese, completions B1, mirror C2, LOD coarse e publicação de visibilidade rodam exclusivamente na worker thread.
- **Pool de Jobs CPU (`cpu-job-system` + `environment-jobs-migration`, `crates/vox-engine/src/job_system.rs`)**: pool próprio em `std::thread` + `parking_lot` com filas de prioridade (`Interactive`, `Simulation`, `Background`), agendamento atrasado (`submit_after`), retorno `bool` em `submit`/`submit_after`, threads nomeadas `vox-job-<n>` (em prioridade `BELOW_NORMAL`), dimensionamento `available_parallelism - 2` (mínimo `2`, teto padrão `8`), primitivas *fork-join* `parallel_map` e `parallel_for_each_mut` com *work-helping* na thread chamadora preservando ordem determinística, zones Tracy (`job_dispatch`, `job_worker_execute`, `job_pack_fluid_page`, `job_fluid_step`, `job_hydrology_step`, `job_biome_map_step`, `job_build_voxel_collider`) e `shutdown()` idempotente em `voxapp.rs::shutdown_engine()` (instanciado em `EngineState::new` e compartilhado entre `VoxelGpu`, `WorldAtmosphere`, `VoxelEngine` e `EcsWorld`). Todos os subsistemas CPU de ambiente (`wind_field`, `voxel_fluid_worker`, `voxel_hydrology_stream`, `voxel_river_terraces`, `voxel_water_settlement`, `voxel_biome_map`, `voxel_large_areas`, `physics_world` e `voxel_vegetation_gpu`) executam sobre esse pool único.
- **Handoff worker → main**: triple-buffer `PublishSnapshotSlot` sem bloqueio; a main publica `(frame_index, camera_chunk)` e consome o snapshot pronto. O `camera_chunk` vem do `CameraChunkTracker`: só muda quando a câmera passa 2 voxels da divisa do chunk atual, para que oscilações na divisa não refaçam mirror, streaming e visibilidade.
- **Ciclo de vida de slots (B1)**:
  - `1 claim = 1 lote = 1 valor de timeline` (`compute_timeline` para chunks `GENERATING` e `graphics_timeline` para `CACHED`/`RENDERABLE`; `coarse_timeline_semaphore` para LOD coarse).
  - Anti-ABA por `(coord, slot, generation)`: conclusões só são aceitas quando os três coincidem com o registro ativo.
- **Chunks vazios virtuais (`EMPTY` + `edited-chunk-to-empty`)**: chunks sem sólidos transitam para estado virtual `EMPTY` (feedback via binding `18`) e liberam o slot imediatamente. Quando um chunk `Cached`/`Renderable` é esvaziado por edições E1, `apply_voxel_edits` sinaliza `EDIT_RESULT_FLAG_CHUNK_EMPTY` (bit 16 de `edit_results[job.first_edit]`), a `voxel_worker` valida ausência de edições não resolvidas (`has_unresolved_edits_for`) e de referências `source_full_slot` no `CoarseLodManager`, aposenta o slot via `retiring_slots` (`graphics_timeline + frames_in_flight`) e marca o coarse dirty (`COARSE_SOURCE_EMPTY_SLOT`). Edições ar-em-ar em `EMPTY` são no-op; edições sólidas rematerializam um slot limpo (`CHUNK_GEN_FLAG_CLEAR_EMPTY`, sem stamping de estruturas).
- **Distâncias**: diferenças e distâncias quadradas entre chunks usam inteiros `i64`.

---

## 5. Geração Procedural, Biomas, Plantas e Multiblocos

- **Geração Topográfica e Grafos Modulares de Ruído (`worldgen-noise-graphs`)**:
  - **Passe 1A (`worldgen_columns_2d`)**: `[numthreads(8,8,1)]`, dispatch `(5, 5, N)` avaliando tile `34×34` (com halo de 1 voxel, layout x-contíguo via BDA) executando `CoreTopographicPipeline` (`Relevo -> Erosão -> Clima com lapse_rate -> Bioma 3D (T, H, h_norm)`) via `eval_graph_value` (VM linearizada `regs[16]` com *inlining* estático de `SubGraph` e FBM/Ridged/PingPong multi-oitava).
  - **Passe 1B (`generate_voxels`)**: `[numthreads(8,8,8)]`, dispatch `(4, 4, 4·N)` leve sem `FastNoiseLite`, lendo o tile `34×34` para calcular declividade $|\nabla h|$ (`ColumnSample`) e aplicar estratigrafia/penhascos.
  - **LOD Coarse (`lod_generate`)**: cache 2D `groupshared` de `1024` colunas compartilhando os mesmos grafos de `worldgen_columns_2d`. Folhas e outros cubos recortados ocupam a célula a partir de 6 voxels e são desenhados opacos.
  - **Paridade CPU**: `MultiblockRegistry` avalia colunas de célula diretamente via `worldgen_column_topographic_cpu` quando o pipeline usa grafos padrão (sem stall de fence), com fallback para `probe_worldgen_columns` em pipelines Slang customizados.
- **`pack_chunk`** (dispatch `(N, 1, 1)`): 4 fases (ocupação/custo, coarse/prefixo, paleta com índice `rank + 1` mantendo slot `0` = AR e até `255` sólidos, planos e subdivisão de bricks em `1`/`2`/`4` grupos). Excedentes recebem `CHUNK_FLAG_PALETTE_OVERFLOW` (chunk somente-leitura) + `SpecialVoxelRecord`.
- **Multiblocos e Estruturas**: `MultiblockRegistry` em CPU, `worldgen_cpu` bit-exato ao Slang, Stamp Buffer unificado (`stamp_chunk_voxels` no full e `lod_stamp_cells` no coarse `8³`), ativação *any-chunk*, emissão de `WorldLifecycleEvent::Structure*` para o `EcsWorld` (`DynamicMessageBus`) em estruturas com `event_mask != 0`, rastreamento espacial `voxel_to_mb`, cache `pending_chunk_mutations` e desconexão via BFS-6 na `voxel_worker`.
- **Áreas por Wave Function Collapse (`kind: "wfc"`, `.vpack` v12)**: `vox_vpack::wfc` monta uma grade de até `4096` peças (estruturas estáticas do mod) a partir de rótulos por face, com aritmética só inteira: a mesma semente dá o mesmo resultado no Mod Studio e na engine. `structure_wfc.rs` gera as áreas grandes como jobs `Background` no `JobSystem` (`voxel_large_areas.rs`) e as pequenas na `voxel_worker` (zonas Tracy `large_area_build`, `wfc_generate_area`, `wfc_sample_ground`, `wfc_solve` e `wfc_build_blueprint`) e a entrega ao Stamp Buffer. Áreas de até `32` voxels em `x`/`z` usam a célula de `16`; as maiores (até `128 × 64 × 128`) usam regiões de `256 × 256`, `chance_per_mille` por região, e suprimem estruturas pequenas ancoradas dentro delas. Peças com `terrain: buried` ou `surface` só entram onde a altura do terreno permite; sem espaço para os mínimos, a área não nasce. O buffer de stamps comporta `32³` edições por chunk do lote.
- **Água gerada em todo o mundo (`water-streaming`)**: o streaming hidrológico (`voxel_hydrology_stream.rs`) executa como jobs `Background` single-flight no `JobSystem` (com `parallel_map` em `build_carved_tiles_with_jobs`/`terrace_river_beds_with_jobs` e `parallel_for_each_mut` em `settle_generated_water_with_jobs`) calculando blocos fixos de 4×4 regiões ao redor da câmera; as regiões prontas ficam em uma grade toroidal na GPU (`settled_surfaces`, `macro_water_chunks` e `macro_simulated_layers` em `DEVICE_LOCAL` com cópia por staging), e full, coarse e vegetação esperam por elas. O nivelamento de corpos d'água trabalha por colunas até 1.048.576 células, e `core:water` é sempre o fluido 1. O desenho meso (`fluid_render.slang`) faz culling bitwise de bricks/quartos submersos e culling contra terreno sólido, calculando alturas de canto apenas para voxels com face exposta; o macro consulta `macro_simulated_layers` em `O(1)`.
- **Vegetação por regras (`vegetation-rules`, `.vpack` v13)**: cada espécie é um arquivo `vegetation/<nome>.json` com solo, bioma, clima, água, densidade, grupos, distâncias e prioridade. Vale para blocos e estruturas.
  - **Fase 1 (GPU)**: `vegetation_candidates` avalia áreas de `32×32` colunas em lotes de até `64`, com semáforo de timeline próprio, e devolve por coluna a altura, o bioma e `64` bits de espécies candidatas. Binding `51`.
  - **Água (CPU)**: `water_depth` limita a espécie a uma faixa de profundidade; sem o campo, ela só nasce em terra seca. A pilha de blocos para na superfície, salvo com `emerge`.
  - **Fase 2 (CPU)**: `vox_vpack::vegetation` escolhe as vencedoras por `priority` e, no empate, por hash de semente, posição e espécie. O resultado não depende da ordem de carregamento.
  - **Aplicação**: `VegetationManager` (`voxel_vegetation.rs`), na `voxel_worker`. Chunk ainda não enviado recebe as plantas no stamp; chunk pronto recebe pela fila de edições E1, depois das edições do jogador. Nenhum chunk espera pela vegetação. Precedência: jogador, estruturas de bioma, estruturas de vegetação, blocos de vegetação. As plantas geradas não entram no save.
  - **LOD coarse**: chunk coarse gerado antes das árvores é marcado como sujo quando elas ficam prontas.
- **Cavernas e vida subterrânea (`underground-life` / `underground-worldgen`, `.vpack` v18)**:
  - **`.vmod` e `.vpack` v18**: `VmodEntryKind::OreJson = 28` (`ores/*.json`); `.vpack` v18 (`VPCK_VERSION = 18`, `VPACK_SECTION_COUNT = 60`, `VPACK_HEADER_BYTES = 1392`) com seções `57 = CaveConfig`, `58 = UndergroundBiomes`, `59 = OreRules` e `ore_rule_count` (decodificação retrocompatível v2–v17).
  - **Binding `52` (`UndergroundGlobals`, 128 B)**: concentra ponteiros BDA para `CaveConfigGpu`, `CaveLayerGpu`, `UndergroundClimateGpu`, `UndergroundBiomeGpu`, filtros de superfície e regras/tabelas de minérios sem alterar `BiomeGlobals` nem `BiomeDefinition`.
  - **Cavernas configuráveis (`worldgen.caves`)**: camadas `tunnel`, `cavern` e `fissure` com ruído/fractal/oitavas/warp 3D, limites de profundidade/altitude, entradas e guarda de água, além de integração opcional com grafos 3D (`Noise3D`, `DomainWarp3D`, opcodes `13`/`14`, entradas `WorldY`/`Depth`/`ColumnHeight` `8..=10`).
  - **Biomas subterrâneos 3D (`worldgen.underground_biomes`)**: clima 3D independente avaliado em grade `3×3×3` de 4 voxels com interpolação trilinear na GPU (`generate_voxels`) e na CPU (`BiomeLookup::cave_biome_at_column` / `atmosphere.rs`), modulando `cave_width_scale`, `carving` e `deep_block`.
  - **Decoração e minérios na GPU (`worldgen_underground.slang`)**: entre `generate_voxels` e `stamp_chunk_voxels`, `decorate_underground` (`[numthreads(8,8,8)]`, máscara `groupshared`) pinta `floor_block`, `subsurface_block`, `ceiling_block` e `wall_block`, e `generate_ores` (`[numthreads(64,1,1)]`, janela `4×4×4` de células `16³`) gera veios em ordem decrescente de prioridade com `InterlockedExchange` e exportação ao `mirror_export_ring`.
  - **Conteúdo `core` e Mod Studio**: 5 biomas subterrâneos (`gruta_de_musgo`, `gruta_de_cristal`, `abismo_de_ardosia`, `caverna_de_estalactites`, `gruta_vulcanica`), grafo `cave_detail.vgraph.json`, 10 minérios em `mods/core/ores/` e tags `natural_stone`/`ore`. No Vox Mod Studio, aba `Minérios` (`ores_tab.rs`, preview vertical `X × Y`), seções de cavernas/clima subterrâneo em `Manifesto`, campos subterrâneos em `Biomas` e nós 3D em `Grafos`.

---

## 6. Mirror CPU (C2) e Edição Bufferizada (E1)

- **Mirror CPU**: `MirrorManager` mantém páginas com `ids: [u16; 32768]`, bitmask `solid: [u32; 1024]` e `heights: [u16; 1024]`, exportados diretamente pelo `generate` em ring host-visible (`64` slots × `64 KiB`, binding `16`). Slots de ring só são liberados no handler de conclusão após a timeline.
- **Layouts de grid**:
  - Mirror CPU: y-contíguo (`y | z<<5 | x<<10`).
  - `ChunkPage.heights`: z-contíguo (`x | z<<5`).
  - Scratch GPU e grade coarse `8³`: x-contíguos (`x | z<<3 | y<<6`).
- **Edição E1**: `request_voxel_edit(world_voxel, block_id)` entra no journal CPU (dedup última-escrita-vence, retenção para chunks indisponíveis). `apply_voxel_edits` executa no command buffer do frame antes do render pass (`COMPUTE → TASK|MESH`). Tetos por flush: `4.096` edições, `256` chunks, `1.024` edições/chunk.

---

## 7. Renderização, Frame Graph, Culling, LOD e Iluminação

- **Frame Graph (`vox-framegraph`)**: grafo declarativo Vulkan 1.4 (`Builder` → `Compiler` → `Executor`) com inferência de barreiras `sync2`, culling de passes mortos, `TransientResourcePool` (`CAN_ALIAS` com scratch `Vec`s reutilizados), reuso por frame via `FrameGraph::reset_for_frame` com nomes `Cow<'static, str>`, suporte a `.AsyncCompute` e validação SPIR-V via `rspirv-reflect`.
- **Fronteiras entre chunks**: `VisibleChunk.neighbor_slots[6]` preenchido por frame (`NEIGHBOR_SLOT_INVALID` tratado como ar quando ausente/em geração).
- **Fila de trabalho e orçamento mesh shader**: fila global com `visible_index` de 16 bits (`16|10|2|2`). Orçamento garantido por construção: `256v / 192t` no full (`build_brick_mesh` com cache de 7 words de solidez + planos de material em `groupshared`, skip de ar, fast-path analítico de `TEMPLATE_FLAG_FULL_CUBE` e `WavePrefixSum`), `192v / 96t` no coarse (`2³`, backface culling por câmera + `CullModeFlags::BACK`), `64v / 126t` no heavy.
- **Culling em duas fases (Two-Phase G-Buffer Direto)**:
  - Frustum culling Gribb-Hartmann por chunk e por brick no builder.
  - Hi-Z Two-Phase Occlusion Culling: pirâmide `R32_SFLOAT` em meia resolução `((w+1)/2, (h+1)/2)` com redução `MAX` (`VK_SAMPLER_REDUCTION_MODE_MAX`). `draw_mesh_p1` (`CLEAR`) e `draw_mesh_p2` (`LOAD`, `MESH_PASS_PHASE = 1`) gravam diretamente no **G-Buffer Mínimo de Guias** (`depth_buffer[2]` `D32_SFLOAT` + `guide_normal_block[2]` `R32_UINT` + `albedo_roughness` `R8G8B8A8_UNORM`, `CompareOp::LESS`, `depth_write = true`), eliminando o passe duplicado de geometria.
- **LOD Coarse 4× (`coarse-lod-pool-recycling`)**: grade `8³` por chunk `32³`, anel full (`0..8`) → transição (`8..16`) → coarse (`16..24`), geração limitada a `lod_radius_coarse` (mantendo `[lod_radius_coarse, lod_radius_coarse_unload]` como histerese real), recenter *unload-first* com `slots_starved` sticky, estado virtual `CoarseChunkState::Empty` (zero slot VRAM via `coarse_generation_jobs[job_index].result_flags`, limpo por `lod_stamp_cells`), transição complementar por dither (`250 ms`) e `coarse_lod_update` orientado a trabalho despachável/conclusões na `voxel_worker`. O coarse cobre todo chunk cujo full não está `RENDERABLE` nem `EMPTY`, também durante a regeneração; na borda do anel, a malha emite as faces viradas para chunks full; escavações entram na geração por uma máscara de 1 bit por voxel alterado (`COARSE_SOURCE_EDITED_WORLDGEN`); e slots full lidos por um lote coarse só são liberados depois do valor desse lote na `coarse_timeline` (`distant-terrain-fixes`).
- **Neblina de distância**: o composite mistura o terreno com a cor do céu antes de aplicar as camadas translúcidas, e a água e os blocos translúcidos perdem opacidade pela própria distância, entre `65%` e `100%` de `(lod_radius_coarse - 2) * 32` unidades (`LightGlobals.distance_fog`). Com a câmera dentro de um fluido, a neblina do terreno dá lugar à absorção do fluido, que também cobre o céu.
- **Atmosfera por bioma (`biome-tint`, `sky-clouds`, `ground-fog`, `ambient-particles`)**: `atmosphere.rs` prepara a cada quadro o bloco `AtmosphereGlobals`, no fim de `LightGlobals` (416 B).
  - Tom: mapa de biomas de 512² texels de 4 blocos em volta da câmera (`voxel_biome_map.rs`, jobs `Background` no `JobSystem`), multiplicado na grama e nas folhas; céu e água usam a mistura dos biomas em volta da câmera.
  - Nuvens: camada de blocos desenhada em meia resolução por `clouds.slang`, com sombra no sol direto. Opções `[graphics] clouds` e `[world] cloud_height|thickness|coverage|speed`.
  - Neblina baixa: integral fechada por altura em `lib/atmospheric_fog.slang`, com densidade por bioma e hora, apagada em interiores pela exposição ao céu. Opção `[graphics] ground_fog`.
  - Partículas: pool na GPU (`particles.slang`, `voxel_particles.rs`) alimentado por bioma, bloco, mob e pelo SDK (`particle_emitters.rs`). Opção `[graphics] particles`.
  - Formato: `.vpack` v15, seções `49 = BIOME_PROPERTIES` e `50 = PARTICLE_EFFECTS`, header `1224 B`, leitura v2–v14 preservada.
- **Vento (`wind-simulation`)**: direção e força mudam com o tick do mundo e a região (`wind.rs`), multiplicadas por `atmosphere.wind` do bioma e pela altitude. A rajada viaja com o vento e tem a mesma fórmula na CPU e na GPU.
  - Campo local (`wind_field.rs`, jobs `Simulation` no `JobSystem`): `64 × 32 × 64` células de 2 blocos em volta do jogador, com abrigo atrás de obstáculos e passagem por portas. Folhas e plantas não barram o vento.
  - Empurrão: acima de 14 blocos/s, só onde o campo local alcança. Teto de 60% da caminhada no jogador, 3 blocos/s nos mobs terrestres e 4,5 nos voadores. Opção `[world] wind_push`.
  - Desenho: balanço de plantas e folhas em `render.slang` e `heavy.slang`, partículas e ondulação da água, por `lib/wind.slang`. O estilo e a força do balanço ficam nos bits 2 a 7 de `BlockDefinition.biome_tint`.
  - Mods: `wind_at`, mensagem `vox:wind_changed` e componentes `vox:wind_source` (até 64 ativas) e `vox:wind_resistance`.
- **Shading, Iluminação e Wavefront Path Tracing + ReSTIR GI**:
  - `RenderTargets` único global (sem duplicação por `frames_in_flight`) + G-Buffer Mínimo de Guias (`depth[2]` `D32_SFLOAT` com reconstrução de `world_position` via `inv_view_projection_matrix`, `guide_normal_block[2]` `R32_UINT` com normal octaédrica 20 bits + `block_id` 12 bits, e `albedo_roughness` `R8G8B8A8_UNORM`), `DIRECT_RESERVOIR_BYTES = 16`, intermediários HDR em `B10G11R11_UFLOAT_PACK32` (fallback `RGBA16F`) e aliasing transiente VMA real no `vox-framegraph` (orçamento de tela em 1080p `~228,13 MiB <= 240 MiB`).
  - Iluminação unificada por entidades/Aura: `World-Space Light Grid 3D` + ReSTIR DI (early-out quando `active_light_count == 0` e filtro à-trous em cruz de 5 taps) + NEE estocástico no Wavefront PT (`legacy_block_light = false` por padrão).
  - Wavefront Path Tracing (`wavefront_pt.slang`: `wf_raygen`, `wf_finalize_*`, `wf_intersect`, `wf_hit_shade`, `wf_shadow_traverse`) em checkerboard 1/2 resolução com filas compactadas por `WavePrefixCountBits` + `vkCmdDispatchIndirect` e buffers BDA aliased em `vox-framegraph`, seguido por **ReSTIR GI** em 1/2 resolução (`gi_restir_temporal`, `gi_restir_spatial` com reservatórios `GiReservoir` de 24 B, Jacobian geométrico e validação de visibilidade) e `rt_denoise_0/1/2` (`rt.slang`, 5 taps em cruz guiado por `depth` + `guide_normal_block`, dois passes em meia largura e um de reconstrução).
  - Escala de resolução interna (`[lighting] render_scale`, 50 a 100): o mundo é desenhado em `scene_color` e copiado para a swapchain com filtro linear (`upscale_scene`, zona `UpscaleScene`); a UI fica na resolução da janela.
  - Luz indireta do path tracing em qualidade `full` ou `reduced` (metade dos raios por quadro, sem reuso espacial e com histórico mais longo). Bloco que é luz da grade não soma a própria emissão quando um raio o acerta.
  - Exposição ao céu (`sky_exposure.slang`): volume de 256×128×256 voxels em volta da câmera, 4 bits por voxel, que apaga a luz do céu em salas e cavernas fechadas em todos os níveis com luz e `ao = voxel_corner`.
  - Recursos de tela em alocações dedicadas com prioridade 1,0 quando `VK_EXT_memory_priority` e `VK_EXT_pageable_device_local_memory` existem; as demais usam 0,5.
  - Shaders Slang compilados com `-O3` por padrão (`VOX_SHADER_DEBUG=1` / `-ShaderDebug` para `-g2 -O0`) e telemetria GPU granular (`WfRayGen`, `WfIntersect`, `WfHitShade`, `WfShadowTraverse`, `GiRestirTemporal`, `GiRestirSpatial`, `GiSpatialVisibility`, `RtDenoise`).
  - **Entidades Dinâmicas no Thin G-Buffer (`mob-ai-core` / `mob-visual-pipeline`)**: sentinela `GUIDE_BLOCK_ID_DYNAMIC_ENTITY = 4095u` (`0xFFFu`) em `lib/gbuffer_guides.slang` com guardas contra OOB/AO/highlight (`ray_intersection.slang`, `lighting.slang`, `render.slang`) e rejeição de histórico temporal (`entity_light.slang`, `wavefront_pt.slang`). Passes `mob_cull` + `draw_mobs` (`mob_render.slang`, meshlets `64v/126t` via BDA + `MobGpuTable`, `PoseSSBO` com `BoneTransform` 32 B, `ResourceUsage::MeshShaderRead`, Reversed-Z `CompareOp::GREATER`, viewport positivo) com fallback `draw_mob_proxies` (`mob_proxy.slang`, `48v/24t`) executados após `draw_mesh_p2`/`hiz_build_p2` e antes de `entity_light`/`wf_raygen`, além de *blob shadow* em `render.slang` (`composite_image`).

---

## 8. UI GPU-Driven

- `crates/vox-ui` não depende de `vox-engine` (Regra 13); integra via `UiSetup`, `UiRenderInfo`, `UiBundle` e `UiDataStore`.
- **Motor retido declarativo (`moddable-ui`)**: `UiRuntime` baseado em `taffy` (Flexbox/Grid), `cosmic-text` (shaping e rasterização UTF-8 sob demanda), `UiTextureAtlas` (`1024×1024` RGBA8 para sprites/9-slice), `text_atlas` (`1024×1024` R8 para glifos) e uploads via staging ring por `frames_in_flight` sem `device_wait_idle`. Coexiste em transição com `egui` (menu e seletor Tab).
- **Formato em `.vmod`/`.vpack` v17 (`57` seções, header `1340 B`, retrocompatível v2–v16)**: `VmodEntryKind 23..27` e seções `52..56` (`UI_SCREENS`, `UI_STYLES`, `UI_PATCHES`, `UI_TEXTURES`, `UI_FONTS`). Mods adicionam, modificam ou removem elementos via âncoras (`slot:<nome>`) e patches (`append`, `prepend`, `insert_before`, `insert_after`, `modify`, `replace`, `remove`).
- **Leitura de dados e ações (`ui_bridge.rs`, `vox:ui_action`)**: `UiDataStore` reativo + `ComponentReflectionCatalog` lendo componentes ECS nativos e dinâmicos (`vox_reflect`) via `ecs.player.*`, `ecs.target.*` e `ecs.context.*`; botões/ações emitem `UiActionMessage` (40 B, `MESSAGE_UI_ACTION`) no `DynamicMessageBus`.
- **Renderização GPU-driven**: `UiElement` (64 B) em SSBO ring, renderizado por mesh shader (`bin/ui.spv`) em um único draw por frame sem task shader e sem depth, com bindings `0 = SSBO`, `1 = egui atlas`, `2 = icon_array`, `3 = ui_atlas`, `4 = text_atlas` e flags para sprites UI, glifos, borda SDF, gradientes linear V/H e sombra suave SDF.

---

## 9. Input, ECS (`bevy_ecs`), Física Voxel (`rapier3d`) e Gameplay

- **Input e Replay**: `winit` é produtor puro no `EventBus` (`events.rs`), com gravação/replay JSONL e tabela determinística `winit` ↔ GLFW.
- **ECS (`ecs.rs`, `tick_schedule.rs`, `stateful_voxel.rs`, `bevy_ecs 0.20`)**:
  - `fixed_schedule` (`1/60 s`, clamp `0.25 s`, máx. `5` passos/frame) com `SimulationClock { tick: u64 }`, `FixedTickSet` (`EveryTick = 1`, `Fast = 3`, `Medium = 10`, `Slow = 30`, `VerySlow = 60`, fases escalonadas) e helper `on_tick_interval(period, phase)`.
  - Voxels stateful esparsos (`VoxelPosition`, `VoxelChunk`, `VoxelBlockId`, `LastSimulatedTick`, `DynamicVoxelLight`), índice `VoxelEntityIndex` mantido por Observers (`On<Add<VoxelPosition>>`, `On<Remove<VoxelPosition>>`), `DormantVoxelStore` (preservando `LastSimulatedTick`, `DynamicVoxelLight` e componentes dinâmicos de mods no unload/reload de chunks na mesma sessão) e fila `WorldLifecycleEvent` da `voxel_worker` → `EcsWorld`.
  - Blocos com iluminação dinâmica declarados via `"light": { "dynamic": true }` (ou `"dynamic_light": true`) no `.vmod`/`.vpack` (`BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER`), com iluminação híbrida: `entity_light.slang` ignora emissores dinâmicos na coleta estática, enquanto `EcsWorld` submete `LightInstance`s modulados por `DynamicVoxelLight` até `MAX_DYNAMIC_ENTITY_LIGHTS`. A lógica de combustível e troca de bloco da tocha (`core:torch_fuel`, `core:tocha` → `core:tocha_apagada`) roda como módulo WASM ECS do mod `core` (`mods/core/ecs/torch.rs` → `ecs/torch.wasm`).
  - `InputState` (`HashSet<i32>`), `Messages<MouseDelta>` e `Messages<GameCollisionEvent>` (rotação explícita `.update()` ao fim de cada frame), `Observers` (`JumpAction`, `MouseButtonAction`, `TeleportAction`, `LookAtAction`, `VoxelEditAction`, `CycleSelectedBlockAction`).
  - Extração para render interpola `PreviousTransform` → `Transform` com `render_alpha`.
- **Física (`physics_world.rs`, `rapier3d 0.36`)**:
  - `PhysicsWorld`: pipeline de 4 etapas (`spawn_physics_bodies_system`, `sync_ecs_to_physics_system`, `step_physics_world_system`, `sync_physics_to_ecs_system` com `bypass_change_detection()`) + cleanup reativo `On<Remove<PhysicsHandle>>`.
  - `VoxelColliderCache`: extração bitwise de *surface voxels* de `MirrorChunkPage.solid` → `ColliderBuilder::voxels` por chunk (sem *ghost collisions*), construção assíncrona fora da main thread via `VoxelColliderBuilderWorker` (`THREAD_PRIORITY_BELOW_NORMAL`, `sync_from_mirror_async` com orçamento de apply `600 µs/frame` e fallback síncrono imediato em `dist_sq == 0`), remoção no unload do mirror.
  - Guarda `FrozenInUnknownChunk`: corpos congelam e requisitam chunks à `voxel_worker` quando sua AABB intersecta chunks não materializados ou sem colisor pronto.
- **Jogador e Gameplay**:
  - `KinematicCharacterController` (`PLAYER_SIZE = [0.6, 2.0, 0.6]`, `PLAYER_EYE_HEIGHT = 2.0`, `autostep 1.05 / 0.25`, com nova tentativa a `0.1` quando bloqueado, `snap_to_ground 0.5`, wall sliding, gravidade `-24.0 u/s²`, pulo `1.5` voxels).
  - Mira, seleção, colocação e remoção de blocos usam raycast 3D DDA tri-state (`physics_raycast_with_mirror`, `hittable` vs `blocking`, retorno `Hit`/`Miss`/`Unknown`).
- **Mobs — Etapa 1 Comportamental (`mob-ai-core`, `mob.rs`, `mob_nav.rs`, `mob_ai/`)**:
  - `MirrorManager` compartilhado via `Arc<parking_lot::RwLock<MirrorManager>>` permitindo leituras concorrentes.
  - Componentes ECS fatiados sem tags transitórias (`MobSpeciesId`, `MobLocomotion` com `frozen` escalar, `MobVitals`, `MobBrainState`, `MobNavigation`, `MobAnimationIntent`) + `CharacterControllerConfig` parametrizável em `PhysicsWorld::move_character_cuboid_with_config`.
  - `LocalNavWindow` tri-state (páginas ausentes/`PendingReadback` = intransponíveis), solver A\* 3D *time-sliced* (`MobPathfinderQueue`, `MAX_ASTAR_EXPANSIONS_PER_TICK = 512`), steering e guarda de borda em `FixedTickSet::Fast` (20 Hz).
  - Utility AI nativa com histerese, *staggering* por `ai_phase` e orçamento round-robin `MOB_UTILITY_AI_BUDGET_MICROSECONDS = 1500` (`Idle`, `Wander` com pré-checagem `is_standable_in_mirror`, `Graze` com reserva TTL em `VoxelReservationTable` e edição `core:grama` → `core:terra` via `PendingWorldCommands`, `Flee`), `LocalNavWindow::capture_with_fluid` por snapshot único de fluido e iteração por chunk y-contíguo, hibernação por chunk (`DormantEntityStore`) e spawn manual na tecla `E` (`SpawnMobAction`). O nascimento automático (`mob_spawning.rs`, `vox:chunk_mob_spawner` e `vox:structure_ambient_spawn`) confere o habitat da espécie (`MobHabitat`): mob terrestre não nasce em voxel com água e espera a água do mundo estar calculada; o spawn manual não confere.
- **Mobs — Etapa 2 Visual & Assets (`mob-visual-pipeline`)**:
  - `.vmod`/`.vpack` V8 com `BlockTags`, `MobSpecies`, `MobRigs` e `BlockbenchModels` (`mods/core/mobs/`), parser compartilhado `crates/vox-vpack/src/bbmodel.rs` (16 px = 1 voxel, suporte a Blockbench 5.0 `groups[]`, UVs por face e texturas PNG Base64 embutidas), Asset Baker topológico com cache binário em `cache/mobs/mobs_<hash>.mbake` (`mob_baker.rs`), avaliação de *rest pose* (`mob_render.rs`), e aba `Mobs` + edição de `Tags` de bloco no `Vox Mod Studio` (`tools/vox-mod-studio/src/ui/mobs_tab.rs`).
- **Mobs — Etapa 3 Animação Híbrida (`mob-hybrid-animation`)**:
  - Avaliador compartilhado de clipes TRS e stop-motion (`evaluate_clip_pose`, `rig_animated_preview_vertices`, `rig_animated_skeleton_lines`) em `crates/vox-vpack/src/bbmodel.rs`.
  - Baker multi-frame stop-motion (`MOB_BAKER_CACHE_VERSION = 3` com serialização/desserialização completa de `bone_names` e `clips`) e seleção por byte em `mob_cull` (`src/assets/shaders/mob_render.slang`, `packed_frames[2]`).
  - Controller híbrido (`crates/vox-engine/src/mob_anim.rs`, `FixedTickSet::EveryTick`, zona Tracy `mob_anim_control`): ponte `MobAnimationIntent` → clipes via `animation_map` (`idle`/`walk`/`graze`/`flee`), cross-fade `0.18 s`, *look-at* amortecido na cabeça, *spring-damper* na cauda e *step-up IK* nas pernas, avaliado por `extract_mob_render_instances_system` (zona Tracy `mob_pose_upload`).
  - Exposição WASM ECS ABI (`crates/vox-mod-abi/src/lib.rs`, `wasm_ecs_runtime.rs`): 4 componentes POD nativos adicionais (`vox:mob_species_id`, `vox:mob_vitals`, `vox:mob_brain_state`, `vox:mob_animation_intent`).
  - `Vox Mod Studio`: aba `Mobs` com listagem e reprodução de animações (~60 FPS, `Reproduzir`/`Pausar`, `Parar`, `Loop`, `0.5×`/`1×`/`2×`, barra de progresso), renderização de texturas embutidas `.bbmodel` via `gl_renderer.rs` e simulador `tools/sim/mob_anim_sim.py`.
- **Mobs — Nascimento por regras (`mob-biome-spawning`, `mob_spawning.rs`)**: a lista `spawn` da espécie define camada (`surface`, `cave`, `water`), biomas, solo, altitude, distância da água, hora, grupo, peso e limite por área. `vox_vpack::mob_spawn_rules` valida e indexa por bioma; o mob nasce entre `24` e `96` blocos do jogador, a 2 Hz.
- **Mobs — Ciclo de vida (`mob-lifecycle`, `mob_lifecycle.rs`)**: `lifecycle` (filhote, adulto, idade máxima) e `reproduction` (par saciado, ninhada, intervalo e limite por área). Com `health` em zero o mob toca `death`, é removido e emite `vox:mob_died` com causa e autor. `commands.spawn_mob` e `VOX_CMD_SPAWN_MOB` criam mobs completos pelo SDK.
- **Mobs — Ações e relações (`mob-behavior-actions`, `mob_ai/`, `mob_herd.rs`)**: 11 ações (`idle`, `wander`, `graze`, `flee`, `chase`, `attack`, `follow`, `drink`, `sleep`, `go_to`, `shelter`) escolhidas por urgência, com os componentes `vox:mob_predation`, `vox:mob_herd`, `vox:mob_needs` e `vox:mob_home`.
- **Mobs — Água (`mob-aquatic-locomotion`, `mob_aquatic.rs`)**: `habitat` `land`, `water` ou `amphibious` e `vox:mob_aquatic_locomotion`. Peixe fora d'água morre; mob terrestre boia e procura a margem.
- **Conteúdo do `core` (`core-living-world`, `tools/core_content/`)**: 18 biomas de superfície e 2 de caverna, 45 espécies, 829 blocos, casas, marcos, 3 vilas, 4 dungeons e 2 castelos, gerados por código. `mods/core/ecs/` tem 15 sistemas de interação (polinização, sementes, sucessão do solo, morte e queda de árvores, zeladores e defesas). `herbivore_pilot` não nasce mais no mundo. Guia: `docs/obsidian/conteudo-do-core.md`.

---

## 10. Observabilidade, Telemetria e Profiling

- **Telemetria (`telemetry.rs`)**: Vulkan timestamps + VMA + contadores `EMPTY` (`empty_chunks_active`, `slots_saved_total`) exportados em CSV/JSON, além de contadores de hardware GPU opt-in via `VK_KHR_performance_query` (`gpu_perf_counters.rs`, `[telemetry] hardware_counters = false` em `vox.ini`).
- **Tracy (`vox-tracy`)**: `tracy-client` sob `--features tracy` com `manual-lifetime` e `delayed-init` (inicializado após Vulkan). Zonas CPU (`frame`, `render_frame`, `ecs_*`, `rapier_*`, `worker_*`), **zonas GPU Vulkan nativas** (`TracyGpuContext` / `TracyGpuSpan` com upload monotônico de timestamps para `FrameTotal`, `ApplyEdits`, `BuildWorkQueue`, `FinalizeWorkQueue`, `MeshDraw`), plots e rastreamento de memória `RAM` (`#[global_allocator]`), `VRAM` e `VRAM_Blocks` com invariante `untracked_frees = 0`.
- **Journal de estado (`debug/journal/`, só com `debug_assertions`)**: `--journal`, `--journal-dir <pasta>` e `--journal-vram-mib <n>` (padrão 64, `0` desliga) gravam toda mudança de estado em `debug/<version>/journal/<data>_<hora>/`, um `.vjl` por jogador, mob, entidade, estrutura, chunk e buffer de VRAM (agrupados por tipo durante o jogo e separados ao fechar). Cada thread envia cópias do que possui; a thread `vox-journal` compara com o último valor e grava só a diferença, com fila limitada a 256 MiB e sem descarte. VRAM: cópia por quadro para um staging por frame em voo, slots alterados primeiro, buffers de até 1 MiB em seguida e rodízio nos demais. `vox journal list|text|timeline|state` converte para texto. Guia: `docs/obsidian/journal-de-estado.md`.
- **Diagnóstico e Qualidade**:
  - Crash dumps GPU (`gpu_crash_dump.rs`): breadcrumbs por passe via `VK_NV_device_diagnostic_checkpoints`, detecção dinâmica opcional de `GFSDK_Aftermath_Lib.x64.dll` e dump automático `gpu_crash_<timestamp>.json` em `ERROR_DEVICE_LOST`.
  - Guard completo de input live durante `--replay` (`EventBus::is_replay_active()`).
  - Validação opt-in de readback em chunk de superfície (`--validate-surface-readback`, exigindo sólidos + ar) e guarda de dimensão/mip-chain mínima segura (`MIN_SAFE_TEXTURE_DIMENSION = 16`).
- **API de consulta em debug (`debug-web-api`)**: `http://127.0.0.1:8690/`, somente leitura e só na build de debug; estado de chunks, blocos, estruturas, jogador, mobs, configuração e quadro em JSON. Flags `--debug-api-port` e `--no-debug-api`. Rotas em `docs/manual-tecnico.md`, seção 26.
- **Saídas de debug**: `./bin/debug/<version>/` (`tracy/`, `events/`, `telemetry/`, `journal/`, `log.txt`). Teardown fast-exit por padrão; `--full-teardown` executa destruição completa Vulkan para validação `0 VUIDs` + `untracked_frees = 0`.

---

## 11. Ferramentas de Autoria (`vox-mod-studio`)

- **Mundos salvos (`crates/vox-save`, `world_save`)**: cada mundo fica em `bin/profiles/<slug>/saves/<mundo>/`, ou na pasta escolhida no perfil, com `world.json` (manifesto), `world.previous.json` (gravação anterior), `session.lock` e `regions/*.vxr` (16³ chunks cada, `deflate` e CRC32). São gravadas só as diferenças em relação ao terreno gerado: blocos alterados, componentes de blocos, estruturas, mobs, líquidos, ticks por chunk, personagem e relógio. Nomes de conteúdo vão em paletas, e conteúdo de mods ausentes é preservado. Sem `--save`, nada é gravado. `[save] autosave_minutes` (padrão `5`, `0` desliga) controla a gravação automática; o menu tem `Salvar mundo` e a saída grava sempre. As regiões são lidas do disco conforme o jogador se move e saem da RAM quando ele se afasta: ficam carregadas as que tocam o raio de streaming mais 1 chunk, e são liberadas 8 chunks além dele. A RAM não depende do tamanho do save.
- **Vox Launcher (`tools/vox-launcher`, `vox launcher`)**: cada perfil em `bin/profiles/<slug>/` guarda `profile.json`, `vox.ini` e `game.vpack`; a biblioteca fica em `bin/mods/`. Cada perfil usa uma versão por mod, com dependências sempre acima de quem as usa; em conflito, vale o mod mais abaixo. O pacote é remontado quando mods, ordem ou `vox-pack.exe` mudam, e só substitui o anterior depois de `--check-content`. A tela de configurações é gerada do catálogo de `vox-config` e mostra o consumo estimado: `cost_table.json` corrigido pelas medições que o jogo grava em `bin/measurements/` enquanto é jogado pelo launcher. Cada perfil escolhe também a build (`vox.exe` ou `vox-debug.exe`), as flags do jogo e a pasta dos mundos.
- **Vox Mod Studio (`tools/vox-mod-studio`, `vox studio`)**: ferramenta desktop em Rust (`gpui` + `gpui-kit 0.12`) com renderer 3D OpenGL 3.3 Core offscreen (`glow` + WGL FBO → `gpui::RenderImage`) para criação, edição, validação e exportação de `.vmod` (fechando `BLK-44` e `BLK-46`):
  - **Vegetação**: aba com lista, presets e formulário de `vegetation/*.json` e mapa visto de cima de `128`, `256` ou `512` blocos. As plantas saem do mesmo `VegetationField` da engine; terreno, rios e clima vêm das funções compartilhadas em `vox-vpack` (`hydrology.rs`, `noise_graph.rs`). O painel mostra quantas colunas cada condição recusa. Geradores Slang do mod não são executados no mapa.
  - **Mobs**: a seção `Nascimento` da aba `Mobs` edita a lista `spawn` (camada, biomas, chão, altitude, distância da água, horário, grupo, peso e limite por área), valida cada regra e preserva o resto do JSON.
  - **Blocos**: propriedades (`solid`, `transparent`, `cast_shadows`, `emission`, `physics`, `light`), texturas por face + importação `.png`, malhas builtin (`cube`, `cross`, `inset_cube`) e importação de `.vox` (MagicaVoxel → `.vmesh` via `tools/vox2vmesh/vox2vmesh.exe`) com preview 3D orbital.
  - **Biomas**: composição de camadas de ruído (`simplex`/`perlin`/`cellular`, `add`/`subtract`, `octaves` 1..8), visualização em tempo real do ruído resultante (mapa 2D topográfico/escala de cinza + corte 1D + modo multi-bioma via `vox_vpack::worldgen`), propriedades climáticas/altura, seleção de blocos e spawns de estruturas com frequência (`chance_per_mille`). O recorte 3D de `128 × 128` colunas usa uma caixa ajustada à faixa de altura do terreno e das estruturas (`BiomeChunkFrame`), a seed da visualização é trocada na barra sem alterar a do mod, e o foco da câmera se move com botão direito, `Shift` + arrastar ou duplo clique.
  - **Estruturas Estáticas**: editor 3D estilo MagicaVoxel com picking 3D DDA (`Attach`, `Paint`, `Erase`, `BoxFill`, `BoxErase`, `Eyedropper`), espelhamento X/Z, filtro de fatia `Y`, paleta de blocos, `Undo`/`Redo` e serialização `layers_y`/`voxels`.
  - **Código ECS em módulos**: `ecs/<mod>.rs` é a raiz do crate (declara os módulos e registra componentes e sistemas), com um arquivo por componente em `ecs/components/`, um por sistema em `ecs/systems/` e código comum em `ecs/shared/`. Um arquivo usa outro com `use crate::shared::<nome>::<item>;`, e tudo compila em um só `ecs/<mod>.wasm`. O Studio mantém a raiz em dia (`ecs_modules.rs`), separa ao abrir os mods que ainda têm um arquivo só e detecta edições externas (`ecs_disk.rs`).
  - **Gravação em pasta**: o Studio só apaga ou move arquivos que ele mesmo leu (`disk_index.rs`): renomear ou excluir um item remove o arquivo antigo, e um arquivo com lista de blocos é separado em um por bloco. Campos de estrutura que o Studio não edita e arquivos que ele não abre (`fluids/`, `*.h`, `wasm/`) são preservados. Dois itens que usariam o mesmo arquivo interrompem a gravação.
  - **Dependências**: texturas, malhas e componentes `dep:nome` são lidos da pasta `dep` ao lado do mod; sem a pasta, a referência vira aviso.
  - **Pastas nas listas**: blocos, biomas, estruturas e mobs podem ser agrupados em pastas, gravadas em `studio_folders` no `mod.json` e ignoradas pela engine.
  - **Core compartilhado (`crates/vox-vpack`)**: `vmod.rs` (encode/decode `.vmod` bit-compatível com `vox-mod`) e `vmesh.rs` (parser `.vmesh` v2/v3 e malhas builtin).

---

## 12. Invariantes Inegociáveis

1. Voxel = `1` unidade³ sempre; objetos maiores = múltiplos voxels-parte.
2. Slot `0` da paleta é AR e nunca é reciclado.
3. `1 claim = 1 lote = 1 valor de timeline` (B1) + anti-ABA por `(coord, slot, generation)`.
4. Slot de ring em voo nunca é liberado fora do handler de conclusão (C2).
5. Orçamento mesh shader `256v/192t` (full), `192v/96t` (coarse) e `64v/126t` (heavy) garantido por construção.
6. Chunk com `CHUNK_FLAG_PALETTE_OVERFLOW` é somente-leitura.
7. Layouts de grid (mirror y-contíguo, `heights` z-contíguo, scratch/coarse x-contíguos) nunca se misturam.
8. Ownership do mundo pertence exclusivamente à `voxel_worker`.
9. `vox-ui` nunca depende de `vox-engine`.
10. `winit` é produtor puro no `EventBus`.
11. `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks` com `0 VUIDs`.

## Scripts WebAssembly (`.wasm`) para Estruturas em Mods (`wasm-mods`)
- **`.vmod` (`VMOD_VERSION = 1`)**: suporta `WasmModule = 9` (`scripts/*.wasm`, `wasm/*.wasm`, magic `\0asm` validado) e `ScriptSource = 10` (`scripts/*.rs`, `scripts/*.c`, `scripts/*.h`, preservado pelo Vox Mod Studio e ignorado pelo `vox-pack`).
- **`.vpack` (`VPCK_VERSION = 3`, header `792 B`, 28 seções)**: seção `WasmModules = 27` armazenando `(handler_name, wasm_bytes)`; decodificador Rust (`crates/vox-vpack`) retrocompatível com v2.
- **Runtime `wasmtime` (`crates/vox-engine/src/wasm_runtime.rs`)**: `wasmtime = "51.0"` enxuto (`cranelift`, `runtime`, `std`, sem WASI), *fuel metering*, limite de 16 MiB de memória linear e zones Tracy (`wasm_compile_module`, `wasm_on_generate`). Contrato C-ABI `"env"` exclusivo para geração procedural determinística com `host_palette_block`, `host_block_id`, `host_param`, `host_emit_voxel`, `host_emit_voxels_batch` (`EmittedVoxel` 16 B) e `host_log`; exports `"memory"` e `mod_on_generate`. Eventos de runtime de estruturas (`on_spawn`, `on_broken`, `on_replaced`, `on_tick`, `on_unload`) foram unificados no runtime ECS WASM (`"engine"`).
- **Integração**: `MultiblockRegistry` unifica `StructureHandler::Native | Wasm`, registrando automaticamente módulos `.wasm` de `VoxelAssets::wasm_modules` em `VoxelEngine::start`. SDKs em `sdk/c/vox_mod_sdk.h` e `sdk/rust/vox_mod_sdk.rs`.
- **Vox Mod Studio (`tools/vox-mod-studio`)**: aba `Scripts Wasm` com `Editor`/`EditorState` (`tree-sitter-c` e `tree-sitter-rust`), templates C/Rust, compilação assíncrona (`clang`/`rustc` → `wasm32-unknown-unknown`), inspeção de exports `.wasm` e vinculação a estruturas procedurais.
- **Simulação de Eventos, Modo Gameplay e Estruturas Dinâmicas (`tools/vox-mod-studio`)**:
  - `wasm_simulator.rs` executa `mod_on_generate` via `"env"` e simula eventos/ticks de estrutura (`on_spawn`, `on_tick` com `Play`/`Pause`/`Stop / Restart` + período em ms e **Modo Gameplay** disparando `on_broken`/`on_replaced` com clique esquerdo/direito, scroll para trocar bloco e `ESC` para restaurar) via mini-runtime ECS (`"engine"`).
- **`core:procedural_tree` via `.vmod`**: o gerador procedural de árvores foi migrado da engine nativa (`structure_tree.rs` removido) para [procedural_tree.rs](file:///d:/Dev/projects/vox/mods/core/scripts/procedural_tree.rs) / `procedural_tree.wasm` em `mods/core/scripts/`, empacotado em `bin/mods/core.vmod` → `bin/game.vpack` e carregado dinamicamente via `wasmtime`.
- **`core:cacto` via ECS WASM**: o comportamento de quebra em cadeia do cacto foi migrado de `mods/core/scripts/cacto.rs` para [cacto.rs](file:///d:/Dev/projects/vox/mods/core/ecs/cacto.rs) / `mods/core/ecs/cacto.wasm`, escutando `StructureVoxelBrokenMessage` e `BlockBrokenMessage`.

## Mods ECS via WebAssembly (`wasm-ecs-mods`)
- **Crates de ABI e SDK**: `crates/vox-mod-abi` (`#![no_std]`, `ABI_VERSION = 1`), `crates/vox-mod-macros` (`#[derive(Component)]` / `#[derive(ModMessage)]` com validação `#[repr(C)]` + `PodField` e custom section `"vox_reflect"` `VXRF` v1), `crates/vox-mod-sdk` (SDK Rust seguro: `Query<Q, F>`, `Commands` com `EntityTarget::temp` e `flush_commands`, `Res<Time>`/`Res<WorldInfo>`, `MessageReader`/`MessageWriter`, ponte voxel e `export_mod!`) e header C `sdk/c/vox_ecs_sdk.h`.
- **`.vmod` / `.vpack` V7**: `VmodEntryKind::EcsWasmModule = 13` (`ecs/*.wasm`), `EcsScriptSource = 14`; `.vpack` V7 (`VPCK_VERSION = 7`, `VPACK_SECTION_COUNT = 35`, `VPACK_HEADER_BYTES = 916`, seção `EcsWasmModules = 34`, retrocompatível V2–V6) + parser estático `vox_reflect` em Rust (`crates/vox-vpack/src/wasm_reflect.rs`) e Odin (`tools/vpack/wasm_reflect.odin`).
- **Runtime Host (`crates/vox-engine/src/wasm_ecs_runtime.rs`, `wasm_aot_cache.rs`)**: `ComponentRegistry` unificado (31 componentes nativos `vox:*`, incluindo os componentes modulares de mob `vox:mob_lifecycle`, `vox:mob_predation`, `vox:mob_herd`, `vox:mob_needs`, `vox:mob_home`, `vox:mob_aquatic_locomotion`, `vox:mob_perception`, `vox:mob_diet`, `vox:mob_fear`, `vox:mob_ground_locomotion`, `vox:mob_aerial_locomotion`, `vox:mob_brain_override` e de bloco `vox:explosive_fuse`, `vox:fuel_burner`, `vox:light_animator` + dinâmicos via `ComponentDescriptor::new_with_layout`), `DynamicMessageBus` (incluindo `vox:neighbor_changed` e os 5 `vox:random_*_tick`), sandbox `wasmtime` sem WASI (`consume_fuel`, `StoreLimits` 16 MiB, quarentena automática), empacotamento SoA por lote, write-back seletivo, agendamento nos `FixedTickSet` / `on_tick_interval` / `post_fixed_schedule`, ponte voxel/espacial/nav (`MirrorHandle`, `SpatialEntityGrid`, `WorldConditionCatalog`, `world_detonate`, `world_spawn_structure`, `register_edit_guard`, `register_chunk_ticker`, `sampler_*`), preservação de componentes dinâmicos e nativos stateful em `DormantVoxelStore`, cache AOT `.cwasm` (`bin/cache/wasm/`) e zones Tracy (`wasm_ecs_*`).

## Suíte Padrão de Modding (`modding-standard-suite`, `.vpack` v10)

- **`.vpack` v10 (`VPCK_VERSION = 10`, `VPACK_SECTION_COUNT = 44`, header `1096 B`, retrocompatível v2–v9)**: seções `40 = MOB_TAGS`, `41 = STRUCTURE_TAGS`, `42 = BLOCK_RULES` (nunca seta `BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY`) e `43 = WORLD_TICKERS`.
- **Regras declarativas e guards**: `WorldConditionCatalog` (com suporte a inteiros JSON codificados como float pelo Odin), `placement_rules` síncrono no `GameplayManager`, `support_rules` reativo em `NeighborChanged` (`MAX_NEIGHBOR_CASCADE_DEPTH = 4`) e guards WASM síncronos `BeforeBlockPlace`/`BeforeBlockBreak` (`MAX_GUARD_FUEL_PER_CALL = 50_000`).
- **`ChunkTicker` de 5 domínios**: `ChunkTickerRegistry` + `flora_tickers.rs` com máscaras densas O(1), MTTH (`PerChunk`/`PerEntity`), catch-up por chunk, `MAX_TICKER_CHUNKS_PER_TICK = 32`, `MAX_RANDOM_TICK_EVENTS_PER_TICK = 256`, `BudgetedBfsQueue` (`MAX_BFS_EXPANSIONS_PER_TICK = 512`) e 13 tickers padrão nativos. Cada `ChunkTicker` dispara no próprio período (`period_elapsed_since_last_run`) e tem cursor próprio de rodízio. As regras em JSON não dependem dessas mensagens: `growth_clock.rs` indexa por chunk os blocos com regra, visita até 32 chunks por passo num raio de 6 e sorteia com `1 - exp(-tempo desde a última visita / mean_interval_seconds)`, até `MAX_GROWTH_FIRINGS_PER_RUN = 256`, de modo que o tempo médio bate com o pedido em qualquer área carregada; ao recarregar um chunk, o tempo ausente conta. Em `structures/` e `mobs/`, `random_tickers` aceita uma lista (item com `ticker`) ou um objeto (`id`), e `structure`/`mob_species` omitidos valem o próprio arquivo. `NativeTickerCatalog::tracks_structure` marca as estruturas que têm regra, ticker próprio de domínio `structure` ou a tag de um `min_spacing_tag`: elas emitem `StructureSpawned` e ganham entidade mesmo sem `components`, e essa entidade não grava estado no save.
- **Mobs modulares e explosões/blocos prontos**: `mob_perception.rs` (player, mobs por tag via `SpatialEntityGrid`, blocos por tag e LOS opcional), Context Steering 2D de 16 direções em `mob_nav.rs`, `mob_aerial.rs` (AGL PID, whiskers 3D, A\* 3D esparso, *perching*, `locomotion_mode = Aerial`), `voxel_explosion.rs` (ray-march Fibonacci sphere multi-tick, `MAX_EXPLOSION_EDITS_PER_TICK = 512`, `blast_resistance`, reação em cadeia), `FuelBurner` e `LightAnimator` (5 perfis) e migração de `mods/core` (morcego, tocha, tnt, cacto, `oak_sapling`, cobre).

---

## 11. Geração de Mundo Extensível via Slang (`worldgen-slang-mods`)

- **Contrato na Engine (`src/assets/shaders/`)**: `worldgen_api.slang` define `[anyValueSize(16)] interface IBiomeGenerator`, `interface IWorldPipeline`, `extern struct ActiveWorldPipeline`, `extern static const bool HAS_DYNAMIC_BIOME_DISPATCH` e `extern struct SingleBiomeGenerator`. Os kernels `worldgen_chunk.slang` (`generate_voxels`), `worldgen_lod.slang` (`lod_generate`) e `worldgen_probe.slang` (`probe_worldgen_columns`) consomem apenas `worldgen_api`.
- **Geração Padrão no Mod `core`**: `mods/core/worldgen/layered_biome.slang` (`CoreLayeredBiomeGen`) e `mods/core/worldgen/climate_pipeline.slang` (`CoreClimatePipeline`) são declarados em `mods/core/mod.json` (`worldgen.pipeline` e `worldgen.default_biome_generator`).
- **Formatos `.vmod` / `.vpack` v4**: `VmodEntryKind::WorldgenSlang = 11`; `.vpack` v4 (header `860 B`, `32` seções, decode retrocompatível v2/v3) adiciona `WorldgenModules`, `WorldgenConfig`, `BiomeGenerators` e `BiomeCustomParams`, expandindo `BiomeDefinition` para `64 B` (`generator_type_id`, `custom_params_size`, `custom_params_address` BDA).
- **Linker Slang no Host (`crates/vox-engine/src/slang_linker.rs`)**: linka os módulos Slang do `.vpack` via `slangc` com `-conformance` (quando há >1 gerador) e especialização estática (`HAS_DYNAMIC_BIOME_DISPATCH = false`) quando há gerador único, valida via `rspirv-reflect` e armazena em cache por ponto de entrada (`bin/cache/worldgen/worldgen_<hash>_<ponto de entrada>.spv`), compilando em paralelo com `-O1`.
- **Paridade CPU ↔ GPU**: `probe_worldgen_columns` (`binding 50`, `WorldgenProbeGlobals` 32 B) consulta alturas/biomas na GPU para o spawn inicial (`main.rs`) e para ancoragem de estruturas/multiblocks (`voxel_worker.rs` / `voxel_lod.rs` / `voxel_multiblock.rs`).

## 12. Subvoxels Dinâmicos `16³` (`dynamic-subvoxels`)

- **Formato compacto (`crates/vox-engine/src/subvoxel_grid.rs`, `src/assets/shaders/lib/subvoxel_dda.slang`)**: grade `16×16×16` contida em `[0, 1]³` com indexação x-contígua (`x | (z<<4) | (y<<8)`), layout SoA `SubvoxelSlotGpu` (`10.768 B`: `header` `16 B` com `coarse_mask` `4³` + tight sub-AABB + flags, `occupancy[128]` 1 bit, `color_rgb565` 16 bits sRGB→linear e `alpha4[512]` 4 bits).
- **Pool compartilhado LRU + anti-ABA (`subvoxel_pool.rs`, `subvoxel_render.rs`)**: receitas procedurais (`SubvoxelRecipe`, `32 B`) são avaliadas na CPU/WASM e materializadas em `SubvoxelShapePool` (`SubvoxelShapeId` geracional, deduplicação por hash, cache LRU quando `refcount == 0`, aposentadoria adiada por `graphics_timeline`). `SubvoxelGpu` aloca buffers BDA e staging ring com paridade Tracy (`untracked_frees = 0`), gerenciados pela seção `[subvoxels]` (`max_shapes = 4096`, `max_instances = 32768`, `render_radius = 6`, `exact_collider_rebuild_budget = 4`).
- **Pipeline GPU (`subvoxel.slang`, `render_graph_bridge.rs`)**: culling frustum + Hi-Z (`subvoxel_cull`), mesh proxy de tight AABBs (`16` caixas/workgroup = `128v/192t` ≤ `256v/192t`), passe opaco em 2 modos (`outside` com `SV_DepthLessEqual` em Reversed-Z e `inside` com `CullMode::FRONT`), passe translúcido WBOIT (`alpha 1..14` front-to-back limitado pelo depth opaco) e tabela hash espacial GPU (`subvoxel_hash_build`) consultada por sombras e Wavefront PT via DDA 2 níveis (`4³ → 16³`).
- **Colisão configurável, mira e quebra integral (`physics_world.rs`, `physics.rs`, `gameplay.rs`)**: modos `none`, `bounding_box`, `tight_aabb` e `exact` (`SharedShape::voxels(1/16)` em `SubvoxelColliderCache` compartilhado por `SubvoxelShapeId`). Raycast CPU DDA `16³` acerta apenas subvoxels ocupados e remove o voxel inteiro via E1 (`request_voxel_edit(pos, 0)`).
- **Mods WASM, persistência e bloco piloto**: componente POD `vox:subvoxel_recipe` (`crates/vox-mod-abi`), persistência no `DormantVoxelStore` (`stateful_voxel.rs`) e bloco piloto `core:planta_filamento` (`mods/core/blocks/planta_filamento.json`, `"subvoxel": true`, `"collision_shape": "none"`).

## Terreno sob estruturas e proteção de construções (`terrain-adaptation`, `block-provenance`)

- **Formato `.vpack` v16** (`VPACK_SECTION_COUNT = 52`, `VPACK_HEADER_BYTES = 1240`): seção `StructureProperties = 51` com `STRUCTURE_FLAG_CARVE_AIR = 1 << 1` e `STRUCTURE_FLAG_WEATHERING = 1 << 2`, `terrain_fit` (`none`, `foundation`, `level`, com `max_fill`, `max_cut`, `margin` e `foundation_block`) e `roads` (largura, inclinação, saídas, bloco, ponte e bloco por bioma). Pacote antigo continua legível.
- **Ajuste do relevo** (`structure_terrain_fit.rs`, `voxel_multiblock.rs`): fundação, corte, nivelamento e espaço interno limpo entram no blueprint da célula, em full e coarse, com ordem estável e sem duplicar voxels. Áreas WFC usam `WfcSolver::with_surface_slack` conforme o modo de ajuste.
- **Caminhos** (`structure_roads.rs`): A* em grade de 4 voxels, largura, bloco por bioma, ponte sobre água e carimbo full e coarse. A vegetação mantém 1 bloco de folga das colunas de caminho e sai das áreas `Large`.
- **Proveniência de blocos** (`block_provenance.rs`): registro por chunk, lista ordenada até 2048 voxels e bitmap acima, 100 mil blocos em menos de 1 MiB. Persistido na seção 7 (`SECTION_PLAYER_BLOCKS`) de cada região e publicado por snapshot sem bloqueio.
- **Proteção contra a natureza**: edições com causa `GROWTH`, `SPREAD`, `TICKER` ou `MOB` em bloco do jogador ou de estrutura não `weathering` são recusadas na worker (`WorldLifecycleEvent::VoxelEditRefused`, mensagem `MESSAGE_VOXEL_EDIT_REFUSED`), salvo se o bloco crescente declara `overgrows` para o bloco existente. O ticker espera 600 ticks antes de insistir no voxel recusado, e brotos só viram árvore onde não há bloco protegido.
- **Mods**: `engine::voxel_get_provenance` devolve `VOXEL_PROVENANCE_PLAYER_BUILT`, `VOXEL_PROVENANCE_STRUCTURE` e `VOXEL_PROVENANCE_STRUCTURE_WEATHERING`; condição `player_built` e funções `is_player_built`, `is_structure_voxel` e `is_protected_from_nature` no SDK.
- **Vox Mod Studio**: seção "Adaptação ao Terreno" nos inspetores de estrutura estática, procedural e WFC, e alternância "Plano" / "Encosta" na pré-visualização.

### Pendências

- **`terrain-adaptation`**
  - `TAD-04`: teste com 100 povoados em relevo variado sem peça flutuando.
  - `TAD-05`: gerar `road_blueprints` entre áreas `Large` vizinhas (`build_road_blueprint`, `compute_area_road_exits`, `canonical_road_pair`); hoje só o carimbo e o afastamento da vegetação estão ligados, e `structure_roads.rs` ainda emite avisos de código não usado.
  - `TAD-06`: margem de vegetação para estruturas `Standard` e publicação de `StructureOccupancySnapshot` para leitura sem bloqueio.
  - `TAD-07`: seletores de bloco de fundação, de estrada e de ponte, que hoje só existem no modelo e no JSON.
  - `TAD-08`: `vox build`, `vox build --tracy`, replay com `--validation --full-teardown` (`0 VUIDs`, `untracked_frees = 0`) e `vox perf -OutputName terrain-adaptation` contra a `main`.
- **`block-provenance`**
  - `BPR-02`: rodar `cargo test -p vox-save` (teste novo `save_format_player_blocks_round_trip_and_absent_section`) e criar o teste de ida e volta de `player_blocks` em `world_save/tests.rs`.
  - `BPR-03` e `BPR-04`: rodar `vox test voxel_multiblock` e `vox test voxel_worker`.
  - `BPR-06`: conferência no jogo, `--validation --full-teardown`, `vox perf -OutputName block-provenance` e `untracked_frees = 0`.
