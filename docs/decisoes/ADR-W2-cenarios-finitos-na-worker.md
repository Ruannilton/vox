---
id: ADR-W2
titulo: Cenários finitos pela mesma worker
tipo: decisao
status: pendente
specs_afetadas: [bounded-scenarios]
ultima_atualizacao: 2027-01-02
---

# ADR-W2 — Cenários finitos pela mesma worker

## Contexto

Modders e testes de desempenho precisam de mapas fechados. O mundo atual é infinito: a `voxel_worker` carrega tudo dentro de um raio em volta da câmera, e cada chunk nasce do gerador de terreno. O Ruan propôs duas saídas: limitar por onde o jogador anda ou ter um mundo realmente finito, que ele espera ser mais rápido e estável.

## Requisitos relacionados

- `bounded-scenarios`, `SCN-01` a `SCN-17`.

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
- Não resolve o conteúdo: ainda falta um formato para entregar o castelo e apagar o terreno.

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

Pendente. Recomendação: opção B.

## Consequências

- Um cenário pequeno usa dezenas de MiB em vez de centenas, e testes começam com a cena comprovadamente carregada.
- Testes em cenário não medem geração nem streaming; o replay do mundo infinito continua necessário para isso.
- Todo sistema novo que dependa do terreno gerado precisa dizer o que faz em um cenário.
- O formato de cenário passa a ser um contrato com modders e precisa de versão.

## Histórico

- 2027-01-02 — Decisão registrada como pendente, com recomendação da opção B.
