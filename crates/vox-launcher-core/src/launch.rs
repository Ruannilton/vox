use std::collections::BTreeMap;
use std::ffi::OsString;

use serde::{Deserialize, Serialize};

const DEFAULT_DEBUG_API_PORT: u64 = 8690;
const DEFAULT_JOURNAL_VRAM_MIB: u64 = 64;
const MAXIMUM_JOURNAL_VRAM_MIB: u64 = 4096;
const JOURNAL_FLAG: &str = "--journal";
const TRACY_FLAG: &str = "--tracy";
const TRACY_HEADLESS_FLAG: &str = "--tracy-headless";
const TRACY_SAVE_INTERVAL_FLAG: &str = "--tracy-save-interval";
const TRACY_DIR_FLAG: &str = "--tracy-dir";
const DEFAULT_TRACY_SAVE_INTERVAL_SECS: u64 = 30;
const MINIMUM_TRACY_SAVE_INTERVAL_SECS: u64 = 1;
const MAXIMUM_TRACY_SAVE_INTERVAL_SECS: u64 = 3600;

const FLAG_CATALOG: &[FlagDescriptor] = &[
    FlagDescriptor {
        flag: "--validation",
        label: "Validação do Vulkan",
        description: "Aponta erros de uso da placa de vídeo no log. Deixa o jogo mais lento.",
        debug_only: false,
        requires: None,
        kind: FlagKind::Toggle,
    },
    FlagDescriptor {
        flag: "--no-async-compute",
        label: "Desligar computação assíncrona",
        description: "Usa uma única fila da placa de vídeo. Ajuda a isolar falhas de sincronização.",
        debug_only: false,
        requires: None,
        kind: FlagKind::Toggle,
    },
    FlagDescriptor {
        flag: "--full-teardown",
        label: "Liberar tudo ao fechar",
        description: "Libera toda a memória antes de sair. O fechamento fica mais demorado.",
        debug_only: false,
        requires: None,
        kind: FlagKind::Toggle,
    },
    FlagDescriptor {
        flag: "--no-debug-api",
        label: "Desligar a API de debug",
        description: "O jogo não abre o servidor local de consulta.",
        debug_only: true,
        requires: None,
        kind: FlagKind::Toggle,
    },
    FlagDescriptor {
        flag: "--debug-api-port",
        label: "Porta da API de debug",
        description: "Porta local do servidor de consulta.",
        debug_only: true,
        requires: None,
        kind: FlagKind::Number {
            minimum: 1,
            maximum: u16::MAX as u64,
            default: DEFAULT_DEBUG_API_PORT,
        },
    },
    FlagDescriptor {
        flag: JOURNAL_FLAG,
        label: "Gravar journal de estado",
        description: "Registra o que mudou no jogo, quando e por qual causa.",
        debug_only: true,
        requires: None,
        kind: FlagKind::Toggle,
    },
    FlagDescriptor {
        flag: "--journal-vram-mib",
        label: "Memória de vídeo do journal (MiB)",
        description: "0 desliga a gravação da memória de vídeo.",
        debug_only: true,
        requires: Some(JOURNAL_FLAG),
        kind: FlagKind::Number {
            minimum: 0,
            maximum: MAXIMUM_JOURNAL_VRAM_MIB,
            default: DEFAULT_JOURNAL_VRAM_MIB,
        },
    },
    FlagDescriptor {
        flag: "--journal-dir",
        label: "Pasta do journal",
        description: "Onde as gravações do journal são salvas.",
        debug_only: true,
        requires: Some(JOURNAL_FLAG),
        kind: FlagKind::Directory,
    },
    FlagDescriptor {
        flag: TRACY_FLAG,
        label: "Inicializar com o Tracy",
        description: "Ativa a instrumentação do Tracy no jogo e abre o profiler gráfico, exceto no modo sem janela.",
        debug_only: true,
        requires: None,
        kind: FlagKind::Toggle,
    },
    FlagDescriptor {
        flag: TRACY_HEADLESS_FLAG,
        label: "Capturar Tracy sem janela",
        description: "Inicia o tracy-capture sem janela conectado automaticamente, salvando periodicamente e ao fechar.",
        debug_only: true,
        requires: Some(TRACY_FLAG),
        kind: FlagKind::Toggle,
    },
    FlagDescriptor {
        flag: TRACY_SAVE_INTERVAL_FLAG,
        label: "Intervalo de salvamento do Tracy (s)",
        description: "Intervalo em segundos entre salvamentos periódicos do .tracy (cada save sobrepõe o anterior).",
        debug_only: true,
        requires: Some(TRACY_HEADLESS_FLAG),
        kind: FlagKind::Number {
            minimum: MINIMUM_TRACY_SAVE_INTERVAL_SECS,
            maximum: MAXIMUM_TRACY_SAVE_INTERVAL_SECS,
            default: DEFAULT_TRACY_SAVE_INTERVAL_SECS,
        },
    },
    FlagDescriptor {
        flag: TRACY_DIR_FLAG,
        label: "Pasta da captura do Tracy",
        description: "Onde o arquivo .tracy da captura sem janela é salvo.",
        debug_only: true,
        requires: Some(TRACY_HEADLESS_FLAG),
        kind: FlagKind::Directory,
    },
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameBuild {
    #[default]
    Standard,
    Debug,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchSettings {
    pub build: GameBuild,
    pub flags: BTreeMap<String, FlagValue>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FlagValue {
    Enabled(bool),
    Number(u64),
    Text(String),
    Unsupported(serde_json::Value),
}

#[derive(Debug, PartialEq, Eq)]
pub struct FlagDescriptor {
    pub flag: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub debug_only: bool,
    pub requires: Option<&'static str>,
    pub kind: FlagKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlagKind {
    Toggle,
    Number {
        minimum: u64,
        maximum: u64,
        default: u64,
    },
    Directory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlagAvailability {
    Available,
    NeedsDebugBuild,
    NeedsFlag(&'static FlagDescriptor),
}

impl LaunchSettings {
    pub fn arguments(&self) -> Vec<OsString> {
        let mut arguments = Vec::new();
        for descriptor in FLAG_CATALOG {
            if self.availability(descriptor) != FlagAvailability::Available {
                continue;
            }
            let value = match self.value(descriptor) {
                Some(FlagValue::Enabled(true)) => None,
                Some(FlagValue::Number(number)) => Some(OsString::from(number.to_string())),
                Some(FlagValue::Text(text)) => Some(OsString::from(text)),
                _ => continue,
            };
            arguments.push(OsString::from(descriptor.flag));
            arguments.extend(value);
        }
        arguments
    }

    pub fn value(&self, descriptor: &FlagDescriptor) -> Option<&FlagValue> {
        self.flags
            .get(descriptor.flag)
            .filter(|value| match (descriptor.kind, value) {
                (FlagKind::Toggle, FlagValue::Enabled(_)) => true,
                (
                    FlagKind::Number {
                        minimum, maximum, ..
                    },
                    FlagValue::Number(number),
                ) => (minimum..=maximum).contains(number),
                (FlagKind::Directory, FlagValue::Text(text)) => !text.is_empty(),
                _ => false,
            })
    }

    pub fn availability(&self, descriptor: &FlagDescriptor) -> FlagAvailability {
        if descriptor.debug_only && self.build != GameBuild::Debug {
            return FlagAvailability::NeedsDebugBuild;
        }
        let missing = descriptor
            .requires
            .and_then(|required| FLAG_CATALOG.iter().find(|other| other.flag == required))
            .filter(|required| self.value(required) != Some(&FlagValue::Enabled(true)));
        match missing {
            Some(required) => FlagAvailability::NeedsFlag(required),
            None => FlagAvailability::Available,
        }
    }

    pub(crate) fn tracy_enabled(&self) -> bool {
        FLAG_CATALOG
            .iter()
            .find(|descriptor| descriptor.flag == TRACY_FLAG)
            .is_some_and(|descriptor| {
                self.availability(descriptor) == FlagAvailability::Available
                    && self.value(descriptor) == Some(&FlagValue::Enabled(true))
            })
    }

    pub(crate) fn tracy_headless_enabled(&self) -> bool {
        FLAG_CATALOG
            .iter()
            .find(|descriptor| descriptor.flag == TRACY_HEADLESS_FLAG)
            .is_some_and(|descriptor| {
                self.availability(descriptor) == FlagAvailability::Available
                    && self.value(descriptor) == Some(&FlagValue::Enabled(true))
            })
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

pub fn flag_catalog() -> &'static [FlagDescriptor] {
    FLAG_CATALOG
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(build: GameBuild, flags: &[(&str, FlagValue)]) -> LaunchSettings {
        LaunchSettings {
            build,
            flags: flags
                .iter()
                .map(|(flag, value)| (flag.to_string(), value.clone()))
                .collect(),
        }
    }

    fn every_flag() -> Vec<(&'static str, FlagValue)> {
        vec![
            ("--journal-dir", FlagValue::Text("saida".to_string())),
            ("--journal-vram-mib", FlagValue::Number(0)),
            ("--journal", FlagValue::Enabled(true)),
            ("--debug-api-port", FlagValue::Number(9000)),
            ("--no-debug-api", FlagValue::Enabled(true)),
            ("--full-teardown", FlagValue::Enabled(true)),
            ("--no-async-compute", FlagValue::Enabled(true)),
            ("--validation", FlagValue::Enabled(true)),
            ("--tracy", FlagValue::Enabled(true)),
            ("--tracy-headless", FlagValue::Enabled(true)),
            ("--tracy-save-interval", FlagValue::Number(15)),
            ("--tracy-dir", FlagValue::Text("capturas".to_string())),
            ("--desconhecida", FlagValue::Enabled(true)),
        ]
    }

    #[test]
    fn launcher_launch_arguments_follow_the_catalog_order() {
        let arguments = settings(GameBuild::Debug, &every_flag()).arguments();
        assert_eq!(
            arguments,
            [
                "--validation",
                "--no-async-compute",
                "--full-teardown",
                "--no-debug-api",
                "--debug-api-port",
                "9000",
                "--journal",
                "--journal-vram-mib",
                "0",
                "--journal-dir",
                "saida",
                "--tracy",
                "--tracy-headless",
                "--tracy-save-interval",
                "15",
                "--tracy-dir",
                "capturas",
            ]
        );
    }

    #[test]
    fn launcher_launch_skips_unavailable_and_invalid_flags() {
        let standard = settings(GameBuild::Standard, &every_flag()).arguments();
        assert_eq!(
            standard,
            ["--validation", "--no-async-compute", "--full-teardown"]
        );
        let invalid = settings(
            GameBuild::Debug,
            &[
                ("--validation", FlagValue::Enabled(false)),
                ("--full-teardown", FlagValue::Number(1)),
                ("--debug-api-port", FlagValue::Number(70_000)),
                ("--journal-vram-mib", FlagValue::Number(8)),
                ("--journal-dir", FlagValue::Text("saida".to_string())),
            ],
        );
        assert!(invalid.arguments().is_empty());
    }

    #[test]
    fn launcher_launch_tracy_requires_debug_build() {
        let debug_with_tracy = settings(GameBuild::Debug, &[("--tracy", FlagValue::Enabled(true))]);
        assert!(debug_with_tracy.tracy_enabled());
        let standard_with_tracy =
            settings(GameBuild::Standard, &[("--tracy", FlagValue::Enabled(true))]);
        assert!(!standard_with_tracy.tracy_enabled());
        let debug_without_tracy = settings(GameBuild::Debug, &[]);
        assert!(!debug_without_tracy.tracy_enabled());
    }

    #[test]
    fn launcher_launch_tracy_headless_requires_debug_and_tracy() {
        let headless_only = settings(
            GameBuild::Debug,
            &[("--tracy-headless", FlagValue::Enabled(true))],
        );
        assert!(!headless_only.tracy_headless_enabled());
        let standard = settings(
            GameBuild::Standard,
            &[
                ("--tracy", FlagValue::Enabled(true)),
                ("--tracy-headless", FlagValue::Enabled(true)),
            ],
        );
        assert!(!standard.tracy_headless_enabled());
        let enabled = settings(
            GameBuild::Debug,
            &[
                ("--tracy", FlagValue::Enabled(true)),
                ("--tracy-headless", FlagValue::Enabled(true)),
            ],
        );
        assert!(enabled.tracy_headless_enabled());
    }

    #[test]
    fn launcher_launch_settings_keep_unknown_keys() {
        let text = r#"{"build":"debug","flags":{"--futura":-3,"--validation":true,"--x":"y"}}"#;
        let parsed: LaunchSettings = serde_json::from_str(text).expect("ler");
        assert_eq!(parsed.build, GameBuild::Debug);
        assert_eq!(parsed.arguments(), ["--validation"]);
        let written = serde_json::to_value(&parsed).expect("gravar");
        assert_eq!(
            written,
            serde_json::from_str::<serde_json::Value>(text).expect("ler")
        );
    }
}
