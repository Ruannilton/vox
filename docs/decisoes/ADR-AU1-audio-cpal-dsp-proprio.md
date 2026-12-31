---
id: ADR-AU1
titulo: Áudio com cpal, rtrb e DSP próprio
tipo: decisao
status: pendente
specs_afetadas: [game-audio]
ultima_atualizacao: 2026-12-31
---

# ADR-AU1 — Áudio com cpal, rtrb e DSP próprio

## Contexto

A engine não tem áudio. A especificação `game-audio` pede síntese procedural e amostras `.ogg` no mesmo barramento, reverberação controlada pela geometria do mundo, troca de dispositivo durante o jogo e encerramento limpo com o Tracy (`untracked_frees = 0`).

## Requisitos relacionados

- `game-audio`, `AUD-01` a `AUD-16`; `ENG-10`.

## Opções

### Opção A — `cpal` + `rtrb` + DSP próprio + `lewton`

- `cpal` só abre o dispositivo e chama o callback; mixer, vozes, síntese e reverberação ficam em `crates/vox-audio`.
- Controle total do callback: nenhuma alocação, trava ou leitura de disco, e o mesmo mixer roda sem dispositivo nos testes.
- Mais código para manter.

### Opção B — `kira`

- Mixer, trilhas, tweening e streaming prontos.
- Síntese procedural e FDN próprios entram como extensões do grafo da biblioteca. A oclusão por fonte e o roubo de vozes por volume percebido teriam de contornar o modelo de trilhas dela, e o encerramento e as alocações passam a depender da biblioteca.

### Decodificador: `lewton` ou `symphonia`

- `lewton` é pequeno, em Rust puro, e lê só Ogg Vorbis, o único formato do pacote.
- `symphonia` lê muitos formatos, com mais crates e tempo de compilação sem uso atual.

## Decisão

Opção A com `lewton`, implementada assim à espera da ratificação do Ruan no PR.

## Consequências

- `vox-audio` não depende de `vox-engine` e pode ser usado pelo Mod Studio na prévia de sons.
- A comunicação com o callback usa duas filas SPSC: comandos na ida e vozes encerradas na volta, para que a memória seja liberada fora da thread de áudio.
- O dispositivo é aberto e reaberto por job. Sem dispositivo, o jogo segue em silêncio.
- No Linux, compilar passa a exigir `libasound2-dev`.
- Outros formatos de amostra exigem converter para `.ogg` antes de empacotar.

## Histórico

- 2026-12-31 — Decisão registrada como pendente de ratificação.
