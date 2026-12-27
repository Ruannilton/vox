---
id: ADR-WS1
titulo: Mundos salvos por diferença, em regiões com manifesto
tipo: decisao
status: aceita
specs_afetadas: [world-saves, save-region-streaming]
ultima_atualizacao: 2026-12-27
---

# ADR-WS1 — Mundos salvos por diferença, em regiões com manifesto

## Contexto

O terreno é gerado de forma determinística pela semente, e a worker descarta os chunks distantes. Um mundo salvo precisa guardar o que o jogador mudou, sobreviver a quedas durante a gravação e continuar legível quando os mods do perfil mudam.

## Requisitos relacionados

- `world-saves`, `WSV-01` a `WSV-16`.

## Opções

### Opção A — Gravar só as diferenças

- Arquivos pequenos e captura rápida. O terreno não alterado depende da semente e dos mods, e pode mudar com eles.

### Opção B — Gravar chunks completos

- O terreno visitado nunca muda. Exige ler cada chunk da GPU e ocupa muito mais disco.

### Opção C — Banco de dados embutido

- Traz transações prontas. Acrescenta uma dependência grande para um padrão de escrita simples.

## Decisão

Opção A, em regiões de 16³ chunks. As regiões nunca são sobrescritas: cada gravação cria arquivos novos e troca o manifesto por renomeação. Blocos, mobs, estruturas e líquidos são identificados por nome em paletas.

## Consequências

- Uma gravação interrompida recua para a anterior.
- Conteúdo de mods ausentes é preservado e volta com o mod.
- Atualizar um mod que altera a geração pode mudar o terreno não editado; o launcher avisa antes de jogar.
- Cada região pode ser lida e gravada sozinha, e por isso só as próximas do jogador ficam na RAM (`save-region-streaming`).
- Mudar o formato exige nova versão e conversão.

## Histórico

- 2026-12-26 — Decisão registrada e aceita, com os mundos dentro de cada perfil por escolha do Ruan.
