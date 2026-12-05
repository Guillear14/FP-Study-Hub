use std::collections::HashMap;

use rusqlite::params;
use tauri::State;

use super::Db;
use crate::error::{AppError, AppResult};
use crate::importer::ai;
use crate::models::AiStatus;

/// Claves que el frontend puede guardar. La API key nunca se persiste.
const ALLOWED_KEYS: &[&str] = &["ai_endpoint", "ai_model", "pomodoro_work", "pomodoro_break", "import_extensions"];

#[tauri::command]
pub async fn get_settings(db: State<'_, Db>) -> AppResult<HashMap<String, String>> {
    db.run(|conn| {
        let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    })
    .await
}

#[tauri::command]
pub async fn set_setting(db: State<'_, Db>, key: String, value: String) -> AppResult<()> {
    if !ALLOWED_KEYS.contains(&key.as_str()) {
        return Err(AppError::Validation(format!("Ajuste desconocido: {key}")));
    }
    if value.chars().count() > 2_000 {
        return Err(AppError::Validation("Valor de ajuste demasiado largo".into()));
    }
    db.run(move |conn| {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value.trim()],
        )?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn check_ai(endpoint: Option<String>, api_key: Option<String>) -> AppResult<AiStatus> {
    let endpoint = endpoint.unwrap_or_else(|| ai::DEFAULT_ENDPOINT.to_string());
    Ok(ai::status(&endpoint, api_key.as_deref()).await)
}
