# closed-space-lighting — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-ag597d`
- **Atualizado em**: 2026-12-27 00:45
- **Próximo passo**: nenhum; restos no backlog (`BLK-92`, `BLK-93`)
- **Bloqueios e achados**:
  - PC (RTX 3050, 720p), pixels que mudam mais de 8 níveis em sala fechada: HighGi de 37% para 2,7%, Ultra reduzido 1,9%, Low 0,7%. `SkyExposure` 0,13 ms em média; quadro no replay padrão de 3,92 para 4,06 ms de GPU contra a 0.1.149; VRAM +4 MiB.
  - `0 VUIDs` e `untracked_frees = 0` em Low, HighGi e Ultra reduzido. Low não foi comparado direto com a `main`, e a troca de nível com o jogo aberto não foi testada.
  - O reduzido ainda mostra granulação fina em alguns tijolos.
  - A granulação e as manchas vinham de o raio somar a emissão do bloco da tocha, que já entra como luz da grade. Na simulação, tirar a soma e trocar o sorteio das direções reduz a granulação em 4 vezes nos dois modos, sem raio a mais. Vale também para `gi_quality = full` e para blocos com luz não dinâmica, como o cristal.
  - A propagação do shader real, executada em placa simulada, é igual ao preenchimento exato em sala fechada e em cavernas sorteadas.
  - `spirv-val` do Ubuntu recusa todos os mesh shaders, também os da `main` (VUID-PrimitiveTriangleIndicesEXT-07054); os outros pontos de entrada foram validados em separado.
  - Com um único ponto de entrada, o `slangc` grava o nome `main` no SPIR-V; o pipeline da exposição ao céu usa `c"main"`, como o `edit.slang`.
  - Na placa simulada (lavapipe 25.2.8) o jogo abriu em Low e desenhou terreno e água ao ar livre em uma de várias tentativas. Nas outras o driver caiu quando os chunks apareceram, também com `ao = off`. A sala fechada não chegou a ser vista no jogo.
  - No PC, a cintilação do Surface Cache com o jogador parado vinha da tocha do jogador (F6): ela limitava o histórico a 4 amostras em todo quadro, também na `main`. `track_player_light` agora invalida só quando ela liga, desliga ou anda 0,5 voxel.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Simulação

- [x] **CSL-01 — Medir o ruído em sala fechada**
  - **Depende de**: —
  - **Escopo**: `tools/sim/closed_room_gi_sim.py`: Surface Cache e path tracing reduzido, antes e depois.
  - **Validação**: `python tools/sim/closed_room_gi_sim.py`.

- [x] **CSL-02 — Simular a propagação da exposição ao céu**
  - **Depende de**: —
  - **Escopo**: `tools/sim/sky_exposure_sim.py`: sala fechada, porta, abertura e fechamento do teto, janela que anda, comparação com o preenchimento exato e leitura nos cantos.
  - **Validação**: `python tools/sim/sky_exposure_sim.py`.

## Fase 2 — Exposição ao céu

- [x] **CSL-03 — Criar o shader do volume**
  - **Depende de**: `CSL-02`
  - **Escopo**: `sky_exposure.slang` e `lib/sky_exposure_common.slang`.
  - **Validação**: compilação e `spirv-val --target-env vulkan1.4`.

- [x] **CSL-04 — Criar recursos, passe e zona Tracy**
  - **Depende de**: `CSL-03`
  - **Escopo**: `voxel_sky_exposure.rs`, Frame Graph, `vox-config`, aplicação e telemetria `SkyExposure`.
  - **Validação**: `cargo test -p vox-engine -q` e `cargo test -p vox-config -q`, com e sem `tracy`.

- [x] **CSL-05 — Aplicar a exposição na iluminação**
  - **Depende de**: `CSL-03`
  - **Escopo**: `lighting.slang`, `render.slang` e fim dos raios em `surface_cache.slang` e `wavefront_pt.slang`.
  - **Validação**: compilação e `spirv-val`.

## Fase 3 — Luz indireta

- [x] **CSL-06 — Reduzir granulação e manchas**
  - **Depende de**: `CSL-01`
  - **Escopo**: `surface_cache.slang` e `wavefront_pt.slang`: emissão sem repetição, direções em baixa discrepância e histórico do reduzido.
  - **Validação**: simuladores `closed_room_gi_sim.py`, `gi_reduced_sim.py`, `surface_cache_sim.py` e `wavefront_pt_sim.py`, e `spirv-val`.

## Fase 4 — Validação

- [x] **CSL-07 — Conferir e medir no PC**
  - **Depende de**: `CSL-04`..`CSL-06`
  - **Escopo**: imagens em sala fechada e ao ar livre, custo por nível, VUIDs e memória, contra a `main`.
  - **Validação**: critérios 2, 3 e 4 do plano.

- [x] **CSL-08 — Atualizar documentação**
  - **Depende de**: `CSL-07`
  - **Escopo**: `00-especificacao-raiz.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md`, `docs/tracking/backlog.md`.
  - **Validação**: documentos iguais ao código.
