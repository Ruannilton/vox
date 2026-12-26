# wfc-structures — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-3geiul`
- **Atualizado em**: 2026-12-26 04:15 UTC
- **Próximo passo**: teste manual do Ruan e merge do PR 4
- **Bloqueios e achados**: a engine só roda no Windows com GPU. A masmorra de exemplo está ligada ao bioma planícies. Os testes no jogo mostraram o teto exposto em encostas, rente à grama e em leitos de rio, onde a masmorra alagava; `WFC-13` corrige os três casos. Em uma amostra de 73 masmorras sorteadas com o terreno real, 44 nascem (uma com 2 colunas do teto rentes ao chão) e 29 são descartadas por falta de espaço. No jogo, duas masmorras foram percorridas até o andar mais fundo (0.1.117 e 0.1.119) e uma até o penúltimo andar (0.1.120), sem água nem cortes entre chunks. A porta de 3 voxels ficava baixa com o chão 1 voxel acima do piso; com 4 voxels (0.1.120), a física da engine passa nas 15 masmorras analisadas, e a entrada e a saída foram conferidas no jogo em uma. Tracy na 0.1.119 (release, 1 captura): quadro médio de 5,55 ms, p99 de 13,3 ms e pior quadro de 31 ms ao chegar a masmorras novas, contra 5,53 a 5,60, 13,0 a 13,3 e 28 a 32 ms na `main`; `wfc_generate_area` em média 17 ms; 0 VUIDs e `untracked_frees = 0`. As ferramentas Odin compilam no Linux; o Studio também, com `cargo build -p vox-mod-studio --target x86_64-pc-windows-gnu`, e foi conferido no Wine (criar, editar, gerar, testar seeds, salvar e reabrir). No Wine, só falham os 8 testes que chamam `cargo`, `rustc`, `clang` ou `slangc`.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`; na interface, também `tools/vox-mod-studio/AGENTS.md`.

---

## Fase 1 — Solver

- [x] **WFC-01 — Resolver uma grade 3D com regras de encaixe**
  - **Depende de**: —
  - **Escopo**: `crates/vox-vpack/src/wfc.rs`: `WfcRules`, validação, variantes por rotação, propagação e novas tentativas com semente derivada.
  - **Validação**: `cargo test -p vox-vpack --lib wfc` (encaixes sempre válidos, mesma semente = mesmo resultado, regras impossíveis = erro que nomeia a causa).

- [x] **WFC-02 — Borda e quantidade mínima e máxima por peça**
  - **Depende de**: `WFC-01`
  - **Escopo**: `wfc.rs`.
  - **Validação**: `cargo test -p vox-vpack --lib wfc`.

- [x] **WFC-03 — Descartar áreas isoladas pelas passagens**
  - **Depende de**: `WFC-01`
  - **Escopo**: `wfc.rs`: só a maior área conectada permanece.
  - **Validação**: `cargo test -p vox-vpack --lib wfc`.

## Fase 2 — Formato e empacotamento

- [x] **WFC-04 — Ler, validar e montar os voxels do `kind: "wfc"`**
  - **Depende de**: `WFC-03`
  - **Escopo**: documento JSON em `vox-vpack` e montagem dos voxels das peças rotacionadas, com `carve_air`.
  - **Validação**: `cargo test -p vox-vpack --lib wfc`.

- [x] **WFC-05 — Empacotar em `.vmod` e `.vpack` v12**
  - **Depende de**: `WFC-04`
  - **Escopo**: `tools/vpack`, `tools/vox_mod`, `tools/vox_pack`, `format.rs`, `voxel_assets.rs`.
  - **Validação**: `.vpack` gerado pelo Odin lido pelo Rust com as mesmas regras; `.vpack` v11 ainda carrega.

## Fase 3 — Engine

- [x] **WFC-06 — Gerar a área no `MultiblockRegistry`**
  - **Depende de**: `WFC-05`
  - **Escopo**: `voxel_multiblock.rs`, com zone Tracy `wfc_solve`.
  - **Validação**: `cargo test -p vox-engine --lib voxel_multiblock`.

- [x] **WFC-07 — Posicionar áreas maiores que 32 voxels**
  - **Depende de**: `WFC-06`
  - **Escopo**: grade própria para áreas grandes e lote de stamps sem perda de voxels.
  - **Validação**: teste que gera os chunks em ordens diferentes e compara voxel a voxel com a área inteira.

- [x] **WFC-13 — Peças que respeitam o relevo**
  - **Depende de**: `WFC-07`
  - **Escopo**: campo `terrain` (`free`, `buried`, `surface`) no solver, na engine, nas ferramentas Odin, no Studio e na masmorra de exemplo; recusa imediata quando os mínimos não cabem.
  - **Validação**: `cargo test -p vox-vpack --lib wfc`, `cargo test -p vox-engine --lib wfc`, `odin test tools/vpack` e conferência no jogo sem teto exposto nem porta enterrada.

- [x] **WFC-14 — Jogador atravessa portas de 3 voxels de altura**
  - **Depende de**: —
  - **Escopo**: `physics_world.rs`. Nas emendas do piso, o degrau de `1,05` não cabia sob o vão e o personagem parava; quando o movimento é bloqueado, o controlador tenta de novo com um degrau de `0,1`. Vale para jogador e mobs.
  - **Validação**: `cargo test -p vox-engine --lib low_doorways` (16 de 16 travessias; antes, 5 de 16).

- [x] **WFC-15 — Gerar áreas sem travar o quadro**
  - **Depende de**: `WFC-07`
  - **Escopo**: `voxel_multiblock.rs`, `voxel_worker.rs`, `voxel_lod.rs`, `wfc.rs`. A geração segurava o mutex do registro, e a thread principal esperava por ele. Em `wfc.rs`, a fronteira de corredores é incremental e o orçamento de retrocessos cresce a cada tentativa: em 51 terrenos reais, a média caiu de 37,9 para 4,6 ms e o pior caso de 390 para 72 ms.
  - **Validação**: `cargo test -p vox-engine --lib voxel_multiblock` e captura Tracy com masmorras surgindo no meio do jogo, sem aumento do pior quadro em relação à `main`.

- [x] **WFC-16 — Não congelar o jogador depois de um teleporte**
  - **Depende de**: —
  - **Escopo**: `voxel_worker.rs`. Um chunk descarregado ainda na fila de geração não devolvia a vaga do anel do mirror (`release_ring` nunca era chamado). Sem vagas, nenhuma colisão nova chega e a física deixa o jogador parado. O defeito já existia na `main`.
  - **Validação**: `cargo test -p vox-engine --lib voxel_worker` e, no jogo, 200 teleportes a cada 60 ms: na 0.1.119 o jogador caiu e andou em 3 de 3 execuções; antes congelava, também na `main`.

## Fase 4 — Studio

- [x] **WFC-08 — Modelo, leitura, gravação e validação do projeto**
  - **Depende de**: `WFC-04`
  - **Escopo**: `model.rs`, `io.rs`.
  - **Validação**: `cargo test -p vox-mod-studio wfc`.

- [x] **WFC-09 — Editar peças e encaixes na aba Estruturas**
  - **Depende de**: `WFC-08`
  - **Escopo**: `structures_tab.rs` e componentes de `controls.rs`.
  - **Validação**: conferência na tela contra o checklist de `tools/vox-mod-studio/AGENTS.md`.

- [x] **WFC-10 — Gerar, trocar a semente e salvar como estrutura estática**
  - **Depende de**: `WFC-09`
  - **Escopo**: preview no viewport; falha mostra qual encaixe ficou sem par.
  - **Validação**: a mesma semente dá o mesmo resultado no Studio e na engine.

## Fase 5 — Conteúdo e fechamento

- [x] **WFC-11 — Masmorra de exemplo no `mods/core`**
  - **Depende de**: `WFC-07`
  - **Validação**: conferência no jogo.

- [x] **WFC-12 — Documentação, Tracy e fechamento**
  - **Depende de**: `WFC-11`
  - **Escopo**: `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md`, `manual-tecnico.md`.
  - **Validação**: captura Tracy com `0 VUIDs` e `untracked_frees = 0`.
