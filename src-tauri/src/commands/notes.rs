use rusqlite::{params, Connection, OptionalExtension};
use tauri::State;

use super::{require, unique_violation, Db};
use crate::db::{insert_card, now, sha256};
use crate::error::{AppError, AppResult};
use crate::importer::code_parser::{self, ItemKind, Lang};
use crate::importer::markdown;
use crate::models::{CheatsheetItem, Note, NoteInput, NoteSummary};

const MAX_SUMMARY: usize = 320;
const MAX_CODE_LINES: usize = 14;

fn get_note_row(conn: &Connection, id: i64) -> AppResult<Note> {
    conn.query_row(
        "SELECT id, module_id, title, topic, kind, language, content, source_path, created_at, updated_at
         FROM notes WHERE id = ?1",
        [id],
        |r| {
            Ok(Note {
                id: r.get(0)?,
                module_id: r.get(1)?,
                title: r.get(2)?,
                topic: r.get(3)?,
                kind: r.get(4)?,
                language: r.get(5)?,
                content: r.get(6)?,
                source_path: r.get(7)?,
                created_at: r.get(8)?,
                updated_at: r.get(9)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| AppError::NotFound(format!("apunte {id}")))
}

struct ValidNote {
    title: String,
    topic: String,
    kind: &'static str,
    language: String,
    content: String,
}

fn validate(input: &NoteInput) -> AppResult<ValidNote> {
    let kind = match input.kind.as_deref().unwrap_or("markdown") {
        "markdown" => "markdown",
        "code" => "code",
        other => return Err(AppError::Validation(format!("Tipo de apunte inválido: {other}"))),
    };
    if input.content.trim().is_empty() {
        return Err(AppError::Validation("El contenido no puede estar vacío".into()));
    }
    Ok(ValidNote {
        title: require(&input.title, "título", 200)?,
        topic: input.topic.as_deref().map(str::trim).filter(|t| !t.is_empty()).unwrap_or("General").to_string(),
        kind,
        language: input.language.clone().filter(|l| !l.trim().is_empty()).unwrap_or_else(|| "markdown".into()),
        content: input.content.replace("\r\n", "\n"),
    })
}

#[tauri::command]
pub async fn list_notes(db: State<'_, Db>, module_id: Option<i64>, search: Option<String>) -> AppResult<Vec<NoteSummary>> {
    let pattern = search.filter(|s| !s.trim().is_empty()).map(|s| format!("%{}%", s.trim()));
    db.run(move |conn| query_notes(conn, module_id, pattern)).await
}

fn query_notes(conn: &Connection, module_id: Option<i64>, pattern: Option<String>) -> AppResult<Vec<NoteSummary>> {
    let mut stmt = conn.prepare(
        "SELECT id, module_id, title, topic, kind, language, source_path, updated_at FROM notes
         WHERE (?1 IS NULL OR module_id = ?1)
           AND (?2 IS NULL OR title LIKE ?2 OR content LIKE ?2)
         ORDER BY topic COLLATE NOCASE, kind DESC, title COLLATE NOCASE",
    )?;
    let rows = stmt.query_map(params![module_id, pattern], |r| {
        Ok(NoteSummary {
            id: r.get(0)?,
            module_id: r.get(1)?,
            title: r.get(2)?,
            topic: r.get(3)?,
            kind: r.get(4)?,
            language: r.get(5)?,
            source_path: r.get(6)?,
            updated_at: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[tauri::command]
pub async fn get_note(db: State<'_, Db>, id: i64) -> AppResult<Note> {
    db.run(move |conn| get_note_row(conn, id)).await
}

#[tauri::command]
pub async fn create_note(db: State<'_, Db>, input: NoteInput) -> AppResult<Note> {
    let v = validate(&input)?;
    db.run(move |conn| {
        conn.execute(
            "INSERT INTO notes (module_id, title, topic, kind, language, content, content_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![input.module_id, v.title, v.topic, v.kind, v.language, v.content, sha256(&[&v.content])],
        )
        .map_err(|e| unique_violation(e, "Ya existe un apunte con exactamente el mismo contenido en este módulo"))?;
        get_note_row(conn, conn.last_insert_rowid())
    })
    .await
}

#[tauri::command]
pub async fn update_note(db: State<'_, Db>, id: i64, input: NoteInput) -> AppResult<Note> {
    let v = validate(&input)?;
    db.run(move |conn| {
        // Si el apunte viene de una importación, se marca como editado para que una
        // reimportación posterior no pise los cambios hechos en la app.
        let n = conn
            .execute(
                "UPDATE notes SET module_id = ?1, title = ?2, topic = ?3, kind = ?4, language = ?5, content = ?6,
                    content_hash = ?7, updated_at = ?8,
                    edited_locally = CASE WHEN source_key IS NOT NULL AND content_hash <> ?7 THEN 1 ELSE edited_locally END
                 WHERE id = ?9",
                params![input.module_id, v.title, v.topic, v.kind, v.language, v.content, sha256(&[&v.content]), now(), id],
            )
            .map_err(|e| unique_violation(e, "Ya existe otro apunte con exactamente el mismo contenido en este módulo"))?;
        if n == 0 {
            return Err(AppError::NotFound(format!("apunte {id}")));
        }
        get_note_row(conn, id)
    })
    .await
}

#[tauri::command]
pub async fn delete_note(db: State<'_, Db>, id: i64) -> AppResult<()> {
    db.run(move |conn| {
        let n = conn.execute("DELETE FROM notes WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(AppError::NotFound(format!("apunte {id}")));
        }
        Ok(())
    })
    .await
}

/// Ejecuta los extractores sobre un apunte existente y guarda las tarjetas nuevas.
#[tauri::command]
pub async fn generate_cards_from_note(db: State<'_, Db>, id: i64) -> AppResult<i64> {
    db.run(move |conn| cards_for_note(conn, id)).await
}

fn cards_for_note(conn: &Connection, id: i64) -> AppResult<i64> {
    let note = get_note_row(conn, id)?;
    let cards = if note.kind == "markdown" {
        markdown::extract_cards(&note.content)
    } else {
        lang_of(&note.language).map(|l| code_parser::extract_cards(l, &note.content)).unwrap_or_default()
    };
    let mut inserted = 0;
    for c in &cards {
        if insert_card(conn, note.module_id, Some(note.id), c, "import")? {
            inserted += 1;
        }
    }
    Ok(inserted)
}

fn lang_of(id: &str) -> Option<Lang> {
    match id {
        "java" => Some(Lang::Java),
        "kotlin" => Some(Lang::Kotlin),
        "csharp" => Some(Lang::CSharp),
        "sql" => Some(Lang::Sql),
        _ => None,
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>().trim_end())
    }
}

fn truncate_lines(s: &str, max: usize) -> String {
    let lines: Vec<&str> = s.lines().collect();
    if lines.len() <= max {
        s.to_string()
    } else {
        format!("{}\n…", lines[..max].join("\n"))
    }
}

/// Construye las tarjetas del modo cheatsheet a partir de un apunte.
pub fn cheatsheet_for(note_id: i64, title: &str, kind: &str, language: &str, content: &str) -> Vec<CheatsheetItem> {
    if kind == "markdown" {
        return markdown::sections(content)
            .into_iter()
            .map(|s| CheatsheetItem {
                note_id,
                note_title: title.to_string(),
                heading: s.heading,
                summary: truncate_chars(&s.paragraph, MAX_SUMMARY),
                bullets: s.bullets.into_iter().take(5).collect(),
                code_lang: s.code.as_ref().map(|(l, _)| l.clone()),
                code: s.code.map(|(_, c)| truncate_lines(&c, MAX_CODE_LINES)),
            })
            .collect();
    }
    let Some(lang) = lang_of(language) else { return vec![] };
    code_parser::parse(lang, content)
        .into_iter()
        .take(12)
        .map(|item| {
            let (heading, code) = match &item.kind {
                ItemKind::Sql(k) => (format!("{k} {}", item.name), item.body.clone().unwrap_or(item.signature.clone())),
                ItemKind::Class(k) => (format!("{k} {}", item.name), item.signature.clone()),
                ItemKind::Method => (format!("{}()", item.name), item.signature.clone()),
            };
            let mut bullets: Vec<String> = item.params.iter().map(|(n, d)| format!("`{n}`: {d}")).collect();
            if let Some(r) = &item.returns {
                bullets.push(format!("Devuelve: {r}"));
            }
            CheatsheetItem {
                note_id,
                note_title: title.to_string(),
                heading,
                summary: truncate_chars(&item.description, MAX_SUMMARY),
                bullets,
                code: Some(truncate_lines(&code, MAX_CODE_LINES)),
                code_lang: Some(lang.id().to_string()),
            }
        })
        .collect()
}

#[tauri::command]
pub async fn get_cheatsheet(db: State<'_, Db>, module_id: i64) -> AppResult<Vec<CheatsheetItem>> {
    // Solo se lee la BD con el mutex tomado; el análisis (costoso) se hace después.
    let notes = db.run(move |conn| load_module_notes(conn, module_id)).await?;
    tauri::async_runtime::spawn_blocking(move || {
        notes
            .iter()
            .flat_map(|(id, title, kind, lang, content)| cheatsheet_for(*id, title, kind, lang, content))
            .collect()
    })
    .await
    .map_err(|e| AppError::Task(e.to_string()))
}

type NoteRow = (i64, String, String, String, String);

fn load_module_notes(conn: &Connection, module_id: i64) -> AppResult<Vec<NoteRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, kind, language, content FROM notes WHERE module_id = ?1
         ORDER BY topic COLLATE NOCASE, kind DESC, title COLLATE NOCASE",
    )?;
    let notes = stmt
        .query_map([module_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(notes)
}
