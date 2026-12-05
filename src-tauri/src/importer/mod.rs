//! Importador: escanea una carpeta (local o clonada), crea apuntes navegables y
//! genera flashcards deterministas (y opcionalmente con IA).

pub mod ai;
pub mod code_parser;
pub mod git;
pub mod markdown;

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path};

use rusqlite::{params, Connection, OptionalExtension};
use walkdir::{DirEntry, WalkDir};

use crate::db::{insert_card, sha256};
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

/// Recorre `root` y analiza los archivos con las extensiones pedidas.
///
/// Las subcarpetas de primer nivel se convierten en módulos; los archivos sueltos
/// en la raíz van a un módulo con el nombre de la carpeta raíz.
pub fn scan(root: &Path, extensions: &[String], warnings: &mut Vec<String>) -> Vec<ParsedFile> {
    let root_name = root
        .file_name()
        .and_then(|n| n.to_str())
        .map(prettify)
        .unwrap_or_else(|| "Importado".into());
    let mut files = Vec::new();

    for entry in WalkDir::new(root).follow_links(false).into_iter().filter_entry(|e| !is_ignored_dir(e)) {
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
        match entry.metadata() {
            Ok(m) if m.len() > MAX_FILE_BYTES => {
                warnings.push(format!("{rel_str}: omitido (más de 512 KB)"));
                continue;
            }
            Err(e) => {
                warnings.push(format!("{rel_str}: {e}"));
                continue;
            }
            _ => {}
        }
        let content = match std::fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).replace("\r\n", "\n"),
            Err(e) => {
                warnings.push(format!("{rel_str}: {e}"));
                continue;
            }
        };
        if content.trim().is_empty() {
            continue;
        }

        let parts: Vec<String> = rel
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect();
        let module_name = if parts.len() > 1 { prettify(&parts[0]) } else { root_name.clone() };
        let topic = if parts.len() > 2 {
            let dirs = &parts[1..parts.len() - 1];
            dirs[dirs.len().saturating_sub(2)..].join(" / ")
        } else {
            "General".to_string()
        };
        let file_name = parts.last().cloned().unwrap_or_default();
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(&file_name).to_string();

        let (kind, language, title, cards) = if ext == "md" {
            let title = markdown::title(&content).unwrap_or_else(|| prettify(&stem));
            ("markdown", "markdown".to_string(), title, markdown::extract_cards(&content))
        } else {
            let Some(lang) = Lang::from_extension(&ext) else { continue };
            ("code", lang.id().to_string(), file_name.clone(), code_parser::extract_cards(lang, &content))
        };

        files.push(ParsedFile {
            hash: sha256(&[&content]),
            rel_path: rel_str,
            module_name,
            topic,
            title,
            kind,
            language,
            content,
            cards,
        });
    }
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    files
}

/// Hashes de los archivos que ya existen en la BD (para saltar la IA en duplicados).
pub fn existing_hashes(conn: &Connection, files: &[ParsedFile]) -> AppResult<HashSet<String>> {
    let mut stmt = conn.prepare("SELECT 1 FROM notes WHERE content_hash = ?1")?;
    let mut out = HashSet::new();
    for f in files {
        if stmt.exists([&f.hash])? {
            out.insert(f.hash.clone());
        }
    }
    Ok(out)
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
            let color = MODULE_COLORS[count as usize % MODULE_COLORS.len()];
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

/// Guarda apuntes y tarjetas en una única transacción.
pub fn persist(
    conn: &mut Connection,
    files: &[ParsedFile],
    ai_cards: &HashMap<usize, Vec<CardDraft>>,
    target_module_id: Option<i64>,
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
    let mut used: Vec<String> = Vec::new();

    for (idx, f) in files.iter().enumerate() {
        let module_id = match target_module_id {
            Some(id) => id,
            None => resolve_module(&tx, &f.module_name, &mut cache, summary)?,
        };
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO notes (module_id, title, topic, kind, language, content, source_path, content_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![module_id, f.title, f.topic, f.kind, f.language, f.content, f.rel_path, f.hash],
        )?;
        if inserted == 0 {
            summary.duplicates_skipped += 1;
            continue;
        }
        let note_id = tx.last_insert_rowid();
        if f.kind == "markdown" {
            summary.markdown_notes += 1;
        } else {
            summary.code_files += 1;
        }
        let module_name: String = tx.query_row("SELECT name FROM modules WHERE id = ?1", [module_id], |r| r.get(0))?;
        if !used.contains(&module_name) {
            used.push(module_name);
        }
        for card in &f.cards {
            if insert_card(&tx, module_id, Some(note_id), card, "import")? {
                summary.flashcards += 1;
            }
        }
        for card in ai_cards.get(&idx).into_iter().flatten() {
            if insert_card(&tx, module_id, Some(note_id), card, "ai")? {
                summary.ai_flashcards += 1;
            }
        }
    }
    tx.commit()?;
    summary.modules_used = used;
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

    #[test]
    fn scans_maps_modules_and_dedups() {
        let root = std::env::temp_dir().join(format!("fpsh-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        write(&root, "README.md", "# Repo\n\n## Uso\n\nClona y estudia.\n");
        write(&root, "acceso-datos/tema1/jdbc.md", "# JDBC\n\n## Driver\n\nCarga el driver JDBC.\n");
        write(
            &root,
            "acceso-datos/src/main/java/Dao.java",
            "public class Dao {\n    /** Cuenta filas. */\n    public int count() {\n        return 0;\n    }\n}\n",
        );
        write(&root, "acceso-datos/target/Gen.java", "/** no */\nclass Gen {}\n");
        write(&root, "acceso-datos/node_modules/x.md", "# ignorado");
        write(&root, "bbdd/consultas.sql", "-- Todos los alumnos\nSELECT * FROM alumno;\n");
        write(&root, "bbdd/copia.md", "# JDBC\n\n## Driver\n\nCarga el driver JDBC.\n"); // duplicado
        write(&root, "notas.txt", "ignorado por extensión");

        let mut warnings = vec![];
        let exts = normalize_extensions(&["*.md".into(), ".java".into(), "sql".into()]);
        let files = scan(&root, &exts, &mut warnings);
        let rels: Vec<_> = files.iter().map(|f| f.rel_path.as_str()).collect();
        assert_eq!(
            rels,
            vec![
                "README.md",
                "acceso-datos/src/main/java/Dao.java",
                "acceso-datos/tema1/jdbc.md",
                "bbdd/consultas.sql",
                "bbdd/copia.md"
            ]
        );
        let dao = &files[1];
        assert_eq!(dao.module_name, "Acceso datos");
        assert_eq!(dao.topic, "main / java");
        assert_eq!(dao.language, "java");
        assert!(!dao.cards.is_empty());
        assert_eq!(files[0].module_name, prettify(root.file_name().unwrap().to_str().unwrap()));

        let mut conn = db::open_in_memory().unwrap();
        let mut summary = ImportSummary::default();
        persist(&mut conn, &files, &HashMap::new(), None, &mut summary).unwrap();
        assert_eq!(summary.markdown_notes, 2);
        assert_eq!(summary.code_files, 2);
        assert_eq!(summary.duplicates_skipped, 1);
        assert!(summary.flashcards >= 4, "{summary:?}");
        assert_eq!(summary.modules_created.len(), 3);

        // Reimportar no duplica nada.
        let mut again = ImportSummary::default();
        persist(&mut conn, &files, &HashMap::new(), None, &mut again).unwrap();
        assert_eq!(again.duplicates_skipped, 5);
        assert_eq!(again.flashcards, 0);
        assert!(again.modules_created.is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn normalizes_extensions() {
        assert_eq!(normalize_extensions(&["*.MD".into(), "exe".into()]), vec!["md"]);
        assert_eq!(normalize_extensions(&[]).len(), DEFAULT_EXTENSIONS.len());
    }
}
