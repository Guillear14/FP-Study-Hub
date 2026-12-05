use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use tauri::State;

use super::{require, unique_violation, Db};
use chrono::NaiveDate;

use crate::db::{now, sha256, today, today_date};
use crate::error::{AppError, AppResult};
use crate::models::{Flashcard, FlashcardFilter, FlashcardInput};
use crate::srs::{due_date_from, preview, schedule, Rating, SrsState};

const SELECT: &str = "SELECT f.id, f.module_id, m.name, f.note_id, f.front, f.back, f.language, f.card_type,
    f.source, f.ease, f.interval_days, f.repetitions, f.lapses, f.due_date, f.last_reviewed, f.stale
    FROM flashcards f JOIN modules m ON m.id = f.module_id";

pub const LANGUAGES: &[&str] = &["markdown", "java", "kotlin", "csharp", "sql"];

fn map_card(r: &rusqlite::Row) -> rusqlite::Result<Flashcard> {
    let state = SrsState { ease: r.get(9)?, interval_days: r.get(10)?, repetitions: r.get(11)?, lapses: r.get(12)? };
    Ok(Flashcard {
        id: r.get(0)?,
        module_id: r.get(1)?,
        module_name: r.get(2)?,
        note_id: r.get(3)?,
        front: r.get(4)?,
        back: r.get(5)?,
        language: r.get(6)?,
        card_type: r.get(7)?,
        source: r.get(8)?,
        ease: state.ease,
        interval_days: state.interval_days,
        repetitions: state.repetitions,
        lapses: state.lapses,
        due_date: r.get(13)?,
        last_reviewed: r.get(14)?,
        stale: r.get(15)?,
        next_intervals: preview(state),
    })
}

pub fn get_card(conn: &Connection, id: i64) -> AppResult<Flashcard> {
    conn.query_row(&format!("{SELECT} WHERE f.id = ?1"), [id], map_card)
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("flashcard {id}")))
}

pub fn query_cards(conn: &Connection, filter: &FlashcardFilter) -> AppResult<Vec<Flashcard>> {
    let mut clauses: Vec<&str> = Vec::new();
    let mut args: Vec<Value> = Vec::new();
    if let Some(m) = filter.module_id {
        clauses.push("f.module_id = ?");
        args.push(Value::Integer(m));
    }
    if let Some(l) = filter.language.as_ref().filter(|l| !l.is_empty()) {
        clauses.push("f.language = ?");
        args.push(Value::Text(l.clone()));
    }
    if filter.due_only.unwrap_or(false) {
        clauses.push("f.due_date <= ?");
        args.push(Value::Text(today()));
    }
    if let Some(s) = filter.search.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        clauses.push("(f.front LIKE ? OR f.back LIKE ?)");
        args.push(Value::Text(format!("%{s}%")));
        args.push(Value::Text(format!("%{s}%")));
    }
    let where_sql = if clauses.is_empty() { String::new() } else { format!(" WHERE {}", clauses.join(" AND ")) };
    let order = if filter.due_only.unwrap_or(false) {
        // Primero las más atrasadas; dentro del mismo día, orden aleatorio.
        " ORDER BY f.due_date, RANDOM()"
    } else {
        " ORDER BY f.created_at DESC, f.id DESC"
    };
    let limit = filter.limit.unwrap_or(500).clamp(1, 5000);
    let sql = format!("{SELECT}{where_sql}{order} LIMIT {limit}");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(args), map_card)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn validate(input: &FlashcardInput) -> AppResult<(String, String, String, String)> {
    let front = require(&input.front, "anverso", 20_000)?;
    let back = require(&input.back, "reverso", 20_000)?;
    let language = input.language.clone().unwrap_or_else(|| "markdown".into());
    if !LANGUAGES.contains(&language.as_str()) {
        return Err(AppError::Validation(format!("Lenguaje no soportado: {language}")));
    }
    let card_type = input.card_type.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "manual".into());
    Ok((front, back, language, card_type))
}

#[tauri::command]
pub async fn list_flashcards(db: State<'_, Db>, filter: Option<FlashcardFilter>) -> AppResult<Vec<Flashcard>> {
    let filter = filter.unwrap_or_default();
    db.run(move |conn| query_cards(conn, &filter)).await
}

#[tauri::command]
pub async fn get_review_queue(
    db: State<'_, Db>,
    module_id: Option<i64>,
    language: Option<String>,
    limit: Option<i64>,
) -> AppResult<Vec<Flashcard>> {
    let filter = FlashcardFilter { module_id, language, due_only: Some(true), search: None, limit: Some(limit.unwrap_or(50)) };
    db.run(move |conn| query_cards(conn, &filter)).await
}

#[tauri::command]
pub async fn create_flashcard(db: State<'_, Db>, input: FlashcardInput) -> AppResult<Flashcard> {
    let (front, back, language, card_type) = validate(&input)?;
    db.run(move |conn| {
        conn.execute(
            "INSERT INTO flashcards (module_id, front, back, language, card_type, source, content_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, 'manual', ?6)",
            params![input.module_id, front, back, language, card_type, sha256(&[&front, &back])],
        )
        .map_err(|e| unique_violation(e, "Ya existe una flashcard idéntica en este módulo"))?;
        get_card(conn, conn.last_insert_rowid())
    })
    .await
}

#[tauri::command]
pub async fn update_flashcard(db: State<'_, Db>, id: i64, input: FlashcardInput) -> AppResult<Flashcard> {
    let (front, back, language, card_type) = validate(&input)?;
    db.run(move |conn| {
        // Editar la tarjeta a mano la da por revisada: deja de estar «obsoleta».
        let n = conn
            .execute(
                "UPDATE flashcards SET module_id = ?1, front = ?2, back = ?3, language = ?4, card_type = ?5,
                    content_hash = ?6, stale = 0 WHERE id = ?7",
                params![input.module_id, front, back, language, card_type, sha256(&[&front, &back]), id],
            )
            .map_err(|e| unique_violation(e, "Ya existe otra flashcard idéntica en este módulo"))?;
        if n == 0 {
            return Err(AppError::NotFound(format!("flashcard {id}")));
        }
        get_card(conn, id)
    })
    .await
}

#[tauri::command]
pub async fn delete_flashcard(db: State<'_, Db>, id: i64) -> AppResult<()> {
    db.run(move |conn| {
        let n = conn.execute("DELETE FROM flashcards WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(AppError::NotFound(format!("flashcard {id}")));
        }
        Ok(())
    })
    .await
}

/// Aplica la autoevaluación (1 Difícil, 2 Bien, 3 Fácil) y reprograma la tarjeta.
pub fn apply_review(conn: &mut Connection, id: i64, rating: i64) -> AppResult<Flashcard> {
    apply_review_on(conn, id, rating, today_date())
}

/// Igual que [`apply_review`] pero con la fecha de «hoy» inyectada (tests deterministas).
pub fn apply_review_on(conn: &mut Connection, id: i64, rating: i64, today: NaiveDate) -> AppResult<Flashcard> {
    let rating = Rating::try_from(rating)?;
    let card = get_card(conn, id)?;
    let next = schedule(
        SrsState {
            ease: card.ease,
            interval_days: card.interval_days,
            repetitions: card.repetitions,
            lapses: card.lapses,
        },
        rating,
    );
    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE flashcards SET ease = ?1, interval_days = ?2, repetitions = ?3, lapses = ?4,
            due_date = ?5, last_reviewed = ?6 WHERE id = ?7",
        params![
            next.ease,
            next.interval_days,
            next.repetitions,
            next.lapses,
            due_date_from(today, next.interval_days),
            now(),
            id
        ],
    )?;
    tx.execute(
        "INSERT INTO reviews (flashcard_id, rating, interval_days) VALUES (?1, ?2, ?3)",
        params![id, rating as i64, next.interval_days],
    )?;
    tx.commit()?;
    get_card(conn, id)
}

#[tauri::command]
pub async fn review_flashcard(db: State<'_, Db>, id: i64, rating: i64) -> AppResult<Flashcard> {
    db.run(move |conn| apply_review(conn, id, rating)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn review_updates_schedule_and_history() {
        let mut conn = db::open_in_memory().unwrap();
        crate::seed::seed_if_empty(&mut conn).unwrap();
        let due = query_cards(&conn, &FlashcardFilter { due_only: Some(true), ..Default::default() }).unwrap();
        assert!(!due.is_empty());
        let id = due[0].id;
        assert_eq!(due[0].next_intervals, [1, 1, 4], "previsión para una tarjeta nueva");

        let day0 = d("2026-12-30");
        let updated = apply_review_on(&mut conn, id, 3, day0).unwrap();
        assert_eq!(updated.interval_days, 4);
        assert_eq!(updated.due_date, "2027-01-03", "cruza el cambio de año");
        assert_eq!(updated.next_intervals, preview(SrsState { ease: 2.65, interval_days: 4, repetitions: 1, lapses: 0 }));

        // Siguiente repaso en la fecha programada: Bien → 3 días.
        let again = apply_review_on(&mut conn, id, 2, d("2027-01-03")).unwrap();
        assert_eq!(again.interval_days, 3);
        assert_eq!(again.due_date, "2027-01-06");

        let reviews: i64 = conn.query_row("SELECT COUNT(*) FROM reviews WHERE flashcard_id = ?1", [id], |r| r.get(0)).unwrap();
        assert_eq!(reviews, 2);
        assert!(apply_review(&mut conn, id, 7).is_err(), "puntuación fuera de rango");
        assert!(apply_review(&mut conn, 999_999, 2).is_err(), "tarjeta inexistente");

        let java = query_cards(&conn, &FlashcardFilter { language: Some("java".into()), ..Default::default() }).unwrap();
        assert!(java.iter().all(|c| c.language == "java") && !java.is_empty());
    }
}
