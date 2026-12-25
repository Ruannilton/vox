# <slug> — Tasks

Checklist de execução derivado de [`plan.md`](plan.md).

## Estado

- **Responsável**: livre
- **Branch**: —
- **Atualizado em**: AAAA-MM-DD HH:MM
- **Próximo passo**: —
- **Bloqueios e achados**: —

## Regras de Execução

- Marcar `[x]` apenas após a validação da task passar.
- Respeitar as regras do `AGENTS.md` (zero comentários no código exceto máscara de bit, visibilidade mínima, organização de módulo e paridade Tracy).
- Ao concluir a última fase, atualizar `docs/obsidian/especificacoes/00-especificacao-raiz.md`, `docs/obsidian/tracking/backlog.md`, `docs/arquitetura.md` e `docs/manual-tecnico.md`.

---

## Fase 1 — <Nome da Fase>

- [ ] **<PREFIX>-01 — <Título curto e imperativo>**
  - **Depende de**: —
  - **Escopo**: arquivos e alterações concretas necessárias para concluir a task.
  - **Validação**: comando exato ou teste unitário/simulador que comprova a entrega.

- [ ] **<PREFIX>-02 — <Título curto e imperativo>**
  - **Depende de**: `<PREFIX>-01`
  - **Escopo**: arquivos e alterações concretas necessárias para concluir a task.
  - **Validação**: comando exato ou gate de validação.
