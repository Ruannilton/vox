# game-audio — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-sbemxc` (PR 55; o PR 54 da especificação já está na `main`)
- **Atualizado em**: 2026-12-31
- **Próximo passo**: conferir no PC as telas do Mod Studio (`AUD-11` a `AUD-13`: código no PR 55, build e testes verdes no Linux e no Windows em `4481554`) e concluir a `AUD-16` (escuta do Ruan)
- **Mod Studio**: modelo em `audio_model.rs`, prévia em `audio_preview.rs`, números em `audio_fields.rs`, estado em `ui/app_shell_audio.rs`, telas em `ui/audio_tab.rs`, `ui/audio_form.rs` e `ui/audio_sections.rs`. Uma camada, um modo ou uma caixa por vez é editada; `synced_context` recarrega os campos quando a seleção muda
- **Validação**: CI do PR 55 verde no Linux e no Windows no commit `505fe2b`; `pack_sim.py` e `tools/core_content/check.py` sem falhas
- **Decisões da implementação**: reconexão do dispositivo feita na thread principal com espera de 2 a 30 s, em vez de `submit_after`; `audio_play` e `audio_trigger_event` são imports do WASM, como `particles_emit`, em vez de comando; em replay e benchmark o jogo não abre o dispositivo, mas zonas e mensagens continuam rodando; os sons do `core` saem de `tools/core_content/sounds.py`
- **Medido no PC (2026-12-31, 0.1.259 contra a `main` 0.1.254, release, duas capturas de cada)**: quadro médio de CPU 6,82 ms contra 7,01 ms e de GPU 6,63 ms contra 6,77 ms, diferença dentro da variação térmica; RAM e VRAM iguais. Com som real, `audio_update` custou 0,098 ms em média, 0,224 ms no p95 e 1,34 ms no pior caso; `audio_acoustics_solve` 0,228 ms e `audio_diffraction` 0,491 ms nas threads auxiliares; carga do callback até 2%. Sessão de 2 min com `--validation --full-teardown`: 0 VUIDs, `untracked_frees=0`, sem avisos
- **Mod Studio conferido no PC (2026-12-31, `fa110e31`)**: as quatro visões da aba `Áudio`, prévia com ambiente e parede, listas, edição, seções em `Blocos`, `Biomas`, `Mobs` e `Estruturas` e contorno 3D funcionam. Corrigidos depois disso, ainda sem nova conferência no PC: lista de escolha cortada à direita, tempo do marcador desatualizado, nome repetido, faixa das barras e ritmo da prévia de animação. Não conferidos: importar `.ogg`, salvar, seção em áreas WFC e janela no tamanho mínimo
- **Falta na `AUD-16`**: o Ruan ouvir, e conferir caverna, outros biomas, estruturas e troca do dispositivo de som; o jogador ficou parado na sessão medida. O pico do sinal ficou em 0,076, baixo: reavaliar os volumes na escuta
- **Merge do PR 55**: usar squash, porque o commit `505fe2b` incluiu por engano 6 MB de pacotes Python, já removidos
- **Áudio enviado pelo Ruan**: `freesound_community-horror-ambient-37056.mp3` veio do Pixabay (confirmado por ele). Fica fora do repositório, que é público, porque os termos do Pixabay não puderam ser lidos daqui e podem restringir a redistribuição do arquivo isolado; usar só em teste local na `AUD-16`. A versão convertida está em `audio/caverna_enviada.ogg` nos arquivos do projeto
- **Bloqueios e achados**: plano reestruturado a partir da `main` pós-`environment-jobs-migration` (`.vpack` v18, `VmodEntryKind` até `28`, `JobSystem` com 3 prioridades + `submit_after` + `parallel_*`) para arquitetura híbrida CPU-side, pipeline orientado a eventos/triggers por AABB e autoria no `Vox Mod Studio`. Depende de: [`mob-biome-spawning`](../mob-biome-spawning/plan.md) (`MBS-01`), [`day-night-cycle`](../day-night-cycle/plan.md), `cpu-job-system`.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar (CI do GitHub Actions ou checagem aplicável sem build/teste local — Regra 17).
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit/`// SAFETY:`, visibilidade mínima, organização de módulo e paridade Tracy).
- Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação (após v18 / `VmodEntryKind` 28).
- Ao concluir a última fase, atualizar `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 0 — Decisões e Contratos

- [x] **AUD-01 — Escolher stack DSP/saída e registrar ADR**
  - **Depende de**: —
  - **Escopo**: avaliar `cpal` + `rtrb` + DSP próprio + `symphonia`/`lewton` vs. `kira` com foco em síntese procedural, ER/FDN customizado, hot-plug (*device-lost*) e encerramento limpo compatível com Tracy (`untracked_frees = 0`); gravar ADR em `docs/decisoes/` e indexar em `00-indice.md`.
  - **Validação**: ADR revisada e aprovada pelo Ruan, indexada em `docs/decisoes/00-indice.md`.

## Fase 1 — Crate `vox-audio` Híbrido e Empacotamento

- [x] **AUD-02 — Criar `crates/vox-audio` com mixer lock-free e backend nulo**
  - **Depende de**: `AUD-01`
  - **Escopo**: tipos base, fila SPSC lock-free, pool de 64 vozes com *voice stealing* por *loudness* percebida pós-oclusão, categorias (`master`, `ambience`, `effects`, `mobs`, `music`, `ui`), *smoothing* contra *zipper noise*, backend silencioso para CI/`--replay`/`--check-content` e suporte a reconexão *device-lost* via callback/timer.
  - **Validação**: testes unitários offline no CI (renderização de blocos PCM sem dispositivo de som) verdes com 0 warnings.

- [x] **AUD-03 — Implementar fontes híbridas e `audio_loader.rs` no `JobSystem`**
  - **Depende de**: `AUD-02`
  - **Escopo**: em `vox-audio`, geradores procedurais (ressonador modal + transiente, ruído rosa/marrom + LFO, granular leve) e decodificador/streaming `.ogg` no mesmo barramento DSP; em `crates/vox-engine/src/audio_loader.rs`, pré-decodificação de SFX curtos via `JobSystem::parallel_map(JobPriority::Background, ...)`, streaming em `JobPriority::Simulation`, carga sob demanda em `Interactive` e retry *device-lost* via `submit_after(Background)`.
  - **Validação**: testes unitários offline no CI validando mistura procedural + `.ogg` e cancelamento limpo de streams.

- [x] **AUD-04 — Empacotar sons, materiais acústicos e zonas no `.vmod`/`.vpack`**
  - **Depende de**: `AUD-01`
  - **Escopo**: novos `VmodEntryKind` a partir de `29` (após `OreJson = 28`), próximas seções livres do `.vpack` (após v18) em `crates/vox-vpack`, `tools/vox_mod` e `tools/vox_pack` para `sounds/*.json`, `sounds/materials/*.json` (por tag de bloco com override), `sounds/patches/*.json`, `sounds/zones/*.json` e `sounds/assets/*.ogg`, preservando retrocompatibilidade.
  - **Validação**: `python tools/sim/pack_sim.py` e testes `sounds_format` verdes no CI.

## Fase 2 — Pipeline Orientado a Eventos e Zonas/Triggers

- [x] **AUD-05 — Implementar `audio_events.rs` (blocos, fluidos e vento)**
  - **Depende de**: `AUD-03`, `AUD-04`
  - **Escopo**: criar `crates/vox-engine/src/audio_events.rs` com resolução `O(1)` (`evento + alvo` → fallback `#tag` → `default`), coalescência espacial em bursts (explosões, desabamentos, flush E1) e emissão de `block.*`, `fluid.*` (incluindo mergulho/emerge) e `wind.*` (amostrando `WindFieldPair` em voxels próximos com tags `#foliage`/`#wind_whistle`, agregados por célula).
  - **Validação**: testes `audio_events` no CI verificando evento correto por ação, fallback por tag e coalescência sem repetição por tick.

- [x] **AUD-06 — Integrar áudio de mobs e marcadores de timeline de animação**
  - **Depende de**: `AUD-04`, `AUD-05`
  - **Escopo**: adicionar `MobAnimAudioMarker` (`{ clip_name, time_seconds, event_id, intensity }`) em `crates/vox-vpack/src/bbmodel.rs`, emitir `mob.action`, `mob.anim.start` e `mob.anim.marker` em `crates/vox-engine/src/mob_anim.rs` (ao cruzar `clip_time`) e `mob_lifecycle.rs`.
  - **Validação**: testes unitários no CI validando cruzamento de `clip_time` (incluindo loop e cross-fade) sem disparo duplicado.

- [x] **AUD-07 — Implementar `audio_zones.rs` e triggers por bounding box**
  - **Depende de**: `AUD-03`, `AUD-04`
  - **Escopo**: criar `crates/vox-engine/src/audio_zones.rs` com pilha de prioridades, *crossfade* e histerese (1–2 blocos) para biomas de superfície/subterrâneos (`BiomeLookup`), `sky_fraction`, `MultiblockHeader.bounds` (`AabbI32`), áreas WFC, sub-volumes locais `trigger_boxes` em estruturas/dungeons e componente dinâmico `vox:audio_trigger_box`; emitir `vox:audio_zone_entered` / `vox:audio_zone_exited`.
  - **Validação**: testes unitários no CI cobrindo pilha de prioridades, histerese na borda e entrada/saída em `trigger_boxes` sobrepostos.

## Fase 3 — Acústica Espacial CPU no `JobSystem`

- [x] **AUD-08 — Implementar cache `Arc<AcousticPage>` e oclusão direta por fonte**
  - **Depende de**: `AUD-03`, `AUD-05`
  - **Escopo**: criar `crates/vox-engine/src/audio_acoustics.rs` com cache incremental `Arc<AcousticPage>` indexado por `PageRevision { generation, edit_seq }` do `MirrorManager` (layout y-contíguo `y | z<<5 | x<<10`, excluindo blocos permeáveis), cadência 20 Hz via `FixedTickSet::Fast`, padrão *single-in-flight + overwrite-latest* em `JobPriority::Simulation`, fallback síncrono quando `JobSystem` é `None` e oclusão por 1–5 raios DDA por fonte (com fallback seguro em chunks `Unknown`).
  - **Validação**: testes unitários offline no CI validando oclusão através de parede sólida, passagem em bloco permeável e *overwrite-latest*.

- [x] **AUD-09 — Implementar estimador *listener-centric* + ER + FDN compartilhado**
  - **Depende de**: `AUD-08`
  - **Escopo**: em `audio_acoustics.rs`, lançar 32–64 raios Fibonacci saindo do ouvinte para estimar `sky_fraction`, tamanho do recinto e absorção média; em `vox-audio`, processar banco de *Early Reflections* (ER), 1 FDN compartilhado (4 ou 8 linhas Hadamard com `RT60`/`damping` interpolados) e filtro *low-pass* subaquático via `AcousticSnapshot` *double-buffered*/atômico.
  - **Validação**: testes unitários offline no CI comparando energia de cauda e `sky_fraction` entre céu aberto, sala pequena e caverna.

- [x] **AUD-10 — Implementar difração estável em grade coarse `2³`**
  - **Depende de**: `AUD-09`
  - **Escopo**: BFS/Dijkstra curto (~16–24 blocos) em grade coarse `2³` para portas e corredores sem *flicker*, com *fan-out* via `parallel_for_each_mut(JobPriority::Simulation, ...)` apenas acima de limiar explícito e respeitando nível de qualidade acústica (`off` / `occlusion` / `full`).
  - **Validação**: testes unitários offline no CI verificando passagem sonora por porta/corredor em L sem oscilação brusca.

## Fase 4 — Autoria no `Vox Mod Studio`

- [ ] **AUD-11 — Criar aba `Áudio` no `Vox Mod Studio`**
  - **Depende de**: `AUD-04`, `AUD-03`
  - **Escopo**: seguir `tools/vox-mod-studio/AGENTS.md` (tema centralizado, `ListPanel` com pastas, `Segmented` para Eventos / Materiais Acústicos / Zonas, `Dock inferior` de `.ogg`, preview real-time via `vox-audio` com forma de onda e prévia de sala/caverna/oclusão), adicionar `Sound`, `AcousticMaterial`, `AudioZone` e `SoundAsset` ao `DiskIndex` e regras de validação na `TopBar`.
  - **Validação**: compilação e testes do `vox-mod-studio` verdes no CI; conferência visual no PC.

- [ ] **AUD-12 — Integrar seções `Áudio` em `Blocos`, `Biomas` e `Mobs`**
  - **Depende de**: `AUD-06`, `AUD-11`
  - **Escopo**: seguindo o padrão `event_bindings.rs` (`InspectorSection` + herança `via tag #...`), adicionar material acústico/override e eventos com preview `▶` em `Blocos`; zona de ambiente, vento na folhagem e *stinger* em `Biomas`; sons por ação e editor de `MobAnimAudioMarker` na timeline do player de animações em `Mobs`.
  - **Validação**: compilação e testes do `vox-mod-studio` verdes no CI; conferência de preview sincronizado no PC.

- [ ] **AUD-13 — Integrar `Áudio & Triggers` em `Estruturas` e `WFC`**
  - **Depende de**: `AUD-07`, `AUD-11`
  - **Escopo**: seção `Áudio & Triggers` no inspetor de `Estruturas` e `WFC` com editor de sub-volumes `trigger_boxes` (`min`, `max`, `zone`, `on_enter`, `on_exit`, `priority`, `fade_blocks`) e renderização de *wireframe* 3D em `tools/vox-mod-studio/src/gl_renderer.rs`.
  - **Validação**: compilação e testes do `vox-mod-studio` verdes no CI; conferência do *wireframe* 3D no PC.

## Fase 5 — Mods WASM, Configuração, Debug API e Fechamento

- [x] **AUD-14 — Expor áudio e zonas na ABI/SDK WASM**
  - **Depende de**: `AUD-05`, `AUD-07`
  - **Escopo**: expor `VOX_CMD_AUDIO_PLAY`, `audio_trigger_event`, componente POD `vox:audio_trigger_box` e eventos `vox:audio_zone_entered`/`exited` em `crates/vox-mod-abi`, `crates/vox-mod-sdk` e `crates/vox-engine/src/wasm_ecs_runtime.rs`, com *rate-limiting* por mod e região.
  - **Validação**: módulo WASM de teste e testes de ABI/runtime verdes no CI.

- [x] **AUD-15 — Integrar `vox-config`, UI, launcher, debug API e teardown**
  - **Depende de**: `AUD-07`, `AUD-09`, `AUD-10`
  - **Escopo**: volumes por categoria e qualidade acústica (`off` / `occlusion` / `full`) em `crates/vox-config`, menu e `tools/vox-launcher`; rota `/audio` na `debug-web-api` (vozes ativas, `RT60`, zona ativa, oclusão); zonas/plots Tracy; e ordem determinística de teardown em `crates/vox-app` (`cancel_and_wait` → `cpal` → `job_system.shutdown()` → `drop(audio_engine)` → `vox_tracy::tracing_shutdown()`).
  - **Validação**: testes `config` e `debug-web-api` verdes no CI.

- [ ] **AUD-16 — Validar no PC e atualizar documentação**
  - **Depende de**: `AUD-12`, `AUD-13`, `AUD-14`, `AUD-15`
  - **Escopo**: conferência no jogo e no `Vox Mod Studio`, `--validation`, `--full-teardown`, `vox perf -OutputName game-audio` comparado com a `main`, guia de modding de áudio e atualização de `docs/especificacoes/00-especificacao-raiz.md`, `docs/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano atendidos, com números registrados em `## Estado`.

## Conteúdo sonoro do `core`

- [x] **AUD-17 — Criar os sons do `core` e registrar origem e licença**
  - **Depende de**: `AUD-04`
  - **Escopo**: eventos, materiais acústicos, patches, zonas e amostras `.ogg` em `mods/core/sounds/`. Todo arquivo de `sounds/assets/` tem uma linha em `mods/core/sounds/CREDITOS.md` com arquivo, origem (URL), autor e licença; `tools/core_content/check.py` recusa amostra sem essa linha. Só entram amostras com licença que permita redistribuição, conferida na página de origem.
  - **Validação**: `python tools/core_content/check.py` verde e pacote do `core` compilado no CI.
