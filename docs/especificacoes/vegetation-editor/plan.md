# vegetation-editor — Plano

## 1. Objetivo

O designer de mods cria e ajusta as espécies de `vegetation/*.json` no Vox Mod Studio e vê, em um mapa visto de cima, onde as plantas nascem.

## 2. Escopo

- Aba `Vegetação`: lista com pastas, presets, duplicar, excluir, salvar, desfazer e renomear.
- Formulário com todos os campos do formato (`vegetation-rules/plan.md`, seção 3).
- Mapa visto de cima com as vencedoras calculadas pelas mesmas funções da engine.
- Motivo da recusa: quantas colunas cada condição elimina e, ao passar o mouse, o motivo de cada coluna.
- Validação das espécies junto com a do mod.

### Não escopo

- Editar `overrides/vegetation/`, que continua preservado sem alteração.
- Ler os biomas das dependências: biomas de outros mods aparecem como terreno simulado.
- Executar geradores Slang do mod: o mapa usa os blocos declarados no bioma.

## 3. Contratos e Arquitetura

### Documento (`vegetation_model.rs`)

- `VegetationAsset` guarda o caminho, o texto original e o objeto JSON. Sem edição, o arquivo é gravado byte a byte igual; com edição, campos desconhecidos são mantidos.
- As faixas `{min, max}` vêm da tabela `VEGETATION_RANGE_FIELDS`. Uma faixa nova no formato é uma linha nessa tabela: formulário, gravação e validação saem dela.

### Escolha das plantas (`vox-vpack`)

- `VegetationRules::unmet_condition` devolve a primeira condição não atendida de uma coluna; `accepts_site` usa a mesma função.
- `worldgen_climate_cpu` calcula o clima usado pelas regras.
- A geração dos tiles de água sai de `voxel_hydrology.rs` para `vox-vpack::hydrology`, para o Studio usar os mesmos rios e lagos. A engine reexporta os tipos e mantém o cache e as tabelas da GPU.

### Mapa (`vegetation_preview.rs`)

- O mapa abre no lugar mais próximo da origem com um bioma e uma altitude da espécie; o designer também escolhe outro bioma ou a origem do mundo. Bioma de outro mod, ou que não aparece com a seed, usa um terreno simulado.
- Cálculo fora da thread da interface. Um cálculo por vez; edições feitas durante o cálculo geram um novo ao final.
- O terreno fica em cache enquanto bioma, seed e grafos não mudam; mudar uma regra refaz só as plantas.
- Referências a outros mods não bloqueiam o mapa: a condição que depende delas é ignorada e um aviso diz qual foi.

## 4. Fases

- **Fase 1 — Base (`VGE-01`..`VGE-02`)**: funções compartilhadas e documento.
- **Fase 2 — Mapa (`VGE-03`)**: cálculo e imagem.
- **Fase 3 — Interface (`VGE-04`..`VGE-05`)**: lista, formulário e mapa na aba.
- **Fase 4 — Fechamento (`VGE-06`)**: documentação e conferência visual.

## 5. Critérios de Aceite

1. Testes de `vox-vpack`, `vox-engine` e `vox-mod-studio` verdes, com 0 warnings novos.
2. Abrir e salvar `mods/core` sem editar não altera nenhum arquivo de `vegetation/`.
3. O mapa tem as mesmas plantas que `VegetationField` escolhe para a mesma seed.
4. A aba segue o checklist de `tools/vox-mod-studio/AGENTS.md`.
