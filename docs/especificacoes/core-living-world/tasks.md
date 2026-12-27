# core-living-world — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-xl6pxl`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: Ruan testa no jogo (Windows). Depois, marcar as tasks que pedem conferência no jogo.
- **Bloqueios e achados**: Ruan pediu só o código, sem testes, e um único build no fim; ele testa no jogo. `BLK-109` não tem código na `main`. `BLK-08` só tem constantes na `main`: nenhum bloco gira. A engine não gera estradas entre áreas vizinhas. Build único feito no Linux em 2026-12-27: shaders, `core.wasm`, `core.vmod`, `game.vpack` e engine compilaram, e `vox --check-content` passou. Nada foi visto no jogo, nem `untracked_frees`, VUIDs ou Tracy. Áreas WFC sem eventos não têm instância: moradores nascem por regra de solo. Os JSON novos são gerados por `tools/core_content/generate.py`; não editar à mão.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Base

- [x] **CLW-01 — Texturas originais**
  - **Escopo**: `tools/core_content/`, `mods/core/textures/`.
  - **Validação**: `python tools/core_content/check.py`.
- [x] **CLW-02 — Blocos de construção, luzes, solos e malhas**
  - **Depende de**: `CLW-01`
  - **Escopo**: `mods/core/blocks/`, `mods/core/meshes/`, `mods/core/mod.json`.
  - **Validação**: pacote `core.vmod` gerado sem erro.
- [x] **CLW-03 — Vocabulário de tags nos blocos existentes**
  - **Escopo**: `mods/core/blocks/`.
  - **Validação**: `python tools/core_content/check.py`.

## Fase 2 — Mundo

- [ ] **CLW-04 — 18 biomas de superfície**
  - **Depende de**: `CLW-02`
  - **Escopo**: `mods/core/biomes/` e referências aos nomes antigos.
  - **Validação**: distribuição de área por bioma na simulação e conferência no jogo.
- [ ] **CLW-05 — Árvores, plantas e cultivos**
  - **Depende de**: `CLW-04`
  - **Escopo**: `mods/core/scripts/`, `mods/core/structures/`, `mods/core/vegetation/`.
  - **Validação**: `python tools/core_content/check.py` e conferência no jogo.
- [ ] **CLW-06 — Ciclo de vida das plantas**
  - **Depende de**: `CLW-05`
  - **Escopo**: `random_tickers` e `mods/core/ecs/`.
  - **Validação**: `python tools/sim/ecosystem_sim.py` e observação no jogo.

## Fase 3 — Animais

- [ ] **CLW-07 — Espécies, rigs e nascimento**
  - **Depende de**: `CLW-04`
  - **Escopo**: `mods/core/mobs/`.
  - **Validação**: `python tools/core_content/check.py` e conferência no jogo.
- [ ] **CLW-08 — Interações entre mobs, plantas e mundo**
  - **Depende de**: `CLW-07`
  - **Escopo**: `mods/core/ecs/`.
  - **Validação**: `core.wasm` compilado e observação no jogo.

## Fase 4 — Construções

- [ ] **CLW-09 — Casas e marcos**
  - **Depende de**: `CLW-02`
  - **Escopo**: `mods/core/structures/`.
  - **Validação**: pacote gerado sem erro e conferência no jogo.
- [ ] **CLW-10 — Vilas**
  - **Depende de**: `CLW-09`
  - **Validação**: pacote gerado sem erro e conferência no jogo.
- [ ] **CLW-11 — Dungeons e castelos**
  - **Depende de**: `CLW-09`
  - **Validação**: pacote gerado sem erro e conferência no jogo.

## Fase 5 — Fechamento

- [x] **CLW-12 — Verificador de conteúdo e aviso de blocos no empacotador**
  - **Validação**: `python tools/core_content/check.py`.
- [x] **CLW-13 — Documentação e inventário de texturas**
  - **Validação**: links e nomes conferidos com o conteúdo.
- [x] **CLW-14 — Build único**
  - **Validação**: `python tools/vox_cli build`.
