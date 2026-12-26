# studio-item-folders — Plano

## 1. Objetivo

Agrupar blocos, biomas, estruturas e mobs em pastas na lista da esquerda do Vox Mod Studio.

## 2. Escopo

- Criar, renomear, desfazer, recolher e expandir pastas.
- Mover um item por arraste ou pelo menu de contexto, e mover de uma vez todos os itens que passam no filtro.
- Gravar as pastas no mod.

### Não escopo

- Pastas dentro de pastas.
- Listas de `ECS`, `Scripts`, `Grafos` e peças WFC.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `tools/vox-desktop-ui/src/controls.rs`; em `tools/vox-mod-studio/src/`, `item_folders.rs`, `ui/folder_list.rs`, `io.rs`, `model.rs`, `ui/app_shell.rs` e as quatro abas.
- **Estruturas, componentes e interfaces**:
  - `mod.json`: campo opcional `studio_folders`, com `blocks`, `biomes`, `structures` e `mobs`; cada um associa o nome da pasta à lista de nomes dos itens. A engine e as ferramentas Odin ignoram o campo.
  - `render_foldered_list_panel(entries, folder_actions)`: lista com pastas; `render_list_panel` continua igual para as demais telas.
- **Invariantes e limites**: um item fica em no máximo uma pasta; sem pastas, o `mod.json` gravado é idêntico ao anterior; desfazer uma pasta nunca exclui itens; o estado recolhido fica nas preferências locais.

## 4. Fases

- **Fase 1 — Pastas (`SIF-01`..`SIF-03`)**: modelo, interface e conferência na tela.

## 5. Critérios de Aceite

1. As pastas voltam iguais ao reabrir a pasta do mod e o `.vmod`.
2. Renomear ou duplicar um item mantém a pasta dele.
3. Com filtro ativo, pastas com resultado aparecem abertas e as vazias somem.
