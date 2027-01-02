# Pacotes binários por push na main

## Objetivo
Quem baixar o pacote testa o jogo, o launcher, o Mod Studio, as ferramentas de mod e o mod `core` sem compilar.

## Desenho
- `vox package [--release]` monta `dist/vox-<versão>-<sistema>-<perfil>` e compacta (`.zip` no Windows, `.tar.gz` no Linux, que preserva a permissão de execução).
- O perfil `debug` usa o `dev` do Cargo; `vox-debug` é sempre `dev` com a feature `tracy`, como no `vox launcher`.
- O `slangc` vai junto porque o jogo monta a geração de mundo em tempo de execução.
- `.github/workflows/packages.yml` gera os quatro pacotes, confere cada um fora do repositório e publica como artifact por 30 dias.

## Fora do escopo
- Release pública: descartada por ora; os pacotes saem só como artifacts do Actions (texturas da BLK-117).
- Compilar scripts Rust pelo Mod Studio sem o repositório.
