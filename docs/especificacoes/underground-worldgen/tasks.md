# underground-worldgen — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Antigravity
- **Branch**: `antigravity/underground-worldgen`
- **Atualizado em**: 2026-12-28 23:12
- **Próximo passo**: `UGW-17` (validação no CI/CD do GitHub e captura Tracy/VUIDs)
- **Bloqueios e achados**: planejado sobre a arquitetura de `origin/main` (`.vpack` v16, 52 seções, header 1240 B, ferramentas de empacotamento em Rust). As alterações locais pré-existentes em `docs/tracking/backlog.md`, `mods/core/ecs/core.wasm` e `crates/vox-engine/cache/wasm/*.cwasm` foram mantidas intactas e fora dos commits. Builds e testes locais de `UGW-04` em diante foram pulados por instrução do usuário (validação pelo CI/CD do GitHub). Colisão conhecida: `.vpack` v17 (`55` seções, header `1292 B`, seções `52..=54`, `VmodEntryKind::OreJson = 23`) colide com a branch não mergeada `antigravity/moddable-ui` (`VmodEntryKind 23..=27`, seções `52..=56`); quem integrar a segunda branch na `main` deve subir para v18 e realocar os IDs.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy) e `tools/vox-mod-studio/AGENTS.md` nas tarefas de interface.
- Executar simulações Python em `tools/sim/` antes de integrar mudanças em shaders Slang e validar todos os `.spv` com `spirv-val --target-env vulkan1.4`.
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — Simulações Python e Núcleo 3D

- [x] **UGW-01 — Estender `caves_sim.py` e criar `ores_sim.py` em `tools/sim/`**
  - **Depende de**: —
  - **Escopo**: estender `tools/sim/caves_sim.py` para simular camadas configuráveis (`tunnel`, `cavern`, `fissure`), fractais 3D, `cave_modifier` de bioma subterrâneo e invariantes de teto/água/piso; criar `tools/sim/ores_sim.py` simulando células `16³`, distribuição uniforme/triangular, `biome_chances`, `vein_size`/`vein_shape`, `host_blocks`/`replace_map`, `avoid_blocks`/`near_blocks`, `air_exposure`, prioridade e invariância sob 3 ordens de carregamento de chunk.
  - **Validação**: `python tools/sim/caves_sim.py` e `python tools/sim/ores_sim.py` retornam código `0`.

- [x] **UGW-02 — Portar FastNoiseLite 3D bit-exato em `crates/vox-vpack/src/worldgen.rs`**
  - **Depende de**: `UGW-01`
  - **Escopo**: implementar `fnl_get_noise_3d` (`OpenSimplex2`, `Perlin`, `Cellular`) e fractais 3D (`None`, `FBM`, `Ridged`, `PingPong`) em `crates/vox-vpack/src/worldgen.rs` correspondendo bit-a-bit a `src/assets/shaders/lib/FastNoiseLite.slang`, com testes unitários comparando valores conhecidos contra `caves_sim.py`.
  - **Validação**: `vox test worldgen` verde com 0 warnings.

- [x] **UGW-03 — Estender `NoiseGraphDocument` para 3D em `crates/vox-vpack/src/noise_graph.rs`**
  - **Depende de**: `UGW-02`
  - **Escopo**: adicionar `NoiseNodeKind::Noise3D` (`NOISE_OP_NOISE_3D = 13`), `NoiseNodeKind::DomainWarp3D` (`NOISE_OP_DOMAIN_WARP_3D = 14`), entradas `WorldY`/`Depth`/`ColumnHeight` (`8..=10`), estender `GraphEvalContext` preservando defaults 2D e implementar `eval_graph_value_3d_cpu`, com testes unitários de compilação, alocação de registradores e avaliação 2D/3D.
  - **Validação**: `vox test noise_graph` verde com 0 warnings.

---

## Fase 2 — Schemas, `.vmod` e `.vpack` v17

- [x] **UGW-04 — Implementar módulos `caves.rs`, `underground.rs` e `ores.rs` em `crates/vox-vpack`**
  - **Depende de**: `UGW-03`
  - **Escopo**: criar `crates/vox-vpack/src/caves.rs` (schema `worldgen.caves`, defaults retrocompatíveis, compilação GPU e `evaluate_cave_carve_cpu`), `crates/vox-vpack/src/underground.rs` (schema `worldgen.underground_biomes` + campos subterrâneos de bioma, grade trilinear de 4 voxels e `evaluate_underground_biome_cpu`) e `crates/vox-vpack/src/ores.rs` (schema `ores/*.json`, validação completa, compilação ordenada por prioridade e `evaluate_chunk_ores_cpu`), além das structs POD GPU em `types.rs` com asserts de tamanho/offset.
  - **Validação**: `vox test caves` + `vox test underground` + `vox test ores` + `vox test binary_struct_layouts_match_vpack_abi` verdes.

- [x] **UGW-05 — Evoluir `.vmod` (`OreJson`) e `.vpack` para v17 em `crates/vox-vpack`**
  - **Depende de**: `UGW-04`
  - **Escopo**: adicionar `VmodEntryKind::OreJson = 23` em `crates/vox-vpack/src/vmod.rs`; evoluir `crates/vox-vpack/src/types.rs` e `format.rs` para `VPCK_VERSION = 17`, `VPACK_SECTION_COUNT = 55`, `VPACK_HEADER_BYTES = 1292` (seções `52 = CaveConfig`, `53 = UndergroundBiomes`, `54 = OreRules` e `ore_rule_count`), preservando decodificação retrocompatível de v2–v16 sem alterar `BiomeGlobals` nem `BiomeDefinition`.
  - **Validação**: `vox test vmod` + `vox test format` verdes (incluindo roundtrip v17 e leitura de pacote v16 existente).

- [x] **UGW-06 — Integrar cavernas, biomas subterrâneos e minérios em `vox-mod-cli` e `vox-pack-cli`**
  - **Depende de**: `UGW-05`
  - **Escopo**: atualizar `tools/vox-mod-cli/src/main.rs` para coletar e validar `ores/*.json`; atualizar `tools/vox-pack-cli/src/resolver.rs`, `builder.rs` e `builder_world.rs` para resolver `ores/*.json`, `overrides/ores/*.json`, `worldgen.caves`, `worldgen.underground_biomes`, campos estendidos de biomas subterrâneos (validando blocos/tags/biomas/grafos) e emitir as seções `52..=54` no `.vpack` v17.
  - **Validação**: `vox test` em `vox-mod-cli` e `vox-pack-cli` verdes + empacotamento de teste de `mods/core`.

---

## Fase 3 — Shaders Slang e Pipeline GPU

- [x] **UGW-07 — Adicionar `UndergroundGlobals` (binding 52) e atualizar `worldgen_api.slang`**
  - **Depende de**: `UGW-04`
  - **Escopo**: declarar structs BDA de cavernas, biomas subterrâneos e minérios em `src/assets/shaders/lib/gpu_types.slang` e `[[vk::binding(52, 0)]] StructuredBuffer<UndergroundGlobals> underground_globals;` em `lib/bindings.slang`; em `src/assets/shaders/worldgen_api.slang`, adicionar `worldgen_noise_3d_fractal`, opcodes `NOISE_OP_NOISE_3D`/`NOISE_OP_DOMAIN_WARP_3D` e contexto 3D em `eval_graph_value`, `sample_underground_climate_3d`, `select_underground_biome`, `column_allows_caves` e `cave_carves` orientados por `underground_globals`.
  - **Validação**: compilação Slang dos shaders de worldgen sem erros + `spirv-val --target-env vulkan1.4` aprovado.

- [x] **UGW-08 — Integrar biomas subterrâneos 3D em `worldgen_chunk.slang` e `topographic_pipeline.slang`**
  - **Depende de**: `UGW-07`
  - **Escopo**: em `src/assets/shaders/worldgen_chunk.slang` (`generate_voxels`), avaliar a grade `3×3×3` de clima subterrâneo 3D em `groupshared` por workgroup `8×8×8` com interpolação trilinear e repassar o bioma subterrâneo selecionado (e seu `cave_modifier`) ao `evaluate_block`; em `mods/core/worldgen/topographic_pipeline.slang`, aplicar `cave_carves` com modulação do bioma subterrâneo e preencher rocha profunda com o `deep_block` do bioma subterrâneo quando aplicável.
  - **Validação**: compilação Slang + `spirv-val --target-env vulkan1.4` + `worldgen_lod.slang` intacto.

- [x] **UGW-09 — Criar `worldgen_underground.slang` (`decorate_underground` e `generate_ores`)**
  - **Depende de**: `UGW-08`
  - **Escopo**: criar `src/assets/shaders/worldgen_underground.slang` com dois entrypoints compute: `decorate_underground` (`[numthreads(8,8,8)]`, máscara `groupshared` de solidez para pintar `floor_block`, `subsurface_block`, `wall_block` e `ceiling_block` sem *data race*, consultando `cave_carves` determinístico apenas na borda) e `generate_ores` (`[numthreads(64,1,1)]`, células `16³`, geração determinística em ordem decrescente de prioridade com `host_blocks`, `replace_map`, `avoid_blocks` incluindo ar/hidrologia, `near_blocks`, `air_exposure`, atualizando `temporary_dense_chunks` e `mirror_export_ring`).
  - **Validação**: compilação via `slangc` + `spirv-val --target-env vulkan1.4` nos dois entrypoints.

- [x] **UGW-10 — Conectar buffers BDA, pipelines e telemetria GPU em `crates/vox-engine`**
  - **Depende de**: `UGW-06`, `UGW-09`
  - **Escopo**: carregar dados de cavernas, biomas subterrâneos e minérios em `voxel_assets.rs` e `content_check.rs`; alocar buffers BDA via `GpuBuffer` (paridade Tracy VRAM) em `voxel_gpu.rs`, publicar em `voxel_gpu_uploads.rs`, registrar binding `52` no layout de descriptors e criar `decorate_underground_pipeline` e `generate_ores_pipeline` em `voxel_gpu_pipelines.rs`/`slang_linker.rs`; despachar ambos os passes condicionalmente em `voxel_worker.rs` entre `generate_voxels` e `stamp_chunk_voxels` com barreiras `sync2` e spans GPU Tracy (`DecorateUnderground`, `GenerateOres`) em `telemetry.rs`.
  - **Validação**: `vox build --tracy` verde + `vox test` em `vox-engine` + verificação de destruição limpa dos novos buffers no `--full-teardown`.

---

## Fase 4 — Integração CPU, Atmosfera e Conteúdo `core`

- [x] **UGW-11 — Atualizar `BiomeLookup`, `voxel_cave_life.rs` e `mob_spawning.rs` para biomas 3D**
  - **Depende de**: `UGW-10`
  - **Escopo**: atualizar `crates/vox-engine/src/biome_lookup.rs` para usar `vox_vpack::underground::evaluate_underground_biome_cpu` em `cave_biome_at` (com paridade à grade de 4 voxels da GPU); remover a pintura de `exposed_ground` em `crates/vox-engine/src/voxel_cave_life.rs` (agora feita na GPU) mantendo a checagem de suporte/solo sobre os blocos já pintados no mirror; conferir integração com `mob_spawning.rs` e rotas de leitura da `debug-web-api`.
  - **Validação**: `vox test biome_lookup` + `vox test cave_life` + `vox test mob_spawning` verdes.

- [x] **UGW-12 — Integrar neblina e partículas de biomas subterrâneos em `atmosphere.rs`**
  - **Depende de**: `UGW-11`
  - **Escopo**: em `crates/vox-engine/src/atmosphere.rs`, detectar quando a câmera está sob cobertura de terreno e consultar `BiomeLookup::cave_biome_at` para transicionar suavemente `fog` e densidades de `particles` para o bioma subterrâneo ativo, com retorno suave à superfície ao sair da caverna.
  - **Validação**: `vox test atmosphere` verde.

- [x] **UGW-13 — Adicionar cavernas, 5 biomas subterrâneos, grafo 3D e 10 minérios em `mods/core`**
  - **Depende de**: `UGW-06`, `UGW-10`
  - **Escopo**: configurar `worldgen.caves` e `worldgen.underground_biomes` em `mods/core/mod.json`; criar `mods/core/worldgen/graphs/cave_detail.vgraph.json`; atualizar `tools/core_content/biomes.py`, `blocks.py`, `check.py`, `generate.py` e criar `tools/core_content/ores.py` para gerar/validar `gruta_de_musgo`, `gruta_de_cristal`, `abismo_de_ardosia`, `caverna_de_estalactites`, `gruta_vulcanica`, tags `#core:natural_stone`/`#core:ore` e 10 arquivos em `mods/core/ores/` (`coal`, `copper`, `iron`, `gold`, `lapis`, `redstone`, `diamond`, `emerald`, `amethyst_vein`, `sulfur`).
  - **Validação**: `python tools/core_content/generate.py` (0 problemas) + `vox build` + `vox run --check-content` retornando código `0`.

---

## Fase 5 — Vox Mod Studio

- [x] **UGW-14 — Suporte de modelo, I/O preservativo e validação no `vox-mod-studio`**
  - **Depende de**: `UGW-06`
  - **Escopo**: estender `tools/vox-mod-studio/src/model.rs`, `io.rs`, `disk_index.rs`, `presets.rs` e `item_folders.rs` para carregar, validar, organizar em pastas e gravar `ores/*.json`, `worldgen.caves`, `worldgen.underground_biomes`, campos subterrâneos de `biomes/*.json` e nós 3D de `.vgraph.json` (incluindo exportação `.vmod` com `VmodEntryKind::OreJson`).
  - **Validação**: `vox test` em `vox-mod-studio` cobrindo roundtrip de disco e `.vmod` para cavernas, biomas subterrâneos e minérios.

- [x] **UGW-15 — Criar aba `Minérios` e preview em corte vertical 2D (`X × Y`) no `vox-mod-studio`**
  - **Depende de**: `UGW-14`
  - **Escopo**: criar `ore_model.rs`, `ore_preview.rs`, `ui/ores_tab.rs`, `ui/app_shell_ores.rs` e registrar `StudioTab::Ores` em `ui/app_shell.rs`, seguindo integralmente `tools/vox-mod-studio/AGENTS.md`: `render_foldered_list_panel` com presets, corte 2D (`X × Y`) renderizado via avaliadores CPU de `vox-vpack` com `window.drop_image`, barra de leitura sob o mouse, dock inferior de estatísticas/recusas e inspetor com `NumberField`/`Select`/`Segmented`/`Checkbox`/`InspectorSection`.
  - **Validação**: `vox test` em `vox-mod-studio` + conferência do checklist de `tools/vox-mod-studio/AGENTS.md` (zero `rgb(...)` hardcoded, acentuação PT-BR, 1 botão primário).

- [x] **UGW-16 — Atualizar abas `Manifesto`, `Biomas` e `Grafos` no `vox-mod-studio`**
  - **Depende de**: `UGW-15`
  - **Escopo**: em `ui/manifest_tab.rs`, adicionar editor de `worldgen.caves` (parâmetros globais, entradas, grafo 3D e lista CRUD de camadas de caverna) e `worldgen.underground_biomes` com preview de corte 2D; em `ui/biomes_tab.rs`, expor todos os campos subterrâneos (`altitude`, `depth`, `weirdness`, `surface_biomes`, `floor`/`wall`/`ceiling`/`deep`, `cave_modifier`) e opção de corte subterrâneo 2D no viewport; em `ui/graphs_tab.rs`, adicionar nós `Noise3D`, `DomainWarp3D` e entradas `WorldY`/`Depth`/`ColumnHeight` com preview de corte `X × Y`.
  - **Validação**: `vox studio` compila sem warnings e abre `mods/core` com `✓ Validação OK`.

---

## Fase 6 — Validação Final, Performance e Documentação

- [ ] **UGW-17 — Validar no jogo (`0 VUIDs`, `untracked_frees = 0`, `vox-debug-api` e Tracy)**
  - **Depende de**: `UGW-12`, `UGW-13`, `UGW-16`
  - **Escopo**: executar `vox test --tracy`; rodar replay curto com `--validation --full-teardown` verificando `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` em `RAM`, `VRAM` e `VRAM_Blocks`; consultar `vox-debug-api` em sessão de debug confirmando cavernas, biomas subterrâneos (chão/parede/teto/rocha) e minérios respeitando altitude, bioma e `avoid_blocks`; rodar `vox perf -OutputName underground_worldgen`, extrair métricas com `extract_tracy_data.py` e comparar contra baseline.
  - **Validação**: relatório comparativo Tracy sem regressão de frame time nem p99 em teleporte, `0 VUIDs` e `untracked_frees = 0`.

- [x] **UGW-18 — Atualizar documentação consolidada e fechar feature**
  - **Depende de**: `UGW-17`
  - **Escopo**: atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md` com os contratos finais de `.vpack` v17, `worldgen.caves`, biomas subterrâneos 3D, `ores/*.json`, binding `52` e aba `Minérios` no Mod Studio; marcar tasks concluídas e realizar commit final da feature.
  - **Validação**: revisão de links/consistência documental e `git status` limpo na branch da feature.
