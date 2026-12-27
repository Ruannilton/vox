# ultra-lighting-optimization — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-vhtstz`
- **Atualizado em**: 2026-12-27 03:15
- **Próximo passo**: medir as fases 1 a 3 no PC (`ULO-09`); preparar a fase 4
- **Bloqueios e achados**:
  - `lighting_shader_check.py` precisa de `slangpy`, `numpy` e um driver Vulkan (funciona no lavapipe, sem GPU). Ele retira os bindings explícitos numa cópia temporária dos shaders.
  - Fases 1 a 3 comparadas com a `main` no lavapipe: raios idênticos e diferença máxima de 1,2e-5 na luz global e 4,3e-6 na direta. No cenário só com a tocha, todos os raios de sombra do passe espacial são reaproveitados.
  - `ULO-04`: os blocos inativos são ignorados dentro do shader, sem listas nem dispatch indireto; o `Composite` não muda.
  - Fase 4 preparada fora da branch, como patches só de shader: `ULO-07` tem diferença média de 1,9% (3,2% no reduzido), mesma média e mesma cintilação no lavapipe; `ULO-08` só pode ser visto no jogo.
  - Falta executar com GPU: `ULO-03`, `ULO-04` e `ULO-06` dependem da medição e dos VUIDs.
  - A tocha do jogador vem ligada e alcança 14 blocos; em chão plano ilumina de 33% a 54% da tela.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.

---

## Fase 1 — Sem mudança de imagem

- [x] **ULO-01 — Pular leituras de bloco em voxels que raio não atinge**
  - **Depende de**: —
  - **Escopo**: `trace_ray` e `trace_occluded_emitter` consultam o bit do brick antes de ler o bloco; shifts no lugar de divisões.
  - **Validação**: `python tools/sim/lighting_shader_check.py --rays 200000` sem raio diferente.

- [x] **ULO-02 — Baratear os filtros e a reutilização temporal**
  - **Depende de**: —
  - **Escopo**: posição dos vizinhos por incremento, potência 32 por multiplicações, reservatório anterior lido antes do G-buffer anterior.
  - **Validação**: `lighting_shader_check.py` com diferença abaixo de 1e-4.

- [ ] **ULO-03 — Ler o G-buffer como textura amostrada**
  - **Depende de**: —
  - **Escopo**: descritores, layouts e uso das imagens; `inactive_lighting` no `Composite`.
  - **Validação**: `vox run --validation` com `0 VUIDs` em todos os níveis.

## Fase 2 — Luz direta

- [ ] **ULO-04 — Limitar os passes aos blocos de tela com luz**
  - **Depende de**: `ULO-02`
  - **Escopo**: buffer transiente de atividade e guardas nos passes espacial e à-trous.
  - **Validação**: `lighting_shader_check.py` igual à fase 1; medir a cobertura e o ganho no PC.

- [x] **ULO-05 — Reaproveitar o raio de sombra já testado no pixel**
  - **Depende de**: `ULO-04`
  - **Escopo**: bits 30 e 31 de `packed_sample`.
  - **Validação**: `lighting_shader_check.py` igual à fase 1.

## Fase 3 — Visibilidade da luz global

- [ ] **ULO-06 — Traçar a visibilidade espacial em fila compacta**
  - **Depende de**: `ULO-01`
  - **Escopo**: `wf_finalize_spatial_queue`, `gi_spatial_visibility`, contador e zona Tracy.
  - **Validação**: `lighting_shader_check.py` igual à fase 1; ganho medido no PC.

## Fase 4 — Protótipos que mudam a imagem

- [ ] **ULO-07 — Filtro da luz global em meia resolução**
  - **Depende de**: `ULO-06`
  - **Escopo**: dois passes em meia largura e um de reconstrução; não integrar.
  - **Validação**: imagens lado a lado e diferença média para o Ruan decidir.

- [ ] **ULO-08 — Atalho de exposição ao céu e oclusão no Composite**
  - **Depende de**: —
  - **Escopo**: leitura única quando a luz global cobre o pixel; altera o reflexo do céu; não integrar.
  - **Validação**: imagens lado a lado e diferença média para o Ruan decidir.

## Fase 5 — Medição e documentação

- [ ] **ULO-09 — Medir as fases 1 a 3 no PC**
  - **Depende de**: `ULO-03`, `ULO-05`, `ULO-06`
  - **Validação**: capturas Tracy no replay novo, `0 VUIDs`, `untracked_frees = 0`.

- [ ] **ULO-10 — Atualizar a documentação**
  - **Depende de**: `ULO-09`
  - **Validação**: especificação raiz, backlog, arquitetura e manual técnico.
