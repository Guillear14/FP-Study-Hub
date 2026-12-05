//! Comandos `#[tauri::command]` expuestos al frontend vía `invoke()`.

pub mod dashboard;
pub mod exams;
pub mod flashcards;
pub mod import;
pub mod modules;
pub mod notes;
pub mod settings;

use std::sync::Mutex;

use rusqlite::Connection;

use crate::error::AppError;

/// Estado gestionado: conexión única a SQLite.
pub type Db = Mutex<Connection>;

/// Traduce violaciones de UNIQUE a un mensaje comprensible.
pub(crate) fn unique_violation(e: rusqlite::Error, msg: &str) -> AppError {
    match &e {
        rusqlite::Error::SqliteFailure(err, _) if err.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE => {
            AppError::Validation(msg.to_string())
        }
        _ => AppError::Db(e),
    }
}

pub(crate) fn require(value: &str, field: &str, max: usize) -> Result<String, AppError> {
    let v = value.trim();
    if v.is_empty() {
        return Err(AppError::Validation(format!("El campo «{field}» es obligatorio")));
    }
    if v.chars().count() > max {
        return Err(AppError::Validation(format!("El campo «{field}» supera {max} caracteres")));
    }
    Ok(v.to_string())
}
