//! Importador: escanea una carpeta (local o clonada), crea apuntes navegables y
//! genera flashcards deterministas (y opcionalmente con IA).
//!
//! ## Reimportación
//! Cada archivo importado guarda `source_key = origen::ruta/relativa` y el hash del
//! archivo (`source_hash`). Al reimportar:
//! - sin cambios → se omite;
//! - con cambios → se actualiza el apunte y se regeneran sus tarjetas: las nunca
//!   repasadas se sustituyen, las que tienen historial SM-2 se conservan marcadas
//!   como `stale` («origen modificado»), salvo que sigan existiendo tal cual;
//! - editado en la app (`edited_locally`) → se conserva la versión local y se avisa.

pub mod ai;
pub mod code_parser;
pub mod git;
pub mod markdown;

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path};
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::{params, Connection, OptionalExtension};
use walkdir::{DirEntry, WalkDir};

use crate::db::{card_hash, insert_card, now, sha256};
use crate::error::{AppError, AppResult};
use crate::models::{CardDraft, ImportSummary};
use code_parser::Lang;

/// Directorios de compilación, dependencias o metadatos que nunca se recorren.
pub const IGNORED_DIRS: &[&str] = &[
    ".git", "target", "bin", "obj", "build", ".gradle", ".idea", "node_modules", ".vs", ".vscode", "out",
    "dist", "__pycache__",
];
pub const DEFAULT_EXTENSIONS: &[&str] = &["md", "java", "kt", "cs", "sql"];
const MAX_FILE_BYTES: u64 = 512 * 1024;
/// Límites de una importación para no cargar repositorios enormes en memoria.
pub const MAX_FILES: usize = 5_000;
pub const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
const MODULE_COLORS: &[&str] = &["#6366f1", "#22c55e", "#f59e0b", "#ec4899", "#06b6d4", "#a855f7", "#ef4444", "#84cc16"];

#[derive(Debug, Clone)]
pub struct ParsedFile {
    pub rel_path: String,
    pub module_name: String,
    pub topic: String,
    pub title: String,
    pub kind: &'static str,
    pub language: String,
    pub content: String,
    pub hash: String,
    pub cards: Vec<CardDraft>,
}

/// Acepta `*.md`, `.md` o `md` y devuelve extensiones en minúsculas sin punto.
pub fn normalize_extensions(exts: &[String]) -> Vec<String> {
    let mut out: Vec<String> = exts
        .iter()
        .map(|e| e.trim().trim_start_matches('*').trim_start_matches('.').to_ascii_lowercase())
        .filter(|e| DEFAULT_EXTENSIONS.contains(&e.as_str()) || e == "kts")
        .collect();
    out.sort();
    out.dedup();
    if out.is_empty() {
        DEFAULT_EXTENSIONS.iter().map(|s| s.to_string()).collect()
    } else {
        out
    }
}

/// Decodifica un archivo de texto: respeta BOM (UTF-8/UTF-16), acepta UTF-8 y, si no
/// lo es, asume Windows-1252 (habitual en apuntes creados con editores de Windows).
/// Devuelve `None` para archivos binarios y `true` si se usó Windows-1252.
/// Normaliza los saltos de línea a `\n`.
pub fn decode(bytes: &[u8]) -> Option<(String, bool)> {
    let (text, fallback) = if let Some((enc, bom_len)) = encoding_rs::Encoding::for_bom(bytes) {
        (enc.decode_without_bom_handling(&bytes[bom_len..]).0.into_owned(), false)
    } else if bytes.contains(&0) {
        return None;
    } else {
        match std::str::from_utf8(bytes) {
            Ok(s) => (s.to_owned(), false),
            Err(_) => (encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0.into_owned(), true),
        }
    };
    Some((text.replace("\r\n", "\n"), fallback))
}

fn is_ignored_dir(e: &DirEntry) -> bool {
    e.depth() > 0
        && e.file_type().is_dir()
        && e.file_name().to_str().map(|n| IGNORED_DIRS.contains(&n) || n.starts_with('.')).unwrap_or(false)
}

/// `acceso-a_datos` → `Acceso a datos`.
pub fn prettify(name: &str) -> String {
    let s = name.replace(['_', '-'], " ");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = s.chars();
    match chars.next() {
        Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Importado".into(),
    }
}

/// Analiza un archivo ya leído. `rel` es su ruta relativa a la raíz de importación.
///
/// Las subcarpetas de primer nivel se convierten en módulos; los archivos sueltos
/// en la raíz van al módulo `root_name`.
pub fn parse_file(rel: &Path, root_name: &str, content: String) -> Option<ParsedFile> {
    let ext = rel.extension()?.to_str()?.to_ascii_lowercase();
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let module_name = if parts.len() > 1 { prettify(&parts[0]) } else { root_name.to_string() };
    let topic = if parts.len() > 2 {
        let dirs = &parts[1..parts.len() - 1];
        dirs[dirs.len().saturating_sub(2)..].join(" / ")
    } else {
        "General".to_string()
    };
    let file_name = parts.last().cloned().unwrap_or_default();
    let stem = rel.file_stem().and_then(|s| s.to_str()).unwrap_or(&file_name).to_string();

    let (kind, language, title, cards) = if ext == "md" {
        let title = markdown::title(&content).unwrap_or_else(|| prettify(&stem));
        ("markdown", "markdown".to_string(), title, markdown::extract_cards(&content))
    } else {
        let lang = Lang::from_extension(&ext)?;
        ("code", lang.id().to_string(), file_name, code_parser::extract_cards(lang, &content))
    };

    Some(ParsedFile {
        hash: sha256(&[&content]),
        rel_path: parts.join("/"),
        module_name,
        topic,
        title,
        kind,
        language,
        content,
        cards,
    })
}

/// Recorre `root` y analiza los archivos con las extensiones pedidas (sin cancelación).
#[cfg(test)]
pub fn scan(root: &Path, extensions: &[String], warnings: &mut Vec<String>) -> Vec<ParsedFile> {
    scan_with(root, extensions, warnings, &AtomicBool::new(false), &mut |_, _| {}).unwrap_or_default()
}

/// Igual que [`scan`], comprobando `cancel` e informando del progreso (nº de archivos, ruta).
pub fn scan_with(
    root: &Path,
    extensions: &[String],
    warnings: &mut Vec<String>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize, &str),
) -> AppResult<Vec<ParsedFile>> {
    let root_name = root
        .file_name()
        .and_then(|n| n.to_str())
        .map(prettify)
        .unwrap_or_else(|| "Importado".into());
    let mut files = Vec::new();
    let mut total_bytes = 0u64;

    for entry in WalkDir::new(root).follow_links(false).into_iter().filter_entry(|e| !is_ignored_dir(e)) {
        if cancel.load(Ordering::Relaxed) {
            return Err(AppError::Cancelled);
        }
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                warnings.push(format!("No se pudo leer una ruta: {e}"));
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase) else {
            continue;
        };
        if !extensions.contains(&ext) {
            continue;
        }
        let rel = path.strip_prefix(root).unwrap_or(path);
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if files.len() >= MAX_FILES {
            warnings.push(format!("Se alcanzó el límite de {MAX_FILES} archivos; el resto se ha omitido."));
            break;
        }
        let size = match entry.metadata() {
            Ok(m) if m.len() > MAX_FILE_BYTES => {
                warnings.push(format!("{rel_str}: omitido (más de 512 KB)"));
                continue;
            }
            Ok(m) => m.len(),
            Err(e) => {
                warnings.push(format!("{rel_str}: {e}"));
                continue;
            }
        };
        if total_bytes + size > MAX_TOTAL_BYTES {
            warnings.push(format!(
                "Se alcanzó el límite de {} MB por importación; el resto se ha omitido.",
                MAX_TOTAL_BYTES / 1024 / 1024
            ));
            break;
        }
        total_bytes += size;
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                warnings.push(format!("{rel_str}: {e}"));
                continue;
            }
        };
        let Some((content, fallback)) = decode(&bytes) else {
            warnings.push(format!("{rel_str}: omitido (parece un archivo binario)"));
            continue;
        };
        if fallback {
            warnings.push(format!("{rel_str}: no es UTF-8; se leyó como Windows-1252"));
        }
        if content.trim().is_empty() {
            continue;
        }
        if let Some(f) = parse_file(rel, &root_name, content) {
            files.push(f);
            if files.len() % 25 == 1 {
                progress(files.len(), &rel_str);
            }
        }
    }
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(files)
}

/// Hashes que ya están en la BD (para no gastar IA en archivos sin cambios).
pub fn existing_hashes(conn: &Connection, hashes: &[String]) -> AppResult<HashSet<String>> {
    let mut stmt = conn.prepare("SELECT 1 FROM notes WHERE content_hash = ?1 OR source_hash = ?1")?;
    let mut out = HashSet::new();
    for h in hashes {
        if stmt.exists([h])? {
            out.insert(h.clone());
        }
    }
    Ok(out)
}

/// Clave estable de un archivo importado: `origen::ruta/relativa`.
pub fn source_key(origin: &str, rel_path: &str) -> String {
    format!("{origin}::{rel_path}")
}

fn resolve_module(
    conn: &Connection,
    name: &str,
    cache: &mut HashMap<String, i64>,
    summary: &mut ImportSummary,
) -> AppResult<i64> {
    let key = name.to_lowercase();
    if let Some(id) = cache.get(&key) {
        return Ok(*id);
    }
    let existing: Option<i64> = conn
        .query_row("SELECT id FROM modules WHERE lower(name) = lower(?1)", [name], |r| r.get(0))
        .optional()?;
    let id = match existing {
        Some(id) => id,
        None => {
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM modules", [], |r| r.get(0))?;
            let color = MODULE_COLORS[count.unsigned_abs() as usize % MODULE_COLORS.len()];
            conn.execute(
                "INSERT INTO modules (name, description, color) VALUES (?1, 'Importado automáticamente', ?2)",
                params![name, color],
            )?;
            summary.modules_created.push(name.to_string());
            conn.last_insert_rowid()
        }
    };
    cache.insert(key, id);
    Ok(id)
}

fn is_unique_violation(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(err, _) if err.code == rusqlite::ErrorCode::ConstraintViolation)
}

/// Tarjetas de un archivo (deterministas + IA) con su `source`.
fn file_cards<'a>(f: &'a ParsedFile, ai: Option<&'a Vec<CardDraft>>) -> Vec<(&'a CardDraft, &'static str)> {
    f.cards.iter().map(|c| (c, "import")).chain(ai.into_iter().flatten().map(|c| (c, "ai"))).collect()
}

fn insert_cards(
    conn: &Connection,
    module_id: i64,
    note_id: i64,
    cards: &[(&CardDraft, &str)],
    summary: &mut ImportSummary,
) -> AppResult<()> {
    for (card, source) in cards {
        if insert_card(conn, module_id, Some(note_id), card, source)? {
            if *source == "ai" {
                summary.ai_flashcards += 1;
            } else {
                summary.flashcards += 1;
            }
        } else {
            // Ya existía en el módulo: sigue siendo válida, así que deja de estar obsoleta.
            conn.execute(
                "UPDATE flashcards SET stale = 0, note_id = COALESCE(note_id, ?3) WHERE module_id = ?1 AND content_hash = ?2",
                params![module_id, card_hash(card), note_id],
            )?;
        }
    }
    Ok(())
}

/// Actualiza un apunte importado cuyo archivo cambió y regenera sus tarjetas.
fn refresh_note(
    conn: &Connection,
    note_id: i64,
    module_id: i64,
    f: &ParsedFile,
    cards: &[(&CardDraft, &str)],
    summary: &mut ImportSummary,
) -> AppResult<bool> {
    let updated = conn.execute(
        "UPDATE notes SET title = ?1, topic = ?2, kind = ?3, language = ?4, content = ?5, content_hash = ?6,
            source_hash = ?6, source_path = ?7, updated_at = ?8 WHERE id = ?9",
        params![f.title, f.topic, f.kind, f.language, f.content, f.hash, f.rel_path, now(), note_id],
    );
    match updated {
        Ok(_) => {}
        Err(e) if is_unique_violation(&e) => {
            summary.warnings.push(format!(
                "{}: su nuevo contenido ya existe en otro apunte del módulo; no se ha actualizado",
                f.rel_path
            ));
            return Ok(false);
        }
        Err(e) => return Err(e.into()),
    }
    let stale_before: i64 =
        conn.query_row("SELECT COUNT(*) FROM flashcards WHERE note_id = ?1 AND stale = 1", [note_id], |r| r.get(0))?;
    // Tarjetas generadas que nunca se repasaron: se sustituyen sin perder nada.
    let removed = conn.execute(
        "DELETE FROM flashcards WHERE note_id = ?1 AND source IN ('import', 'ai') AND repetitions = 0
            AND last_reviewed IS NULL AND NOT EXISTS (SELECT 1 FROM reviews r WHERE r.flashcard_id = flashcards.id)",
        [note_id],
    )?;
    // Las que tienen historial se conservan; quedan obsoletas salvo que se vuelvan a generar.
    conn.execute(
        "UPDATE flashcards SET stale = 1 WHERE note_id = ?1 AND source IN ('import', 'ai')",
        [note_id],
    )?;
    insert_cards(conn, module_id, note_id, cards, summary)?;
    let stale_after: i64 =
        conn.query_row("SELECT COUNT(*) FROM flashcards WHERE note_id = ?1 AND stale = 1", [note_id], |r| r.get(0))?;
    summary.cards_removed += removed as i64;
    summary.cards_marked_stale += (stale_after - stale_before).max(0);
    summary.notes_updated += 1;
    Ok(true)
}

/// Guarda apuntes y tarjetas en una única transacción.
///
/// `origin` identifica la fuente (URL normalizada del repo o ruta de la carpeta) para
/// reconocer los archivos en reimportaciones posteriores.
pub fn persist(
    conn: &mut Connection,
    files: &[ParsedFile],
    ai_cards: &HashMap<usize, Vec<CardDraft>>,
    target_module_id: Option<i64>,
    origin: &str,
    summary: &mut ImportSummary,
) -> AppResult<()> {
    let tx = conn.transaction()?;
    if let Some(id) = target_module_id {
        let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM modules WHERE id = ?1)", [id], |r| r.get(0))?;
        if !exists {
            return Err(AppError::NotFound(format!("módulo {id}")));
        }
    }
    let mut cache = HashMap::new();
    let mut used: Vec<i64> = Vec::new();

    for (idx, f) in files.iter().enumerate() {
        let key = source_key(origin, &f.rel_path);
        let cards = file_cards(f, ai_cards.get(&idx));

        let known: Option<(i64, i64, Option<String>, bool)> = tx
            .query_row(
                "SELECT id, module_id, source_hash, edited_locally FROM notes WHERE source_key = ?1",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;

        if let Some((note_id, module_id, source_hash, edited)) = known {
            if source_hash.as_deref() == Some(f.hash.as_str()) {
                summary.duplicates_skipped += 1;
                continue;
            }
            if edited {
                tx.execute("UPDATE notes SET source_hash = ?1 WHERE id = ?2", params![f.hash, note_id])?;
                summary.warnings.push(format!(
                    "{}: cambió en el origen, pero lo editaste en la app; se conserva tu versión",
                    f.rel_path
                ));
                continue;
            }
            if refresh_note(&tx, note_id, module_id, f, &cards, summary)? && !used.contains(&module_id) {
                used.push(module_id);
            }
            continue;
        }

        let module_id = match target_module_id {
            Some(id) => id,
            None => resolve_module(&tx, &f.module_name, &mut cache, summary)?,
        };

        // Apuntes importados antes de la v2 (sin `source_key`): se adoptan por ruta.
        let legacy: Option<(i64, String)> = tx
            .query_row(
                "SELECT id, content_hash FROM notes
                 WHERE module_id = ?1 AND source_path = ?2 AND source_key IS NULL ORDER BY id LIMIT 1",
                params![module_id, f.rel_path],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((note_id, hash)) = legacy {
            tx.execute("UPDATE notes SET source_key = ?1 WHERE id = ?2", params![key, note_id])?;
            if hash == f.hash {
                tx.execute("UPDATE notes SET source_hash = ?1 WHERE id = ?2", params![f.hash, note_id])?;
                summary.duplicates_skipped += 1;
            } else if refresh_note(&tx, note_id, module_id, f, &cards, summary)? && !used.contains(&module_id) {
                used.push(module_id);
            }
            continue;
        }

        let inserted = tx.execute(
            "INSERT OR IGNORE INTO notes (module_id, title, topic, kind, language, content, source_path,
                source_key, source_hash, content_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
            params![module_id, f.title, f.topic, f.kind, f.language, f.content, f.rel_path, key, f.hash],
        )?;
        if inserted == 0 {
            // Mismo contenido ya presente en el módulo (otro archivo idéntico).
            summary.duplicates_skipped += 1;
            continue;
        }
        let note_id = tx.last_insert_rowid();
        if f.kind == "markdown" {
            summary.markdown_notes += 1;
        } else {
            summary.code_files += 1;
        }
        if !used.contains(&module_id) {
            used.push(module_id);
        }
        insert_cards(&tx, module_id, note_id, &cards, summary)?;
    }

    let mut names = Vec::with_capacity(used.len());
    for id in used {
        names.push(tx.query_row("SELECT name FROM modules WHERE id = ?1", [id], |r| r.get::<_, String>(0))?);
    }
    tx.commit()?;
    summary.modules_used = names;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn write(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, content).unwrap();
    }

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("fpsh-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn import(conn: &mut Connection, files: &[ParsedFile], origin: &str) -> ImportSummary {
        let mut summary = ImportSummary::default();
        persist(conn, files, &HashMap::new(), None, origin, &mut summary).unwrap();
        summary
    }

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn scans_maps_modules_and_dedups() {
        let root = temp_root("scan");
        write(&root, "README.md", "# Repo\n\n## Uso\n\nClona y estudia.\n");
        write(&root, "acceso-datos/tema1/jdbc.md", "# JDBC\n\n## Driver\n\nCarga el driver JDBC.\n");
        write(
            &root,
            "acceso-datos/src/main/java/Dao.java",
            "public class Dao {\n    /** Cuenta filas. */\n    public int count() {\n        return 0;\n    }\n}\n",
        );
        write(&root, "acceso-datos/target/Gen.java", "/** no */\nclass Gen {}\n");
        write(&root, "acceso-datos/node_modules/x.md", "# ignorado");
        write(&root, "acceso-datos/copia.md", "# JDBC\n\n## Driver\n\nCarga el driver JDBC.\n"); // duplicado en el módulo
        write(&root, "bbdd/consultas.sql", "-- Todos los alumnos\nSELECT * FROM alumno;\n");
        write(&root, "bbdd/jdbc.md", "# JDBC\n\n## Driver\n\nCarga el driver JDBC.\n"); // mismo contenido, otro módulo
        write(&root, "notas.txt", "ignorado por extensión");

        let mut warnings = vec![];
        let exts = normalize_extensions(&["*.md".into(), ".java".into(), "sql".into()]);
        let files = scan(&root, &exts, &mut warnings);
        let rels: Vec<_> = files.iter().map(|f| f.rel_path.as_str()).collect();
        assert_eq!(
            rels,
            vec![
                "README.md",
                "acceso-datos/copia.md",
                "acceso-datos/src/main/java/Dao.java",
                "acceso-datos/tema1/jdbc.md",
                "bbdd/consultas.sql",
                "bbdd/jdbc.md",
            ]
        );
        let dao = &files[2];
        assert_eq!(dao.module_name, "Acceso datos");
        assert_eq!(dao.topic, "main / java");
        assert_eq!(dao.language, "java");
        assert!(!dao.cards.is_empty());
        assert_eq!(files[0].module_name, prettify(root.file_name().unwrap().to_str().unwrap()));

        let mut conn = db::open_in_memory().unwrap();
        let summary = import(&mut conn, &files, "test-origin");
        assert_eq!(summary.markdown_notes, 3, "el mismo contenido en otro módulo sí se importa");
        assert_eq!(summary.code_files, 2);
        assert_eq!(summary.duplicates_skipped, 1, "copia.md repite contenido en el mismo módulo");
        assert!(summary.flashcards >= 4, "{summary:?}");
        assert_eq!(summary.modules_created.len(), 3);

        // Reimportar sin cambios no duplica nada.
        let again = import(&mut conn, &files, "test-origin");
        assert_eq!(again.duplicates_skipped, 6);
        assert_eq!(again.flashcards, 0);
        assert_eq!(again.notes_updated, 0);
        assert!(again.modules_created.is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    const DAO_V1: &str = "public class Dao {\n    /** Cuenta las filas de la tabla. */\n    public int count() {\n        return 0;\n    }\n\n    /** Borra todas las filas. */\n    public void clear() {\n        run(\"x\");\n    }\n}\n";
    const DAO_V2: &str = "public class Dao {\n    /** Cuenta las filas de la tabla. */\n    public int count() {\n        return 0;\n    }\n\n    /** Vacía la tabla con TRUNCATE. */\n    public void clear() {\n        run(\"TRUNCATE\");\n    }\n}\n";

    fn dao(content: &str) -> Vec<ParsedFile> {
        vec![parse_file(Path::new("ad/Dao.java"), "Root", content.to_string()).unwrap()]
    }

    #[test]
    fn reimport_updates_changed_files_and_keeps_review_history() {
        let mut conn = db::open_in_memory().unwrap();
        let first = import(&mut conn, &dao(DAO_V1), "repo");
        assert_eq!(first.code_files, 1);
        let cards_v1 = count(&conn, "SELECT COUNT(*) FROM flashcards");
        assert!(cards_v1 >= 4, "dos métodos × (doc→código + código→propósito): {cards_v1}");

        // Se repasa una tarjeta de `clear` (que cambiará) y otra de `count` (que no).
        let reviewed_clear: i64 = conn
            .query_row("SELECT id FROM flashcards WHERE back LIKE '%clear()%' ORDER BY id LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let reviewed_count: i64 = conn
            .query_row("SELECT id FROM flashcards WHERE back LIKE '%count()%' ORDER BY id LIMIT 1", [], |r| r.get(0))
            .unwrap();
        crate::commands::flashcards::apply_review(&mut conn, reviewed_clear, 2).unwrap();
        crate::commands::flashcards::apply_review(&mut conn, reviewed_count, 2).unwrap();

        let second = import(&mut conn, &dao(DAO_V2), "repo");
        assert_eq!(second.notes_updated, 1);
        assert_eq!(second.code_files, 0, "no se crea un apunte nuevo");
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM notes"), 1);
        let content: String = conn.query_row("SELECT content FROM notes", [], |r| r.get(0)).unwrap();
        assert!(content.contains("TRUNCATE"));

        let stale = |id: i64| -> bool { conn.query_row("SELECT stale FROM flashcards WHERE id = ?1", [id], |r| r.get(0)).unwrap() };
        assert!(stale(reviewed_clear), "repasada y ya no generada → se conserva como obsoleta");
        assert!(!stale(reviewed_count), "repasada y sigue igual → válida");
        assert_eq!(second.cards_marked_stale, 1);
        assert!(second.cards_removed >= 1, "las no repasadas de la versión anterior se sustituyen");
        assert!(count(&conn, "SELECT COUNT(*) FROM flashcards WHERE back LIKE '%TRUNCATE%'") > 0);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM reviews"), 2, "el historial se conserva");

        // Tercera importación idéntica: nada cambia.
        let third = import(&mut conn, &dao(DAO_V2), "repo");
        assert_eq!(third.duplicates_skipped, 1);
        assert_eq!(third.notes_updated + third.flashcards + third.cards_removed, 0);
    }

    #[test]
    fn reimport_respects_local_edits() {
        let mut conn = db::open_in_memory().unwrap();
        import(&mut conn, &dao(DAO_V1), "repo");
        conn.execute("UPDATE notes SET content = 'mi versión', content_hash = 'x', edited_locally = 1", []).unwrap();
        let s = import(&mut conn, &dao(DAO_V2), "repo");
        assert_eq!(s.notes_updated, 0);
        assert_eq!(s.warnings.len(), 1, "{:?}", s.warnings);
        let content: String = conn.query_row("SELECT content FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(content, "mi versión");
        // No vuelve a avisar por el mismo cambio de origen.
        assert!(import(&mut conn, &dao(DAO_V2), "repo").warnings.is_empty());
    }

    #[test]
    fn legacy_notes_are_adopted_and_identical_content_is_not_duplicated() {
        let mut conn = db::open_in_memory().unwrap();
        // Apunte importado antes de la v2: sin source_key.
        import(&mut conn, &dao(DAO_V1), "repo-a");
        conn.execute("UPDATE notes SET source_key = NULL", []).unwrap();
        let adopted = import(&mut conn, &dao(DAO_V1), "repo-a");
        assert_eq!(adopted.duplicates_skipped, 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM notes"), 1);
        let key: String = conn.query_row("SELECT source_key FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(key, "repo-a::ad/Dao.java");

        // Otro origen con el mismo contenido en el mismo módulo → duplicado, no se repite.
        let other = import(&mut conn, &dao(DAO_V1), "repo-b");
        assert_eq!(other.duplicates_skipped, 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM notes"), 1);
    }

    #[test]
    fn decodes_bom_utf16_and_windows_1252() {
        let (s, fb) = decode(b"\xEF\xBB\xBF# T\xC3\xADtulo\r\nx").unwrap();
        assert_eq!(s, "# Título\nx");
        assert!(!fb);
        let (s, fb) = decode(b"// Configuraci\xF3n del a\xF1o").unwrap();
        assert_eq!(s, "// Configuración del año");
        assert!(fb, "no es UTF-8 → Windows-1252");
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("Año".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        assert_eq!(decode(&utf16).unwrap().0, "Año");
        assert!(decode(b"\x89PNG\x00\x00").is_none(), "binario");
    }

    #[test]
    fn bom_does_not_break_titles_or_docs() {
        let root = temp_root("bom");
        write(&root, "m/Doc.md", "\u{feff}# Título real\n\n## Sección\n\nTexto.\n");
        write(&root, "m/Svc.cs", "\u{feff}/// <summary>Servicio.</summary>\npublic class Svc { }\n");
        let files = scan(&root, &normalize_extensions(&[]), &mut vec![]);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].title, "Título real");
        assert!(!files[0].content.starts_with('\u{feff}'));
        assert!(!files[1].cards.is_empty(), "la doc de la primera línea se reconoce");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_can_be_cancelled() {
        let root = temp_root("cancel");
        write(&root, "a.md", "# A\n\n## B\n\nTexto.\n");
        let cancel = AtomicBool::new(true);
        let r = scan_with(&root, &normalize_extensions(&[]), &mut vec![], &cancel, &mut |_, _| {});
        assert!(matches!(r, Err(AppError::Cancelled)));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn normalizes_extensions() {
        assert_eq!(normalize_extensions(&["*.MD".into(), "exe".into()]), vec!["md"]);
        assert_eq!(normalize_extensions(&[]).len(), DEFAULT_EXTENSIONS.len());
    }
}
