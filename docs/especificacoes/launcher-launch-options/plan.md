# launcher-launch-options — Plano

## 1. Objetivo

Cada perfil do Vox Launcher escolhe a build do jogo (padrão ou debug), as flags passadas ao `vox.exe` por uma tela própria e a pasta onde ficam os seus mundos.

## 2. Escopo

- **Build por perfil**: `Padrão` abre `bin/vox.exe`; `Debug` abre `bin/vox-debug.exe`, sempre compilado no perfil dev, com `debug_assertions` (API de debug e journal).
- **`vox launcher`**: publica os dois executáveis. Sem `--release`, a build única dev vira `vox.exe` e `vox-debug.exe`. Com `--release`, `vox.exe` é release e `vox-debug.exe` é dev.
- **Flags por perfil**: aba `Inicialização`, gerada de um catálogo. Flag nova é um descritor novo.
- **Pasta dos mundos por perfil**: padrão em `bin/profiles/<slug>/saves/`; o jogador pode escolher outra e decidir se move os mundos existentes.

### Não escopo

- `--replay` e `--exit-after-replay`: o jogo recusa `--replay` junto com `--save`, e o launcher sempre abre um mundo.
- Build com a feature `tracy` pelo launcher.
- Mudar o comportamento do `vox.exe` aberto sem o launcher.

## 3. Contratos e Arquitetura

### `crates/vox-launcher-core`

```rust
pub enum GameBuild { Standard, Debug }

pub struct LaunchSettings {
    pub build: GameBuild,
    pub flags: BTreeMap<String, FlagValue>,
}

pub enum FlagValue { Enabled(bool), Number(u64), Text(String) }

pub struct FlagDescriptor {
    pub flag: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub debug_only: bool,
    pub requires: Option<&'static str>,
    pub kind: FlagKind,
}

pub enum FlagKind {
    Toggle,
    Number { minimum: u64, maximum: u64, default: u64 },
    Directory,
}

pub fn flag_catalog() -> &'static [FlagDescriptor];

pub struct WorldLocation { slug: String, directory: PathBuf, custom: bool }
```

- `Profile` ganha `launch: LaunchSettings` e `saves_directory: Option<PathBuf>`, com `serde(default)` e omitidos quando iguais ao padrão. `format_version` continua `1`.
- `LaunchSettings::arguments()` percorre o catálogo na ordem e emite só flags disponíveis: `debug_only` exige a build `Debug`; `requires` exige a outra flag ligada; valor de tipo errado ou fora dos limites é ignorado. Chaves desconhecidas no arquivo são mantidas e nunca emitidas.
- `record_events` continua no perfil e passa a ser editado na aba `Inicialização`.

| Flag | Tipo | Só debug | Exige |
| --- | --- | --- | --- |
| `--validation` | liga/desliga | não | — |
| `--no-async-compute` | liga/desliga | não | — |
| `--full-teardown` | liga/desliga | não | — |
| `--no-debug-api` | liga/desliga | sim | — |
| `--debug-api-port` | número 1..65535, padrão 8690 | sim | — |
| `--journal` | liga/desliga | sim | — |
| `--journal-vram-mib` | número 0..4096, padrão 64 | sim | `--journal` |
| `--journal-dir` | pasta | sim | `--journal` |

- `LauncherPaths::game_executable(build)`. Montagem e abertura usam o executável da build do perfil: `GameContentVerifier { build }`. Executável ausente é `ToolMissing`.
- Um teste em `vox-engine` percorre o catálogo e falha se `CliOptions` não reconhece uma flag.

### Pasta dos mundos

- `WorldLocation` é criado a partir de `LauncherPaths` e `StoredProfile`, e `WorldStore` e `GameLaunchOptions` passam a recebê-lo.
- **Pasta escolhida pelo jogador**: só conta como mundo a subpasta com `world.json` ou o manifesto anterior de `vox-save`. Uma pasta comum nunca aparece na lista nem pode ser apagada pelo launcher. Na pasta padrão, o comportamento atual não muda.
- **Validação**: caminho absoluto, gravável e fora de qualquer pasta de mundo. Escolher a pasta padrão volta a `None`.
- **Mover**: `move_worlds(&WorldLocation, &Path)` recusa se algum mundo está aberto; usa `rename` e, se falhar (outro disco), copia tudo com o manifesto por último, confere os tamanhos e só então apaga a origem. Nome repetido recebe sufixo `-2`. Se um mundo falha, os já movidos voltam. O perfil só é salvo depois do sucesso. Devolve os nomes antigos e novos, para `last_worlds`.
- **Não mover**: os mundos ficam onde estão e a tela informa a pasta antiga.
- **Duplicar perfil** mantém build, flags e pasta escolhida; perfis com a mesma pasta compartilham mundos e a tela avisa.
- **Excluir perfil** envia à Lixeira só a pasta do perfil. Mundos em pasta escolhida permanecem, e a confirmação diz isso.

### Telas

- **Aba `Inicialização`** (depois de `Configurações`): `Build do jogo` (`Segmented`); flags com checkbox, campo numérico ou pasta, descrição curta abaixo; flags de debug desabilitadas na build padrão, com o motivo; `Gravar eventos do jogo`; no fim, o comando resultante em fonte monoespaçada. `Restaurar padrão` limpa build e flags.
- Avisos: executável ausente; `vox.exe` e `vox-debug.exe` iguais (mesmo tamanho), indicando `vox launcher --release` para a build otimizada.
- **Aba `Mundos`**: no topo, a pasta atual com `Alterar…` e, se escolhida, `Usar a pasta do perfil`. Com mundos na pasta atual, um diálogo oferece `Mover` ou `Deixar onde estão`. Mover roda fora da thread da interface e bloqueia `Jogar`.
- **Inspetor**: linha `Build`.
- Tudo bloqueado enquanto o jogo do perfil roda.

## 4. Fases

- **Fase 1 — Núcleo e comando (`LLO-01`..`LLO-04`)**
- **Fase 2 — Telas (`LLO-05`..`LLO-06`)**
- **Fase 3 — Integração (`LLO-07`)**

## 5. Critérios de Aceite

1. Testes verdes e zero avisos de compilação.
2. Um perfil antigo abre igual a antes, com o mesmo comando.
3. Perfil em `Debug` com `--validation` e `--journal` abre `vox-debug.exe` com essas flags.
4. Trocar a pasta movendo os mundos preserva todos os arquivos, inclusive entre discos.
5. Nenhuma pasta sem mundo é listada ou apagada.
