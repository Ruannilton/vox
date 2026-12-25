# wfc-structures — Plano

## 1. Objetivo

O modder monta no Vox Mod Studio um conjunto de peças com regras de encaixe, vê o resultado do Wave Function Collapse (WFC) no viewport e a engine gera masmorras, cidades e detalhes de cenário diferentes a cada instância no mundo.

## 2. Escopo

- Solver WFC 3D determinístico em `crates/vox-vpack`, usado pelo Studio e pela engine: a mesma semente gera o mesmo resultado nos dois.
- Novo tipo de estrutura `kind: "wfc"` em `structures/<nome>.json`. As peças são estruturas estáticas do próprio mod, desenhadas no editor 3D que já existe.
- Encaixe por rótulo em cada uma das 6 faces da peça: duas peças ficam lado a lado quando os rótulos das faces que se tocam são iguais.
- Peso, rotação permitida e quantidade mínima e máxima por peça; rótulo exigido na borda externa; rótulos de passagem, que descartam as áreas isoladas da maior área conectada.
- Escavação opcional: o espaço vazio das peças vira ar, para masmorras dentro do terreno.
- Áreas de até `128 × 64 × 128` voxels, com grade de posicionamento própria (depende da decisão do Ruan sobre o tamanho máximo).
- No Studio: criar o conjunto, editar encaixes, gerar com outra semente, ver o motivo de uma falha e salvar um resultado como estrutura estática.

### Não escopo

- Geração contínua sem borda, que atravessa o mundo inteiro.
- Regras aprendidas a partir de uma imagem ou de um modelo de exemplo.
- Adaptação das peças ao relevo: a área usa a altura do terreno na âncora.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**:
  - `crates/vox-vpack/src/wfc.rs` (novo), `types.rs`, `format.rs`, `lib.rs`.
  - `tools/vpack/{types,vpack_format}.odin`, `tools/vox_mod/main.odin`, `tools/vox_pack/{resolver,builder}.odin`.
  - `crates/vox-engine/src/{voxel_assets,voxel_multiblock}.rs`.
  - `tools/vox-mod-studio/src/{model,io}.rs` e `src/ui/structures_tab.rs`.
- **Formato** (`structures/<nome>.json`):

  | Campo | Conteúdo |
  | --- | --- |
  | `piece_size` | `[x, y, z]` em voxels; `x = z` quando alguma peça permite rotação |
  | `grid` | `[x, y, z]` em peças |
  | `pieces[]` | `structure`, `weight`, `allow_rotation`, `min_count`, `max_count` e `faces` (`east`, `west`, `up`, `down`, `south`, `north`) |
  | `border` | rótulo exigido nas faces externas; ausente = livre |
  | `passages` | rótulos que contam como passagem; vazio = não filtra |
  | `carve_air` | `true` = vazio da peça vira ar |
  | `max_attempts` | tentativas antes de desistir |

- **Interfaces** (`vox_vpack::wfc`): `WfcRules` (entrada já resolvida), `WfcSolver::new(&WfcRules) -> Result<WfcSolver, WfcRulesError>`, `WfcSolver::solve(seed) -> Result<WfcSolution, WfcSolveError>` e `WfcSolution { cells: Vec<Option<WfcPlacement>> }`, com `WfcPlacement { piece_index, rotation_steps }`.
- **`.vpack` v12**: `STRUCTURE_KIND_WFC = 2` e uma seção com as regras por estrutura; leitura de v2 a v11 preservada.
- **Invariantes e limites**:
  - Só aritmética inteira no solver: nenhum `f32` decide o resultado. A ordem de visita não depende de `HashMap`.
  - A rotação segue `structure_rotate_local_coordinate`, a mesma das estruturas estáticas.
  - `grid` com no máximo 4096 peças e 256 variantes (peça × rotação).
  - Falha do solver não derruba a geração: a instância é descartada com aviso no log.
  - A geração roda na worker thread (regra 12) e sai pelo Stamp Buffer atual. `stamp_chunk_voxels` já grava `block_id = 0`, então a escavação não muda shader.
  - `MAX_STAMP_EDITS_PER_BATCH` (65536) hoje corta o excedente em silêncio; uma área grande não pode perder voxels por isso.
  - Sem `events`, a instância não registra voxels em `voxel_to_mb`.

## 4. Fases

- **Fase 1 — Solver (`WFC-01`..`WFC-03`)**: regras, propagação, restrições de borda, quantidade e passagem. Gate: testes unitários.
- **Fase 2 — Formato e empacotamento (`WFC-04`..`WFC-05`)**: JSON, `.vmod`, `.vpack` v12. Gate: roundtrip Odin → Rust.
- **Fase 3 — Engine (`WFC-06`..`WFC-07`)**: geração no mundo e posicionamento de áreas grandes. Gate: testes de costura entre chunks.
- **Fase 4 — Studio (`WFC-08`..`WFC-10`)**: modelo, interface e preview. Gate: uso no Windows.
- **Fase 5 — Conteúdo e fechamento (`WFC-11`..`WFC-12`)**: masmorra de exemplo no `mods/core`, documentação e Tracy.

## 5. Critérios de Aceite

1. `cargo test --workspace` verde, com 0 warnings.
2. A mesma semente dá a mesma área no Studio e no jogo.
3. A masmorra de exemplo aparece no mundo sem corte entre chunks e com todas as salas alcançáveis.
4. `0 VUIDs`, `untracked_frees = 0` e captura Tracy sem regressão de quadro.
