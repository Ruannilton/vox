use std::path::{Path, PathBuf};

use thiserror::Error;
use vox_framegraph::GeometryPipelineKind;

pub const DEFAULT_TRACY_SAVE_INTERVAL_SECS: u64 = 30;
pub const MIN_TRACY_SAVE_INTERVAL_SECS: u64 = 1;
pub const MAX_TRACY_SAVE_INTERVAL_SECS: u64 = 3600;
pub const DEFAULT_BENCH_WARMUP_FRAMES: u32 = 120;
pub const DEFAULT_BENCH_FRAMES: u32 = 600;

#[cfg(debug_assertions)]
const DEFAULT_DEBUG_API_PORT: u16 = 8690;

#[derive(Clone, Debug, PartialEq)]
pub struct CliOptions {
    pub record_enabled: bool,
    pub record_path: Option<PathBuf>,
    pub replay_path: Option<PathBuf>,
    pub exit_after_replay: bool,
    pub full_teardown: bool,
    pub disable_async_compute: bool,
    pub validate_surface_readback: bool,
    pub validation: bool,
    pub geometry_pipeline: GeometryPipelineKind,
    pub config_path: Option<PathBuf>,
    pub pack_path_override: Option<PathBuf>,
    pub conflicting_record_flags: bool,
    pub check_content: bool,
    pub save_path: Option<PathBuf>,
    pub measurements_path: Option<PathBuf>,
    pub time_of_day: Option<f32>,
    pub tracy: bool,
    pub tracy_headless: bool,
    pub tracy_save_interval_secs: Option<u64>,
    pub tracy_output_dir: Option<PathBuf>,
    pub tracy_output_path: Option<PathBuf>,
    pub bench_enabled: bool,
    pub bench_warmup_frames: u32,
    pub bench_frames: u32,
    pub fixed_dt: Option<f32>,
    pub bench_output_path: Option<PathBuf>,
    #[cfg(debug_assertions)]
    pub journal_enabled: bool,
    #[cfg(debug_assertions)]
    pub journal_directory: Option<PathBuf>,
    #[cfg(debug_assertions)]
    pub journal_vram_mib: Option<u64>,
    #[cfg(debug_assertions)]
    pub debug_api_enabled: bool,
    #[cfg(debug_assertions)]
    pub debug_api_port: u16,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            record_enabled: true,
            record_path: None,
            replay_path: None,
            exit_after_replay: false,
            full_teardown: false,
            disable_async_compute: false,
            validate_surface_readback: false,
            validation: false,
            geometry_pipeline: GeometryPipelineKind::default(),
            config_path: None,
            pack_path_override: None,
            conflicting_record_flags: false,
            check_content: false,
            save_path: None,
            measurements_path: None,
            time_of_day: None,
            tracy: false,
            tracy_headless: false,
            tracy_save_interval_secs: None,
            tracy_output_dir: None,
            tracy_output_path: None,
            bench_enabled: false,
            bench_warmup_frames: DEFAULT_BENCH_WARMUP_FRAMES,
            bench_frames: DEFAULT_BENCH_FRAMES,
            fixed_dt: None,
            bench_output_path: None,
            #[cfg(debug_assertions)]
            journal_enabled: false,
            #[cfg(debug_assertions)]
            journal_directory: None,
            #[cfg(debug_assertions)]
            journal_vram_mib: None,
            #[cfg(debug_assertions)]
            debug_api_enabled: true,
            #[cfg(debug_assertions)]
            debug_api_port: DEFAULT_DEBUG_API_PORT,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CliError {
    #[error("Flag {flag} exige um caminho")]
    MissingPathArgument { flag: &'static str },
    #[error(
        "Flags --save e --replay não podem ser usadas juntas: a repetição alteraria o mundo salvo"
    )]
    SaveWithReplay,
    #[cfg(debug_assertions)]
    #[error("Flag {flag} exige um numero inteiro nao negativo")]
    InvalidNumberArgument { flag: &'static str },
    #[cfg(debug_assertions)]
    #[error("Flag --debug-api-port exige uma porta entre 1 e 65535")]
    InvalidDebugApiPort,
    #[error("Flag --time-of-day exige um número entre 0.0 e 1.0")]
    InvalidTimeOfDay,
    #[error("Flag --tracy-save-interval exige um número inteiro entre 1 e 3600")]
    InvalidTracySaveInterval,
    #[error("Flag {flag} exige um número inteiro não negativo")]
    InvalidBenchNumber { flag: &'static str },
    #[error("Flag --geometry-pipeline exige mesh_shader ou compute")]
    InvalidGeometryPipeline,
    #[error("Flag --fixed-dt exige um número positivo finito em segundos")]
    InvalidFixedDt,
}

impl CliOptions {
    pub fn parse_env() -> Result<Self, CliError> {
        Self::parse_from_args(std::env::args().skip(1))
    }

    pub fn parse_from_args<I: IntoIterator<Item = String>>(args: I) -> Result<Self, CliError> {
        let arguments: Vec<String> = args.into_iter().collect();
        let mut options = CliOptions::default();
        let mut record_explicit = false;
        let mut index = 0usize;

        while index < arguments.len() {
            match arguments[index].as_str() {
                "--record" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .ok_or(CliError::MissingPathArgument { flag: "--record" })?;
                    options.record_path = Some(PathBuf::from(value));
                    record_explicit = true;
                }
                "--check-content" => {
                    options.check_content = true;
                }
                "--no-record" => {
                    options.record_enabled = false;
                }
                "--replay" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .ok_or(CliError::MissingPathArgument { flag: "--replay" })?;
                    options.replay_path = Some(PathBuf::from(value));
                }
                "--exit-after-replay" => {
                    options.exit_after_replay = true;
                }
                "--full-teardown" => {
                    options.full_teardown = true;
                }
                "--no-async-compute" | "--disable-async-compute" => {
                    options.disable_async_compute = true;
                }
                "--validation" => {
                    options.validation = true;
                }
                "--geometry-pipeline" => {
                    index += 1;
                    options.geometry_pipeline = arguments
                        .get(index)
                        .and_then(|value| geometry_pipeline_from_name(value))
                        .ok_or(CliError::InvalidGeometryPipeline)?;
                }
                "--validate-surface-readback" => {
                    options.validate_surface_readback = true;
                }
                "--config" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .ok_or(CliError::MissingPathArgument { flag: "--config" })?;
                    options.config_path = Some(PathBuf::from(value));
                }
                "--save" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .ok_or(CliError::MissingPathArgument { flag: "--save" })?;
                    options.save_path = Some(PathBuf::from(value));
                }
                "--measure-performance" => {
                    index += 1;
                    let value = arguments.get(index).ok_or(CliError::MissingPathArgument {
                        flag: "--measure-performance",
                    })?;
                    options.measurements_path = Some(PathBuf::from(value));
                }
                "--pack" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .ok_or(CliError::MissingPathArgument { flag: "--pack" })?;
                    options.pack_path_override = Some(PathBuf::from(value));
                }
                "--time-of-day" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .and_then(|value| value.parse::<f32>().ok())
                        .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
                        .ok_or(CliError::InvalidTimeOfDay)?;
                    options.time_of_day = Some(if value == 1.0 { 0.0 } else { value });
                }
                "--tracy" => {
                    options.tracy = true;
                }
                "--tracy-headless" => {
                    options.tracy_headless = true;
                    options.tracy = true;
                }
                "--tracy-save-interval" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .and_then(|value| value.parse::<u64>().ok())
                        .filter(|value| {
                            (MIN_TRACY_SAVE_INTERVAL_SECS..=MAX_TRACY_SAVE_INTERVAL_SECS)
                                .contains(value)
                        })
                        .ok_or(CliError::InvalidTracySaveInterval)?;
                    options.tracy_save_interval_secs = Some(value);
                    options.tracy_headless = true;
                    options.tracy = true;
                }
                "--tracy-dir" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .ok_or(CliError::MissingPathArgument {
                            flag: "--tracy-dir",
                        })?;
                    options.tracy_output_dir = Some(PathBuf::from(value));
                    options.tracy_headless = true;
                    options.tracy = true;
                }
                "--tracy-output" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .ok_or(CliError::MissingPathArgument {
                            flag: "--tracy-output",
                        })?;
                    options.tracy_output_path = Some(PathBuf::from(value));
                    options.tracy_headless = true;
                    options.tracy = true;
                }
                "--bench" => {
                    options.bench_enabled = true;
                }
                "--bench-warmup-frames" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .and_then(|value| value.parse::<u32>().ok())
                        .ok_or(CliError::InvalidBenchNumber {
                            flag: "--bench-warmup-frames",
                        })?;
                    options.bench_warmup_frames = value;
                    options.bench_enabled = true;
                }
                "--bench-frames" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .and_then(|value| value.parse::<u32>().ok())
                        .filter(|&count| count > 0)
                        .ok_or(CliError::InvalidBenchNumber {
                            flag: "--bench-frames",
                        })?;
                    options.bench_frames = value;
                    options.bench_enabled = true;
                }
                "--fixed-dt" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .and_then(|value| value.parse::<f32>().ok())
                        .filter(|value| value.is_finite() && *value > 0.0)
                        .ok_or(CliError::InvalidFixedDt)?;
                    options.fixed_dt = Some(value);
                }
                "--bench-out" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .ok_or(CliError::MissingPathArgument {
                            flag: "--bench-out",
                        })?;
                    options.bench_output_path = Some(PathBuf::from(value));
                    options.bench_enabled = true;
                }
                #[cfg(debug_assertions)]
                "--journal" => {
                    options.journal_enabled = true;
                }
                #[cfg(debug_assertions)]
                "--journal-dir" => {
                    index += 1;
                    let value = arguments.get(index).ok_or(CliError::MissingPathArgument {
                        flag: "--journal-dir",
                    })?;
                    options.journal_directory = Some(PathBuf::from(value));
                    options.journal_enabled = true;
                }
                #[cfg(debug_assertions)]
                "--journal-vram-mib" => {
                    index += 1;
                    let value = arguments
                        .get(index)
                        .and_then(|value| value.parse::<u64>().ok())
                        .ok_or(CliError::InvalidNumberArgument {
                            flag: "--journal-vram-mib",
                        })?;
                    options.journal_vram_mib = Some(value);
                    options.journal_enabled = true;
                }
                #[cfg(debug_assertions)]
                "--debug-api-port" => {
                    index += 1;
                    options.debug_api_port = arguments
                        .get(index)
                        .and_then(|value| value.parse().ok())
                        .filter(|&port| port != 0)
                        .ok_or(CliError::InvalidDebugApiPort)?;
                }
                #[cfg(debug_assertions)]
                "--no-debug-api" => {
                    options.debug_api_enabled = false;
                }
                _ => {}
            }
            index += 1;
        }

        if options.save_path.is_some() && options.replay_path.is_some() {
            return Err(CliError::SaveWithReplay);
        }

        if record_explicit {
            if !options.record_enabled {
                options.conflicting_record_flags = true;
            }
            options.record_enabled = true;
        }

        Ok(options)
    }

    pub fn effective_tracy_save_interval_secs(&self) -> u64 {
        self.tracy_save_interval_secs
            .unwrap_or(DEFAULT_TRACY_SAVE_INTERVAL_SECS)
    }

    pub fn performance_measurements_path(&self) -> Option<&Path> {
        #[cfg(debug_assertions)]
        if self.journal_enabled {
            return None;
        }
        let alters_frame_time = self.replay_path.is_some()
            || self.validation
            || self.validate_surface_readback
            || self.geometry_pipeline != GeometryPipelineKind::default()
            || self.disable_async_compute;
        self.measurements_path
            .as_deref()
            .filter(|_| !alters_frame_time)
    }
}

fn geometry_pipeline_from_name(name: &str) -> Option<GeometryPipelineKind> {
    match name {
        "mesh_shader" => Some(GeometryPipelineKind::MeshShader),
        "compute" => Some(GeometryPipelineKind::ComputeExpansion),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use vox_launcher_core::{FlagKind, flag_catalog};

    use super::*;

    #[test]
    fn cli_parses_all_flags_and_record_conflict_rule() {
        let args = vec![
            "--no-record",
            "--record",
            "out.jsonl",
            "--replay",
            "in.jsonl",
            "--exit-after-replay",
            "--full-teardown",
            "--no-async-compute",
            "--validation",
            "--config",
            "custom.ini",
            "--pack",
            "custom.vpack",
        ]
        .into_iter()
        .map(String::from);

        let parsed = CliOptions::parse_from_args(args).expect("parse deve suceder");
        assert!(parsed.record_enabled);
        assert!(parsed.conflicting_record_flags);
        assert_eq!(parsed.record_path, Some(PathBuf::from("out.jsonl")));
        assert_eq!(parsed.replay_path, Some(PathBuf::from("in.jsonl")));
        assert!(parsed.exit_after_replay);
        assert!(parsed.full_teardown);
        assert!(parsed.disable_async_compute);
        assert!(parsed.validation);
        assert_eq!(parsed.config_path, Some(PathBuf::from("custom.ini")));
        assert_eq!(
            parsed.pack_path_override,
            Some(PathBuf::from("custom.vpack"))
        );
    }

    #[test]
    fn geometry_pipeline_flag_selects_the_pipeline() {
        let parse = |arguments: &[&str]| {
            CliOptions::parse_from_args(arguments.iter().map(|argument| argument.to_string()))
        };
        assert_eq!(
            parse(&[]).expect("sem flags").geometry_pipeline,
            GeometryPipelineKind::MeshShader
        );
        for (name, expected) in [
            ("mesh_shader", GeometryPipelineKind::MeshShader),
            ("compute", GeometryPipelineKind::ComputeExpansion),
        ] {
            let options = parse(&["--geometry-pipeline", name]).expect("valor conhecido");
            assert_eq!(options.geometry_pipeline, expected);
        }
        assert_eq!(
            parse(&["--geometry-pipeline", "outro"]),
            Err(CliError::InvalidGeometryPipeline)
        );
    }

    #[test]
    fn launcher_flags_are_known_by_the_game() {
        for descriptor in flag_catalog() {
            if descriptor.debug_only && !cfg!(debug_assertions) {
                continue;
            }
            let value = match descriptor.kind {
                FlagKind::Toggle => None,
                FlagKind::Number {
                    minimum,
                    maximum,
                    default,
                } => Some(if default == maximum { minimum } else { maximum }.to_string()),
                FlagKind::Directory => Some("pasta".to_owned()),
            };
            let arguments = std::iter::once(descriptor.flag.to_owned()).chain(value);
            let parsed = CliOptions::parse_from_args(arguments).expect(descriptor.flag);
            assert_ne!(parsed, CliOptions::default(), "{}", descriptor.flag);
        }
    }

    #[test]
    fn tracy_flag_is_parsed() {
        let parsed = CliOptions::parse_from_args(vec!["--tracy".to_owned()])
            .expect("parse deve suceder");
        assert!(parsed.tracy);
        assert!(!parsed.tracy_headless);
        assert!(!CliOptions::default().tracy);
    }

    #[test]
    fn tracy_headless_flags_are_parsed_and_validated() {
        let headless = CliOptions::parse_from_args(vec!["--tracy-headless".to_owned()])
            .expect("parse deve suceder");
        assert!(headless.tracy);
        assert!(headless.tracy_headless);
        assert_eq!(headless.effective_tracy_save_interval_secs(), 30);

        let full = CliOptions::parse_from_args(
            [
                "--tracy-save-interval",
                "10",
                "--tracy-dir",
                "capturas",
                "--tracy-output",
                "saida.tracy",
            ]
            .map(String::from),
        )
        .expect("parse deve suceder");
        assert!(full.tracy);
        assert!(full.tracy_headless);
        assert_eq!(full.effective_tracy_save_interval_secs(), 10);
        assert_eq!(full.tracy_output_dir, Some(PathBuf::from("capturas")));
        assert_eq!(full.tracy_output_path, Some(PathBuf::from("saida.tracy")));

        for args in [
            &["--tracy-save-interval"][..],
            &["--tracy-save-interval", "0"],
            &["--tracy-save-interval", "3601"],
            &["--tracy-save-interval", "abc"],
        ] {
            assert_eq!(
                CliOptions::parse_from_args(args.iter().map(|argument| (*argument).to_owned())),
                Err(CliError::InvalidTracySaveInterval)
            );
        }
        assert_eq!(
            CliOptions::parse_from_args(vec!["--tracy-dir".to_owned()]),
            Err(CliError::MissingPathArgument {
                flag: "--tracy-dir",
            })
        );
        assert_eq!(
            CliOptions::parse_from_args(vec!["--tracy-output".to_owned()]),
            Err(CliError::MissingPathArgument {
                flag: "--tracy-output",
            })
        );
    }

    #[test]
    fn time_of_day_flag_is_parsed_and_validated() {
        let parsed = CliOptions::parse_from_args(["--time-of-day", "0.25"].map(String::from))
            .expect("parse deve suceder");
        assert_eq!(parsed.time_of_day, Some(0.25));
        let wrapped = CliOptions::parse_from_args(["--time-of-day", "1.0"].map(String::from))
            .expect("parse deve suceder");
        assert_eq!(wrapped.time_of_day, Some(0.0));
        assert_eq!(CliOptions::default().time_of_day, None);
        for args in [
            &["--time-of-day"][..],
            &["--time-of-day", "-0.1"],
            &["--time-of-day", "1.2"],
            &["--time-of-day", "abc"],
        ] {
            assert_eq!(
                CliOptions::parse_from_args(args.iter().map(|argument| (*argument).to_owned())),
                Err(CliError::InvalidTimeOfDay)
            );
        }
    }

    #[test]
    fn check_content_flag_is_parsed() {
        let parsed = CliOptions::parse_from_args(vec!["--check-content".to_owned()])
            .expect("parse deve suceder");
        assert!(parsed.check_content);
        assert!(!CliOptions::default().check_content);
    }

    #[test]
    fn cli_keeps_validation_off_by_default() {
        let parsed = CliOptions::parse_from_args(Vec::<String>::new()).expect("parse vazio");
        assert!(!parsed.validation);
        assert!(!parsed.validate_surface_readback);
    }

    #[test]
    fn cli_rejects_missing_path_arguments() {
        let err = CliOptions::parse_from_args(vec!["--config".to_owned()])
            .expect_err("esperado erro de argumento faltando");
        assert_eq!(err, CliError::MissingPathArgument { flag: "--config" });
    }

    #[test]
    fn cli_measures_performance_only_in_normal_play() {
        let measure = |extra: &[&str]| {
            let arguments = ["--measure-performance", "medicoes.json"]
                .iter()
                .chain(extra)
                .map(|argument| argument.to_string());
            CliOptions::parse_from_args(arguments)
                .expect("parse deve suceder")
                .performance_measurements_path()
                .map(Path::to_path_buf)
        };
        assert_eq!(measure(&[]), Some(PathBuf::from("medicoes.json")));
        assert_eq!(measure(&["--validation"]), None);
        assert_eq!(measure(&["--no-async-compute"]), None);
        assert_eq!(measure(&["--replay", "entrada.jsonl"]), None);
        #[cfg(debug_assertions)]
        assert_eq!(measure(&["--journal"]), None);
        assert_eq!(CliOptions::default().performance_measurements_path(), None);
    }

    #[test]
    fn save_load_flag_is_parsed() {
        let parsed =
            CliOptions::parse_from_args(["--save", "saves/ilha"].map(String::from)).unwrap();
        assert_eq!(parsed.save_path, Some(PathBuf::from("saves/ilha")));
        assert_eq!(CliOptions::default().save_path, None);
        assert_eq!(
            CliOptions::parse_from_args(["--save".to_owned()]),
            Err(CliError::MissingPathArgument { flag: "--save" })
        );
    }

    #[test]
    fn save_load_rejects_replay_together_with_save() {
        for arguments in [
            ["--save", "mundo", "--replay", "entrada.jsonl"],
            ["--replay", "entrada.jsonl", "--save", "mundo"],
        ] {
            assert_eq!(
                CliOptions::parse_from_args(arguments.map(String::from)),
                Err(CliError::SaveWithReplay)
            );
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn journal_flags_enable_the_journal() {
        let plain = CliOptions::parse_from_args(vec!["--journal".to_owned()]).expect("parse");
        assert!(plain.journal_enabled);
        assert_eq!(plain.journal_directory, None);
        assert_eq!(plain.journal_vram_mib, None);

        let directory =
            CliOptions::parse_from_args(["--journal-dir", "saida"].into_iter().map(String::from))
                .expect("parse");
        assert!(directory.journal_enabled);
        assert_eq!(directory.journal_directory, Some(PathBuf::from("saida")));

        let budget =
            CliOptions::parse_from_args(["--journal-vram-mib", "0"].into_iter().map(String::from))
                .expect("parse");
        assert!(budget.journal_enabled);
        assert_eq!(budget.journal_vram_mib, Some(0));
        assert!(!CliOptions::default().journal_enabled);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn journal_flags_reject_bad_values() {
        let missing = CliOptions::parse_from_args(vec!["--journal-dir".to_owned()])
            .expect_err("esperado erro");
        assert_eq!(
            missing,
            CliError::MissingPathArgument {
                flag: "--journal-dir"
            }
        );
        let invalid = CliOptions::parse_from_args(
            ["--journal-vram-mib", "muito"]
                .into_iter()
                .map(String::from),
        )
        .expect_err("esperado erro");
        assert_eq!(
            invalid,
            CliError::InvalidNumberArgument {
                flag: "--journal-vram-mib"
            }
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    fn debug_api_flags_are_parsed_and_validated() {
        let parse = |args: &[&str]| {
            CliOptions::parse_from_args(args.iter().map(|argument| (*argument).to_owned()))
        };
        let default = parse(&[]).expect("parse vazio");
        assert!(default.debug_api_enabled);
        assert_eq!(default.debug_api_port, 8690);
        let custom = parse(&["--debug-api-port", "9000"]).expect("porta válida");
        assert_eq!(custom.debug_api_port, 9000);
        assert!(!parse(&["--no-debug-api"]).expect("flag").debug_api_enabled);
        for args in [
            &["--debug-api-port"][..],
            &["--debug-api-port", "0"],
            &["--debug-api-port", "70000"],
            &["--debug-api-port", "abc"],
        ] {
            assert_eq!(parse(args), Err(CliError::InvalidDebugApiPort));
        }
    }

    #[test]
    fn bench_flags_are_parsed_and_validated() {
        let parsed = CliOptions::parse_from_args(
            [
                "--bench",
                "--bench-warmup-frames",
                "60",
                "--bench-frames",
                "300",
                "--fixed-dt",
                "0.0166667",
                "--bench-out",
                "out/bench_summary.json",
            ]
            .map(String::from),
        )
        .expect("flags bench validas");
        assert!(parsed.bench_enabled);
        assert_eq!(parsed.bench_warmup_frames, 60);
        assert_eq!(parsed.bench_frames, 300);
        assert!(parsed.fixed_dt.is_some());
        assert_eq!(
            parsed.bench_output_path,
            Some(PathBuf::from("out/bench_summary.json"))
        );
        assert_eq!(
            CliOptions::parse_from_args(["--bench-frames", "0"].map(String::from)),
            Err(CliError::InvalidBenchNumber {
                flag: "--bench-frames",
            })
        );
        assert_eq!(
            CliOptions::parse_from_args(["--fixed-dt", "-1.0"].map(String::from)),
            Err(CliError::InvalidFixedDt)
        );
    }
}
