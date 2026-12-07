use thiserror::Error;

/// Erros da biblioteca.
#[derive(Debug, Error)]
pub enum Error {
    #[error("não consegui ler o arquivo {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("arquivo de dispositivos inválido: {0}")]
    Json(#[from] serde_json::Error),
    #[error("dispositivo '{0}' não encontrado")]
    UnknownDevice(String),
    #[error("dispositivo '{0}' está desconectado")]
    Offline(String),
    #[error("DP {dp} de '{device}' não é liga/desliga (valor atual: {value})")]
    NotBoolean {
        device: String,
        dp: String,
        value: String,
    },
    #[error("ainda não recebi o status de '{0}'")]
    NoStatus(String),
    #[error("{0}")]
    Cloud(String),
    #[error("rotina inválida: {0}")]
    Routine(String),
    #[error(transparent)]
    Tuya(#[from] rustuya::tokio::TuyaError),
}

pub type Result<T> = std::result::Result<T, Error>;
