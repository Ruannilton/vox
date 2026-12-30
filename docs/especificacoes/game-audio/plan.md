# game-audio — Plano

## 1. Objetivo

Dotar a Vox Engine de áudio **híbrido CPU-side** (síntese procedural + amostras `.ogg` no mesmo barramento DSP), **orientado a eventos e zonas/triggers espaciais**, com acústica espacial em CPU integrada ao `JobSystem` e autoria visual no `Vox Mod Studio`.

Item `BLK-102` do backlog, seção `evolucao`. Atende a `ENG-10` dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- **Novo crate `crates/vox-audio`**, sem dependência de `vox-engine`: mixer real-time lock-free (`cpal` + `rtrb`, 48 kHz, 64 vozes com *voice stealing* por *loudness* percebida pós-oclusão), backend silencioso para CI/`--replay`/`--check-content` e recuperação automática de *device-lost* via `JobSystem::submit_after`.
- **Fontes híbridas unificadas**:
  - **Procedural**: ressonador modal + transiente curto para sólidos/impactos/passos; ruído rosa/marrom filtrado + LFO para vento, água e cavernas; síntese granular leve para detritos.
  - **Sampleado (`.ogg`)**: pré-carga em paralelo para SFX curtos (fauna, vocalizações, UI) e streaming por blocos para trilhas e camas ambientes longas.
- **Modelo orientado a eventos (`audio_events.rs`)**: todo som nasce como resposta declarativa a eventos semânticos com resolução `O(1)` (`evento + alvo` → fallback `#tag` → `default`) e coalescência espacial contra bursts (explosões, desabamentos, flush E1):
  - **Blocos**: `block.step`, `block.break`, `block.place`, `block.hit`, `block.collapse`, `block.interact`.
  - **Mobs e animações**: `mob.action` (`idle`, `walk`, `graze`, `flee`, `chase`, `attack`, `drink`, `sleep`, `hurt`, `death`, `ambient`), `mob.anim.start` e **marcadores na timeline de animação** (`mob.anim.marker` disparados em `mob_anim.rs` ao cruzar `clip_time`).
  - **Fluidos e física**: `fluid.enter`, `fluid.exit`, `fluid.submerge`, `fluid.emerge`, `fluid.flow`, parametrizados por velocidade e energia.
  - **Vento e superfícies**: `wind.gust`, `wind.foliage_rustle` e `wind.aperture_whistle`, amostrando `WindFieldPair` sobre voxels próximos com tags `#foliage`/`#wind_whistle` e aberturas, agregados por célula.
  - **Zonas e triggers (`audio_zones.rs`)**: `zone.enter`, `zone.exit` e camadas contínuas em pilha de prioridades com *crossfade* e histerese (1–2 blocos) para biomas de superfície/subterrâneos (`BiomeLookup`), exposição ao céu (`sky_fraction`), bounding boxes (`AabbI32`) de estruturas e áreas WFC (`MultiblockInstance.bounds`), **sub-volumes `trigger_boxes`** locais a estruturas/dungeons e componente dinâmico `vox:audio_trigger_box`.
  - **UI e Mods WASM**: eventos de UI e imports/comandos `audio_play` / `audio_trigger_event` na `vox-mod-abi` com *rate-limiting* por mod e região.
- **Acústica espacial CPU-side no `JobSystem` (`audio_acoustics.rs`)**:
  - Cache incremental `Arc<AcousticPage>` por `PageRevision { generation, edit_seq }` do `MirrorManager` (padrão `WindFieldTracker`, layout y-contíguo `y | z<<5 | x<<10`, excluindo blocos permeáveis).
  - Oclusão direta por fonte (1–5 raios DDA com atenuação e *low-pass* por perfil acústico de material).
  - Estimador *listener-centric* (32–64 raios Fibonacci a 20 Hz → `sky_fraction`, tamanho do recinto e absorção média) alimentando **ER + 1 FDN compartilhado** (4 ou 8 linhas com matriz Hadamard) + filtro subaquático.
  - Difração estável em grade coarse `2³` (BFS/Dijkstra curto de ~16–24 blocos para portas e corredores sem *flicker*).
- **Empacotamento AOT**: novos `VmodEntryKind` a partir de `29` (após `OreJson = 28`) e próximas seções livres do `.vpack` (após v18) para `sounds/*.json`, `sounds/materials/*.json` (por tag de bloco com override), `sounds/patches/*.json`, `sounds/zones/*.json` e `sounds/assets/*.ogg`.
- **Autoria no `Vox Mod Studio`** (seguindo integralmente `tools/vox-mod-studio/AGENTS.md`):
  - Nova aba `Áudio` na `TopBar` (layout 3 colunas + `ListPanel` com pastas, `Segmented` para Eventos / Materiais Acústicos / Zonas, `Dock inferior` de `.ogg`, preview DSP real-time usando `vox-audio` com forma de onda e prévia de sala/caverna/oclusão).
  - Integração contextual nas abas existentes (padrão `event_bindings.rs` com `InspectorSection` e herança `via tag #...`):
    - `Blocos`: material acústico herdado/override + mapeamento de eventos (`break`, `place`, `step`, `hit`, `wind_brush`, `interact`) com preview `▶`.
    - `Mobs`: sons por ação + **marcadores de evento na timeline do player de animações** sincronizados com o preview 3D.
    - `Biomas`: zona de áudio do bioma (superfície/caverna), vento na folhagem e *stinger* de entrada.
    - `Estruturas` / `WFC`: zona na `AabbI32` da estrutura + editor de sub-volumes `trigger_boxes` (`min`, `max`, `zone`, `on_enter`, `on_exit`, `priority`, `fade_blocks`) com *wireframe* 3D em `gl_renderer.rs`.
  - Suporte em `DiskIndex` (`Sound`, `AcousticMaterial`, `AudioZone`, `SoundAsset`) e validação na `TopBar`.
- **Configuração e Observabilidade**: volumes por categoria (`master`, `ambience`, `effects`, `mobs`, `music`, `ui`) e qualidade acústica (`off` / `occlusion` / `full`) em `vox-config`, menu e `vox-launcher`; rota `/audio` na `debug-web-api`; zonas e plots Tracy.

### Não escopo

- Compute acústico em GPU ou readback Vulkan.
- VoIP / chat de voz.
- Síntese musical adaptativa por MIDI ou *stems* complexos.
- HRTF individualizado completo (inicialmente ILD/ITD + panning estéreo extensível).

## 3. Contratos e Arquitetura

### Situação atual

- A engine não possui subsistema de áudio nem dependência para saída/DSP.
- Já existem e serão reaproveitados: `JobSystem` (`Interactive`, `Simulation`, `Background`, `submit_after`, `parallel_map`, `parallel_for_each_mut`), `MirrorManager` compartilhado via `Arc<parking_lot::RwLock<MirrorManager>>`, `WindFieldPair`, `BiomeLookup` (superfície e 5 biomas subterrâneos), `AabbI32` em `MultiblockInstance.bounds`, `MobAnimationState` em `mob_anim.rs`, estado submerso em `voxel_fluid` e `event_bindings.rs` / `DiskIndex` no `Vox Mod Studio`.

### Módulos e arquivos afetados

- `crates/vox-audio` *(novo)*: `AudioEngine`, mixer DSP real-time, vozes híbridas (procedural + `.ogg`), ER/FDN, *smoothing*, backend nulo e `AcousticSnapshot`.
- `crates/vox-engine`: `audio_events.rs`, `audio_acoustics.rs`, `audio_zones.rs`, `audio_loader.rs`, `mob_anim.rs`, `mob_lifecycle.rs`, `voxel_multiblock.rs`, `wasm_ecs_runtime.rs`, `debug/api/`.
- `crates/vox-app`: instanciação, conexão do listener/ouvinte e ordem determinística de teardown.
- `crates/vox-vpack`: `VmodEntryKind` (`>= 29`), seções `.vpack` (após v18), tipos de áudio, materiais acústicos, zonas e `MobAnimAudioMarker` em `src/bbmodel.rs`.
- `crates/vox-config`: categorias de volume e qualidade acústica (`off` / `occlusion` / `full`).
- `crates/vox-mod-abi` e `crates/vox-mod-sdk`: `VOX_CMD_AUDIO_PLAY`, `audio_trigger_event`, componente POD `vox:audio_trigger_box` e eventos `vox:audio_zone_entered` / `vox:audio_zone_exited`.
- `tools/vox_mod` e `tools/vox_pack`: empacotamento e validação dos novos tipos/seções.
- `tools/vox-mod-studio`: aba `Áudio`, seções contextuais em `Blocos`, `Mobs`, `Biomas`, `Estruturas`/`WFC`, *wireframe* 3D em `gl_renderer.rs` e `DiskIndex`.
- `tools/vox-launcher`: exposição das opções de áudio e qualidade acústica.

### Divisão de execução no `JobSystem`

| Subsistema | Onde roda | Justificativa |
| :--- | :--- | :--- |
| Mixer DSP + Síntese Procedural + ER/FDN (48 kHz) | **Fora do `JobSystem`** (thread real-time do `cpal`/SO) | Prazo rígido (5–10 ms); zero dependência de `BELOW_NORMAL`, mutex ou heap. |
| Acústica espacial (20 Hz) + streaming de `.ogg` longo | `JobPriority::Simulation` | Evita fila atrás de hidrologia/WFC/vegetação (`Background`), cedendo para `Interactive`. |
| Pré-decodificação de `.ogg` curtos no startup | `JobSystem::parallel_map(JobPriority::Background, ...)` | Aproveita múltiplos cores no load do `.vpack` sem travar a main thread. |
| Reconexão após *device-lost* | `JobSystem::submit_after(..., JobPriority::Background, ...)` | Reaproveita a fila de timers existente sem thread de watchdog dedicada. |
| Carga sob demanda / hot-reload de som | `JobPriority::Interactive` | Menor latência quando um mod solicita som ainda não decodificado. |
| *Fan-out* de difração coarse `2³` / lotes grandes | `parallel_for_each_mut(JobPriority::Simulation, ...)` | Ativado somente acima de limiar explícito para evitar overhead de `job_dispatch`. |

### Estruturas, componentes e interfaces

- **`AudioEventKind` / `AudioEventPayload`**: enum semântico (`BlockStep`, `BlockBreak`, `BlockPlace`, `BlockHit`, `BlockCollapse`, `BlockInteract`, `MobAction`, `MobAnimStart`, `MobAnimMarker`, `FluidEnter`, `FluidExit`, `FluidSubmerge`, `FluidEmerge`, `FluidFlow`, `WindGust`, `WindFoliageRustle`, `WindApertureWhistle`, `ZoneEnter`, `ZoneExit`, `UiAction`, `ModCustom`) com posição, intensidade/energia, alvo (`block_id` / `species_id` / `zone_id`) e *flags* de coalescência.
- **`AudioVoiceSpec`**: descritor unificado de fonte (`.ogg` ou patch procedural modal/ruído/granular), categoria, atenuação, *pitch/gain jitter*, cooldown e prioridade.
- **`AcousticMaterialProfile`**: perfil por tag de bloco (com override opcional por bloco) contendo absorção, transmissão, corte *low-pass*, refletividade e modos de ressonância procedural.
- **`AcousticPage`**: snapshot imutável (`Arc<AcousticPage>`) indexado por `PageRevision { generation, edit_seq }`, contendo `solid_occluding: [u32; 1024]` e `material_class: Box<[u8; 32768]>` no layout **y-contíguo** (`y | z<<5 | x<<10`).
- **`AcousticSnapshot`**: parâmetros acústicos por fonte ativa + estado de ER/FDN do ouvinte (`sky_fraction`, `rt60`, `damping`, estado submerso), publicados de forma *double-buffered*/atômica para leitura lock-free no callback.
- **`AudioZoneSpec` / `AudioTriggerBox`**: camadas ambientes, música, *stingers* de entrada/saída, `priority`, `fade_blocks`, `min`/`max` locais (ou componente POD `vox:audio_trigger_box` para volumes dinâmicos de mods).
- **`MobAnimAudioMarker`**: `{ clip_name, time_seconds, event_id, intensity }` associado ao `.bbmodel` / rig.
- **`AudioZoneEvent` / `VOX_CMD_AUDIO_PLAY`**: eventos `vox:audio_zone_entered` / `vox:audio_zone_exited` e comando WASM com *rate-limiting* por mod e região.

### Invariantes e limites

- **Callback real-time**: 0 alocações, 0 locks bloqueantes e 0 I/O.
- **Lock de mundo**: nunca segurar `MirrorManager::read()` dentro de jobs que chamem `parallel_map`/`parallel_for_each_mut`.
- **Cadência acústica**: disparada por `FixedTickSet::Fast` (20 Hz) com padrão *single-in-flight + overwrite-latest* (igual a `WindFieldSolver`) e fallback síncrono quando `JobSystem` é `None` em testes.
- **Ordem de teardown determinística (Regra 14)**: `cancel_and_wait` nos solvers/streams → parar e dar `drop` no stream `cpal` → `engine_state.job_system.shutdown()` → `drop(audio_engine)` → `vox_tracy::tracing_shutdown()` (`untracked_frees = 0`).
- **Modo silencioso**: sem placa de som, em CI, `--replay` ou `--check-content`, o jogo roda em silêncio e sem erro.
- **Orçamento**: `<= 0,1 ms/frame` na main thread; teto de **64 vozes**; degradação configurável (`off` / `occlusion` / `full`) para CPUs de poucos núcleos.

**Depende de**: [`mob-biome-spawning`](../mob-biome-spawning/plan.md) (`MBS-01`), [`day-night-cycle`](../day-night-cycle/plan.md), `cpu-job-system`.

## 4. Fases

- **Fase 0 — Decisões e Contratos (`AUD-01`)**: escolher stack DSP/saída (`cpal` + `rtrb` + DSP próprio + `symphonia`/`lewton` vs. `kira`) e registrar ADR indexada.
- **Fase 1 — Crate `vox-audio` Híbrido e Empacotamento (`AUD-02`..`AUD-04`)**: mixer lock-free, backend nulo, fontes híbridas (procedural + `.ogg` via `JobSystem`) e empacotamento `.vmod`/`.vpack`.
- **Fase 2 — Pipeline Orientado a Eventos e Zonas/Triggers (`AUD-05`..`AUD-07`)**: `audio_events.rs` com coalescência espacial, marcadores de animação em `mob_anim.rs` e `audio_zones.rs` com `AabbI32`/`trigger_boxes`.
- **Fase 3 — Acústica Espacial CPU no `JobSystem` (`AUD-08`..`AUD-10`)**: cache `Arc<AcousticPage>`, oclusão direta por fonte, ER + FDN *listener-centric* e difração em grade coarse `2³`.
- **Fase 4 — Autoria no `Vox Mod Studio` (`AUD-11`..`AUD-13`)**: aba `Áudio`, seções contextuais em `Blocos`/`Biomas`/`Mobs` (timeline de animação) e editor visual de `trigger_boxes` em `Estruturas`/`WFC`.
- **Fase 5 — Mods WASM, Configuração, Debug API e Fechamento (`AUD-14`..`AUD-16`)**: ABI/SDK WASM com *rate-limiting*, `vox-config`/launcher, rota `/audio`, teardown determinístico, validação no PC e documentação.

## 5. Critérios de Aceite

1. Cada bioma, caverna e dungeon do `core` tem identidade sonora reconhecível, com transições suaves por zona/bounding box sem re-disparo na borda.
2. Eventos de bloco, animações de mob (incluindo marcadores), mergulho em água e vento nas folhas disparam respostas corretas com coalescência em bursts.
3. Modder consegue criar e vincular sons (`.ogg` e procedurais), materiais acústicos por tag, marcadores de animação e caixas de trigger no `Vox Mod Studio` com preview e validação verde.
4. Desconectar ou trocar o dispositivo de som durante o jogo não trava nem fecha, e o jogo roda em silêncio sem erro em CI, `--replay` e `--check-content`.
5. Pipeline do GitHub Actions verde (testes PCM/acústica offline, simulações Python e `clippy`/`fmt` sem warnings novos).
6. No PC: `0 VUIDs` com `--validation`, `untracked_frees = 0` com `--full-teardown` e captura Tracy `<= 0,1 ms/frame` na main thread.
