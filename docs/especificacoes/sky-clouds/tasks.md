# sky-clouds — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-lobe0s` (as quatro features na mesma branch, a pedido do Ruan)
- **Atualizado em**: 2026-12-27
- **Próximo passo**: falta compilar e testar o código já juntado com a `main` 0.1.168 (com o Ruan), conferir no jogo e medir (Tracy, `0 VUIDs`, custo de GPU)
- **Bloqueios e achados**: Código completo. Cor e hora vêm do `day-night-cycle` da `main`. As nuvens não entram na luz indireta. Simulações `clouds_sim.py` aprovadas em 2026-12-27.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Mapa e simulação

- [ ] **SKC-01 — Gerar o mapa de cobertura**
  - **Depende de**: —
  - **Escopo**: `voxel_clouds.rs` com ruído repetível, semente e curva de cobertura; `tools/sim/clouds_sim.py` com o mesmo resultado.
  - **Validação**: `python tools/sim/clouds_sim.py` e `vox test voxel_clouds`.

- [x] **SKC-02 — Simular o percurso na camada**
  - **Depende de**: `SKC-01`
  - **Escopo**: DDA na camada em Python: câmera abaixo, dentro e acima; limite de passos.
  - **Validação**: `clouds_sim.py`: nenhum raio passa de 48 passos nem pula célula.

## Fase 2 — Desenho

- [ ] **SKC-03 — Criar o passe `cloud_layer`**
  - **Depende de**: `SKC-02`
  - **Escopo**: `clouds.slang`, pipeline, registro no Frame Graph e zona Tracy GPU `CloudLayer`.
  - **Validação**: `slangc`, `spirv-val --target-env vulkan1.4` e `python tools/sim/framegraph_sim.py`.

- [ ] **SKC-04 — Compor com céu, terreno e translúcidos**
  - **Depende de**: `SKC-03`
  - **Escopo**: `render.slang`: ordem entre terreno, nuvens, água e WBOIT, com a cor da hora vinda de `sky_state`.
  - **Validação**: Capturas de baixo, da serra e de cima, sem borda serrilhada contra montanhas.

- [ ] **SKC-05 — Projetar a sombra das nuvens**
  - **Depende de**: `SKC-03`
  - **Escopo**: Função em `lib/clouds_common.slang` usada em `lighting.slang` e `fluid_render.slang`; decidir por medida se entra na luz indireta.
  - **Validação**: Sombra e nuvem alinhadas às 9h, 12h e 16h.

## Fase 3 — Opções

- [ ] **SKC-06 — Adicionar as opções e os perfis**
  - **Depende de**: `SKC-04`, `SKC-05`
  - **Escopo**: `vox-config`, painel `Graficos`, catálogo do launcher e custo em `cost_table.json`.
  - **Validação**: `vox test config` e troca em jogo sem reiniciar.

## Fase 4 — Fechamento

- [ ] **SKC-07 — Medir no PC e documentar**
  - **Depende de**: `SKC-06`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName sky-clouds` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
