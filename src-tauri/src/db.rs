//! Apertura de SQLite, PRAGMAs y migraciones versionadas con `PRAGMA user_version`.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rusqlite::Connection;
use sha2::{Digest, Sha256};

use crate::error::{AppError, AppResult};

/// Cada entrada es una migración. Nunca modifiques una ya publicada: añade otra.
const MIGRATIONS: &[&str] = &[
    // v1: esquema inicial
    r#"
    CREATE TABLE modules (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        name        TEXT NOT NULL UNIQUE,
        description TEXT NOT NULL DEFAULT '',
        color       TEXT NOT NULL DEFAULT '#6366f1',
        created_at  TEXT NOT NULL DEFAULT (datetime('now','localtime'))
    );

    CREATE TABLE notes (
        id           INTEGER PRIMARY KEY AUTOINCREMENT,
        module_id    INTEGER NOT NULL REFERENCES modules(id) ON DELETE CASCADE,
        title        TEXT NOT NULL,
        topic        TEXT NOT NULL DEFAULT 'General',
        kind         TEXT NOT NULL CHECK (kind IN ('markdown','code')),
        language     TEXT NOT NULL DEFAULT 'markdown',
        content      TEXT NOT NULL,
        source_path  TEXT,
        content_hash TEXT NOT NULL UNIQUE,
        created_at   TEXT NOT NULL DEFAULT (datetime('now','localtime')),
        updated_at   TEXT NOT NULL DEFAULT (datetime('now','localtime'))
    );
    CREATE INDEX idx_notes_module ON notes(module_id);

    CREATE TABLE flashcards (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        module_id     INTEGER NOT NULL REFERENCES modules(id) ON DELETE CASCADE,
        note_id       INTEGER REFERENCES notes(id) ON DELETE SET NULL,
        front         TEXT NOT NULL,
        back          TEXT NOT NULL,
        language      TEXT NOT NULL DEFAULT 'markdown',
        card_type     TEXT NOT NULL DEFAULT 'manual',
        source        TEXT NOT NULL DEFAULT 'manual',
        content_hash  TEXT NOT NULL UNIQUE,
        ease          REAL NOT NULL DEFAULT 2.5,
        interval_days INTEGER NOT NULL DEFAULT 0,
        repetitions   INTEGER NOT NULL DEFAULT 0,
        lapses        INTEGER NOT NULL DEFAULT 0,
        due_date      TEXT NOT NULL DEFAULT (date('now','localtime')),
        last_reviewed TEXT,
        created_at    TEXT NOT NULL DEFAULT (datetime('now','localtime'))
    );
    CREATE INDEX idx_cards_module ON flashcards(module_id);
    CREATE INDEX idx_cards_due ON flashcards(due_date);

    CREATE TABLE reviews (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        flashcard_id  INTEGER NOT NULL REFERENCES flashcards(id) ON DELETE CASCADE,
        rating        INTEGER NOT NULL CHECK (rating BETWEEN 1 AND 3),
        interval_days INTEGER NOT NULL,
        reviewed_at   TEXT NOT NULL DEFAULT (datetime('now','localtime'))
    );
    CREATE INDEX idx_reviews_date ON reviews(reviewed_at);

    CREATE TABLE questions (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        module_id     INTEGER NOT NULL REFERENCES modules(id) ON DELETE CASCADE,
        kind          TEXT NOT NULL CHECK (kind IN ('mcq','code')),
        prompt        TEXT NOT NULL,
        code          TEXT,
        language      TEXT,
        options       TEXT NOT NULL,
        correct_index INTEGER NOT NULL,
        explanation   TEXT NOT NULL DEFAULT '',
        created_at    TEXT NOT NULL DEFAULT (datetime('now','localtime'))
    );
    CREATE INDEX idx_questions_module ON questions(module_id);

    CREATE TABLE exam_attempts (
        id              INTEGER PRIMARY KEY AUTOINCREMENT,
        module_id       INTEGER REFERENCES modules(id) ON DELETE SET NULL,
        total           INTEGER NOT NULL,
        correct         INTEGER NOT NULL,
        score           REAL NOT NULL,
        duration_secs   INTEGER NOT NULL,
        time_limit_secs INTEGER,
        created_at      TEXT NOT NULL DEFAULT (datetime('now','localtime'))
    );

    CREATE TABLE exam_answers (
        id             INTEGER PRIMARY KEY AUTOINCREMENT,
        attempt_id     INTEGER NOT NULL REFERENCES exam_attempts(id) ON DELETE CASCADE,
        question_id    INTEGER NOT NULL REFERENCES questions(id) ON DELETE CASCADE,
        selected_index INTEGER,
        is_correct     INTEGER NOT NULL
    );
    CREATE INDEX idx_answers_attempt ON exam_answers(attempt_id);

    CREATE TABLE study_sessions (
        id         INTEGER PRIMARY KEY AUTOINCREMENT,
        module_id  INTEGER REFERENCES modules(id) ON DELETE SET NULL,
        kind       TEXT NOT NULL,
        minutes    INTEGER NOT NULL,
        created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
    );

    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    "#,
];

/// Abre (o crea) la base de datos y aplica las migraciones pendientes.
pub fn open(path: &Path) -> AppResult<Connection> {
    let conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

/// Base de datos en memoria con el esquema completo (tests).
#[cfg(test)]
pub fn open_in_memory() -> AppResult<Connection> {
    let conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> AppResult<()> {
    conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")?;
    Ok(())
}

pub fn migrate(conn: &Connection) -> AppResult<()> {
    let current: usize = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize;
    for (idx, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {}", idx + 1))?;
        tx.commit()?;
    }
    Ok(())
}

/// Bloquea la conexión compartida y traduce el envenenamiento del mutex.
pub fn lock(db: &Mutex<Connection>) -> AppResult<MutexGuard<'_, Connection>> {
    db.lock().map_err(|_| AppError::Lock)
}

/// SHA-256 en hexadecimal, usado para deduplicar apuntes y tarjetas.
pub fn sha256(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            hasher.update([0x1f]);
        }
        hasher.update(p.as_bytes());
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Inserta una tarjeta si no existe otra con el mismo anverso+reverso. Devuelve si se insertó.
pub fn insert_card(
    conn: &Connection,
    module_id: i64,
    note_id: Option<i64>,
    card: &crate::models::CardDraft,
    source: &str,
) -> AppResult<bool> {
    let hash = sha256(&[card.front.trim(), card.back.trim()]);
    let n = conn.execute(
        "INSERT OR IGNORE INTO flashcards (module_id, note_id, front, back, language, card_type, source, content_hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![module_id, note_id, card.front.trim(), card.back.trim(), card.language, card.card_type, source, hash],
    )?;
    Ok(n > 0)
}

pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

pub fn now() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_apply_and_are_idempotent() {
        let conn = open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v as usize, MIGRATIONS.len());
    }

    #[test]
    fn sha256_is_stable() {
        assert_eq!(sha256(&["a", "b"]), sha256(&["a", "b"]));
        assert_ne!(sha256(&["ab"]), sha256(&["a", "b"]));
    }
}
