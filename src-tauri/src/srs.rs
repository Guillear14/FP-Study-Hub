//! Repetición espaciada: variante de SM-2 con tres botones (Difícil, Bien, Fácil).
//!
//! - **Difícil (1)**: la tarjeta costó o no se sabía. Se reinicia la racha
//!   (`repetitions = 0`), cuenta como fallo, baja la facilidad y vuelve mañana.
//!   El frontend además la reencola una vez en la misma sesión.
//! - **Bien (2)**: intervalos 1 → 3 → intervalo × facilidad.
//! - **Fácil (3)**: sube la facilidad y aplica un bonus de ×1.3.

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

/// Fecha (YYYY-MM-DD) dentro de `days` días a partir de hoy.
pub fn due_date_in(days: i64) -> String {
    (chrono::Local::now().date_naive() + chrono::Duration::days(days))
        .format("%Y-%m-%d")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_progression_grows() {
        let mut s = SrsState::default();
        let mut seen = vec![];
        for _ in 0..5 {
            s = schedule(s, Rating::Good);
            seen.push(s.interval_days);
        }
        assert_eq!(&seen[..3], &[1, 3, 8]);
        assert!(seen.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn hard_resets_and_lowers_ease() {
        let s = SrsState { ease: 1.4, interval_days: 30, repetitions: 6, lapses: 0 };
        let n = schedule(s, Rating::Hard);
        assert_eq!(n.interval_days, 1);
        assert_eq!(n.repetitions, 0);
        assert_eq!(n.lapses, 1);
        assert!((n.ease - MIN_EASE).abs() < 1e-9);
    }

    #[test]
    fn easy_beats_good() {
        let s = SrsState { ease: 2.5, interval_days: 10, repetitions: 3, lapses: 0 };
        assert!(schedule(s, Rating::Easy).interval_days > schedule(s, Rating::Good).interval_days);
        assert_eq!(schedule(SrsState::default(), Rating::Easy).interval_days, 4);
    }

    #[test]
    fn interval_is_capped() {
        let s = SrsState { ease: 3.0, interval_days: 300, repetitions: 10, lapses: 0 };
        assert_eq!(schedule(s, Rating::Easy).interval_days, MAX_INTERVAL);
    }

    #[test]
    fn rating_validation() {
        assert!(Rating::try_from(0).is_err());
        assert_eq!(Rating::try_from(3).unwrap(), Rating::Easy);
    }
}
