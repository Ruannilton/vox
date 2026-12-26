@AGENTS.md

## Específico do Claude

- **Nome em `## Estado`**: `Claude`.
- **Modelo forte**: `opus`. **Modelo rápido**: `sonnet`. Passar no parâmetro `model` do Agent.
- **Skills**: `.claude/skills/` contém apenas ponteiros gerados; o conteúdo está em `.agents/skills/`.
- **Comandos**: usar o `vox` descrito em `AGENTS.md`. Na ferramenta PowerShell, `.\vox <comando>`; na Bash, `python tools/vox_cli <comando>`. `vox tracy`, `vox studio` e `vox launcher` só retornam quando a janela fecha: rodar em segundo plano.
- **Memória automática**: serve só de rascunho. O que o Antigravity também precisar saber vai para o repositório.
- **Na nuvem (Linux, sem GPU)**: a engine não roda; deixar em aberto as tasks que exigem execução, Tracy ou VUIDs e registrar isso em `## Estado`.
