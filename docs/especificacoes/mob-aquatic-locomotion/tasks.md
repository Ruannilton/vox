# mob-aquatic-locomotion — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-afeiep`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: `vox test mob_aquatic` no PC, depois conferir no jogo e `MAQ-06`
- **Bloqueios e achados**: A engine, os shaders e o pacote do `core` compilaram na nuvem depois da integração da `main` `39d3efd`; os testes Rust foram escritos mas não executados e o Mod Studio não foi compilado. Código em `mob_aquatic.rs`; `mob_aquatic_sim.py` passa. Espécies de referência: `peixe_prateado` e `sapo`. Documentação geral pronta (0.1.171); falta a medição no PC.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Nado

- [x] **MAQ-01 — Simular nado e flutuação**
  - **Depende de**: —
  - **Escopo**: `tools/sim/mob_aquatic_sim.py`: profundidade, superfície, correnteza e encalhe.
  - **Validação**: `python tools/sim/mob_aquatic_sim.py`.

- [ ] **MAQ-02 — Generalizar a navegação 3D**
  - **Depende de**: `MAQ-01`
  - **Escopo**: Critério de célula em `find_aerial_path_3d`, com os testes do voo intactos.
  - **Validação**: `vox test mob_aerial` e `vox test mob_nav`.

- [ ] **MAQ-03 — Implementar a locomoção aquática e anfíbia**
  - **Depende de**: `MAQ-02`
  - **Escopo**: `mob_aquatic.rs`, habitat do JSON e troca de modo na margem.
  - **Validação**: `vox test mob_aquatic`: 1 hora simulada sem peixe fora d'água.

- [ ] **MAQ-04 — Fazer mobs terrestres boiarem**
  - **Depende de**: `MAQ-01`
  - **Escopo**: Empuxo e correnteza no controlador de mobs e saída para a margem.
  - **Validação**: `vox test mob`: mob solto no fundo do lago chega à margem.

## Fase 2 — Conteúdo

- [ ] **MAQ-05 — Criar 1 peixe e 1 anfíbio de referência**
  - **Depende de**: `MAQ-03`
  - **Escopo**: Modelos, regras de nascimento e guia.
  - **Validação**: Conferência no PC em lago, rio e mar.

## Fase 3 — Fechamento

- [ ] **MAQ-06 — Medir no PC e documentar**
  - **Depende de**: `MAQ-04`, `MAQ-05`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName mob-aquatic-locomotion` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
