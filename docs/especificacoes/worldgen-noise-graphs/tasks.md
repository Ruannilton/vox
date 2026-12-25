# worldgen-noise-graphs — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — FBM Multi-Oitava e IR/VM de Grafos

- [x] **WGN-01 — Corrigir FBM/Ridged/PingPong multi-oitava em Rust e Slang**
  - **Depende de**: —
  - **Escopo**: ativar `FNL_FRACTAL_FBM` quando `octaves > 1` e adicionar `worldgen_noise_2d_fractal` em `src/assets/shaders/worldgen_api.slang`; implementar `FNL_FRACTAL_FBM`/`RIDGED`/`PINGPONG` e despacho fractal em `crates/vox-vpack/src/worldgen.rs`.
  - **Validação**: `cargo test -p vox-vpack` (testes confirmando diferença entre 1 e múltiplas oitavas e estabilidade FBM/Ridged/PingPong).

- [x] **WGN-02 — Implementar IR de grafos, compilador com inlining/linear-scan (`regs[16]`) e VM compartilhada**
  - **Depende de**: `WGN-01`
  - **Escopo**: definir `NoiseGraphHeader` (16 B), `NoiseNodeOp` (64 B), `ColumnTileSample` (8 B), `BiomeGlobals` (96 B) e `BiomeDefinition` (80 B) em `crates/vox-vpack/src/types.rs` e `src/assets/shaders/lib/gpu_types.slang`; criar `crates/vox-vpack/src/noise_graph.rs` (inlining estático de `SubGraph`, detecção de ciclos, alocação em 16 registradores, `eval_graph_value_cpu`, `worldgen_column_topographic_cpu`); implementar `eval_graph_value` e `ColumnSample` em `src/assets/shaders/worldgen_api.slang`.
  - **Validação**: `cargo test -p vox-vpack` (testes de tamanho de structs, inlining, ciclo, limite de registradores e determinismo CPU).

---

## Fase 2 — `.vmod`/`.vpack` v5 e `mod core` Topográfico

- [x] **WGN-03 — Estender `.vmod` (`WorldgenGraph = 12`) e `.vpack` v5 (33 seções) em Odin e Rust**
  - **Depende de**: `WGN-02`
  - **Escopo**: atualizar `tools/vpack/{types,vmod_format,vpack_format}.odin`, `tools/vox_mod/main.odin`, `tools/vox_pack/{resolver,builder}.odin` e `crates/vox-vpack/src/{vmod,types,format}.rs` para empacotar `worldgen/graphs/*.vgraph.json`, ler campos topográficos de `mod.json`/`biomes/*.json` e decodificar `.vpack` v5 mantendo retrocompatibilidade v2/v3/v4.
  - **Validação**: compilar `vox_mod` e `vox_pack` em Odin, gerar `core.vmod` + `bin/game.vpack` e rodar `cargo test -p vox-vpack`.

- [x] **WGN-04 — Criar grafos base e `CoreTopographicPipeline` no `mod core` + simulador Python**
  - **Depende de**: `WGN-03`
  - **Escopo**: criar `mods/core/worldgen/graphs/{base_terrain,erosion,temperature,humidity}.vgraph.json`, `mods/core/worldgen/topographic_pipeline.slang`, atualizar `mods/core/worldgen/{layered_biome,climate_pipeline}.slang`, `mods/core/mod.json`, `mods/core/biomes/*.json`; criar `tools/sim/noise_graph_sim.py` e atualizar `tools/sim/{biomes_sim,worldgen_link_sim}.py`.
  - **Validação**: `python tools/sim/noise_graph_sim.py`, `python tools/sim/biomes_sim.py`, `python tools/sim/worldgen_link_sim.py` e rebuild de `core.vmod` + `bin/game.vpack`.

---

## Fase 3 — Passe 2D com Halo, BDA, LOD Cache e Paridade CPU

- [x] **WGN-05 — Implementar `worldgen_columns_2d` (`34×34`), `generate_voxels` leve e cache 2D no `worldgen_lod.slang`**
  - **Depende de**: `WGN-04`
  - **Escopo**: adicionar `worldgen_columns_2d` e leitura do tile `34×34` com declividade $|\nabla h|$ em `src/assets/shaders/worldgen_chunk.slang`; adicionar cache `groupshared` de colunas em `src/assets/shaders/worldgen_lod.slang`; registrar o 4º entry point e reflexão em `crates/vox-engine/src/slang_linker.rs`.
  - **Validação**: `cargo test -p vox-engine slang_linker` e `spirv-val --target-env vulkan1.4`.

- [x] **WGN-06 — Alocar buffers BDA na GPU, despachar passe 1A→1B e instrumentar `WorldgenColumns2D` no Tracy**
  - **Depende de**: `WGN-05`
  - **Escopo**: compilar grafos em `voxel_assets.rs`, alocar/destruir `noise_graph_headers`, `noise_graph_ops` e `column_tiles_scratch` em `voxel_gpu.rs`, preencher endereços BDA em `voxel_gpu_uploads.rs`, criar `worldgen_columns_pipeline` em `voxel_gpu_pipelines.rs` e despachar 1A→1B com `COMPUTE_GPU_QUERY_COUNT = 8` e span `"WorldgenColumns2D"` em `voxel_worker.rs`.
  - **Validação**: `cargo test --workspace` e `cargo test --workspace --features tracy`.

- [x] **WGN-07 — Paridade CPU para estruturas sem stall de fence e `invalidate_allocation` no mirror**
  - **Depende de**: `WGN-06`
  - **Escopo**: usar `worldgen_column_topographic_cpu` em `voxel_multiblock.rs`/`voxel_worker.rs` quando `can_use_cpu_worldgen_parity` for true (mantendo `probe_worldgen_columns` como fallback para Slang customizado) e chamar `invalidate_allocation` no `mirror_export_ring` antes da cópia CPU.
  - **Validação**: `cargo test --workspace --features tracy`.

---

## Fase 4 — Editor Visual de Grafos no Vox Mod Studio (GPUI)

- [x] **WGN-08 — Persistência `.vgraph.json`/`.vmod`, campos topográficos e preview de grafo no Studio**
  - **Depende de**: `WGN-04`
  - **Escopo**: estender `tools/vox-mod-studio/src/{model,io,noise_preview}.rs` e `tools/vox-mod-studio/src/ui/{manifest_tab,biomes_tab}.rs` para carregar/salvar `worldgen/graphs/*.vgraph.json` e `VmodEntryKind::WorldgenGraph = 12`, editar parâmetros topográficos e renderizar preview 2D + corte transversal por grafo e mundo topográfico.
  - **Validação**: `cargo test -p vox-mod-studio -- --test-threads=1`.

- [x] **WGN-09 — Implementar aba visual `Grafos` em GPUI (`graphs_tab.rs`)**
  - **Depende de**: `WGN-08`
  - **Escopo**: adicionar `EditorTab::WorldgenGraphs` em `app_shell.rs` e criar `tools/vox-mod-studio/src/ui/graphs_tab.rs` com lista de grafos, paleta de nós, canvas GPUI interativo (drag, conexões, pinos tipados), HUD de custo (`ops`, `regs X/16`, `noise_samples`, erros) e inspetor + preview ao vivo.
  - **Validação**: `cargo test -p vox-mod-studio -- --test-threads=1` e `cargo build --bin vox-mod-studio`.

---

## Fase 5 — Validação Integrada, Captura Tracy e Documentação

- [x] **WGN-10 — Validação end-to-end, captura Tracy (`0 VUIDs`, `untracked_frees = 0`) e atualização da documentação**
  - **Depende de**: `WGN-07`, `WGN-09`
  - **Escopo**: rodar suíte completa (`cargo test --workspace`, `--features tracy`, `vox-mod-studio`, simuladores Python, `spirv-val`), executar `bin/vox.exe --full-teardown` e captura Tracy validando `0 VUIDs`, `untracked_frees = 0` e zona `WorldgenColumns2D`, e atualizar `00-especificacao-raiz.md`, `backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: logs limpos (`0 VUIDs`, `untracked_frees=0`) e todas as tasks marcadas `[x]`.
