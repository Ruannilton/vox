# inventory-items — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: livre
- **Branch**: —
- **Atualizado em**: 2026-12-27
- **Próximo passo**: revisão do plano pelo Ruan; depois, `INV-01`
- **Bloqueios e achados**: planejado a partir da leitura do código na `main` `a034873`; nada foi implementado nem medido. Depende de: [`block-interaction`](../block-interaction/plan.md).

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md`.
- Os testes citados são os que a task cria ou estende. Seção do `.vpack` e versão de formato: usar a próxima livre na `main` no momento da implementação.

---

## Fase 1 — Itens

- [ ] **INV-01 — Definir e empacotar itens e coleta**
  - **Depende de**: —
  - **Escopo**: Formatos, seções do `.vpack` e item automático para cada bloco.
  - **Validação**: `python tools/sim/pack_sim.py` e `vox test items_format`.

- [ ] **INV-02 — Criar inventário e trocas**
  - **Depende de**: `INV-01`
  - **Escopo**: Regras de pilha, espaço cheio e transferência.
  - **Validação**: `vox test inventory`, com operações aleatórias conservando o total.

- [ ] **INV-03 — Soltar e coletar itens**
  - **Depende de**: `INV-01`
  - **Escopo**: Coleta ao quebrar, morte de mob, entidade solta e atração.
  - **Validação**: `vox test item_drops`.

## Fase 2 — Interface e contêiner

- [ ] **INV-04 — Desenhar barra e inventário**
  - **Depende de**: `INV-02`
  - **Escopo**: Tela em `egui`, arrastar, dividir e atalhos.
  - **Validação**: `python tools/sim/ui_sim.py` e uso no PC.

- [ ] **INV-05 — Criar baús e recompensas**
  - **Depende de**: `INV-02`
  - **Escopo**: Componente de voxel, interação de usar e sorteio de estrutura.
  - **Validação**: `vox test containers`: baú na divisa de chunks e mundo recarregado.

## Fase 3 — Persistência e mods

- [ ] **INV-06 — Salvar tudo e escolher o modo do mundo**
  - **Depende de**: `INV-02`, `INV-03`, `INV-05`
  - **Escopo**: `PlayerState`, voxels, modo criativo ou de coleta no launcher.
  - **Validação**: `vox test world_save` e interrupção no meio da gravação.

- [ ] **INV-07 — Expor ao SDK e ao Mod Studio**
  - **Depende de**: `INV-02`, `INV-03`
  - **Escopo**: Imports, mensagens e aba de itens.
  - **Validação**: Módulo WASM que troca trigo por semente.

## Fase 4 — Fechamento

- [ ] **INV-08 — Medir no PC e documentar**
  - **Depende de**: `INV-04`, `INV-06`, `INV-07`
  - **Escopo**: conferência no jogo, `--validation`, `--full-teardown`, `vox perf -OutputName inventory-items` contra a `main`, guia de modding e atualização de `00-especificacao-raiz.md`, `backlog.md`, `arquitetura.md` e `manual-tecnico.md`.
  - **Validação**: critérios de aceite do plano, com os números registrados em `## Estado`.
