//! Apertura de SQLite, PRAGMAs y migraciones versionadas con `PRAGMA user_version`.

use std::path::Path;
use std::sync::{Arc, Mutex};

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
    // v2: reimportación incremental.
    // - `notes.source_key` (origen + ruta) identifica un archivo importado entre importaciones;
    //   `source_hash` es el hash del archivo en la última importación y `edited_locally`
    //   protege las ediciones hechas en la app.
    // - La deduplicación por contenido pasa a ser por módulo (antes era global).
    // - `flashcards.stale` marca tarjetas ya repasadas cuyo archivo de origen cambió.
    // Se reconstruyen las tablas (SQLite no permite cambiar restricciones UNIQUE con ALTER).
    r#"
    CREATE TABLE notes_v2 (
        id             INTEGER PRIMARY KEY AUTOINCREMENT,
        module_id      INTEGER NOT NULL REFERENCES modules(id) ON DELETE CASCADE,
        title          TEXT NOT NULL,
        topic          TEXT NOT NULL DEFAULT 'General',
        kind           TEXT NOT NULL CHECK (kind IN ('markdown','code')),
        language       TEXT NOT NULL DEFAULT 'markdown',
        content        TEXT NOT NULL,
        source_path    TEXT,
        source_key     TEXT,
        source_hash    TEXT,
        edited_locally INTEGER NOT NULL DEFAULT 0,
        content_hash   TEXT NOT NULL,
        created_at     TEXT NOT NULL DEFAULT (datetime('now','localtime')),
        updated_at     TEXT NOT NULL DEFAULT (datetime('now','localtime')),
        UNIQUE (module_id, content_hash)
    );
    INSERT INTO notes_v2 (id, module_id, title, topic, kind, language, content, source_path, source_hash,
                          content_hash, created_at, updated_at)
        SELECT id, module_id, title, topic, kind, language, content, source_path,
               CASE WHEN source_path IS NOT NULL THEN content_hash END,
               content_hash, created_at, updated_at
        FROM notes;
    DROP TABLE notes;
    ALTER TABLE notes_v2 RENAME TO notes;
    CREATE INDEX idx_notes_module ON notes(module_id);
    CREATE INDEX idx_notes_hash ON notes(content_hash);
    CREATE UNIQUE INDEX idx_notes_source_key ON notes(source_key) WHERE source_key IS NOT NULL;

    CREATE TABLE flashcards_v2 (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        module_id     INTEGER NOT NULL REFERENCES modules(id) ON DELETE CASCADE,
        note_id       INTEGER REFERENCES notes(id) ON DELETE SET NULL,
        front         TEXT NOT NULL,
        back          TEXT NOT NULL,
        language      TEXT NOT NULL DEFAULT 'markdown',
        card_type     TEXT NOT NULL DEFAULT 'manual',
        source        TEXT NOT NULL DEFAULT 'manual',
        content_hash  TEXT NOT NULL,
        stale         INTEGER NOT NULL DEFAULT 0,
        ease          REAL NOT NULL DEFAULT 2.5,
        interval_days INTEGER NOT NULL DEFAULT 0,
        repetitions   INTEGER NOT NULL DEFAULT 0,
        lapses        INTEGER NOT NULL DEFAULT 0,
        due_date      TEXT NOT NULL DEFAULT (date('now','localtime')),
        last_reviewed TEXT,
        created_at    TEXT NOT NULL DEFAULT (datetime('now','localtime')),
        UNIQUE (module_id, content_hash)
    );
    INSERT INTO flashcards_v2 (id, module_id, note_id, front, back, language, card_type, source, content_hash,
                               ease, interval_days, repetitions, lapses, due_date, last_reviewed, created_at)
        SELECT id, module_id, note_id, front, back, language, card_type, source, content_hash,
               ease, interval_days, repetitions, lapses, due_date, last_reviewed, created_at
        FROM flashcards;
    DROP TABLE flashcards;
    ALTER TABLE flashcards_v2 RENAME TO flashcards;
    CREATE INDEX idx_cards_module ON flashcards(module_id);
    CREATE INDEX idx_cards_due ON flashcards(due_date);
    CREATE INDEX idx_cards_note ON flashcards(note_id);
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
    let current = usize::try_from(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?).unwrap_or(0);
    if current >= MIGRATIONS.len() {
        return Ok(());
    }
    // Las migraciones que reconstruyen tablas necesitan las FK desactivadas: con ellas
    // activas, eliminar `notes` pondría a NULL el `note_id` de todas las tarjetas.
    // `PRAGMA foreign_keys` no tiene efecto dentro de una transacción.
    conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
    let result = (|| -> AppResult<()> {
        for (idx, sql) in MIGRATIONS.iter().enumerate().skip(current) {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(sql)?;
            let broken: i64 = tx.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
            if broken > 0 {
                return Err(AppError::Validation(format!(
                    "La migración {} dejaría {broken} referencias rotas; se ha revertido",
                    idx + 1
                )));
            }
            tx.execute_batch(&format!("PRAGMA user_version = {}", idx + 1))?;
            tx.commit()?;
        }
        Ok(())
    })();
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    result
}

/// Conexión compartida. Cada comando la usa desde el pool de hilos bloqueantes de
/// Tokio (`spawn_blocking`) para no congelar nunca el hilo principal de la UI.
#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

impl Db {
    pub fn new(conn: Connection) -> Self {
        Self(Arc::new(Mutex::new(conn)))
    }

    /// Ejecuta `f` con acceso exclusivo a la conexión fuera del hilo principal.
    pub async fn run<T, F>(&self, f: F) -> AppResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> AppResult<T> + Send + 'static,
    {
        let inner = Arc::clone(&self.0);
        tauri::async_runtime::spawn_blocking(move || {
            // Un pánico previo no deja la BD inconsistente (las transacciones hacen
            // rollback al soltarse), así que recuperamos el guard envenenado.
            let mut conn = inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            f(&mut conn)
        })
        .await
        .map_err(|e| AppError::Task(e.to_string()))?
    }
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

/// Hash de deduplicación de una tarjeta (anverso + reverso sin espacios extremos).
pub fn card_hash(card: &crate::models::CardDraft) -> String {
    sha256(&[card.front.trim(), card.back.trim()])
}

/// Inserta una tarjeta si no existe otra con el mismo anverso+reverso en el módulo.
/// Devuelve si se insertó.
pub fn insert_card(
    conn: &Connection,
    module_id: i64,
    note_id: Option<i64>,
    card: &crate::models::CardDraft,
    source: &str,
) -> AppResult<bool> {
    let hash = card_hash(card);
    let n = conn.execute(
        "INSERT OR IGNORE INTO flashcards (module_id, note_id, front, back, language, card_type, source, content_hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![module_id, note_id, card.front.trim(), card.back.trim(), card.language, card.card_type, source, hash],
    )?;
    Ok(n > 0)
}

pub fn today() -> String {
    today_date().format("%Y-%m-%d").to_string()
}

pub fn today_date() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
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
    fn v2_migration_preserves_data_and_references() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.execute_batch("PRAGMA user_version = 1;").unwrap();
        conn.execute_batch(
            "INSERT INTO modules (id, name) VALUES (1, 'AD'), (2, 'BD');
             INSERT INTO notes (id, module_id, title, kind, content, source_path, content_hash)
                 VALUES (10, 1, 'Dao', 'code', 'class Dao {}', 'ad/Dao.java', 'h1'),
                        (11, 2, 'Manual', 'markdown', '# x', NULL, 'h2');
             INSERT INTO flashcards (id, module_id, note_id, front, back, content_hash, repetitions)
                 VALUES (100, 1, 10, 'f', 'b', 'c1', 3);
             INSERT INTO reviews (flashcard_id, rating, interval_days) VALUES (100, 2, 3);",
        )
        .unwrap();

        migrate(&conn).unwrap();

        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v as usize, MIGRATIONS.len());
        let (note_id, reps, stale): (Option<i64>, i64, i64) = conn
            .query_row("SELECT note_id, repetitions, stale FROM flashcards WHERE id = 100", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(note_id, Some(10), "la FK note_id no debe perderse al reconstruir `notes`");
        assert_eq!((reps, stale), (3, 0));
        let reviews: i64 = conn.query_row("SELECT COUNT(*) FROM reviews", [], |r| r.get(0)).unwrap();
        assert_eq!(reviews, 1, "los repasos no se borran en cascada");
        let src_hash: Option<String> = conn.query_row("SELECT source_hash FROM notes WHERE id = 10", [], |r| r.get(0)).unwrap();
        assert_eq!(src_hash.as_deref(), Some("h1"), "los apuntes importados conservan su hash de origen");
        let manual_hash: Option<String> = conn.query_row("SELECT source_hash FROM notes WHERE id = 11", [], |r| r.get(0)).unwrap();
        assert_eq!(manual_hash, None);
        let fk_on: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        assert_eq!(fk_on, 1, "las FK se reactivan tras migrar");

        // Ahora el mismo contenido puede existir en dos módulos distintos...
        conn.execute(
            "INSERT INTO flashcards (module_id, front, back, content_hash) VALUES (2, 'f', 'b', 'c1')",
            [],
        )
        .unwrap();
        // ...pero no dos veces en el mismo.
        assert!(conn
            .execute("INSERT INTO flashcards (module_id, front, back, content_hash) VALUES (1, 'f', 'b', 'c1')", [])
            .is_err());
    }

    #[test]
    fn sha256_is_stable() {
        assert_eq!(sha256(&["a", "b"]), sha256(&["a", "b"]));
        assert_ne!(sha256(&["ab"]), sha256(&["a", "b"]));
    }
}
