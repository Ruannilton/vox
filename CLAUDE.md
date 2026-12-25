@AGENTS.md

## Específico do Claude

- **Nome em `## Estado`**: `Claude`.
- **Modelo forte**: `opus`. **Modelo rápido**: `sonnet`. Passar no parâmetro `model` do Agent.
- **Skills**: `.claude/skills/` contém apenas ponteiros gerados; o conteúdo está em `.agents/skills/`.
- **Memória automática**: serve só de rascunho. O que o Antigravity também precisar saber vai para o repositório.
- **Na nuvem (Linux, sem GPU)**: a engine não roda; deixar em aberto as tasks que exigem execução, Tracy ou VUIDs e registrar isso em `## Estado`.
