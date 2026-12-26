use std::io;
use std::path::PathBuf;

use thiserror::Error;
use vox_save::SaveError;

#[derive(Debug, Error)]
pub enum LauncherError {
    #[error(
        "não foi possível acessar '{}': {source}. Verifique as permissões e se o arquivo não está em uso.",
        path.display()
    )]
    Io { path: PathBuf, source: io::Error },
    #[error("JSON inválido em '{}': {source}. Corrija ou apague o arquivo.", path.display())]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("mod inválido em '{}': {reason}. Exporte o mod novamente.", path.display())]
    InvalidMod { path: PathBuf, reason: String },
    #[error(
        "formato de perfil desconhecido ({version}). Atualize o launcher para abrir este perfil."
    )]
    UnknownFormatVersion { version: String },
    #[error(
        "o mod '{id}' aparece mais de uma vez no perfil. Deixe apenas uma entrada no profile.json."
    )]
    DuplicateMod { id: String },
    #[error("perfil '{slug}' não encontrado. Atualize a lista de perfis.")]
    ProfileNotFound { slug: String },
    #[error("o nome do perfil não pode ficar vazio. Digite um nome.")]
    InvalidProfileName,
    #[error("o nome do mundo não pode ficar vazio. Digite um nome.")]
    InvalidWorldName,
    #[error("a pasta '{}' não pode guardar os mundos: {reason}.", path.display())]
    InvalidSavesDirectory { path: PathBuf, reason: String },
    #[error(
        "a pasta dos mundos '{}' não foi encontrada. Reconecte o disco ou escolha outra pasta.",
        path.display()
    )]
    SavesDirectoryMissing { path: PathBuf },
    #[error(
        "a mudança falhou e parte dos mundos ficou em '{}': {reason}",
        path.display()
    )]
    MoveIncomplete { path: PathBuf, reason: String },
    #[error("mundo '{folder}' não encontrado. Atualize a lista de mundos.")]
    WorldNotFound { folder: String },
    #[error("o mundo '{name}' está aberto. Feche o jogo antes de continuar.")]
    WorldInUse { name: String },
    #[error(
        "não foi possível enviar '{}' à Lixeira: {reason}. Nada foi apagado em definitivo.",
        path.display()
    )]
    Trash { path: PathBuf, reason: String },
    #[error(transparent)]
    Save(#[from] SaveError),
    #[error("o mod 'core' é obrigatório e não pode ser desativado.")]
    CoreRequired,
    #[error("programa não encontrado: '{}'. Compile o projeto com `vox launcher`.", path.display())]
    ToolMissing { path: PathBuf },
    #[error("a montagem do pacote falhou: {message}")]
    PackFailed { message: String },
    #[error("a conferência do conteúdo falhou: {message}")]
    VerificationFailed { message: String },
}
