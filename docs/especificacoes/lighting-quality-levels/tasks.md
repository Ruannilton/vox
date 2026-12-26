# lighting-quality-levels — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/lighting-quality-levels`
- **Atualizado em**: 2026-12-25 21:40
- **Próximo passo**: `LQL-01`
- **Bloqueios e achados**: em 1920×1080 com distância 16, o Ultra passa de cerca de 12 ms para 39 ms; os passes lentos são os que usam a memória temporária do Frame Graph, e a RAM do processo sobe cerca de 200 MB, o que indica bloco de memória movido pelo driver para fora da placa.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Compatibilidade e contratos

- [ ] **LQL-01 — Remover exigências de placa sem uso**
  - **Depende de**: —
  - **Escopo**: `vulkan/context.rs`: tirar `VK_EXT_shader_object` e `VK_KHR_compute_shader_derivatives` das extensões exigidas, dos recursos verificados e habilitados, e o `shader_object_loader`.
  - **Validação**: `cargo test --workspace` e replay com validação ligada e `0 VUIDs`.

- [ ] **LQL-02 — Definir perfis de qualidade e chaves novas**
  - **Depende de**: —
  - **Escopo**: `config.rs`: `HighGi`, `GiQuality`, `RenderQualityProfile`, aplicação e reconhecimento de nível, leitura, validação e gravação das chaves novas preservando comentários.
  - **Validação**: `cargo test --workspace config`.

- [ ] **LQL-03 — Limitar e ajustar distância pela memória**
  - **Depende de**: `LQL-02`
  - **Escopo**: `config.rs` e `engine_state.rs`: aplicar `vision_limit` na derivação; com `auto_fit_memory`, reduzir a distância até caber no orçamento, até o mínimo de 4, e registrar no log. A configuração ajustada precisa chegar a todos os consumidores.
  - **Validação**: `cargo test --workspace config` com orçamentos simulados de 1, 2 e 4 GB.

## Fase 2 — Renderização

- [ ] **LQL-04 — Criar a luz indireta reduzida**
  - **Depende de**: `LQL-02`
  - **Escopo**: simulador em `tools/sim/` provando que cada pixel recebe raio dentro de um ciclo de quadros; depois `wavefront_pt.slang`, `constants.slang` e `voxel_rt.rs`: metade dos raios por quadro e sem reuso espacial.
  - **Validação**: simulador, `spirv-val --target-env vulkan1.4` e `cargo test --workspace`.

- [ ] **LQL-05 — Criar a escala de resolução interna**
  - **Depende de**: `LQL-02`
  - **Escopo**: `swapchain.rs`, `render_graph_bridge.rs`, `voxapp.rs`, `events.rs`, `engine_state.rs`: extensão de renderização separada da extensão da janela, `scene_color`, `upscale_scene` com zona Tracy e recriação ao trocar a escala.
  - **Validação**: `cargo test --workspace` e replay com escala 50, 75 e 100, `0 VUIDs`.

- [ ] **LQL-06 — Priorizar memória dos recursos de tela**
  - **Depende de**: —
  - **Escopo**: usar `VK_EXT_memory_priority` e `VK_EXT_pageable_device_local_memory` quando existirem, com prioridade alta para o pool temporário do Frame Graph, alvos e históricos.
  - **Validação**: Ultra em 1920×1080 com distância 16 comparado a antes; manter só se houver ganho medido.

## Fase 3 — Interface e escolha automática

- [ ] **LQL-07 — Atualizar o painel de configurações do jogo**
  - **Depende de**: `LQL-02`, `LQL-04`, `LQL-05`
  - **Escopo**: `ui_hud.rs` e `voxapp.rs`: nível novo, escala, qualidade da luz indireta, distância de sombra e limite de visão com aviso de reinício.
  - **Validação**: `cargo test --workspace` e troca de todos os níveis em jogo com `0 VUIDs`.

- [ ] **LQL-08 — Escolher o nível na primeira abertura**
  - **Depende de**: `LQL-02`, `LQL-03`
  - **Escopo**: quando o `vox.ini` não define `[lighting]`, escolher o nível pela memória livre e pelo tipo da placa, registrar no log e gravar no `vox.ini`.
  - **Validação**: testes unitários da escolha e abertura com `vox.ini` vazio e com `vox.ini` do jogador.

## Fase 4 — Validação e documentação

- [ ] **LQL-09 — Medir e comparar os níveis**
  - **Depende de**: `LQL-01`..`LQL-08`
  - **Escopo**: capturas Tracy por nível em 1280×720 e 1920×1080 e imagens ao ar livre e em local fechado.
  - **Validação**: tabela de custos, `0 VUIDs` e `untracked_frees = 0`.

- [ ] **LQL-10 — Atualizar documentação**
  - **Depende de**: `LQL-09`
  - **Escopo**: `AGENTS.md` (extensões), `00-especificacao-raiz.md`, `docs/arquitetura.md`, `docs/manual-tecnico.md` e `docs/tracking/backlog.md`.
  - **Validação**: chaves e níveis documentados iguais ao código.
