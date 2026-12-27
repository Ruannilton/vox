# game-audio — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: livre
- **Branch**: —
- **Atualizado em**: 2026-12-27
- **Próximo passo**: revisão do plano pelo Ruan; depois, `AUD-01`
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `a034873`; nada foi implementado nem medido. Depende de: [`mob-biome-spawning`](../mob-biome-spawning/plan.md) (`MBS-01`), [`day-night-cycle`](../day-night-cycle/plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Base

- [ ] **AUD-01 — Escolher a biblioteca**
  - **Depende de**: —
  - **Escopo**: Protótipo com som 3D, troca de volume e término limpo no Windows; ADR em `docs/decisoes/`.
  - **Validação**: Protótipo no PC do Ruan e ADR indexada.

- [ ] **AUD-02 — Criar `vox-audio`**
  - **Depende de**: `AUD-01`
  - **Escopo**: Tipos, fila, vozes, categorias e modo silencioso.
  - **Validação**: `cargo test -p vox-audio -q` na nuvem, sem dispositivo.

- [ ] **AUD-03 — Empacotar `sounds/*.json` e `.ogg`**
  - **Depende de**: `AUD-01`
  - **Escopo**: Novos `VmodEntryKind`, seções do `.vpack` e validação.
  - **Validação**: `python tools/sim/pack_sim.py` e `vox test sounds_format`.

## Fase 2 — Ligação com o jogo

- [ ] **AUD-04 — Emitir sons de passos, blocos, água e mobs**
  - **Depende de**: `AUD-02`, `AUD-03`
  - **Escopo**: `audio_events.rs`, tags de bloco para o tipo de passo e campo `sounds` em mobs.
  - **Validação**: `vox test audio_events`: evento certo por ação, sem repetição por tick.

- [ ] **AUD-05 — Misturar ambientes por bioma e hora**
  - **Depende de**: `AUD-02`, `AUD-03`
  - **Escopo**: Campo `ambience` no bioma, transição de 4 s, abafamento em interiores e embaixo d'água.
  - **Validação**: Caminhada entre 2 biomas no PC, sem corte.

## Fase 3 — Mods e opções

- [ ] **AUD-06 — Tocar som pelo SDK e ajustar volumes**
  - **Depende de**: `AUD-04`
  - **Escopo**: Import `audio_play`, painel de som no menu e no launcher.
  - **Validação**: Módulo WASM de teste e `vox test config`.

## Fase 4 — Fechamento

- [ ] **AUD-07 — Medir no PC e documentar**
  - **Depende de**: `AUD-05`, `AUD-06`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName game-audio` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
