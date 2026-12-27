# wind-simulation — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-az0lz9`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: abrir o jogo no PC do Ruan e medir (`WND-13`); decidir o ventilador (`WND-12`)
- **Estado do código**: tudo de `WND-01` a `WND-11` está escrito. As tasks abertas esperam o que a nuvem não faz: `0 VUIDs`, `--full-teardown`, Tracy, capturas e replay.
- **Decisões do Ruan (2026-12-27)**: vento muito forte pode empurrar jogador e mobs; direção e intensidade podem mudar com o tempo e a região; implementar com build e testes no CI do GitHub.
- **Mudanças em relação ao plano inicial**:
  - Vento regional avaliado uma vez por tick, na posição do jogador, e enviado pronto à GPU.
  - Solver testado direto em Rust (`vox test wind_field`), sem cópia em Python. A simulação Python cobre rajada, constantes e limite do balanço.
  - Opção em `[world] wind_push`, porque a seção `[gameplay]` não existe.
  - Resistência do mob é o componente `vox:wind_resistance`, e não campo da espécie. O Mod Studio usa o editor genérico de componentes.
  - Sem visualização de setas do vento.
- **A conferir no jogo**: o deslocamento é só da posição projetada, então sombra e textura ficam no lugar de repouso; ver se há fresta entre folhas e blocos parados. `spirv-val` com o `slangc` da nuvem acusa `VUID-07054` em todos os mesh shaders, também na `main` sem esta mudança.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Vento regional

- [x] **WND-01 — Criar a fórmula do vento regional**
  - **Depende de**: —
  - **Escopo**: `wind.rs` e `lib/wind.slang` com `regional_wind` e a rajada, pelo tick do mundo; `tools/sim/wind_sim.py` com continuidade no tempo e no espaço e paridade com o shader.
  - **Validação**: `python tools/sim/wind_sim.py` e `vox test wind_regional`.

- [x] **WND-02 — Definir o vento por bioma**
  - **Depende de**: `WND-01`
  - **Escopo**: `atmosphere.wind` (`strength`, `gustiness`) no JSON do bioma, `.vpack`, limites, mistura na divisa e aumento com a altitude; valores nos biomas do `core`.
  - **Validação**: `python tools/sim/pack_sim.py` e `vox test biome_wind`.

- [ ] **WND-03 — Ligar nuvens e partículas ao vento regional**
  - **Depende de**: `WND-02`
  - **Escopo**: trocar `WIND_DIRECTION` e `wind_vector` por `D(t)` e `regional_wind`; remover o uso do relógio do quadro.
  - **Validação**: `python tools/sim/clouds_sim.py`, `vox test voxel_clouds` e `spirv-val --target-env vulkan1.4`.

## Fase 2 — Campo local

- [x] **WND-04 — Simular o campo em qualquer direção**
  - **Depende de**: `WND-01`
  - **Escopo**: testes do solver em `wind_field.rs`: abertura das faces, abrigo e correção de pressão nos 32 setores; casa fechada em posição par e ímpar, portas opostas, parede, campo aberto e borda da janela.
  - **Validação**: `vox test wind_field`, com os limites do critério de aceite 2 em todos os setores.

- [x] **WND-05 — Calcular o campo em thread própria**
  - **Depende de**: `WND-04`
  - **Escopo**: `wind_field.rs`: cópia dos sólidos do mirror, pedido, cálculo, publicação sem bloqueio, tick de troca, mistura entre campos, `wind_at` e zonas Tracy.
  - **Validação**: `vox test wind_field` (casos da simulação, troca no mesmo tick em duas execuções e bloco editado).

- [ ] **WND-06 — Enviar o campo à GPU e usar nas partículas**
  - **Depende de**: `WND-03`, `WND-05`
  - **Escopo**: buffer por frame, leitura em `lib/wind.slang` e `particles.slang`; visualização de debug das setas do vento.
  - **Validação**: `python tools/sim/framegraph_sim.py`, `spirv-val --target-env vulkan1.4`, `--validation --full-teardown` e captura de fumaça ao ar livre e dentro de casa.

## Fase 3 — Empurrão

- [ ] **WND-07 — Empurrar o jogador**
  - **Depende de**: `WND-05`
  - **Escopo**: soma na velocidade em `ecs.rs`, limite, teto e `[world] wind_push`.
  - **Validação**: `vox test wind_push` (abaixo do limite, teto e opção desligada) e, no jogo, andando contra, atrás de parede e submerso.

- [ ] **WND-08 — Empurrar os mobs**
  - **Depende de**: `WND-05`
  - **Escopo**: `mob.rs` e componente `vox:wind_resistance`.
  - **Validação**: `vox test mob_wind_push` (terrestre, voador e resistência) e replay com posições iguais em duas execuções.

## Fase 4 — Plantas e água

- [ ] **WND-09 — Balançar plantas e folhas**
  - **Depende de**: `WND-06`
  - **Escopo**: campo `wind` do bloco no empacotador, deslocamento em `render.slang` e `heavy.slang`, folga nas caixas de descarte, redução com a distância e marcação dos blocos do `core`.
  - **Validação**: `python tools/sim/pack_sim.py`, `python tools/sim/hiz_sim.py`, `spirv-val --target-env vulkan1.4` e capturas sem frestas nas copas nos níveis `Low`, `High` e `Ultra`.

- [ ] **WND-10 — Ondular a água conforme o vento**
  - **Depende de**: `WND-06`
  - **Escopo**: `fluid_render.slang`: amplitude e direção pelo vento do lugar; água lisa em lugar fechado.
  - **Validação**: `python tools/sim/fluid_shading_sim.py` e capturas em mar, lago e caverna; bricks de água acordados iguais aos da `main`.

## Fase 5 — Mods

- [x] **WND-11 — Expor o vento e as fontes ao SDK**
  - **Depende de**: `WND-05`
  - **Escopo**: import `world_wind_sample`, mensagem `vox:wind_changed` e componente `vox:wind_source` (posição, direção, alcance e força, até 64 ativas), somado em `wind_at` e na GPU.
  - **Validação**: `vox test wind_source` e `vox test wasm_wind`.

- [ ] **WND-12 — Criar o ventilador no `core`**
  - **Depende de**: `WND-11` e confirmação do Ruan
  - **Escopo**: bloco que sopra na direção em que aponta, usando `vox:wind_source`.
  - **Validação**: teste do sistema e captura com partículas e mob empurrados.

## Fase 6 — Fechamento

- [ ] **WND-13 — Medir no PC e documentar**
  - **Depende de**: `WND-08`, `WND-09`, `WND-10`, `WND-11`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName wind-simulation` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
