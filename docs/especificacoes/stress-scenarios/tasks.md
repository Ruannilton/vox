# stress-scenarios — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: livre
- **Branch**: —
- **Atualizado em**: 2027-01-02
- **Próximo passo**: `STS-01`, que não depende de outra feature; o restante espera `bounded-scenarios` (`SCN-01` a `SCN-05`)
- **Bloqueios e achados**: pedido pelo Ruan em 2027-01-02. Planejado a partir da leitura do código na `main` `0423e83`; nada foi implementado nem medido. A engine não tem captura de imagem hoje. `WaitStreamingIdle` já liberou cedo demais depois de teleporte (0.1.265); conferir em `STS-04`.

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Build e testes no GitHub Actions (regra 17). Execuções no PC: uma por vez, sem compilação em curso e sem outra thread usando o jogo.
- Achado vira item do backlog com cena, nível e relatório; não corrigir dentro desta feature.

---

## Fase 1 — Base

- [ ] **STS-01 — Contar uso e recusas de cada teto**
  - **Depende de**: —
  - **Escopo**: `limit_usage.rs` e registro nos sistemas da tabela do plano, reaproveitando `voxel_queue_usage.rs`; plots, `/api/limits` e seção `limits` no resumo de `--bench`.
  - **Validação**: testes `limit_usage` no CI, um por sistema, pedindo um item além do teto; no PC, custo por quadro abaixo de 0,05 ms.

- [ ] **STS-02 — Passar parâmetros ao cenário**
  - **Depende de**: `SCN-01`, `SCN-02`
  - **Escopo**: `params` em `scenarios/*.json`, troca por linha de comando com `--scenario-param nome=valor` e `scenario_param` em `vox-mod-abi`, `vox-mod-sdk` e `sdk/c`.
  - **Validação**: testes no CI: valor do arquivo, valor trocado, nome inexistente e chamada fora de cenário.

- [ ] **STS-03 — Gerar o mod `bench`**
  - **Depende de**: `STS-02`, `SCN-04`, `SCN-05`
  - **Escopo**: `tools/vox-stress-content` com gerador por cena, `mods/bench` com o módulo ECS, `controle` e `stress_edicao`; `mods/bench` fora de `vox package`.
  - **Validação**: testes no CI: mesma semente gera o mesmo arquivo, carga bate com o nível e o pacote distribuído não contém o mod.

- [ ] **STS-04 — Criar `vox stress`**
  - **Depende de**: `STS-01`, `STS-03`
  - **Escopo**: comando em `tools/vox_cli`, `.ini` fixo, fases do replay, paradas de segurança, relatório e `compare`, reaproveitando `compare_perf.py` e a leitura do `nvidia-smi`.
  - **Validação**: testes em `tools/vox_cli/tests` com um jogo falso que termina bem, trava, cai e passa dos limites; no PC, `controle` e `stress_edicao` duas vezes, com diferença menor que 5%.

## Fase 2 — Gráficos

- [ ] **STS-05 — Salvar imagens do quadro**
  - **Depende de**: —
  - **Escopo**: `--capture-image`, cópia do quadro final no frame graph, PNG gravado fora da thread principal e comparação com tolerância em Python.
  - **Validação**: testes no CI do comparador e da conversão de formato; no PC, imagem correta nos dois pipelines de geometria e 0 VUIDs.

- [ ] **STS-06 — Criar as cenas gráficas**
  - **Depende de**: `STS-04`, `STS-05`
  - **Escopo**: sete cenas `visual_*`, com pontos de vista no replay e a lista do que conferir em cada imagem.
  - **Validação**: no PC, imagens de todos os pontos de vista, 0 VUIDs e revisão do Ruan.

- [ ] **STS-07 — Criar o estresse de render**
  - **Depende de**: `STS-04`
  - **Escopo**: `stress_faces`, `stress_modelos`, `stress_oclusao`, `stress_translucidos`, `stress_luzes`, `stress_luz_muda`, `stress_subvoxels` e `stress_particulas`.
  - **Validação**: no CI, o gerador alcança a carga calculada; no PC, `LimitUsage` confirma o nível de cada cena.

## Fase 3 — Mundo e simulação

- [ ] **STS-08 — Criar o estresse de mundo**
  - **Depende de**: `STS-04`
  - **Escopo**: `stress_paleta`, `stress_explosoes`, `stress_streaming`, `stress_fluidos` e `stress_ticks`.
  - **Validação**: no CI, teste sem GPU da água e dos ticks no nível 150; no PC, blocos finais iguais em duas rodadas de `stress_edicao` e `stress_paleta`.

- [ ] **STS-09 — Criar o estresse de mobs, som e mods, e a cena combinada**
  - **Depende de**: `STS-07`, `STS-08`
  - **Escopo**: `stress_mobs`, `stress_som`, `stress_mods` e `combinado`.
  - **Validação**: no CI, teste sem GPU dos limites do WASM; no PC, todas as cenas terminam com relatório e `untracked_frees = 0`.

## Fase 4 — Primeiro levantamento

- [ ] **STS-10 — Rodar tudo, relatar e documentar**
  - **Depende de**: `STS-06`, `STS-09`
  - **Escopo**: rodada completa no PC, relatório com a classificação de cada sistema, itens no backlog, guia em `docs/obsidian/`, skill `vox-performance-analysis` e documentação consolidada.
  - **Validação**: critérios de aceite do plano.
