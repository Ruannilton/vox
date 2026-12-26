# studio-ecs-modules — Plano

## 1. Objetivo

Cada sistema e cada componente ECS de um mod tem o próprio arquivo Rust, ligado aos demais pelo sistema de módulos da linguagem, em vez de tudo ficar em `ecs/<mod>.rs`.

## 2. Escopo

- Um arquivo por componente e por sistema, ao lado do JSON correspondente, e arquivos compartilhados para funções comuns.
- `ecs/<mod>.rs` vira a raiz do crate: declara os módulos, registra componentes e sistemas e preserva o que o autor acrescentar.
- Separação automática, ao abrir, dos mods que têm tudo em `ecs/<mod>.rs`.
- Editor do Studio trabalhando sobre arquivos inteiros, com a lista `Arquivos` para ver todos e criar compartilhados.
- `mods/core` separado.

### Não escopo

- Scripts de estrutura procedural (`scripts/`), que já têm um arquivo cada.
- Módulos ECS em C.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: em `tools/vox-mod-studio/src/`, `ecs_modules.rs` (novo), `ecs_codegen.rs`, `wasm_compiler.rs`, `ide_project.rs`, `ui/app_shell.rs`, `ui/app_shell_ecs.rs`, `ui/ecs_tab.rs` e `ui/ecs_files_tab.rs` (novo); `mods/core/ecs/`.
- **Arquivos do mod**:
  - `ecs/<mod>.rs`: raiz do crate.
  - `ecs/components/<componente>.rs`, `ecs/systems/<sistema>.rs`, `ecs/shared/<nome>.rs`.
  - Referência entre arquivos por `use crate::shared::<nome>::<item>;`.
- **Invariantes e limites**:
  - O formato `.vmod` e as ferramentas Odin não mudam: `ecs/**/*.rs` já é recolhido.
  - O módulo publicado continua sendo um só, `ecs/<mod>.wasm`.
  - Só um sistema que tem arquivo entra no registro.
  - A separação falha sem alterar nada quando o arquivo tem itens que ela não sabe mover.
  - Renomear ou excluir apaga do disco só arquivos que o Studio leu ou gravou.

## 4. Fases

- **Fase 1 — Módulos (`SEM-01`..`SEM-03`)**: separação, raiz gerada e compilação.
- **Fase 2 — Interface (`SEM-04`..`SEM-05`)**: editor por arquivo e conferência na tela.

## 5. Critérios de Aceite

1. `mods/core` separado compila para WASM com os mesmos componentes e exports.
2. Função usada por dois sistemas existe em um arquivo só.
3. Renomear sistema, componente ou arquivo compartilhado mantém o mod compilando.
