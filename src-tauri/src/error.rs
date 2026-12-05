use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

/// Error único de la aplicación. Se serializa como `{ kind, message }` para que
/// el frontend reciba siempre un objeto con un mensaje legible.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Error de base de datos: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("Error de E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("Error HTTP: {0}")]
    Http(#[from] reqwest::Error),
    #[error("JSON inválido: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Error de Tauri: {0}")]
    Tauri(#[from] tauri::Error),
    #[error("Git: {0}")]
    Git(String),
    #[error("IA: {0}")]
    Ai(String),
    #[error("{0}")]
    Validation(String),
    #[error("No encontrado: {0}")]
    NotFound(String),
    #[error("Operación cancelada")]
    Cancelled,
    #[error("Tarea interna interrumpida: {0}")]
    Task(String),
}

impl AppError {
    fn kind(&self) -> &'static str {
        match self {
            AppError::Db(_) => "db",
            AppError::Io(_) => "io",
            AppError::Http(_) => "http",
            AppError::Json(_) => "json",
            AppError::Tauri(_) => "tauri",
            AppError::Git(_) => "git",
            AppError::Ai(_) => "ai",
            AppError::Validation(_) => "validation",
            AppError::NotFound(_) => "notFound",
            AppError::Cancelled => "cancelled",
            AppError::Task(_) => "task",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("AppError", 2)?;
        s.serialize_field("kind", self.kind())?;
        s.serialize_field("message", &self.to_string())?;
        s.end()
    }
}

pub type AppResult<T> = Result<T, AppError>;
