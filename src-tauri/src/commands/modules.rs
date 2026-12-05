use rusqlite::{params, Connection, OptionalExtension};
use tauri::State;

use super::{require, unique_violation, Db};
use crate::db::today;
use crate::error::{AppError, AppResult};
use crate::models::{Module, ModuleInput};
use crate::srs::MASTERY_INTERVAL;

fn module_select() -> String {
    format!(
        "SELECT m.id, m.name, m.description, m.color,
            (SELECT COUNT(*) FROM notes n WHERE n.module_id = m.id),
            (SELECT COUNT(*) FROM flashcards f WHERE f.module_id = m.id),
            (SELECT COUNT(*) FROM flashcards f WHERE f.module_id = m.id AND f.due_date <= ?1),
            (SELECT COUNT(*) FROM questions q WHERE q.module_id = m.id),
            (SELECT COALESCE(AVG(MIN(f.interval_days, {m})) * 100.0 / {m}, 0) FROM flashcards f WHERE f.module_id = m.id)
         FROM modules m",
        m = MASTERY_INTERVAL
    )
}

fn map_module(r: &rusqlite::Row) -> rusqlite::Result<Module> {
    Ok(Module {
        id: r.get(0)?,
        name: r.get(1)?,
        description: r.get(2)?,
        color: r.get(3)?,
        note_count: r.get(4)?,
        card_count: r.get(5)?,
        due_count: r.get(6)?,
        question_count: r.get(7)?,
        mastery: (r.get::<_, f64>(8)? * 10.0).round() / 10.0,
    })
}

pub fn query_modules(conn: &Connection) -> AppResult<Vec<Module>> {
    let sql = format!("{} ORDER BY m.name COLLATE NOCASE", module_select());
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([today()], map_module)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn get_module(conn: &Connection, id: i64) -> AppResult<Module> {
    let sql = format!("{} WHERE m.id = ?2", module_select());
    conn.query_row(&sql, params![today(), id], map_module)
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("módulo {id}")))
}

fn color_or_default(c: Option<String>) -> String {
    match c {
        Some(c) if c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit()) => c,
        _ => "#6366f1".into(),
    }
}

#[tauri::command]
pub async fn list_modules(db: State<'_, Db>) -> AppResult<Vec<Module>> {
    db.run(|conn| query_modules(conn)).await
}

#[tauri::command]
pub async fn create_module(db: State<'_, Db>, input: ModuleInput) -> AppResult<Module> {
    let name = require(&input.name, "nombre", 80)?;
    db.run(move |conn| {
        conn.execute(
            "INSERT INTO modules (name, description, color) VALUES (?1, ?2, ?3)",
            params![name, input.description.unwrap_or_default().trim(), color_or_default(input.color)],
        )
        .map_err(|e| unique_violation(e, "Ya existe un módulo con ese nombre"))?;
        get_module(conn, conn.last_insert_rowid())
    })
    .await
}

#[tauri::command]
pub async fn update_module(db: State<'_, Db>, id: i64, input: ModuleInput) -> AppResult<Module> {
    let name = require(&input.name, "nombre", 80)?;
    db.run(move |conn| {
        let n = conn
            .execute(
                "UPDATE modules SET name = ?1, description = ?2, color = ?3 WHERE id = ?4",
                params![name, input.description.unwrap_or_default().trim(), color_or_default(input.color), id],
            )
            .map_err(|e| unique_violation(e, "Ya existe un módulo con ese nombre"))?;
        if n == 0 {
            return Err(AppError::NotFound(format!("módulo {id}")));
        }
        get_module(conn, id)
    })
    .await
}

#[tauri::command]
pub async fn delete_module(db: State<'_, Db>, id: i64) -> AppResult<()> {
    db.run(move |conn| {
        let n = conn.execute("DELETE FROM modules WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(AppError::NotFound(format!("módulo {id}")));
        }
        Ok(())
    })
    .await
}
