# game-launcher — Plano

## 1. Objetivo

Entregar o **Vox Launcher**: o jogador cria perfis, escolhe os mods e as configurações de cada um e clica em **Jogar**; o launcher monta o `.vpack` e abre o jogo. A mesma janela lista e inspeciona os mods instalados e abre o Vox Mod Studio para criar um mod.

## 2. Escopo

- **Perfis**: criar, renomear, duplicar e excluir. Cada perfil guarda seus mods, a ordem deles, suas configurações e seu pacote.
- **Montagem do `.vpack`**: automática ao jogar quando algo mudou, ou pelo botão `Montar pacote`, com erros visíveis na tela.
- **Configurações do jogo por perfil**: presets de qualidade, opções básicas e avançadas, com a mesma validação do jogo e indicação visual de quanto cada uma exige do computador.
- **Mods**: listar, importar, remover e inspecionar arquivos `.vmod`. A biblioteca aceita várias versões do mesmo mod; cada perfil, e portanto cada `.vpack`, usa só uma.
- **Criar mod**: abre o Vox Mod Studio com um mod novo e exportação direcionada à biblioteca do launcher.
- **Comando `vox launcher`**: compila e abre tudo. `vox run` continua igual.

### Não escopo

Vai para `docs/tracking/backlog.md` ao concluir:

- Instalador e distribuição para jogadores, incluindo `slangc` e as ferramentas que o Mod Studio usa para compilar scripts.
- Baixar ou atualizar mods pela internet.
- Ajustar a estimativa de GPU e CPU ao computador do jogador com medições feitas durante o jogo.
- Seed do mundo por perfil (hoje a seed vem do pacote).
- Mundos salvos (`BLK-22`). Quando existirem, a montagem deve usar `--previous-idmap` para não trocar os IDs dos blocos.
- Recarregar mods com o jogo aberto (`BLK-17`).
- Erros do `vox-pack` em formato estruturado.

## 3. Contratos e Arquitetura

### Módulos

| Módulo | Papel |
| --- | --- |
| `crates/vox-launcher-core` (novo) | Biblioteca de mods, perfis, dependências, montagem e abertura do jogo. Sem interface nem Vulkan |
| `tools/vox-launcher` (novo) | Janela em GPUI / `gpui-kit` |
| `crates/vox-config` (novo) | `Config`, leitura, validação e gravação do `vox.ini`, extraídos de `vox-engine`, mais o catálogo de configurações |
| `tools/vox-desktop-ui` (novo) | Tema e componentes genéricos extraídos do Mod Studio |
| `crates/vox-engine`, `crates/vox-app` | Reexportam `vox-config` como `config`; ganham `--check-content` e código de saída de erro |
| `tools/vox-mod-studio` | Usa `vox-desktop-ui`; ganha `--new` e `--library` |
| `tools/vox_cli` | Comando `launcher` |

O launcher é um processo separado. Ele executa `vox-pack.exe`, `vox.exe` e `vox-mod-studio.exe`, com `bin/` como diretório de trabalho.

### Arquivos

```
bin/
  mods/<id>-<versão>.vmod    biblioteca, várias versões por id
  profiles/<slug>/
    profile.json             nome e mods, em ordem
    vox.ini                  configurações do perfil
    game.vpack               pacote montado
    game.idmap.json
    build.json               impressão digital da última montagem
  launcher.json              último perfil e layout da janela
```

```json
{
  "format_version": 1,
  "name": "Sobrevivência",
  "record_events": false,
  "mods": [
    { "id": "core", "version": "1.0.0", "enabled": true },
    { "id": "minecraft", "version": "0.1.0", "enabled": true }
  ]
}
```

- O mod é identificado por id e versão lidos do cabeçalho do `.vmod`, não pelo nome do arquivo; `bin/mods/core.vmod`, gerado por `vox run`, continua válido.
- Toda gravação usa arquivo temporário e `rename`.
- `LauncherPaths` recebe a raiz por parâmetro, para os testes usarem uma pasta temporária.
- Na primeira abertura, cria o perfil `Padrão` com `core` e uma cópia de `bin/vox.ini`, se existir.

### Mods do perfil

- `profile.json` tem no máximo uma entrada por id; id repetido é erro de leitura. Escolher outra versão substitui a atual e mantém a posição na lista.
- Uma versão nova na biblioteca não muda os perfis sozinha: a tela avisa e o jogador troca. Se a versão escolhida foi removida, o perfil mostra o problema e não monta até outra ser escolhida.
- As dependências do `mod.json` não têm versão. Ao ativar uma dependência, o launcher mantém a versão já escolhida no perfil ou usa a mais recente instalada.
- `core` fica sempre ativo e em primeiro lugar, sem opção de desativar.
- Ativar um mod ativa as dependências instaladas e lista as que faltam. Desativar avisa quais mods dependem dele.
- A ordem é a do jogador, ajustada para que cada dependência venha antes de quem a usa. Ciclo é erro. O `vox-pack` só confere se a dependência está presente, então a ordem é responsabilidade do launcher.
- Em overrides e na geração de mundo, o mod mais abaixo na lista prevalece. A tela diz isso.

### Montagem

| Estado | Significado |
| --- | --- |
| `Pronto` | A impressão digital atual é igual à de `build.json` |
| `Desatualizado` | Mudou um mod, a seleção, a ordem ou o `vox-pack.exe`, ou nunca foi montado |
| `Montando` | Montagem em andamento |
| `Erro` | A última montagem falhou; a mensagem fica visível |

1. Impressão digital: ids e versões em ordem, `payload_crc32` e tamanho de cada `.vmod`, e hash do `vox-pack.exe`.
2. `vox-pack --mods <lista.json> -o <temporário> --idmap-out <temporário>`.
3. `vox.exe --check-content --config <vox.ini> --pack <temporário>`: sem janela nem GPU, carrega configuração e pacote, compila a geração de mundo em Slang e os módulos WASM ECS para os caches que o jogo usa, e sai com `0` ou `1`.
4. Com sucesso, os temporários substituem os arquivos do perfil e `build.json` é gravado. Com falha, o pacote anterior permanece e a saída de erro aparece na tela.

### Jogo

- Comando: `vox.exe --config profiles/<slug>/vox.ini --pack profiles/<slug>/game.vpack --no-record`. A gravação de eventos é uma opção avançada do perfil, desligada por padrão.
- O botão de salvar do menu do jogo já grava no arquivo de `--config`, então as mudanças voltam para o perfil. O launcher relê o `vox.ini` quando o jogo fecha.
- Um jogo por vez. Enquanto ele roda, editar, montar e excluir aquele perfil ficam bloqueados.
- O jogo passa a sair com código diferente de `0` quando não consegue iniciar. O launcher mostra as últimas linhas de `bin/debug/<version>/log.txt`.

### Configurações

```rust
pub struct SettingDescriptor {
    pub section: &'static str,
    pub key: &'static str,
    pub label: &'static str,
    pub group: SettingGroup,
    pub level: SettingLevel,
    pub kind: SettingKind,
}

pub enum SettingKind {
    Toggle,
    Integer { minimum: u32, maximum: u32, step: u32 },
    Decimal { minimum: f32, maximum: f32, step: f32 },
    Choice(&'static [SettingChoice]),
}
```

- A tela é gerada a partir do catálogo: uma configuração nova é um descritor novo.
- Os presets vêm de `RenderQualityPreset`. Quando nenhum corresponde, a tela mostra `Personalizado`.
- Regras entre campos (por exemplo, `vision <= generation < unload`) usam `Config::parse_from_str`. Valor inválido não é gravado.

### Consumo das configurações

```rust
pub struct ResourceEstimate {
    pub video_memory_bytes: u64,
    pub graphics_milliseconds: Option<f32>,
    pub processor_milliseconds: Option<f32>,
}

pub fn estimate_resources(configuration: &Config, costs: &CostTable) -> ResourceEstimate;
```

| Recurso | Origem | Comparação na tela |
| --- | --- | --- |
| Memória de vídeo | `provisioned_device_bytes`, calculado da configuração | Memória da placa do jogador, lida por DXGI, com a mesma margem de 10% do jogo |
| GPU e CPU | `CostTable`: milissegundos medidos com Tracy para cada valor de cada opção | Tempo de um quadro a 60 FPS (16,7 ms) na máquina de referência |

- `CostTable` é um arquivo de dados em `crates/vox-config/`, com placa, processador, resolução e versão da engine usados na medição. As medições de iluminação vêm da thread de otimização da engine; as demais opções são medidas na `GLN-17`.
- **Por opção**: a linha mostra um medidor de 3 níveis (`Leve`, `Médio`, `Pesado`) e o recurso mais afetado. O custo é a diferença entre a configuração atual e a mesma configuração com o valor mais barato da opção, então uma opção sem efeito aparece como `Sem custo`.
- **No total**: o inspetor mostra barras de memória de vídeo, GPU e CPU. Ao mudar um valor, a barra mostra a diferença em relação ao que está salvo no perfil.
- **Níveis**: `Leve` abaixo de 5% do recurso, `Médio` de 5% a 15%, `Pesado` acima de 15%. Os limites ficam em `CostTable`. Vale o recurso mais afetado.
- **Cor**: o nível sempre aparece escrito. Barra `ok` até 70%, `accent` até 90% e `danger` acima disso.
- Opção sem medição mostra `Sem medição`, nunca um valor inventado.
- GPU e CPU são estimativas da máquina de referência e a tela identifica essa máquina. A memória de vídeo é comparada com a placa do próprio jogador.

### Telas

Seguem `tools/vox-mod-studio/AGENTS.md`: mesmo tema, medidas, componentes e um botão primário por tela.

| Região | `Perfis` | `Mods` |
| --- | --- | --- |
| `TopBar` | Abas, estado do pacote e botão primário `Jogar` | Abas e botão primário `Criar mod` |
| Navegação | Lista de perfis; criar no `+`; renomear, duplicar e excluir no menu de contexto | Lista de mods com filtro, `Importar…` e atualizar |
| Workspace | `Mods do perfil` ou `Configurações` (`Segmented`) | Conteúdo do mod, com busca |
| Inspetor | Mods ativos, qualidade, estado do pacote, `Montar pacote`, problemas e, em `Configurações`, o consumo total | Id, versão, dependências, perfis que o usam, `Adicionar a um perfil…`, `Abrir no Mod Studio` e `Remover` |

- **Mods do perfil**: mostra todos os mods instalados, uma linha por id, com checkbox, seletor de versão e ordem. `Importar mod…` também instala por aqui.
- **Inspeção**: agrupa as entradas por `VmodEntryKind`, com contagem e nomes, sem código específico por formato. Um `.vmod` ilegível ou incompatível aparece com o motivo.
- **Importar**: valida com `vmod_decode`. Versão nova de um mod instalado entra ao lado das outras. Mesmo id e mesma versão com conteúdo diferente pede confirmação para substituir.
- **Remover**: remove uma versão e avisa antes quais perfis a usam.
- **Criar mod**: `vox-mod-studio --new --library <bin/mods>`. A biblioteca é relida quando a janela volta ao foco e pelo botão de atualizar.

### Invariantes

- `vox-launcher-core` e `vox-config` não dependem de `vox-engine`, `ash` ou GPUI.
- `vox-ui` não muda (regra 13).
- `vox-config` mantém nomes, chaves e padrões atuais do `vox.ini`.
- Só o caminho de `--check-content` recebe zones Tracy; o launcher não usa a engine nem Vulkan.

## 4. Fases

A Fase 1 pode começar já. As Fases 2 e 3 dependem de trabalhos em andamento em outras branches.

- **Fase 1 — Núcleo (`GLN-01`..`GLN-04`)**: biblioteca, perfis, dependências e montagem, com testes no Linux.
- **Fase 2 — Jogo (`GLN-05`..`GLN-08`, `GLN-17`)**: `vox-config`, catálogo, custo das opções, `--check-content` e código de saída. Depois que a branch de otimização da engine entrar na `main`, porque ela altera a iluminação e a compilação Slang.
- **Fase 3 — Interface (`GLN-09`..`GLN-13`)**: componentes compartilhados e telas. Depois do PR 4 (Wave Function Collapse), que altera o Mod Studio e o `.vpack`.
- **Fase 4 — Integração (`GLN-14`..`GLN-16`)**: argumentos do Mod Studio, comando `vox launcher`, validação no Windows e documentação.

## 5. Critérios de Aceite

1. `vox test` e `vox test --tracy` verdes, com 0 warnings.
2. Dois perfis com mods e configurações diferentes abrem o jogo, cada um com o seu conteúdo.
3. Mudar um mod, sua versão, a seleção ou a ordem deixa o perfil `Desatualizado`; `Jogar` remonta sozinho.
4. Um mod com erro mostra a mensagem no launcher e não apaga o último pacote que funcionava.
5. Uma configuração salva dentro do jogo aparece no perfil.
6. Um mod criado no Mod Studio e exportado aparece na lista sem reiniciar o launcher.
7. Dois perfis usam versões diferentes do mesmo mod; nenhum perfil aceita duas versões do mesmo id.
8. Mudar uma opção atualiza na hora o medidor da linha e as barras de consumo.
9. Engine com `0 VUIDs` e `untracked_frees = 0`, sem regressão de frame time na captura Tracy.
