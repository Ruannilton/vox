# animated-textures — Plano

## 1. Objetivo

A textura de um bloco pode ser uma folha de quadros (*tilesheet*) que troca o quadro ativo de tempos em tempos. O designer declara a folha e o ritmo no JSON do bloco ou no Vox Mod Studio.

## 2. Escopo

- `texture` e cada face aceitam, além do nome do PNG, o objeto `{ "sheet", "columns", "rows", "frames", "frame_ms", "mode", "blend" }`.
- O empacotador transforma cada quadro em uma camada do array de texturas, com mipmaps próprios.
- O shader escolhe o quadro pelo tempo de jogo; todos os blocos iguais ficam em sincronia.
- Vox Mod Studio: seção `Textura animada` no inspetor de blocos e prévia em movimento.
- Primeiro uso no `core`: o fogo da lareira.

### Não escopo

- Ritmo ou fase diferentes por posição do bloco.
- Animação em partículas, mobs, líquidos e na máscara de `biome_tint`.
- Os empacotadores antigos em Odin.

## 3. Contratos e Arquitetura

- **Módulos/arquivos afetados**: `crates/vox-vpack/src/texture_animation.rs`, `tools/vox-pack-cli` (`resolver.rs`, `builder_assets.rs`), `lib/texture_animation.slang`, `render.slang`, `rt.slang`, `tools/vox-mod-studio`, `tools/core_content`.
- **Campos**:

| Campo | Padrão | Limite |
|---|---|---|
| `sheet` | obrigatório | nome de um PNG de até `256×256` |
| `columns`, `rows` | sem os dois, a folha vira uma tira de quadros quadrados; com só um, o outro vale `1` | `1..=256`, precisam dividir a folha |
| `frames` | `columns × rows` | `2..=64` |
| `frame_ms` | `100` | `10..=20470`, arredondado para `10 ms` |
| `mode` | `"loop"` | `"loop"` ou `"ping_pong"` |
| `blend` | `false` | mistura o quadro atual com o próximo |

  Os quadros são lidos da esquerda para a direita e de cima para baixo.
- **Codificação**: cada valor de `BlockDefinition.albedo_faces` guarda a camada base (bits `0..11`), quadros menos um (`12..17`), duração em `10 ms` (`18..28`), vai e volta (`29`) e mistura (`30`). Face parada continua sendo só o número da camada, então o `.vpack` mantém tamanho e versão.
- **Invariantes e limites**:
  - Nenhum buffer ou binding novo. Uma face parada custa um teste a mais no fragment shader.
  - Até `4096` camadas por pacote.
  - Ray tracing e Surface Cache usam o primeiro quadro, para a luz indireta não oscilar. Ícones do jogo também.

## 4. Fases

- **Fase 1 — Formato, empacotador e shader (`ATX-01`..`ATX-04`)**: quadros viram camadas e a face mostra o quadro da hora.
- **Fase 2 — Conteúdo e Mod Studio (`ATX-05`, `ATX-06`)**: lareira animada e edição sem escrever JSON.
- **Fase 3 — Validação (`ATX-07`, `ATX-08`)**: CI, documentação, jogo aberto e custo.

## 5. Critérios de Aceite

1. CI verde no Windows e no Linux.
2. `python tools/sim/texture_animation_sim.py` sem falhas.
3. Lareira animada no jogo, `0 VUIDs` e `untracked_frees = 0`.
4. Tempo de GPU e VRAM comparados com a `main`.
