# {pacote}

Binários já compilados do Vox, gerados do commit `{commit}`.

## Requisitos

- Placa de vídeo com 4 GB de memória e driver com Vulkan 1.3. Mesh shader é opcional.
- Windows: [Microsoft Visual C++ Redistributable x64](https://aka.ms/vs/17/release/vc_redist.x64.exe).
- Linux: distribuição com glibc 2.39 ou mais nova (Ubuntu 24.04 ou equivalente), com o carregador do Vulkan, ALSA, X11 ou Wayland.

## Como abrir

Extraia a pasta inteira e rode os programas de dentro dela (no Linux, `./vox-launcher`).

| Programa | Para que serve |
|---|---|
| `vox-launcher` | Perfis, mods, configurações e mundos; abre o jogo |
| `vox` | O jogo, direto, com o mod `core` |
| `vox-debug` | Build de debug instrumentada, com a API em `http://127.0.0.1:8690/` |
| `vox-mod-studio` | Editor de mods; abra `mod-sources/core` |
| `vox-mod`, `vox-pack` | Geram `.vmod` e `game.vpack` |
| `vox2vmesh`, `vmesh-inspect` | Conversão e inspeção de modelos |
| `vox-journal` | Lê as gravações de `vox-debug --journal` |

O `slangc` que acompanha o pacote é usado pelo jogo para montar a geração de mundo. Não o remova.

## Autores de mods

Compilar scripts de mod pede ferramentas que não vêm no pacote: `clang` para C. Scripts Rust ainda dependem do repositório do Vox clonado na máquina que gerou o pacote.
