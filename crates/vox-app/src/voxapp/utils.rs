use std::path::PathBuf;

use vox_engine::cli::CliOptions;
use vox_engine::config::Config;

pub(crate) fn effective_pack_path(config: &Config, cli: &CliOptions) -> PathBuf {
    cli.pack_path_override
        .clone()
        .unwrap_or_else(|| resolve_pack_path(&config.pack_path))
}

pub(crate) fn resolve_shader_path(shader_name: &str) -> PathBuf {
    let candidate = PathBuf::from(shader_name);
    if candidate.exists() {
        return candidate;
    }
    let bin_candidate = PathBuf::from("bin").join(shader_name);
    if bin_candidate.exists() {
        return bin_candidate;
    }
    candidate
}

fn resolve_pack_path(pack_path: &str) -> PathBuf {
    let candidate = PathBuf::from(pack_path);
    if candidate.exists() {
        return candidate;
    }
    let bin_candidate = PathBuf::from("bin").join(pack_path);
    if bin_candidate.exists() {
        return bin_candidate;
    }
    candidate
}
