@AGENTS.md

## Específico do Claude

- **Nome em `## Estado`**: `Claude`.
- **Skills**: `.claude/skills/` contém apenas ponteiros gerados; o conteúdo está em `.agents/skills/`. Fluxo específico novo vira skill, não texto neste arquivo.
- **Comandos**: usar o `vox` descrito em `AGENTS.md`. Na ferramenta PowerShell, `.\vox <comando>`; na Bash, `python tools/vox_cli <comando>`. `vox tracy`, `vox studio` e `vox launcher` só retornam quando a janela fecha: rodar em segundo plano.
- **Memória automática**: serve só de rascunho. O que o Antigravity também precisar saber vai para o repositório.
- **Na nuvem (Linux, sem GPU)**: a engine não roda; deixar em aberto as tasks que exigem execução, Tracy ou VUIDs e registrar isso em `## Estado`.
- **No PC do Ruan**: uma compilação Rust por vez, com `CARGO_BUILD_JOBS=4` no ambiente da sessão e prioridade abaixo do normal. O que não precisa de GPU compila na nuvem. Não abrir o jogo nem medir durante uma compilação.

## Modelos e subagentes

| Tarefa | Modelo |
|---|---|
| Arquitetura, especificações, bugs difíceis, otimização | `opus` (o **modelo forte** do `AGENTS.md`) |
| Documentação, ajustes de UI, build, mudanças bem definidas | `sonnet` (o **modelo rápido** do `AGENTS.md`) |
| Buscas e tarefas simples em subagentes | `haiku` |

- Passar o modelo no parâmetro `model` do Agent.
- Se o `sonnet` precisar de várias correções na mesma tarefa, passar para o `opus`.
- Delegar explorações amplas e pedir só a conclusão. O que é pequeno (buscas pontuais, correção de poucas linhas) fazer direto, sem subagente.

## Economia de contexto

- Saída curta: `cargo build --message-format=short` e `cargo test -q`.
- Testar só o afetado. Na nuvem: `cargo test -p <crate> -q`. No PC do Ruan: `vox test <filtro> -q`, porque `-p` duplica artefatos na `target`. O pacote de `crates/vox-app` é `vulkan-engine`.
- Em logs e arquivos grandes, filtrar antes de ler (`rg`, `head`, `tail`). Começar pelo mapa abaixo em vez de listar o repositório.
- Uma thread por entrega (normalmente um PR). Assunto sem relação pede thread nova ou `/clear`.
- Ao encerrar trabalho incompleto, deixar em `## Estado` o estado atual, as decisões, os arquivos afetados e o próximo passo.
- Em tarefa grande, apresentar o plano antes de implementar.

## Mapa dos módulos

Atualizar quando a estrutura mudar.

| Caminho | Conteúdo |
|---|---|
| `crates/vox-app` | Binário `vox`: janela `winit` e laço principal (`voxapp/`) |
| `crates/vox-engine/src` | Engine. Mundo e streaming: `voxel_engine.rs`, `voxel_worker.rs`, `voxel_lod.rs`, `voxel_mirror.rs`, `voxel_edit.rs` |
| `crates/vox-engine/src` (cont.) | Vegetação e estruturas: `voxel_vegetation*.rs`, `voxel_cave_life.rs`, `voxel_multiblock.rs`, `structure_wfc.rs` |
| `crates/vox-engine/src` (cont.) | Água: `voxel_fluid*.rs`, `voxel_hydrology*.rs`, `voxel_river_terraces.rs`, `voxel_river_falls.rs`, `voxel_water_settlement.rs`. Luz e RT: `voxel_light.rs`, `voxel_entity_light.rs`, `voxel_rt.rs`, `voxel_surface_cache.rs` |
| `crates/vox-engine/src` (cont.) | Céu e atmosfera: `world_clock.rs`, `atmosphere.rs`, `wind.rs`, `wind_field.rs`, `voxel_wind.rs`, `voxel_biome_map.rs`, `biome_lookup.rs`, `voxel_clouds.rs`, `voxel_particles.rs`, `particle_emitters.rs` |
| `crates/vox-engine/src` (cont.) | GPU: `voxel_gpu*.rs`, `geometry_pipeline/`, `voxel_hiz.rs`, `vulkan/`. Mobs: `mob*.rs`, `mob_ai/` (decisão e ações). Física e jogador: `physics*.rs`, `player.rs`, `camera.rs`, `gameplay.rs` |
| `crates/vox-engine/src` (cont.) | Mods WASM: `wasm_*.rs`. Saves: `world_save/`, `world_regions.rs`. API de debug e journal: `debug/`. Eventos: `events.rs` |
| `crates/vox-engine/src` (cont.) | Som: `audio_runtime.rs`, `audio_events.rs`, `audio_zones.rs`, `audio_acoustics.rs`, `audio_ambience.rs`, `audio_loader.rs` |
| `crates/vox-audio` | Mixer, síntese, `.ogg`, eco e saída de som |
| `crates/vox-framegraph` | Frame graph e barreiras |
| `crates/vox-gpu-support` | Capacidades da placa e escolha do pipeline de geometria, comum à engine e ao launcher |
| `crates/vox-ui` | UI do jogo (`egui` + backend Vulkan), desacoplada da engine |
| `crates/vox-vpack` | Formatos `.vpack`, `.vmod`, `.vmesh`, `bbmodel`, WFC e worldgen em Rust |
| `crates/vox-config`, `vox-save` | Catálogo de configurações; formato dos mundos salvos |
| `crates/vox-mod-abi`, `vox-mod-macros`, `vox-mod-sdk` | ABI, macros e SDK dos mods |
| `crates/vox-journal`, `vox-tracy` | Journal de estado; integração com o Tracy |
| `crates/vox-launcher-core`, `tools/vox-launcher` | Lógica e interface do launcher |
| `tools/vox-mod-studio`, `tools/vox-desktop-ui` | Mod Studio; componentes das interfaces desktop |
| `src/assets/shaders` | Shaders Slang (`lib/` é compartilhada) |
| `mods/core`, `mods/minecraft`, `sdk/` | Conteúdo do jogo; SDK para autores de mods (C e Rust) |
| `tools/core_content` | Gerador do conteúdo do `core` (texturas, blocos, biomas, mobs, estruturas) e verificador `check.py` |
| `tools/vox_mod`, `vox_pack`, `vpack` | Empacotadores e formatos em Odin |
| `tools/vox_cli`, `tools/sim`, `tests/e2e_vs34` | Comando `vox`; simulações Python; suíte E2E |
| `docs/` | `especificacoes/`, `decisoes/`, `tracking/backlog.md`, `arquitetura.md`, `manual-tecnico.md` |
