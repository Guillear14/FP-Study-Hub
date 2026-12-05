use rusqlite::{params, Connection, OptionalExtension};
use tauri::State;

use super::{require, Db};
use crate::db::insert_card;
use crate::error::{AppError, AppResult};
use crate::models::{
    CardDraft, ExamAttemptSummary, ExamConfig, ExamMistake, ExamResult, ExamSubmission, Question, QuestionInput,
};

const Q_SELECT: &str = "SELECT q.id, q.module_id, m.name, q.kind, q.prompt, q.code, q.language, q.options,
    q.correct_index, q.explanation FROM questions q JOIN modules m ON m.id = q.module_id";

fn map_question(r: &rusqlite::Row) -> rusqlite::Result<Question> {
    let options: String = r.get(7)?;
    Ok(Question {
        id: r.get(0)?,
        module_id: r.get(1)?,
        module_name: r.get(2)?,
        kind: r.get(3)?,
        prompt: r.get(4)?,
        code: r.get(5)?,
        language: r.get(6)?,
        options: serde_json::from_str(&options).unwrap_or_default(),
        correct_index: r.get(8)?,
        explanation: r.get(9)?,
    })
}

pub fn insert_question(conn: &Connection, q: &QuestionInput) -> AppResult<i64> {
    let prompt = require(&q.prompt, "enunciado", 4000)?;
    if q.kind != "mcq" && q.kind != "code" {
        return Err(AppError::Validation("El tipo debe ser «mcq» o «code»".into()));
    }
    let options: Vec<String> = q.options.iter().map(|o| o.trim().to_string()).filter(|o| !o.is_empty()).collect();
    if !(2..=6).contains(&options.len()) {
        return Err(AppError::Validation("Una pregunta necesita entre 2 y 6 opciones".into()));
    }
    if q.correct_index < 0 || q.correct_index as usize >= options.len() {
        return Err(AppError::Validation("La opción correcta no existe".into()));
    }
    conn.execute(
        "INSERT INTO questions (module_id, kind, prompt, code, language, options, correct_index, explanation)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            q.module_id,
            q.kind,
            prompt,
            q.code.as_deref().map(str::trim).filter(|c| !c.is_empty()),
            q.language,
            serde_json::to_string(&options)?,
            q.correct_index,
            q.explanation.trim()
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

#[tauri::command]
pub async fn list_questions(db: State<'_, Db>, module_id: Option<i64>) -> AppResult<Vec<Question>> {
    db.run(move |conn| {
        let mut stmt = conn.prepare(&format!("{Q_SELECT} WHERE (?1 IS NULL OR q.module_id = ?1) ORDER BY q.id DESC"))?;
        let rows = stmt.query_map([module_id], map_question)?;
        Ok(rows.collect::<Result<_, _>>()?)
    })
    .await
}

#[tauri::command]
pub async fn create_question(db: State<'_, Db>, input: QuestionInput) -> AppResult<Question> {
    db.run(move |conn| {
        let id = insert_question(conn, &input)?;
        Ok(conn.query_row(&format!("{Q_SELECT} WHERE q.id = ?1"), [id], map_question)?)
    })
    .await
}

#[tauri::command]
pub async fn delete_question(db: State<'_, Db>, id: i64) -> AppResult<()> {
    db.run(move |conn| {
        let n = conn.execute("DELETE FROM questions WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(AppError::NotFound(format!("pregunta {id}")));
        }
        Ok(())
    })
    .await
}

/// Selección aleatoria de preguntas para un intento.
#[tauri::command]
pub async fn start_exam(db: State<'_, Db>, config: ExamConfig) -> AppResult<Vec<Question>> {
    db.run(move |conn| pick_questions(conn, &config)).await
}

fn pick_questions(conn: &Connection, config: &ExamConfig) -> AppResult<Vec<Question>> {
    let count = config.count.clamp(1, 100);
    let mut stmt =
        conn.prepare(&format!("{Q_SELECT} WHERE (?1 IS NULL OR q.module_id = ?1) ORDER BY RANDOM() LIMIT ?2"))?;
    let rows: Vec<Question> = stmt.query_map(params![config.module_id, count], map_question)?.collect::<Result<_, _>>()?;
    if rows.is_empty() {
        return Err(AppError::Validation("No hay preguntas para ese módulo todavía".into()));
    }
    Ok(rows)
}

pub fn grade(conn: &mut Connection, sub: &ExamSubmission) -> AppResult<ExamResult> {
    if sub.answers.is_empty() {
        return Err(AppError::Validation("El examen no tiene respuestas".into()));
    }
    let tx = conn.transaction()?;
    let mut graded = Vec::new();
    for a in &sub.answers {
        let correct: Option<i64> = tx
            .query_row("SELECT correct_index FROM questions WHERE id = ?1", [a.question_id], |r| r.get(0))
            .optional()?;
        if let Some(c) = correct {
            graded.push((a.question_id, a.selected_index, a.selected_index == Some(c)));
        }
    }
    let total = graded.len() as i64;
    if total == 0 {
        return Err(AppError::Validation("Las preguntas del examen ya no existen".into()));
    }
    let correct = graded.iter().filter(|g| g.2).count() as i64;
    let score = ((correct as f64 / total as f64) * 1000.0).round() / 100.0;
    let duration = sub.duration_secs.max(0);
    tx.execute(
        "INSERT INTO exam_attempts (module_id, total, correct, score, duration_secs, time_limit_secs)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![sub.module_id, total, correct, score, duration, sub.time_limit_secs],
    )?;
    let attempt_id = tx.last_insert_rowid();
    for (qid, sel, ok) in &graded {
        tx.execute(
            "INSERT INTO exam_answers (attempt_id, question_id, selected_index, is_correct) VALUES (?1, ?2, ?3, ?4)",
            params![attempt_id, qid, sel, ok],
        )?;
    }
    tx.execute(
        "INSERT INTO study_sessions (module_id, kind, minutes) VALUES (?1, 'exam', ?2)",
        params![sub.module_id, (duration / 60).max(1)],
    )?;
    tx.commit()?;
    load_result(conn, attempt_id)
}

pub fn load_result(conn: &Connection, attempt_id: i64) -> AppResult<ExamResult> {
    let mut result = conn
        .query_row(
            "SELECT a.id, m.name, a.total, a.correct, a.score, a.duration_secs, a.created_at
             FROM exam_attempts a LEFT JOIN modules m ON m.id = a.module_id WHERE a.id = ?1",
            [attempt_id],
            |r| {
                Ok(ExamResult {
                    attempt_id: r.get(0)?,
                    module_name: r.get(1)?,
                    total: r.get(2)?,
                    correct: r.get(3)?,
                    score: r.get(4)?,
                    duration_secs: r.get(5)?,
                    created_at: r.get(6)?,
                    mistakes: vec![],
                })
            },
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("intento {attempt_id}")))?;

    let mut stmt = conn.prepare(&format!(
        "{}, ea.selected_index FROM exam_answers ea JOIN questions q ON q.id = ea.question_id
         JOIN modules m ON m.id = q.module_id WHERE ea.attempt_id = ?1 AND ea.is_correct = 0 ORDER BY ea.id",
        Q_SELECT.split(" FROM ").next().unwrap_or_default()
    ))?;
    result.mistakes = stmt
        .query_map([attempt_id], |r| Ok(ExamMistake { question: map_question(r)?, selected_index: r.get(10)? }))?
        .collect::<Result<_, _>>()?;
    Ok(result)
}

#[tauri::command]
pub async fn submit_exam(db: State<'_, Db>, submission: ExamSubmission) -> AppResult<ExamResult> {
    db.run(move |conn| grade(conn, &submission)).await
}

#[tauri::command]
pub async fn get_attempt(db: State<'_, Db>, id: i64) -> AppResult<ExamResult> {
    db.run(move |conn| load_result(conn, id)).await
}

pub fn query_attempts(conn: &Connection, limit: i64) -> AppResult<Vec<ExamAttemptSummary>> {
    let mut stmt = conn.prepare(
        "SELECT a.id, m.name, a.total, a.correct, a.score, a.duration_secs, a.created_at
         FROM exam_attempts a LEFT JOIN modules m ON m.id = a.module_id ORDER BY a.id DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map([limit], |r| {
        Ok(ExamAttemptSummary {
            id: r.get(0)?,
            module_name: r.get(1)?,
            total: r.get(2)?,
            correct: r.get(3)?,
            score: r.get(4)?,
            duration_secs: r.get(5)?,
            created_at: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[tauri::command]
pub async fn list_attempts(db: State<'_, Db>, limit: Option<i64>) -> AppResult<Vec<ExamAttemptSummary>> {
    let limit = limit.unwrap_or(50).clamp(1, 500);
    db.run(move |conn| query_attempts(conn, limit)).await
}

/// Convierte los fallos de un intento en flashcards para repasarlos.
#[tauri::command]
pub async fn cards_from_attempt(db: State<'_, Db>, id: i64) -> AppResult<i64> {
    db.run(move |conn| mistakes_to_cards(conn, id)).await
}

fn mistakes_to_cards(conn: &Connection, id: i64) -> AppResult<i64> {
    let result = load_result(conn, id)?;
    let mut inserted = 0;
    for m in &result.mistakes {
        let q = &m.question;
        let lang = q.language.clone().unwrap_or_else(|| "markdown".into());
        let mut front = q.prompt.clone();
        if let Some(code) = &q.code {
            front.push_str(&format!("\n\n```{lang}\n{code}\n```"));
        }
        let right = q.options.get(q.correct_index as usize).cloned().unwrap_or_default();
        let card = CardDraft {
            front,
            back: format!("**Respuesta correcta:** {right}\n\n{}", q.explanation),
            language: if super::flashcards::LANGUAGES.contains(&lang.as_str()) { lang } else { "markdown".into() },
            card_type: "exam_mistake".into(),
        };
        if insert_card(conn, q.module_id, None, &card, "exam")? {
            inserted += 1;
        }
    }
    Ok(inserted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::models::ExamAnswerInput;

    #[test]
    fn grading_scores_over_ten_and_records_mistakes() {
        let mut conn = db::open_in_memory().unwrap();
        crate::seed::seed_if_empty(&mut conn).unwrap();
        let qs: Vec<(i64, i64)> = conn
            .prepare("SELECT id, correct_index FROM questions ORDER BY id LIMIT 4")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let answers = qs
            .iter()
            .enumerate()
            .map(|(i, (id, c))| ExamAnswerInput {
                question_id: *id,
                selected_index: match i {
                    0 => None,                  // sin responder
                    1 => Some((c + 1) % 2),     // incorrecta
                    _ => Some(*c),              // correctas
                },
            })
            .collect();
        let res = grade(&mut conn, &ExamSubmission { module_id: None, answers, duration_secs: 95, time_limit_secs: None }).unwrap();
        assert_eq!(res.total, 4);
        assert_eq!(res.correct, 2);
        assert!((res.score - 5.0).abs() < 1e-9);
        assert_eq!(res.mistakes.len(), 2);
        assert_eq!(res.mistakes[0].selected_index, None);
        assert_eq!(query_attempts(&conn, 10).unwrap().len(), 1);
    }
}
