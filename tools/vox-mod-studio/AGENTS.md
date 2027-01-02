# AGENTS.md — Vox Mod Studio (`tools/vox-mod-studio/`)

Regras normativas de design system, estilização, componentes e composição de layout para o **Vox Mod Studio** (aplicação desktop Windows em Rust com GPUI / `gpui-kit`).

---

## 1. Escopo e Herança

- **Escopo**: aplica-se a todo código de interface em `tools/vox-mod-studio/src/ui/` e integrações visuais em `tools/vox-mod-studio/src/`.
- **Tema único**: tema escuro único em toda a aplicação, **inclusive no editor de grafos** (nós, conexões, canvas e toolbars).
- **Herança do `AGENTS.md` raiz**:
  - Não escrever comentários no código (apenas documentar máscara de bit quando aplicável).
  - Código extensível; ordem obrigatória: `use` → `const` → `struct`/`enum`/`trait` → funções `pub`/`pub(crate)` → funções privadas.
  - Visibilidade mínima (`pub(crate)` ou privada) e nomes legíveis sem abreviações.
- **Invariantes técnicas**:
  - Chamar `window.drop_image` sempre que substituir imagens do viewport OpenGL (`ViewportImageCache`) para evitar vazamento de atlas no GPUI.
  - Preservar os limites da engine na UI e validação (texturas `<= 256×256`, `octaves` `1..=8`, `chance_per_mille` `0..=1000`, `climate` `[-1, 1]`, estruturas `1..=32 × 1..=64 × 1..=32`, áreas WFC `128 × 64 × 128`).

---

## 2. Estilização e Fundamentos

### 2.1 Tokens de Cor

| Token | Hex | Literal Rust | Uso obrigatório |
|---|---|---|---|
| `bg` | `#1B1D21` | `0x1B1D21` | Fundo da janela |
| `surface` | `#23262C` | `0x23262C` | Painéis (`TopBar`, Navegação, Inspetor, Dock inferior, cards) |
| `raised` | `#2C3037` | `0x2C3037` | Botões secundários, menus, hover de lista, células de grade não selecionadas |
| `field` | `#17191D` | `0x17191D` | Inputs, viewports (3D, 2D) e canvas do editor de grafos |
| `border` | `#363B44` | `0x363B44` | Divisores e bordas de painel |
| `control_border` | `#454B56` | `0x454B56` | Borda de botões/inputs e trilha inativa de sliders |
| `text` | `#E8EAED` | `0xE8EAED` | Texto principal |
| `muted` | `#A4ACB9` | `0xA4ACB9` | Rótulos secundários, ajuda, contagens e `StatusBar` |
| `accent` | `#F2B544` | `0xF2B544` | Ação primária, seleção, foco, aba ativa, segmento ativo, barra ativa de slider, checkbox |
| `on_accent` | `#1B1D21` | `0x1B1D21` | Texto sobre fundo `accent` (sempre peso `600`) |
| `selection_bg` | `#43391F` | `0x43391F` | Fundo de item selecionado em lista ou grade (com contorno `1 px` `accent` em listas) |
| `danger` | `#F07A72` | `0xF07A72` | Ação destrutiva (`Excluir`) e mensagens de erro |
| `ok` | `#6CCB8B` | `0x6CCB8B` | Validação aprovada (`✓ Validação OK`) |
| `info` | `#6AA9FF` | `0x6AA9FF` | Dados e conexões (ex.: pinos/arestas de grafos) |
| `swatch_border` | `#6B7280` | `0x6B7280` | Borda neutra de amostras de cor/emissão |

### 2.2 Centralização de Tema e Contraste

- **Proibido `rgb(...)` hardcoded nas abas**: `blocks_tab.rs`, `biomes_tab.rs`, `structures_tab.rs`, `scripts_tab.rs`, `graphs_tab.rs` e `manifest_tab.rs` não devem definir cores literais avulsas. Todos os tokens devem vir de um módulo central de tema aplicado ao `gpui-kit`.
- **Contraste mínimo**: todo texto legível deve manter contraste mínimo **4.5:1** contra seu fundo (inclusive na toolbar e nos nós do editor de grafos).
- **Foco visível**: todo controle focável exibe anel de foco `2 px` em `accent`.

### 2.3 Tipografia e Ortografia

- **Fontes**: `Inter` (`400` regular, `600` semibold) para UI; `JetBrains Mono` (`400`) para código e valores numéricos.
- **Escala tipográfica fechada**:

| Papel | Tamanho / Peso | Observação |
|---|---|---|
| Título de tela | `20 px` / `600` | — |
| Título de seção | `15 px` / `600` | Cabeçalhos compactos de painel/subseção usam `13 px` / `600` |
| Corpo e controles | `13 px` / `400` | `line-height: 1.45` |
| Rótulo e ajuda | `12 px` / `400` | **Mínimo absoluto** — proibido texto `< 12 px` |
| Código e valores | `13 px` / `400` mono | `JetBrains Mono` |

- **Ortografia PT-BR obrigatória**: toda string de UI deve usar acentuação correta (`Visualização`, `Física`, `Ruído`, `Topográfico`, `Versão`, `Dependências`, `Padrão`, `Sólido`, `Combustível`, `Emissão`, `Validação`).

### 2.4 Medidas e Geometria (`px`)

- **Escala de espaçamento**: estritamente `4 · 8 · 12 · 16 · 24 px`. Nada fora da escala em gaps e paddings de layout (exceções estruturais encapsuladas nos componentes: padding horizontal interno de controle `10 px` e gap vertical denso entre linhas de lista `2 px`).
- **Altura de controle**: `28 px` padrão; `24 px` apenas em toolbar densa e `StatusBar`.
- **Linha de lista**: `28 px` de altura, padding horizontal `8 px`, miniatura `20×20 px` (raio `2 px`).
- **Miniatura em grade (Dock de Texturas/Assets)**: grid `minmax(80px, 1fr)`, gap `8 px`, miniatura `40×40 px`, gap interno `4 px`, padding vertical `8 px`, raio `4 px`.
- **Raios de borda**: `4 px` em controles e linhas de lista; `6 px` em painéis, cards, menus e popovers; `0 px` em abas da `TopBar`.
- **Bordas**: `1 px` padrão (`border` em painéis/divisores, `control_border` em controles); foco `2 px` em `accent`.
- **Ícones**: `16×16 px`, traço `1.5 px`; **tooltip obrigatório** sempre que exibidos sozinhos (incluindo o atalho de teclado quando existir).

---

## 3. Regras de Componentes

### 3.1 Matriz de Escolha de Componente

| Situação | Componente obrigatório |
|---|---|
| Ação pontual | `Button` |
| 2 a 4 opções fixas | `Segmented` |
| 5+ opções ou lista dinâmica | `Select` com busca |
| Liga/desliga (booleano) | `Checkbox` |
| Valor numérico com ajuste contínuo | `NumberField` |
| Coleção de itens do mod | `ListPanel` |
| Cor / emissão RGB | `ColorField` |

### 3.2 `Button`

- **Primário** (`accent`, texto `on_accent` `600`): **no máximo 1 por tela**. Na shell principal é exclusivamente `"Exportar .vmod"`.
- **Proibição**: nunca usar `.primary()` em botões `+ Novo` de listas laterais ou em ações secundárias.
- **Secundário**: fundo `raised`, borda `control_border`, texto `text`.
- **Ghost**: fundo e borda transparentes, hover em `raised`.
- **Destrutivo**: texto `danger` (para ações de exclusão).
- **Desabilitado**: `45%` de opacidade, sem interação.

### 3.3 `ListPanel`

Obrigatório em **toda** coleção (blocos, biomas, estruturas, scripts, grafos):

1. **Cabeçalho**: título, contagem em `muted` e botão secundário `+` com tooltip/label acessível.
2. **Filtro**: campo `Input` em `field`, focado com `Ctrl+F`.
3. **Lista virtualizada**: usar `uniform_list`, linhas de `28 px`, miniatura `20×20 px` quando houver.
4. **Estados**: hover em `raised`; item selecionado com fundo `selection_bg` (`#43391F`) e contorno `1 px` `accent`.
5. **Menu de contexto**: `Duplicar` e `Excluir` (em `danger`) ficam exclusivamente no menu de contexto (clique direito). Proibido barra de botões CRUD abaixo do filtro.
6. **Estado vazio**: mensagem `"Nenhum <item> corresponde. Limpar filtro."` (ex.: `"Nenhum bloco corresponde. Limpar filtro."`) com ação para limpar o filtro.
7. **Pastas**: `Blocos`, `Biomas`, `Estruturas`, `Vegetação`, `Mobs` e `Áudio` usam `render_foldered_list_panel`, com botão secundário `Nova pasta` ao lado do `+`. Pastas em ordem alfabética, antes dos itens soltos; mover por arraste ou pelo menu de contexto.

### 3.4 `Segmented` e `Select` com busca

- **`Segmented`**: 2 a 4 opções fixas, contíguas (`gap: 0`), altura `28 px`. Segmento ativo usa preenchimento `accent` + `on_accent` `600` e **não conta** como botão primário da tela.
- **`Select` com busca**: 5+ opções ou lista dinâmica. Botão gatilho `28 px` com chevron `▾` alinhado à direita; popup com raio `6 px` e campo interno `"Pesquisar…"`.

### 3.5 `Checkbox`

- Usado apenas para flags booleanas. Destaque em `accent`, rótulo à direita com gap `8 px`.

### 3.6 `NumberField` (substitui `"Cfg"`)

- Rótulo à esquerda (`flex: 1`), input numérico `72 px` em `JetBrains Mono` à direita e slider de `4 px` abaixo (trilha `control_border`, barra ativa `accent`).
- Arrastar sobre o valor ajusta continuamente; `Shift` ativa passo fino.
- Clique com botão direito abre popover (raio `6 px`) com `Min`, `Max` e `Step`, **sem empurrar o layout do inspetor**.
- **Proibido** manter botão `"Cfg"` ou expansão inline no inspetor.

### 3.7 `ColorField` e `InspectorSection`

- **`ColorField`**: rótulo + amostra `28×20 px` com borda `swatch_border` (`#6B7280`) + leitura numérica em `muted` (ex.: `0, 0, 0`). O picker abre em popover.
- **`InspectorSection`**: seção recolhível com borda superior `1 px border`, padding `12 px`, gap `8 px` e cabeçalho com indicador `▾`/`▸`.

### 3.8 Mensagens de Erro e Validação

- Validação global na `TopBar`: `✓ Validação OK` em `ok` ou contagem de erros em `danger`.
- Erros de campo em `danger`, sempre dizendo **o que corrigir** (ex.: `"Erro: frequência deve ser maior que 0"`).

---

## 4. Composição de Layout

```
┌──────────────────────────────────────────────────┐
│ TopBar 40: menu · abas · validação · primária    │
├────────────┬────────────────────────┬────────────┤
│ Navegação  │ Workspace (flex)       │ Inspetor   │
│ 240        ├────────────────────────┤ 300        │
│            │ Dock inferior          │            │
├────────────┴────────────────────────┴────────────┤
│ StatusBar 24                                     │
└──────────────────────────────────────────────────┘
```

### 4.1 Contrato das Regiões

| Área | Regra |
|---|---|
| `TopBar` | Altura fixa `40 px`, fundo `surface`, borda inferior `1 px border`. Ordem: `Arquivo ▾` · nome/versão do mod · abas (`Blocos`, `Biomas`, `Estruturas`, `Vegetação`, `Mobs`, `Áudio`, `ECS`, `Scripts`, `Grafos`, `Manifesto`, aba ativa com indicador inferior `2 px accent` e aba suja com `"•"`) · spacer · validação · botão primário `Exportar .vmod`. |
| `Navegação` (esquerda) | `ListPanel` da coleção ativa. Largura padrão `240 px`, redimensionável entre `200` e `360 px`, fundo `surface`. |
| `Workspace` (centro) | `flex: 1`, `min-width: 0`, bordas laterais `1 px border`. Contém 1 toolbar de `40 px` + viewport/editor em `field` ocupando 100% do espaço restante + opcionalmente `Dock inferior`. |
| `Dock inferior` | Dentro da coluna central. Altura de `160 px` até `40%` da altura da janela, recolhível, fundo `surface`, borda superior `1 px border`, padding `12 px`. Uso: texturas, camadas, console, logs. |
| `Inspetor` (direita) | Propriedades da seleção em `InspectorSection`s recolhíveis. Largura padrão `300 px`, redimensionável entre `280` e `420 px`, fundo `surface`, rolagem vertical própria. |
| `StatusBar` | Altura fixa `24 px`, borda superior `1 px border`, texto `12 px muted`. Contexto do mod à esquerda; resumo de contagens/renderer à direita separados por ` · `. |

### 4.2 Janela, Toolbar e Salvamento

- **Janela**: tamanho mínimo `1280×720`. Abaixo de `1280 px` de largura, o `Inspetor` recolhe automaticamente.
- **Persistência**: persistir larguras/alturas e estado recolhido dos painéis entre sessões.
- **Toolbar**: máximo 1 por área, `40 px` de altura, sem quebra de linha. Controles excedentes vão para o menu `"…"`.
- **Salvamento**: `Ctrl+S` salva; abas com alterações exibem `"•"`; `"Descartar"` fica no menu `Arquivo ▾`.

### 4.3 Mapa Canônico das Abas

| Aba | Navegação (esquerda) | Workspace (centro) | Dock inferior | Inspetor (direita) |
|---|---|---|---|---|
| **Blocos** | `ListPanel` de blocos | Preview 3D do bloco + `Reset câmera` | Texturas (modos `Todas` / `Topo/Lados/Base` / `6 faces`, filtro, `Importar PNG…`) | Nome, Malha (`Select`), `Importar .vox…`, `Textura animada`, `Propriedades`, `Física`, `Luz`, `Combustível` |
| **Biomas** | `ListPanel` de biomas | Preview 2D/3D do ruído (`Segmented` "Escopo" + `Select` "Cores") | Camadas de ruído / estatísticas | Clima, altura, blocos (`Select` com busca), spawns |
| **Estruturas** | `ListPanel` de estruturas | Viewport 3D + trilho vertical de ferramentas + barra de transporte abaixo | Paleta de blocos / logs de simulação | Dimensões, `anchor_offset`, `random_yaw`, eventos |
| **Vegetação** | `ListPanel` de espécies com presets no `+` | Mapa visto de cima (`Select` "Local", `Segmented` "Lado", seed) + linha com os dados da coluna sob o mouse | Plantas no mapa, motivos de recusa e observações | `O que nasce`, `Onde nasce`, `Distribuição`, `Convivência`; faixas geradas de `VEGETATION_RANGE_FIELDS` |
| **Mobs** | `ListPanel` de mobs com presets no `+` | Preview 3D do rig (`Segmented` "Modelo/Esqueleto/AABB") + barra de animação | Ossos e peças / animações | `Identidade & Modelo`, `Nascimento` (lista de regras), `Onde nasce`, `Quando nasce`, `Quantos nascem`, `Áudio`, `Sons da animação`, componentes e eventos |
| **Áudio** | `Segmented` Eventos/Materiais/Zonas/Gerados + `ListPanel` com pastas | Barra de prévia (ouvir, parar, `Segmented` de ambiente, parede) + forma de onda | Amostras `.ogg` (importar, ouvir, remover) | Por tipo: quando toca, camadas, acústica, onde toca, mistura, som gerado; números gerados de `AUDIO_NUMBERS`. `Blocos`, `Biomas`, `Mobs` e `Estruturas` têm uma seção de áudio própria (`ui/audio_sections.rs`) |
| **Scripts** | `ListPanel` de scripts | Editor de código (`JetBrains Mono`) + toolbar única `40 px` | Console / saída de compilação WASM/Slang | Metadados, exports e vínculo com estruturas |
| **Grafos** | `ListPanel` de grafos | Canvas de grafos (tema escuro único) / Preview 3D/2D | Logs / estatísticas de registradores | Propriedades do nó selecionado (`NumberField`, `Select`) |
| **Manifesto** | Oculta ou índice de seções | Formulário do `mod.json` + `worldgen` | Lista de problemas de validação | Resumo de dependências e metadados |

### 4.4 Trocas Obrigatórias nas Telas Atuais

| Hoje | Passa a ser |
|---|---|
| Cinco botões de arquivo na barra | Menu `Arquivo ▾`; só `"Exportar .vmod"` fica visível |
| `Attach`, `Paint`, `Erase` etc. em barra solta | Trilho vertical de ícones no viewport, com tooltips e atalhos |
| `Bioma Isolado`, `Multi-Bioma`, `Topográfico`, `Cinza` | `Segmented` `"Escopo"` e `Select` `"Cores"` |
| Controles de `Play` sobre o 3D | Barra de transporte abaixo do viewport |
| Toolbar do grafo ilegível | Mesmos tokens de texto; contraste mínimo `4.5:1` |
| `"Visualizacao"`, `"Fisica"`, `"Ruido"` | Acentuação correta: `"Visualização"`, `"Física"`, `"Ruído"` |

---

## 5. Checklist de Conformidade de UI

1. Apenas 1 botão primário (`accent`) visível por tela (`Exportar .vmod`).
2. Nenhuma cor `rgb(...)` hardcoded fora do módulo central de tema.
3. Toda coleção usa `ListPanel` com `uniform_list`, `Ctrl+F`, menu de contexto e estado vazio.
4. Nenhum botão `"Cfg"` restante; todos os campos numéricos contínuos usam `NumberField`.
5. Todas as strings em português estão corretamente acentuadas.
6. Nenhum texto abaixo de `12 px`; valores numéricos e código em `JetBrains Mono`.
7. Espaçamentos e paddings seguem `4 · 8 · 12 · 16 · 24 px`.
8. Ícones isolados têm `16×16 px`, traço `1.5 px` e tooltip com atalho.
9. `TopBar` e toolbars têm `40 px` de altura, sem quebra de linha, com overflow em `"…"`.
10. Contraste mínimo `4.5:1` verificado, inclusive no editor de grafos.
