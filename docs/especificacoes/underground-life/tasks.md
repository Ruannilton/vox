# underground-life — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: Claude
- **Branch**: `claude/project-thread-afeiep`
- **Atualizado em**: 2026-12-27
- **Próximo passo**: `vox test cave_life` no PC, depois conferir no jogo e `UGL-07`
- **Bloqueios e achados**: A engine, os shaders e o pacote do `core` compilaram na nuvem depois da integração da `main` `39d3efd`; os testes Rust foram escritos mas não executados e o Mod Studio não foi compilado. Cavernas em `worldgen_api.slang`, vegetação em `voxel_cave_life.rs`; `caves_sim.py` passa. Biomas subterrâneos ficam no fim da lista e `num_biomas` conta só os de superfície. O terreno distante (LOD) não mostra as entradas. Mundos salvos antes ganham cavernas nas áreas ainda não editadas. Documentação geral pronta (0.1.171); falta a medição no PC.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Cavernas

- [x] **UGL-01 — Simular o formato das cavernas**
  - **Depende de**: —
  - **Escopo**: `tools/sim/caves_sim.py`: volume, ligação, teto mínimo e distância da água.
  - **Validação**: `python tools/sim/caves_sim.py`: de 4% a 8% do subsolo e nenhuma caverna sob água.

- [ ] **UGL-02 — Cavar no gerador do `core`**
  - **Depende de**: `UGL-01`
  - **Escopo**: Slang, entradas e cache de shaders de mundo.
  - **Validação**: `python tools/sim/worldgen_link_sim.py`, `spirv-val` e água estável em 5 sementes.

## Fase 2 — Vida

- [ ] **UGL-03 — Adicionar biomas subterrâneos**
  - **Depende de**: `UGL-02`
  - **Escopo**: Formato, `BiomeLookup` com profundidade e atmosfera própria.
  - **Validação**: `vox test biome_lookup`.

- [ ] **UGL-04 — Gerar vegetação de caverna**
  - **Depende de**: `UGL-03`
  - **Escopo**: `voxel_cave_life.rs`, camadas novas e zona Tracy `cave_vegetation`.
  - **Validação**: `vox test cave_life`: mesma saída em 3 ordens de carregamento.

- [ ] **UGL-05 — Criar mobs em caverna**
  - **Depende de**: `UGL-03`
  - **Escopo**: Camada `cave` no `spawn`, com luz baixa e espaço livre.
  - **Validação**: `vox test mob_spawning`.

## Fase 3 — Conteúdo

- [ ] **UGL-06 — Criar 2 biomas de caverna no `core`**
  - **Depende de**: `UGL-04`, `UGL-05`
  - **Escopo**: Gruta de musgo e raízes, e gruta de cristal e cogumelos.
  - **Validação**: 2 capturas aprovadas pelo Ruan e caverna encontrada a pé em 3 sementes.

## Fase 4 — Fechamento

- [ ] **UGL-07 — Medir no PC e documentar**
  - **Depende de**: `UGL-06`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName underground-life` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
