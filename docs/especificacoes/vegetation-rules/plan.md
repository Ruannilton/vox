# vegetation-rules — Plano

## 1. Objetivo

Cada espécie de planta declara, em um arquivo do mod, onde nasce, como se agrupa e como se relaciona com as outras espécies. A vegetação do mundo sai dessas regras, igual em qualquer ordem de carregamento.

## 2. Escopo

- Nova categoria de recurso `vegetation/<nome>.json`, um arquivo por espécie, para blocos (flores, juncos) e estruturas (árvores).
- Condições do lugar: bioma, solo, distância da água, altitude, inclinação, temperatura e umidade.
- Distribuição: densidade, distância mínima entre plantas da mesma espécie e grupos com centro denso e borda irregular.
- Relações: `avoid` e `near`, por espécie ou tag. Disputa resolvida por `priority`; empate por sorteio determinístico com chance igual.
- Duas fases: a GPU marca as candidatas de cada coluna; a CPU aplica as relações e escolhe as vencedoras.
- Vegetação aplicada como detalhe depois de o chunk ficar pronto. O chunk não espera por ela.
- Árvores iguais no terreno distante (LOD coarse).
- Plantas de `mods/core` convertidas.

### Não escopo

- Editor no Vox Mod Studio, com mapa visto de cima (segunda entrega). Nesta, o Studio apenas preserva os arquivos.
- Plantas submersas.
- Crescimento e propagação durante o jogo, que continuam em `flora_tickers.rs`.
- Rios e lagos além de 1024 blocos da origem (`BLK-61`).

## 3. Contratos e Arquitetura

### Formato `vegetation/<nome>.json`

| Campo | Conteúdo | Padrão |
| --- | --- | --- |
| `name` | nome da espécie | obrigatório |
| `block` ou `structure` | o que nasce; exatamente um dos dois | obrigatório |
| `height` | `{min, max}`, quantos blocos empilhados (só `block`), 1 a 8 | 1 |
| `tags` | grupos usados por `avoid` e `near` | `[]` |
| `biomes` | biomas aceitos; vazio aceita todos | `[]` |
| `soil` | blocos do chão aceitos, por nome ou `#tag`; vazio aceita todos | `[]` |
| `altitude`, `slope`, `temperature`, `humidity` | faixas `{min, max}`, cada limite opcional | sem limite |
| `water_distance` | faixa em blocos até a água, 0 a 32, com precisão de cerca de 2 blocos | sem limite |
| `density` | chance por coluna, de 0 a 1 | 0,1 |
| `spacing` | distância mínima entre plantas da espécie, 1 a 32 | 1 |
| `group` | `{radius, distance, outside}`: raio da mancha, distância entre centros, fração da densidade fora dela | ausente |
| `avoid` | lista de `{species ou tag, radius}`, raio 1 a 32 | `[]` |
| `near` | igual a `avoid`; exige uma planta por perto, com `priority` maior | `[]` |
| `priority` | inteiro; o maior vence | 100 em estrutura, 0 em bloco |

Referências sem `:` pertencem ao mod do arquivo. `overrides/` também aceita espécies.

### Fase 1 — candidatas (GPU)

- Entrada `vegetation_candidates` em `vegetation_candidates.slang`, ligada ao pipeline de worldgen do mod. Funciona com geradores próprios, sem paridade na CPU.
- Lote de áreas de 32×32 colunas. Saída fixa por coluna: `altura | bioma << 16` e 64 bits, um por espécie do bioma: 12 KB por área. Máximo de 64 espécies por bioma.
- Semáforo de timeline próprio: 1 lote = 1 valor. O slot do ring só é liberado na conclusão.

### Fase 2 — vencedoras (CPU, `crates/vox-vpack/src/vegetation.rs`)

- Ordem de uma candidata: `priority`, depois hash de semente, posição e espécie.
- Uma candidata vence quando nenhuma vencedora de ordem maior ocupa a mesma coluna, viola o `spacing` da espécie ou um `avoid` de qualquer dos dois lados, e todo `near` tem uma vencedora no raio.
- Avaliação recursiva com memória: a ordem cresce a cada passo, então termina. Quando falta a área vizinha, a decisão fica pendente e a área é pedida.

### Aplicação (`crates/vox-engine/src/voxel_vegetation.rs`)

- Área resolvida gera blocos por chunk. Chunk ainda não enviado recebe a vegetação no carimbo da geração; chunk pronto recebe pela fila de edições da GPU, depois das edições do jogador e no orçamento que sobrar.
- Prevalecem, nesta ordem: edição do jogador, masmorra ou monumento, estrutura da vegetação, bloco da vegetação.
- Edições de vegetação não entram no save nem geram evento de bloco editado.
- Chunk coarse com árvore é marcado como sujo e regenerado com ela.

### Invariantes

- Regras 4, 5, 7, 8, 12 e 14 do `AGENTS.md`.
- Nenhuma espera pela GPU na worker thread.
- `.vpack` passa à versão 13, com a seção `VEGETATION_RULES`. Pacotes anteriores continuam abrindo, sem espécies.

## 4. Fases

- **Fase 1 — Formato (`VEG-01`..`VEG-02`)**: arquivo do mod até o `.vpack`.
- **Fase 2 — Escolha (`VEG-03`..`VEG-04`)**: regras e vencedoras na CPU, com simulação Python.
- **Fase 3 — GPU (`VEG-05`..`VEG-06`)**: candidatas e envio em lotes.
- **Fase 4 — Mundo (`VEG-07`..`VEG-09`)**: chunks prontos, LOD coarse e conteúdo do `core`.
- **Fase 5 — Fechamento (`VEG-10`..`VEG-11`)**: documentação, validação no PC.

## 5. Critérios de Aceite

1. Testes dos crates alterados verdes, com 0 warnings.
2. O mesmo mundo tem as mesmas plantas em qualquer ordem de carregamento.
3. `spirv-val --target-env vulkan1.4` aprova a nova entrada.
4. `0 VUIDs`, `untracked_frees = 0` e captura Tracy sem regressão de quadro.
