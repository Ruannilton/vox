# <slug> — Plano

## 1. Objetivo

Resultado observável da feature em 1–3 linhas.

## 2. Escopo

- Entregas incluídas nesta feature.

### Não escopo

- O que fica explicitamente fora desta entrega (vai para `docs/obsidian/tracking/backlog.md` se aplicável).

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: lista objetiva de crates, arquivos Rust e shaders Slang.
- **Estruturas, componentes e interfaces**: apenas tipos, assinaturas, layouts de buffer/binding ou eventos necessários para implementar.
- **Invariantes e limites**: restrições de memória, sincronização Vulkan, ownership ou orçamento que devem ser preservados.

## 4. Fases

- **Fase 1 — <Nome> (`<PREFIX>-01`..`<PREFIX>-NN`)**: resumo da entrega e gate.
- **Fase 2 — <Nome> (`<PREFIX>-NN`..`<PREFIX>-MM`)**: resumo da entrega e gate.

## 5. Critérios de Aceite

1. Testes unitários (`cargo test --workspace` e `--features tracy`) verdes com 0 warnings.
2. Validação funcional (E2E / simulador Python / replay) passando sem regressão.
3. `0 VUIDs` (incluindo `SYNCHRONIZATION_VALIDATION`) e `untracked_frees = 0` (`--full-teardown`).
4. Captura Tracy sem regressão de frame time (quando aplicável).
