# Guia de uso de tokens

Guia para quem pede trabalho ao Claude. As regras que o Claude segue sozinho estão no `CLAUDE.md`.

**Princípio:** o custo cresce com o tamanho do contexto multiplicado pelo número de chamadas. Mantenha o contexto pequeno e as threads curtas.

## Threads

- Uma thread por entrega (normalmente, um PR). Entregou, encerre.
- Assunto sem relação: thread nova, ou `/clear` no Claude Code.
- Antes de encerrar um trabalho incompleto, peça um resumo com estado atual, decisões, arquivos afetados e próximo passo. Comece a thread nova por ele.
- Depois de uma pausa longa, evite retomar uma thread grande para um assunto novo, porque o cache expirado é reescrito.

## Escolha do modelo

| Tipo de tarefa | Modelo |
|---|---|
| Arquitetura, especificações, bugs difíceis, otimização | Opus |
| Documentação, ajustes de UI, build, mudanças bem definidas | Sonnet |
| Buscas e tarefas simples em subagentes | Haiku |

- Em tarefas simples, reduza o esforço com `/effort`.
- Se o Sonnet precisar de várias correções na mesma tarefa, passe para o Opus.

## Como pedir

- Diga o objetivo, os arquivos ou módulos envolvidos e o critério de pronto.
- Diga também o que fica fora do escopo.
- Em tarefas grandes, peça o plano antes da implementação.
- Se o rumo estiver errado, interrompa cedo.

```text
Objetivo:
Onde mexer:
Não mexer em:
Pronto quando:
Como verificar:
```

## Ruído no contexto

- Build e testes com saída curta: `cargo build --message-format=short` e `cargo test -q`.
- Rode só os testes do crate afetado: `cargo test -p <crate> -q`. No Windows local, prefira `vox test <filtro> -q`, que não duplica artefatos na `target`.
- Em logs e arquivos grandes, filtre antes de ler (`rg`, `head`, `tail`).
- Delegue a subagentes as explorações amplas e peça só a conclusão. Eles também consomem tokens, então não delegue o que é pequeno.
- Desative servidores MCP que não estiver usando.

## Contexto fixo do projeto

- `CLAUDE.md` com menos de 200 linhas: mapa dos módulos, comandos e convenções.
- Instruções de fluxos específicos vão em skills.
- Atualize o mapa quando a estrutura do projeto mudar.

## Revisão periódica

- [ ] Ver `/usage` e `/context`
- [ ] Comparar tokens e custo por PR, não só o total
- [ ] Identificar as threads maiores e entender por que cresceram
- [ ] Conferir se o retrabalho aumentou após trocar de modelo
