# inventory-items — Plano

## 1. Objetivo

O jogador colhe, guarda e usa itens: sementes, frutos, recompensas de dungeon e blocos.

Item `BLK-114` do backlog, seção `evolucao`. Atende a ENG-07 dos [requisitos do mod core](../00-requisitos-mod-core.md).

## 2. Escopo

- Recurso `items/*.json` e tabelas de coleta em `loot/*.json`.
- Itens soltos no mundo, coletados ao chegar perto.
- Inventário de 36 espaços com barra rápida, e baús.
- Modo criativo igual ao atual e modo de coleta.
- API do SDK para dar, tirar e contar itens.

### Não escopo

- Fabricação, comércio, ferramentas com desgaste e equipamentos.

## 3. Contratos e Arquitetura

### Situação atual

- O jogador escolhe qualquer bloco em `ui_hud.rs` e coloca sem limite. Quebrar um bloco não gera nada.
- Conteúdo de bloco com estado já é salvo como componente de voxel, base para os baús.

### Proposta

- **Módulos**: novo `items/` na engine (catálogo, inventário, coleta, contêiner), `gameplay.rs`, `ui_hud.rs`, `stateful_voxel.rs`, `vox-vpack`, empacotadores, `vox-save`, ABI, SDK, Mod Studio.
- **Dado**: `ItemStack {item_id, count}`; pilha de até 99. Nomes em paleta no save, como os blocos.
- **Item solto**: entidade leve com posição, giro e junção com iguais próximos. Limite de 512; some em 5 minutos de jogo.
- **Formato**: `"drops"` no bloco e no mob aponta para uma tabela com chance, quantidade e condição. Bloco sem `drops` devolve a si mesmo.
- **Dungeons**: contêiner em estrutura com tabela e sorteio pela semente e posição, feito na primeira abertura.

### Invariantes e limites

- Toda troca é atômica: nenhum item se duplica ou some em fechamento, descarregamento de chunk ou falha.
- Item de mod ausente é preservado no save.
- `vox-ui` continua sem depender da engine (regra 13).

**Depende de**: [`block-interaction`](../block-interaction/plan.md).

## 4. Fases

- **Fase 1 — Itens (`INV-01`..`INV-03`)**: definir e empacotar itens e coleta; criar inventário e trocas; soltar e coletar itens.
- **Fase 2 — Interface e contêiner (`INV-04`..`INV-05`)**: desenhar barra e inventário; criar baús e recompensas.
- **Fase 3 — Persistência e mods (`INV-06`..`INV-07`)**: salvar tudo e escolher o modo do mundo; expor ao SDK e ao Mod Studio.
- **Fase 4 — Fechamento (`INV-08`)**: medidas no PC, documentação e integração.

## 5. Critérios de Aceite

1. Colher, guardar, plantar e reabrir o mundo mantém a contagem.
2. O modo criativo funciona como hoje.
3. `cargo test` dos crates alterados e as simulações citadas em `tasks.md` verdes, com 0 warnings novos.
4. `0 VUIDs` com `--validation` e `untracked_frees = 0` com `--full-teardown`.
5. Captura Tracy comparada com a `main`: 512 itens soltos até 0,2 ms por quadro.
