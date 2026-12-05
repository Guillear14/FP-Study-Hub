//! Extractor de documentación de código fuente (`.java`, `.kt`, `.cs`, `.sql`).
//!
//! Busca comentarios de documentación (`/** */`, `///`) o comentarios `//` / `--`
//! situados **justo encima** de una declaración clave (clase, método, función,
//! sentencia SQL) y genera dos tipos de tarjeta:
//!
//! 1. `doc_to_code`: comentario → firma/implementación.
//! 2. `code_to_purpose`: fragmento de código → propósito (comentarios internos,
//!    parámetros y retorno).

use std::sync::LazyLock;

use regex::Regex;

use crate::models::CardDraft;

const MAX_BODY_LINES: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Java,
    Kotlin,
    CSharp,
    Sql,
}

impl Lang {
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "java" => Some(Lang::Java),
            "kt" | "kts" => Some(Lang::Kotlin),
            "cs" => Some(Lang::CSharp),
            "sql" => Some(Lang::Sql),
            _ => None,
        }
    }
    /// Identificador usado en BD y en los bloques de código Markdown.
    pub fn id(self) -> &'static str {
        match self {
            Lang::Java => "java",
            Lang::Kotlin => "kotlin",
            Lang::CSharp => "csharp",
            Lang::Sql => "sql",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Lang::Java => "Java",
            Lang::Kotlin => "Kotlin",
            Lang::CSharp => "C#",
            Lang::Sql => "SQL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemKind {
    Class(String),
    Method,
    Sql(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct DocItem {
    pub kind: ItemKind,
    pub name: String,
    pub container: Option<String>,
    pub description: String,
    pub params: Vec<(String, String)>,
    pub returns: Option<String>,
    pub signature: String,
    /// Declaración completa (con cuerpo) sin el comentario de documentación.
    pub body: Option<String>,
    pub inline_comments: Vec<String>,
}

static CLASS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:[\w@]+\s+)*?(class|interface|enum|record|object|struct)\s+([A-Za-z_]\w*)").unwrap()
});
static KT_FUN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:[\w@]+\s+)*fun\s+(?:<[^>]+>\s*)?(?:[\w.<>?]+\.)?([A-Za-z_]\w*)\s*\(").unwrap()
});
static C_METHOD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*((?:[\w\[\]<>?,.]+\s+)+)([A-Za-z_]\w*)\s*\(").unwrap());
static LINE_COMMENT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"//\s?(.*)$").unwrap());
static STRING_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""(?:[^"\\]|\\.)*""#).unwrap());
static JAVADOC_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^@(param|return|returns|throws|exception)\b\s*(.*)$").unwrap());
static INLINE_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{@(?:code|link|linkplain|literal)\s+([^}]*)\}").unwrap());
static HTML_TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</?[a-zA-Z][^>]*>").unwrap());
static XML_SUMMARY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<summary>(.*?)</summary>").unwrap());
static XML_REMARKS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<remarks>(.*?)</remarks>").unwrap());
static XML_PARAM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)<param\s+name="(\w+)"\s*>(.*?)</param>"#).unwrap());
static XML_RETURNS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<returns>(.*?)</returns>").unwrap());
static XML_REF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"<(?:see|paramref|typeparamref)\s+(?:cref|name)="([^"]+)"\s*/>"#).unwrap());
static SQL_CREATE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*CREATE\s+(?:OR\s+REPLACE\s+)?(?:TEMP(?:ORARY)?\s+)?(UNIQUE\s+INDEX|TABLE|VIEW|TRIGGER|PROCEDURE|FUNCTION|INDEX)\s+(?:IF\s+NOT\s+EXISTS\s+)?([\w.`\x22\[\]]+)").unwrap()
});
static WORD_BEGIN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bBEGIN\b").unwrap());

const KEYWORDS: &[&str] = &[
    "return", "new", "else", "throw", "throws", "if", "while", "for", "foreach", "switch", "catch",
    "case", "await", "yield", "do", "try", "using", "lock", "when", "var", "val", "in", "is", "as",
    "typeof", "sizeof", "nameof", "default", "super", "this", "goto", "assert", "import", "package",
];

// ───────────────────────────── API pública ─────────────────────────────

pub fn parse(lang: Lang, src: &str) -> Vec<DocItem> {
    match lang {
        Lang::Sql => parse_sql(src),
        _ => parse_c_like(lang, src),
    }
}

pub fn extract_cards(lang: Lang, src: &str) -> Vec<CardDraft> {
    let mut cards = Vec::new();
    for item in parse(lang, src) {
        cards.extend(item_cards(lang, &item));
    }
    cards
}

// ─────────────────────────── Java / Kotlin / C# ───────────────────────────

struct DocComment {
    description: String,
    params: Vec<(String, String)>,
    returns: Option<String>,
}

fn parse_c_like(lang: Lang, src: &str) -> Vec<DocItem> {
    let lines: Vec<&str> = src.lines().collect();
    let mut items = Vec::new();
    let mut current_class: Option<String> = None;
    let mut i = 0;

    while i < lines.len() {
        let t = lines[i].trim_start();
        let (doc, next) = if t.starts_with("/**") {
            let mut end = i;
            while end < lines.len() && !lines[end].contains("*/") {
                end += 1;
            }
            let end = end.min(lines.len() - 1);
            (Some(parse_javadoc(&lines[i..=end])), end + 1)
        } else if t.starts_with("///") {
            let mut end = i;
            while end < lines.len() && lines[end].trim_start().starts_with("///") {
                end += 1;
            }
            (Some(parse_xml_doc(&lines[i..end])), end)
        } else if t.starts_with("//") {
            let mut end = i;
            while end < lines.len() && lines[end].trim_start().starts_with("//") {
                end += 1;
            }
            (Some(parse_line_comments(&lines[i..end], "//")), end)
        } else {
            if let Some(c) = CLASS_RE.captures(lines[i]) {
                if !t.starts_with('*') {
                    current_class = Some(c[2].to_string());
                }
            }
            i += 1;
            continue;
        };

        let Some(doc) = doc.filter(|d| !d.description.is_empty() || !d.params.is_empty()) else {
            i = next;
            continue;
        };

        // Salta anotaciones/atributos entre el comentario y la declaración.
        let mut j = next;
        while j < lines.len() {
            let l = lines[j].trim_start();
            if l.starts_with('@') || (l.starts_with('[') && l.trim_end().ends_with(']')) {
                j += 1;
            } else {
                break;
            }
        }
        let Some(decl) = lines.get(j) else { break };

        if let Some(item) = declaration(lang, &lines, j, &doc, current_class.as_deref()) {
            if let ItemKind::Class(_) = item.kind {
                current_class = Some(item.name.clone());
            }
            items.push(item);
        } else if let Some(c) = CLASS_RE.captures(decl) {
            current_class = Some(c[2].to_string());
        }
        i = j.max(next);
    }
    items
}

fn declaration(lang: Lang, lines: &[&str], j: usize, doc: &DocComment, container: Option<&str>) -> Option<DocItem> {
    let line = lines[j];
    let trimmed = line.trim_start();
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('*') {
        return None;
    }

    if let Some(c) = CLASS_RE.captures(line) {
        let signature = signature_from(lines, j);
        return Some(DocItem {
            kind: ItemKind::Class(c[1].to_string()),
            name: c[2].to_string(),
            container: None,
            description: doc.description.clone(),
            params: doc.params.clone(),
            returns: None,
            signature,
            body: None,
            inline_comments: vec![],
        });
    }

    let name = match lang {
        Lang::Kotlin => KT_FUN_RE.captures(line).map(|c| c[1].to_string()),
        _ => C_METHOD_RE.captures(line).and_then(|c| {
            let first = c[1].split_whitespace().next().unwrap_or("");
            let name = c[2].to_string();
            if KEYWORDS.contains(&first) || KEYWORDS.contains(&name.as_str()) {
                None
            } else {
                Some(name)
            }
        }),
    }?;

    let signature = signature_from(lines, j);
    let (body, inline_comments) = body_from(lines, j);
    Some(DocItem {
        kind: ItemKind::Method,
        name,
        container: container.map(str::to_string),
        description: doc.description.clone(),
        params: doc.params.clone(),
        returns: doc.returns.clone(),
        signature,
        body,
        inline_comments,
    })
}

/// Firma: desde la línea de declaración hasta `{`, `;` o `=` (máx. 6 líneas).
fn signature_from(lines: &[&str], start: usize) -> String {
    let mut sig = Vec::new();
    for (k, l) in lines.iter().enumerate().skip(start).take(6) {
        let code = strip_line_comment(l);
        if let Some(pos) = code.find('{') {
            sig.push(code[..pos].trim_end().to_string());
            break;
        }
        let t = code.trim_end();
        // Función de expresión (`fun f(x: Int): Int = x * 2`): corta antes del `=`.
        let after_parens = t.rfind(')').unwrap_or(0);
        if let Some(eq) = t[after_parens..].find(" = ") {
            sig.push(t[..after_parens + eq].to_string());
            break;
        }
        sig.push(t.to_string());
        if t.ends_with(';') || (t.ends_with(')') && !next_is_continuation(lines, k + 1)) {
            break;
        }
    }
    dedent(&sig.join("\n")).trim().to_string()
}

fn next_is_continuation(lines: &[&str], idx: usize) -> bool {
    lines.get(idx).map(|l| {
        let t = l.trim_start();
        t.starts_with('{') || t.starts_with(':') || t.starts_with("throws") || t.starts_with("where")
    }).unwrap_or(false)
}

/// Cuerpo con llaves balanceadas (ignorando cadenas y comentarios) + comentarios internos.
fn body_from(lines: &[&str], start: usize) -> (Option<String>, Vec<String>) {
    let mut depth: i32 = 0;
    let mut opened = false;
    let mut collected: Vec<&str> = Vec::new();
    let mut comments = Vec::new();
    let mut truncated = false;

    for (k, l) in lines.iter().enumerate().skip(start) {
        let no_strings = STRING_RE.replace_all(l, "\"\"");
        if k > start {
            if let Some(c) = LINE_COMMENT_RE.captures(&no_strings) {
                let text = c[1].trim().to_string();
                if !text.is_empty() {
                    comments.push(text);
                }
            }
        }
        let code = strip_line_comment(&no_strings);
        for ch in code.chars() {
            match ch {
                '{' => {
                    depth += 1;
                    opened = true;
                }
                '}' => depth -= 1,
                _ => {}
            }
        }
        if collected.len() < MAX_BODY_LINES {
            collected.push(l);
        } else {
            truncated = true;
        }
        if opened && depth <= 0 {
            break;
        }
        // Funciones de expresión (Kotlin `= ...`) o métodos abstractos.
        if !opened && (code.trim_end().ends_with(';') || (k == start && code.contains(" = "))) {
            break;
        }
        if !opened && k > start + 6 {
            return (None, comments);
        }
    }
    let mut body = dedent(&collected.join("\n"));
    if truncated {
        body.push_str("\n    // …");
    }
    (Some(body.trim_end().to_string()), comments)
}

/// Quita un comentario `//` final respetando los literales de cadena.
fn strip_line_comment(l: &str) -> String {
    let mut in_str = false;
    let mut prev = '\0';
    for (i, ch) in l.char_indices() {
        if ch == '"' && prev != '\\' {
            in_str = !in_str;
        } else if !in_str && ch == '/' && l[i + 1..].starts_with('/') {
            return l[..i].to_string();
        }
        prev = ch;
    }
    l.to_string()
}

fn parse_javadoc(block: &[&str]) -> DocComment {
    let mut desc = Vec::new();
    let mut params = Vec::new();
    let mut returns = None;
    for raw in block {
        let mut l = raw.trim();
        l = l.trim_start_matches("/**").trim_end_matches("*/").trim();
        l = l.trim_start_matches('*').trim();
        if l.is_empty() {
            continue;
        }
        let l = clean_doc_text(l);
        if let Some(c) = JAVADOC_TAG_RE.captures(&l) {
            let rest = c[2].trim();
            match &c[1] {
                "param" => {
                    let mut parts = rest.splitn(2, char::is_whitespace);
                    let name = parts.next().unwrap_or("").to_string();
                    params.push((name, parts.next().unwrap_or("").trim().to_string()));
                }
                "return" | "returns" => returns = Some(rest.to_string()),
                _ => desc.push(format!("Lanza {rest}")),
            }
        } else if !l.starts_with('@') {
            desc.push(l);
        }
    }
    DocComment { description: desc.join(" ").trim().to_string(), params, returns }
}

fn parse_xml_doc(block: &[&str]) -> DocComment {
    let text: String = block
        .iter()
        .map(|l| l.trim_start().trim_start_matches("///").trim())
        .collect::<Vec<_>>()
        .join(" ");
    let text = XML_REF_RE.replace_all(&text, "`$1`").to_string();
    let grab = |re: &Regex| re.captures(&text).map(|c| clean_doc_text(c[1].trim()));
    let mut description = grab(&XML_SUMMARY_RE).unwrap_or_else(|| clean_doc_text(&text));
    if let Some(r) = grab(&XML_REMARKS_RE) {
        description = format!("{description} {r}");
    }
    let params = XML_PARAM_RE
        .captures_iter(&text)
        .map(|c| (c[1].to_string(), clean_doc_text(c[2].trim())))
        .collect();
    DocComment { description: description.trim().to_string(), params, returns: grab(&XML_RETURNS_RE) }
}

fn parse_line_comments(block: &[&str], marker: &str) -> DocComment {
    let description = block
        .iter()
        .map(|l| l.trim_start().trim_start_matches(marker).trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    DocComment { description, params: vec![], returns: None }
}

fn clean_doc_text(s: &str) -> String {
    let s = INLINE_TAG_RE.replace_all(s, "`$1`");
    let s = s.replace("<c>", "`").replace("</c>", "`");
    HTML_TAG_RE.replace_all(&s, "").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn dedent(s: &str) -> String {
    let min = s
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    s.lines().map(|l| if l.len() >= min { &l[min..] } else { l.trim_start() }).collect::<Vec<_>>().join("\n")
}

// ───────────────────────────────── SQL ─────────────────────────────────

fn parse_sql(src: &str) -> Vec<DocItem> {
    let mut items = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    let mut stmt: Vec<&str> = Vec::new();
    let mut inline: Vec<String> = Vec::new();
    let mut in_block_comment = false;
    let mut block_kind = false;

    let lines: Vec<&str> = src.lines().collect();
    let mut idx = 0;
    while idx < lines.len() {
        let line = lines[idx];
        idx += 1;
        let t = line.trim();

        if stmt.is_empty() {
            if in_block_comment {
                let text = t.trim_end_matches("*/").trim_start_matches('*').trim();
                if !text.is_empty() {
                    pending.push(text.to_string());
                }
                if t.contains("*/") {
                    in_block_comment = false;
                }
                continue;
            }
            if t.is_empty() {
                pending.clear();
                continue;
            }
            if t.to_ascii_uppercase().starts_with("DELIMITER") {
                continue;
            }
            if let Some(c) = t.strip_prefix("--") {
                let c = c.trim();
                if !c.is_empty() && !c.chars().all(|ch| ch == '-' || ch == '=') {
                    pending.push(c.to_string());
                }
                continue;
            }
            if t.starts_with("/*") {
                let text = t.trim_start_matches("/*").trim_end_matches("*/").trim_start_matches('*').trim();
                if !text.is_empty() {
                    pending.push(text.to_string());
                }
                in_block_comment = !t.contains("*/");
                continue;
            }
            let upper = t.to_ascii_uppercase();
            block_kind = upper.starts_with("CREATE")
                && (upper.contains("TRIGGER") || upper.contains("PROCEDURE") || upper.contains("FUNCTION"));
        }

        // Dentro de una sentencia.
        let (code, comment) = split_sql_comment(line);
        if let Some(c) = comment.filter(|c| !c.is_empty()) {
            inline.push(c);
        }
        stmt.push(line);
        let ct = code.trim_end();
        let ends = if block_kind {
            let u = ct.trim_start().to_ascii_uppercase();
            let has_begin = stmt.iter().any(|l| WORD_BEGIN_RE.is_match(l));
            (u.starts_with("END") && (u.ends_with(';') || u.ends_with("$$") || u.ends_with("//") || u == "END"))
                || (!has_begin && ct.ends_with(';'))
        } else {
            ct.ends_with(';')
        };
        if ends || idx == lines.len() {
            if let Some(item) = sql_item(&stmt, &pending, &inline) {
                items.push(item);
            }
            stmt.clear();
            inline.clear();
            pending.clear();
        }
    }
    items
}

/// Separa `código -- comentario` ignorando `--` dentro de literales '...'.
fn split_sql_comment(line: &str) -> (String, Option<String>) {
    let mut in_str = false;
    let bytes: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            '\'' => in_str = !in_str,
            '-' if !in_str && bytes.get(i + 1) == Some(&'-') => {
                let code: String = bytes[..i].iter().collect();
                let comment: String = bytes[i + 2..].iter().collect();
                return (code, Some(comment.trim().to_string()));
            }
            _ => {}
        }
        i += 1;
    }
    (line.to_string(), None)
}

fn sql_item(stmt: &[&str], pending: &[String], inline: &[String]) -> Option<DocItem> {
    let full = dedent(&stmt.join("\n")).trim().to_string();
    let first = full.lines().next().unwrap_or("").trim().to_ascii_uppercase();
    let (kind, name) = if let Some(c) = SQL_CREATE_RE.captures(&full) {
        let k = c[1].to_ascii_uppercase().split_whitespace().collect::<Vec<_>>().join(" ");
        (format!("CREATE {k}"), c[2].trim_matches(['`', '"', '[', ']']).to_string())
    } else {
        let kw = first.split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("").to_string();
        if !["SELECT", "WITH", "INSERT", "UPDATE", "DELETE", "ALTER", "MERGE", "GRANT", "DROP"].contains(&kw.as_str()) {
            return None;
        }
        let has_join = full.to_ascii_uppercase().split_whitespace().any(|w| w == "JOIN");
        let k = if (kw == "SELECT" || kw == "WITH") && has_join {
            "SELECT con JOIN".to_string()
        } else if kw == "WITH" {
            "SELECT (CTE)".to_string()
        } else {
            kw.clone()
        };
        (k, kw.to_lowercase())
    };
    let description = pending.join(" ").trim().to_string();
    if description.is_empty() && inline.is_empty() {
        return None;
    }
    let signature = full.lines().next().unwrap_or("").trim().to_string();
    Some(DocItem {
        kind: ItemKind::Sql(kind),
        name,
        container: None,
        description,
        params: vec![],
        returns: None,
        signature,
        body: Some(full),
        inline_comments: inline.to_vec(),
    })
}

/// Elimina comentarios `--` y `//` de un fragmento para usarlo como pregunta.
fn strip_comments(lang: Lang, code: &str) -> String {
    code.lines()
        .filter_map(|l| {
            let stripped = if lang == Lang::Sql { split_sql_comment(l).0 } else { strip_line_comment(l) };
            let had_comment = stripped.len() != l.len();
            if had_comment && stripped.trim().is_empty() {
                None
            } else {
                Some(stripped.trim_end().to_string())
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ──────────────────────────── Tarjetas ────────────────────────────

fn item_cards(lang: Lang, item: &DocItem) -> Vec<CardDraft> {
    let fence = lang.id();
    let label = lang.label();
    let mut cards = Vec::new();

    let (what, question) = match &item.kind {
        ItemKind::Class(k) => (format!("{k} `{}`", item.name), "¿Cómo se declara?".to_string()),
        ItemKind::Method => {
            let owner = item.container.as_ref().map(|c| format!(" de `{c}`")).unwrap_or_default();
            (format!("método{owner}"), "Escribe su firma e implementación.".to_string())
        }
        ItemKind::Sql(k) => (k.clone(), "Escribe la sentencia SQL.".to_string()),
    };

    let mut details = String::new();
    if !item.params.is_empty() {
        details.push_str("\n\n**Parámetros:**\n");
        for (n, d) in &item.params {
            details.push_str(&format!("- `{n}`: {d}\n"));
        }
    }
    if let Some(r) = &item.returns {
        details.push_str(&format!("\n**Devuelve:** {r}\n"));
    }

    if !item.description.is_empty() {
        let answer = item.body.as_deref().unwrap_or(&item.signature);
        cards.push(CardDraft {
            front: format!("**{label}** · {what}\n\n> {}\n\n{question}", item.description),
            back: format!("```{fence}\n{answer}\n```{details}"),
            language: fence.to_string(),
            card_type: "doc_to_code".into(),
        });
    }

    // Tarjeta inversa: solo para fragmentos con cuerpo que explicar.
    let explainable = matches!(item.kind, ItemKind::Method)
        || matches!(&item.kind, ItemKind::Sql(k) if !k.starts_with("CREATE TABLE") && !k.contains("INDEX"));
    if let (true, Some(body)) = (explainable, item.body.as_deref()) {
        if !item.inline_comments.is_empty() || !item.description.is_empty() {
            let mut back = String::new();
            if !item.description.is_empty() {
                back.push_str(&item.description);
            }
            back.push_str(&details);
            if !item.inline_comments.is_empty() {
                back.push_str("\n\n**Pasos clave:**\n");
                for c in &item.inline_comments {
                    back.push_str(&format!("- {c}\n"));
                }
            }
            let kind_name = match &item.kind {
                ItemKind::Sql(_) => "esta sentencia SQL",
                _ if lang == Lang::Kotlin => "esta función Kotlin",
                _ => "este método",
            };
            cards.push(CardDraft {
                front: format!("¿Qué hace {kind_name} ({label})?\n\n```{fence}\n{}\n```", strip_comments(lang, body)),
                back: back.trim().to_string(),
                language: fence.to_string(),
                card_type: "code_to_purpose".into(),
            });
        }
    }
    cards
}

// ───────────────────────────────── Tests ─────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const JAVA: &str = r#"
package dam.ad;

/**
 * DAO de alumnos que usa JDBC puro.
 */
public class AlumnoDao {

    /**
     * Busca un alumno por su identificador usando un {@code PreparedStatement}.
     * @param id clave primaria del alumno
     * @return el alumno o {@code null} si no existe
     * @throws SQLException si falla la consulta
     */
    @Override
    public Alumno findById(int id) throws SQLException {
        // Consulta parametrizada para evitar inyección SQL
        String sql = "SELECT * FROM alumno WHERE id = ?"; // no concatenar
        try (PreparedStatement ps = conn.prepareStatement(sql)) {
            ps.setInt(1, id);
            if (true) { return map(ps.executeQuery()); }
        }
        return null;
    }

    public void sinDocumentar() {
        // comentario interno que no es doc
        return helper(1);
    }
}
"#;

    const KOTLIN: &str = r#"
/** Repositorio de notas en Room. */
class NotaRepository(private val dao: NotaDao) {
    /**
     * Inserta una nota en segundo plano.
     * @param nota entidad a guardar
     */
    suspend fun guardar(nota: Nota) {
        // Room exige ejecutar fuera del hilo principal
        withContext(Dispatchers.IO) { dao.insert(nota) }
    }

    // Calcula la media de las notas
    fun media(notas: List<Double>): Double = notas.average()
}
"#;

    const CSHARP: &str = r#"
namespace Dam.Di
{
    /// <summary>ViewModel principal siguiendo MVVM.</summary>
    public class MainViewModel : INotifyPropertyChanged
    {
        /// <summary>
        /// Notifica a la vista que una propiedad cambió.
        /// </summary>
        /// <param name="name">Nombre de la propiedad</param>
        [MethodImpl(MethodImplOptions.NoInlining)]
        protected void OnPropertyChanged(string name)
        {
            // Dispara el evento solo si hay suscriptores
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
        }
    }
}
"#;

    const SQL: &str = r#"
-- Tabla de alumnos matriculados
CREATE TABLE alumno (
    id INT PRIMARY KEY,
    nombre VARCHAR(80) NOT NULL -- nombre completo
);

-- Alumnos con su ciclo: ejemplo de INNER JOIN
SELECT a.nombre, c.nombre AS ciclo
FROM alumno a
JOIN ciclo c ON c.id = a.ciclo_id -- solo los que tienen ciclo
WHERE c.nombre = 'DAM--2';

SELECT 1;

-- Auditoría de cambios de nota
CREATE TRIGGER trg_nota_audit
AFTER UPDATE ON nota
FOR EACH ROW
BEGIN
    INSERT INTO auditoria(nota_id, antes, despues) VALUES (OLD.id, OLD.valor, NEW.valor);
END;
"#;

    #[test]
    fn java_doc_to_signature() {
        let items = parse(Lang::Java, JAVA);
        let names: Vec<_> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["AlumnoDao", "findById"], "{items:#?}");

        let m = &items[1];
        assert_eq!(m.container.as_deref(), Some("AlumnoDao"));
        assert_eq!(m.signature, "public Alumno findById(int id) throws SQLException");
        assert!(m.description.contains("`PreparedStatement`"));
        assert!(m.description.contains("Lanza SQLException"));
        assert_eq!(m.params, vec![("id".to_string(), "clave primaria del alumno".to_string())]);
        assert_eq!(m.returns.as_deref(), Some("el alumno o `null` si no existe"));
        let body = m.body.as_ref().unwrap();
        assert!(body.trim_end().ends_with('}') && body.contains("return null;"));
        assert_eq!(m.inline_comments, vec!["Consulta parametrizada para evitar inyección SQL", "no concatenar"]);

        let cards = extract_cards(Lang::Java, JAVA);
        let d2c = cards.iter().find(|c| c.card_type == "doc_to_code" && c.front.contains("AlumnoDao`")).unwrap();
        assert!(d2c.back.contains("```java"));
        let c2p = cards.iter().find(|c| c.card_type == "code_to_purpose").unwrap();
        assert!(!c2p.front.contains("no concatenar"), "el anverso no debe revelar los comentarios");
        assert!(c2p.back.contains("Pasos clave"));
    }

    #[test]
    fn kotlin_kdoc_and_line_comments() {
        let items = parse(Lang::Kotlin, KOTLIN);
        let names: Vec<_> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["NotaRepository", "guardar", "media"]);
        assert_eq!(items[1].signature, "suspend fun guardar(nota: Nota)");
        assert_eq!(items[1].inline_comments, vec!["Room exige ejecutar fuera del hilo principal"]);
        assert_eq!(items[2].description, "Calcula la media de las notas");
        assert!(items[2].body.as_ref().unwrap().contains("notas.average()"));
    }

    #[test]
    fn csharp_xml_doc_with_attribute() {
        let items = parse(Lang::CSharp, CSHARP);
        let names: Vec<_> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["MainViewModel", "OnPropertyChanged"]);
        let m = &items[1];
        assert_eq!(m.description, "Notifica a la vista que una propiedad cambió.");
        assert_eq!(m.params, vec![("name".to_string(), "Nombre de la propiedad".to_string())]);
        assert_eq!(m.container.as_deref(), Some("MainViewModel"));
        assert_eq!(m.signature, "protected void OnPropertyChanged(string name)");
    }

    #[test]
    fn sql_statements_and_triggers() {
        let items = parse(Lang::Sql, SQL);
        let kinds: Vec<_> = items
            .iter()
            .map(|i| match &i.kind {
                ItemKind::Sql(k) => k.as_str(),
                _ => "?",
            })
            .collect();
        assert_eq!(kinds, vec!["CREATE TABLE", "SELECT con JOIN", "CREATE TRIGGER"], "{items:#?}");
        assert_eq!(items[0].name, "alumno");
        assert_eq!(items[1].inline_comments, vec!["solo los que tienen ciclo"]);
        assert!(items[1].body.as_ref().unwrap().contains("'DAM--2'"), "-- dentro de literal no es comentario");
        assert!(items[2].body.as_ref().unwrap().trim_end().ends_with("END;"));

        let cards = extract_cards(Lang::Sql, SQL);
        assert!(cards.iter().any(|c| c.card_type == "doc_to_code" && c.front.contains("CREATE TRIGGER")));
        let explain = cards.iter().find(|c| c.card_type == "code_to_purpose" && c.front.contains("JOIN")).unwrap();
        assert!(!explain.front.contains("solo los que tienen ciclo"));
        // CREATE TABLE no genera tarjeta inversa
        assert!(!cards.iter().any(|c| c.card_type == "code_to_purpose" && c.front.contains("CREATE TABLE")));
    }

    #[test]
    fn extension_mapping() {
        assert_eq!(Lang::from_extension("KT"), Some(Lang::Kotlin));
        assert_eq!(Lang::from_extension("cs").map(Lang::label), Some("C#"));
        assert_eq!(Lang::from_extension("md"), None);
    }
}
