use chrono::NaiveDate;
use rusqlite::{params, Connection};
use tauri::State;

use super::modules::query_modules;
use super::Db;
use crate::db::{today, today_date};
use crate::error::{AppError, AppResult};
use crate::models::{Dashboard, UpcomingDay};
use crate::srs::due_date_in;

/// Días consecutivos con actividad terminando hoy (o ayer, si hoy aún no se ha estudiado).
pub fn streak(dates_desc: &[NaiveDate], today: NaiveDate) -> i64 {
    let mut expected = match dates_desc.first() {
        Some(d) if *d == today => today,
        Some(d) if *d == today.pred_opt().unwrap_or(today) => *d,
        _ => return 0,
    };
    let mut count = 0;
    for d in dates_desc {
        if *d == expected {
            count += 1;
            expected = expected.pred_opt().unwrap_or(expected);
        } else if *d < expected {
            break;
        }
    }
    count
}

pub fn build_dashboard(conn: &Connection) -> AppResult<Dashboard> {
    let today_s = today();
    let dates: Vec<NaiveDate> = conn
        .prepare(
            "SELECT DISTINCT d FROM (
                SELECT date(reviewed_at) AS d FROM reviews
                UNION SELECT date(created_at) FROM study_sessions
                UNION SELECT date(created_at) FROM exam_attempts
             ) WHERE d IS NOT NULL ORDER BY d DESC LIMIT 400",
        )?
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|r| r.ok())
        .filter_map(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok())
        .collect();
    let today_date = today_date();

    let one = |sql: &str, p: &[&dyn rusqlite::ToSql]| -> AppResult<i64> { Ok(conn.query_row(sql, p, |r| r.get(0))?) };

    let minutes_today = one(
        "SELECT COALESCE(SUM(minutes), 0) FROM study_sessions WHERE date(created_at) = ?1",
        &[&today_s],
    )?;
    let reviews_today = one("SELECT COUNT(*) FROM reviews WHERE date(reviewed_at) = ?1", &[&today_s])?;
    let total_cards = one("SELECT COUNT(*) FROM flashcards", &[])?;
    let due_today = one("SELECT COUNT(*) FROM flashcards WHERE due_date <= ?1", &[&today_s])?;

    let modules = query_modules(conn)?;
    let total_weight: i64 = modules.iter().map(|m| m.card_count).sum();
    let overall_mastery = if total_weight == 0 {
        0.0
    } else {
        let w: f64 = modules.iter().map(|m| m.mastery * m.card_count as f64).sum();
        (w / total_weight as f64 * 10.0).round() / 10.0
    };

    let mut stmt = conn.prepare(
        "SELECT due_date, COUNT(*) FROM flashcards WHERE due_date > ?1 AND due_date <= ?2
         GROUP BY due_date ORDER BY due_date",
    )?;
    let counts: Vec<(String, i64)> = stmt
        .query_map(params![today_s, due_date_in(7)], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let upcoming = (1..=7)
        .map(|d| {
            let date = due_date_in(d);
            let count = counts.iter().find(|(dd, _)| *dd == date).map(|c| c.1).unwrap_or(0);
            UpcomingDay { date, count }
        })
        .collect();

    Ok(Dashboard {
        streak_days: streak(&dates, today_date),
        minutes_today,
        reviews_today,
        total_cards,
        due_today,
        overall_mastery,
        modules,
        upcoming,
        recent_attempts: super::exams::query_attempts(conn, 5)?,
    })
}

#[tauri::command]
pub async fn get_dashboard(db: State<'_, Db>) -> AppResult<Dashboard> {
    db.run(|conn| build_dashboard(conn)).await
}

/// Registra una sesión de estudio (p. ej. un pomodoro completado).
#[tauri::command]
pub async fn log_study_session(db: State<'_, Db>, module_id: Option<i64>, kind: String, minutes: i64) -> AppResult<()> {
    if !(1..=600).contains(&minutes) {
        return Err(AppError::Validation("Duración de sesión no válida".into()));
    }
    let kind = match kind.as_str() {
        "pomodoro" | "review" | "exam" | "reading" => kind,
        _ => return Err(AppError::Validation(format!("Tipo de sesión no válido: {kind}"))),
    };
    db.run(move |conn| {
        conn.execute(
            "INSERT INTO study_sessions (module_id, kind, minutes) VALUES (?1, ?2, ?3)",
            params![module_id, kind, minutes],
        )?;
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn streak_counts_consecutive_days() {
        let today = d("2026-12-05");
        assert_eq!(streak(&[d("2026-12-05"), d("2026-12-04"), d("2026-12-03"), d("2026-12-01")], today), 3);
        assert_eq!(streak(&[d("2026-12-04"), d("2026-12-03")], today), 2, "aún cuenta si hoy no se ha estudiado");
        assert_eq!(streak(&[d("2026-12-02")], today), 0);
        assert_eq!(streak(&[], today), 0);
    }

    #[test]
    fn dashboard_on_seeded_db() {
        let mut conn = crate::db::open_in_memory().unwrap();
        crate::seed::seed_if_empty(&mut conn).unwrap();
        let dash = build_dashboard(&conn).unwrap();
        assert_eq!(dash.modules.len(), 4);
        assert!(dash.total_cards >= 12);
        assert_eq!(dash.due_today, dash.total_cards);
        assert_eq!(dash.upcoming.len(), 7);
        assert_eq!(dash.streak_days, 0);
    }
}
