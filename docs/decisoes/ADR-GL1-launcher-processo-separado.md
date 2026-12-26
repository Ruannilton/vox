---
id: ADR-GL1
titulo: Launcher como processo separado da engine
tipo: decisao
status: aceita
specs_afetadas: [game-launcher]
ultima_atualizacao: 2026-12-26
---

# ADR-GL1 — Launcher como processo separado da engine

## Contexto

O jogador precisa criar perfis com mods e configurações próprias, montar o `.vpack` e abrir o jogo. Montar o pacote exige trocar o conteúdo que a engine carrega ao iniciar, e falhas de mods não podem derrubar a interface que as explica.

## Requisitos relacionados

- `docs/especificacoes/game-launcher/plan.md`.

## Opções

### Opção A — Processo separado

- `tools/vox-launcher` (GPUI) executa `vox-pack.exe`, `vox.exe` e `vox-mod-studio.exe`.
- Uma falha do jogo aparece no launcher; a engine não ganha interface de gerenciamento.
- Custo: mais um executável e a necessidade de compartilhar configuração e tema.

### Opção B — Telas dentro da engine

- Uma só janela, em `crates/vox-ui`.
- Exige recarregar assets, shaders e módulos WASM em execução (`BLK-17`) e iniciar o Vulkan antes de escolher o perfil.

### Opção C — Aba do Mod Studio

- Reaproveita a janela existente, mas mistura a ferramenta de autoria com a entrada do jogador.

## Decisão

Opção A. A lógica fica em `crates/vox-launcher-core`, sem interface nem Vulkan. `Config` e o catálogo de configurações saem da engine para `crates/vox-config`, e o tema do Mod Studio para `tools/vox-desktop-ui`. A conferência do conteúdo é feita pelo próprio jogo, com `vox.exe --check-content`.

## Consequências

- Uma configuração nova do `vox.ini` precisa de um descritor no catálogo ou de uma entrada na lista interna; um teste falha quando falta.
- O launcher depende dos executáveis em `bin/`; a distribuição para jogadores continua no backlog (`BLK-66`).
- `vox-config` não pode depender de `ash` nem de `vox-engine`.

## Histórico

- 2026-12-26 — Decisão aceita com a aprovação da implementação do plano pelo mantenedor.
