---
id: ADR-W2
titulo: Limites de cenário, primeiro com parede invisível
tipo: decisao
status: aceita
specs_afetadas: [bounded-scenarios]
ultima_atualizacao: 2027-01-02
---

# ADR-W2 — Limites de cenário, primeiro com parede invisível

## Contexto

Modders e testes de desempenho precisam de mapas fechados. O mundo atual é infinito: a `voxel_worker` carrega tudo dentro de um raio em volta da câmera, e cada chunk nasce do gerador de terreno. O Ruan propôs duas saídas: limitar por onde o jogador anda ou ter um mundo realmente finito, que ele espera ser mais rápido e estável.

## Requisitos relacionados

- `bounded-scenarios`, `SCN-01` a `SCN-07`; `BLK-136` para o mundo finito.

## O que o finito ganha de fato

Medidas da 0.1.265 no PC do Ruan (RTX 3050, 1600×900). Os valores do castelo são cálculos, ainda não medidos.

| Aspecto | Mundo infinito, medido | Castelo de 256 × 128 × 256, estimado |
| --- | --- | --- |
| VRAM do pool de chunks | 644 MiB com raio 8; 1.520 MiB com raio 14 | Cerca de 12 MiB: 256 chunks de 46,5 KiB |
| Carga até o último lote | 5 s com raio 8; 8,6 s com raio 14 | Menor: até 8 lotes de 32 chunks, contra 413 em uma execução de teste |
| Assentar a água gerada | 26 s de CPU somados entre threads, em uns 30 s | Nenhum |
| Piores quadros | 19 a 28 ms, quase todos durante a geração de chunks | Essa causa some depois da carga |
| Quadro médio com tudo carregado | 6,8 a 9,3 ms, limitado pela GPU e sobretudo pela luz | Ganho pequeno: a luz custa o mesmo por pixel |

Ou seja, o ganho está em memória, carga, travadas e repetibilidade. O quadro médio de uma cena parada deve mudar pouco.

## Opções

### Opção A — Streaming atual com barreira

- Só impede o jogador de sair. Muda pouco código.
- Em uma área pequena, o streaming também para depois da carga.
- Continua gerando, guardando e iluminando o terreno em volta, com a mesma VRAM e a mesma carga. Cada troca de chunk pode pedir chunks novos na borda do raio.
- O castelo pode ser entregue como blocos alterados sobre o terreno, com o mecanismo dos mundos salvos. O terreno em volta continua visível.

### Opção B — Mundo finito na mesma worker

- A caixa do cenário limita o que a worker pede, e os chunks nascem do conteúdo do cenário, sem gerador.
- Reusa slots, timelines, edição, mirror, render e saves. Os shaders já sabem devolver um chunk vazio e carimbar os blocos de um chunk inteiro.
- Se cabe na memória, o cenário fica todo carregado e o streaming não trabalha mais. Se não cabe, funciona por distância dentro da caixa.
- Exige tratar o lado de fora em física, edição, água, bioma e terreno distante.

### Opção C — Modo separado, sem streaming

- Um caminho próprio que carrega tudo de uma vez.
- O desempenho depois da carga seria o da opção B, que já chega a zero trabalho de streaming.
- Duplica ciclo de vida de slots, edição, mirror e saves, e cada mudança futura teria de ser feita e testada duas vezes. Um teste de desempenho nesse modo também deixaria de medir o código do jogo real.

## Decisão

Opção A na primeira evolução, por escolha do Ruan. A opção B fica no backlog (`BLK-136`) e é o caminho se for preciso reduzir memória e carga. A opção C continua não recomendada.

## Consequências

- Entrega rápida e pouco risco: streaming, render e geração não mudam.
- Memória, carga e quadro médio ficam iguais aos do mundo infinito. Os ganhos da tabela só vêm com a opção B.
- O conteúdo é uma diferença sobre o terreno: depende da semente e da versão dos mods que geram o mundo.
- O JSON do cenário é um contrato com modders. Início, limites e regras devem continuar valendo se o mundo finito vier depois; o conteúdo ganharia um modo sem terreno.

## Histórico

- 2027-01-02 — Decisão registrada como pendente, com recomendação da opção B.
- 2027-01-02 — Ruan escolheu a opção A para a primeira evolução; status `aceita`.
