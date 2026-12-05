//! Repetición espaciada: variante de SM-2 con tres botones (Difícil, Bien, Fácil).
//!
//! - **Difícil (1)**: la tarjeta costó o no se sabía. Se reinicia la racha
//!   (`repetitions = 0`), cuenta como fallo, baja la facilidad y vuelve mañana.
//!   El frontend la vuelve a mostrar una vez al final de la sesión, pero esa
//!   segunda vista es solo práctica: **no** se envía al backend, así que una tarjeta
//!   nunca se penaliza dos veces el mismo día.
//! - **Bien (2)**: intervalos 1 → 3 → intervalo × facilidad.
//! - **Fácil (3)**: sube la facilidad y aplica un bonus de ×1.3.

use chrono::NaiveDate;

use crate::error::{AppError, AppResult};

pub const MIN_EASE: f64 = 1.3;
pub const MAX_INTERVAL: i64 = 365;
/// Intervalo (días) a partir del cual una tarjeta se considera dominada al 100 %.
pub const MASTERY_INTERVAL: i64 = 21;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rating {
    Hard = 1,
    Good = 2,
    Easy = 3,
}

impl TryFrom<i64> for Rating {
    type Error = AppError;
    fn try_from(v: i64) -> AppResult<Self> {
        match v {
            1 => Ok(Rating::Hard),
            2 => Ok(Rating::Good),
            3 => Ok(Rating::Easy),
            _ => Err(AppError::Validation(format!("Puntuación inválida: {v} (usa 1, 2 o 3)"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SrsState {
    pub ease: f64,
    pub interval_days: i64,
    pub repetitions: i64,
    pub lapses: i64,
}

impl Default for SrsState {
    fn default() -> Self {
        Self { ease: 2.5, interval_days: 0, repetitions: 0, lapses: 0 }
    }
}

pub fn schedule(s: SrsState, rating: Rating) -> SrsState {
    let mut next = s;
    match rating {
        Rating::Hard => {
            next.ease = (s.ease - 0.2).max(MIN_EASE);
            next.repetitions = 0;
            next.lapses = s.lapses + 1;
            next.interval_days = 1;
        }
        Rating::Good => {
            next.repetitions = s.repetitions + 1;
            next.interval_days = match next.repetitions {
                1 => 1,
                2 => 3,
                _ => ((s.interval_days.max(1) as f64 * s.ease).round() as i64).max(s.interval_days + 1),
            };
        }
        Rating::Easy => {
            next.ease = s.ease + 0.15;
            next.repetitions = s.repetitions + 1;
            next.interval_days = if next.repetitions == 1 {
                4
            } else {
                ((s.interval_days.max(1) as f64 * next.ease * 1.3).round() as i64).max(s.interval_days + 2)
            };
        }
    }
    next.interval_days = next.interval_days.clamp(1, MAX_INTERVAL);
    next
}

/// Intervalos (días) que resultarían de pulsar Difícil, Bien o Fácil, para mostrarlos
/// en los botones sin duplicar la fórmula en el frontend.
pub fn preview(s: SrsState) -> [i64; 3] {
    [Rating::Hard, Rating::Good, Rating::Easy].map(|r| schedule(s, r).interval_days)
}

/// Fecha (YYYY-MM-DD) `days` días después de `from`.
pub fn due_date_from(from: NaiveDate, days: i64) -> String {
    (from + chrono::Duration::days(days)).format("%Y-%m-%d").to_string()
}

/// Fecha (YYYY-MM-DD) dentro de `days` días a partir de hoy (hora local).
pub fn due_date_in(days: i64) -> String {
    due_date_from(crate::db::today_date(), days)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn good_progression_follows_sm2() {
        // ease 2.5: 1 → 3 → round(3×2.5)=8 → round(8×2.5)=20 → 50
        let mut s = SrsState::default();
        let seen: Vec<i64> = (0..5)
            .map(|_| {
                s = schedule(s, Rating::Good);
                s.interval_days
            })
            .collect();
        assert_eq!(seen, vec![1, 3, 8, 20, 50]);
        assert_eq!(s.repetitions, 5);
        assert!((s.ease - 2.5).abs() < 1e-9, "Bien no cambia la facilidad");
    }

    #[test]
    fn hard_resets_and_lowers_ease() {
        let s = SrsState { ease: 1.4, interval_days: 30, repetitions: 6, lapses: 0 };
        let n = schedule(s, Rating::Hard);
        assert_eq!(n.interval_days, 1);
        assert_eq!(n.repetitions, 0);
        assert_eq!(n.lapses, 1);
        assert!((n.ease - MIN_EASE).abs() < 1e-9, "la facilidad nunca baja de {MIN_EASE}");
        // Otra vez Difícil: se queda en el mínimo.
        assert!((schedule(n, Rating::Hard).ease - MIN_EASE).abs() < 1e-9);
    }

    #[test]
    fn relearning_after_lapse_restarts_ladder_with_lower_ease() {
        let mut s = SrsState { ease: 2.5, interval_days: 50, repetitions: 5, lapses: 0 };
        s = schedule(s, Rating::Hard);
        assert!((s.ease - 2.3).abs() < 1e-9);
        s = schedule(s, Rating::Good);
        assert_eq!(s.interval_days, 1);
        s = schedule(s, Rating::Good);
        assert_eq!(s.interval_days, 3);
        s = schedule(s, Rating::Good);
        assert_eq!(s.interval_days, 7, "round(3 × 2.3) = 7");
    }

    #[test]
    fn easy_beats_good() {
        let s = SrsState { ease: 2.5, interval_days: 10, repetitions: 3, lapses: 0 };
        let easy = schedule(s, Rating::Easy);
        assert!(easy.interval_days > schedule(s, Rating::Good).interval_days);
        assert_eq!(easy.interval_days, 34, "round(10 × 2.65 × 1.3) = 34");
        assert!((easy.ease - 2.65).abs() < 1e-9);
        assert_eq!(schedule(SrsState::default(), Rating::Easy).interval_days, 4);
    }

    #[test]
    fn interval_always_grows_even_with_min_ease() {
        // Con facilidad mínima y un intervalo de 1, round(1×1.3)=1: se fuerza +1.
        let s = SrsState { ease: MIN_EASE, interval_days: 1, repetitions: 2, lapses: 3 };
        assert_eq!(schedule(s, Rating::Good).interval_days, 2);
        assert_eq!(schedule(s, Rating::Easy).interval_days, 3);
    }

    #[test]
    fn interval_is_capped() {
        let s = SrsState { ease: 3.0, interval_days: 300, repetitions: 10, lapses: 0 };
        assert_eq!(schedule(s, Rating::Easy).interval_days, MAX_INTERVAL);
        assert_eq!(schedule(s, Rating::Good).interval_days, MAX_INTERVAL);
    }

    #[test]
    fn preview_matches_schedule() {
        let s = SrsState { ease: 2.5, interval_days: 8, repetitions: 3, lapses: 0 };
        assert_eq!(preview(s), [1, 20, 28], "Fácil: round(8 × 2.65 × 1.3) = 28");
        assert_eq!(preview(SrsState::default()), [1, 1, 4]);
    }

    #[test]
    fn due_dates_cross_month_year_and_leap_day() {
        assert_eq!(due_date_from(d("2026-12-05"), 1), "2026-12-06");
        assert_eq!(due_date_from(d("2026-12-30"), 3), "2027-01-02");
        assert_eq!(due_date_from(d("2028-02-28"), 1), "2028-02-29", "2028 es bisiesto");
        assert_eq!(due_date_from(d("2027-02-28"), 1), "2027-03-01");
        assert_eq!(due_date_from(d("2026-01-31"), MAX_INTERVAL), "2027-01-31");
    }

    #[test]
    fn rating_validation() {
        assert!(Rating::try_from(0).is_err());
        assert!(Rating::try_from(4).is_err());
        assert_eq!(Rating::try_from(1).unwrap(), Rating::Hard);
        assert_eq!(Rating::try_from(3).unwrap(), Rating::Easy);
    }
}
