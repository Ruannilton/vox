use std::io;
use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum SaveError {
    #[error(
        "não foi possível acessar '{}': {source}. Verifique as permissões e o espaço em disco.",
        path.display()
    )]
    Io { path: PathBuf, source: io::Error },
    #[error("manifesto do mundo inválido em '{}': {source}.", path.display())]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("manifesto do mundo inválido em '{}': {reason}.", path.display())]
    InvalidManifest { path: PathBuf, reason: String },
    #[error("já existe um mundo em '{}'. Escolha outra pasta.", path.display())]
    WorldExists { path: PathBuf },
    #[error("o mundo em '{}' já está aberto. Feche o jogo que o está usando.", path.display())]
    WorldInUse { path: PathBuf },
    #[error("o mundo usa um formato mais novo ({version}). Atualize o Vox para abri-lo.")]
    UnsupportedManifestVersion { version: u64 },
    #[error("uma região usa um formato mais novo ({version}). Atualize o Vox para abrir o mundo.")]
    UnsupportedRegionVersion { version: u32 },
    #[error("região corrompida: {reason}.")]
    CorruptRegion { reason: String },
    #[error(
        "o mundo usa o bloco de índice {index}, que não existe na paleta. O arquivo está corrompido."
    )]
    BlockOutsidePalette { index: u32 },
    #[error("a região '{}' não confere com o manifesto.", path.display())]
    RegionChecksumMismatch { path: PathBuf },
    #[error("dados de região inválidos para gravação: {reason}.")]
    InvalidRegionData { reason: String },
}
