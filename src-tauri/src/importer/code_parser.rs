//! Extractor de documentación de código fuente (`.java`, `.kt`, `.cs`, `.sql`).
//!
//! Busca comentarios de documentación (`/** */`, `///`) o comentarios `//` / `--`
//! situados **justo encima** de una declaración clave (clase, método, función,
//! sentencia SQL) y genera dos tipos de tarjeta:
//!
//! 1. `doc_to_code`: comentario → firma/implementación.
//! 2. `code_to_purpose`: fragmento de código → propósito (comentarios internos,
//!    parámetros y retorno).
//!
//! ## Robustez
//! Antes de buscar declaraciones, un **lexer con estado** enmascara cadenas
//! (`"…"`, text blocks `"""…"""`, verbatim `@"…"` de C#), literales de carácter
//! (`'{'`) y comentarios (`//`, `/* */`, anidados en Kotlin), conservando la longitud
//! en bytes de cada línea. Así las llaves, `//` o `"` dentro de literales no rompen
//! el recuento de llaves ni la detección de comentarios, y el código comentado no
//! se confunde con código real. Para SQL hay un escáner propio que entiende
//! `BEGIN … END` anidados (`END IF`, `END LOOP`…), `DELIMITER`, `$$` y `GO`.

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

// Las regex se aplican sobre líneas ya enmascaradas (sin literales ni comentarios).
// `enum class X` (Kotlin) y `record struct X` (C#): el segundo término es parte del tipo.
static CLASS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:[\w-]+\s+)*?(class|interface|enum|record|object|struct)\s+(?:(?:class|struct|interface)\s+)?([A-Za-z_]\w*)")
        .unwrap()
});
static KT_FUN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:[\w]+\s+)*fun\s+(?:<.+?>\s*)?(?:[\w.<>?]+\.)?([A-Za-z_]\w*)\s*\(").unwrap()
});
static C_METHOD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*((?:[\w\[\]<>?,.]+\s+)+)([A-Za-z_]\w*)\s*(?:<[^()]*>)?\s*\(").unwrap());
/// Anotaciones Java/Kotlin al inicio de línea: `@Override`, `@Table(name = "x")`, `@field:Json("a")`.
static JVM_ANNOTATIONS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:@[\w.:]+(?:\s*\((?:[^()]|\([^()]*\))*\))?\s*)*").unwrap());
/// Atributos C# al inicio de línea: `[HttpGet("x")]`, `[Fact, Trait("a", "b")]`.
static CS_ATTRIBUTES_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:\[(?:[^\[\]]|\[[^\]]*\])*\]\s*)*").unwrap());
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
    Regex::new(r"(?i)^\s*CREATE\s+(?:OR\s+REPLACE\s+)?(?:DEFINER\s*=\s*\S+\s+)?(?:TEMP(?:ORARY)?\s+)?(UNIQUE\s+INDEX|TABLE|VIEW|TRIGGER|PROCEDURE|FUNCTION|INDEX|EVENT)\s+(?:IF\s+NOT\s+EXISTS\s+)?([\w.`\x22\[\]]+)").unwrap()
});
/// Sentencias cuyo cuerpo `BEGIN … END` contiene `;` que no terminan la sentencia.
static SQL_BLOCK_HEAD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)^\s*(?:CREATE\s+(?:OR\s+REPLACE\s+)?(?:DEFINER\s*=\s*\S+\s+)?(?:PROCEDURE|FUNCTION|TRIGGER|EVENT|PACKAGE)\b|DECLARE\b|DO\b)").unwrap()
});
static SQL_DOLLAR_TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\$[A-Za-z_]*\$").unwrap());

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

// ─────────────────────────── Lexer Java / Kotlin / C# ───────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lex {
    Code,
    /// Comentario de bloque; el número es la profundidad (Kotlin los anida).
    Block(u32),
    Str,
    Char,
    /// `"""…"""`: text block de Java, raw string de Kotlin o de C# 11.
    TextBlock,
    /// `@"…"` de C# (las comillas se escapan duplicándolas).
    Verbatim,
}

/// Fuente enmascarada línea a línea. `code[i]` tiene exactamente los mismos bytes que
/// la línea original, con literales y comentarios sustituidos por espacios (las
/// comillas delimitadoras se conservan).
struct Lexed {
    code: Vec<String>,
    /// La línea empieza fuera de cualquier comentario o literal multilínea.
    starts_in_code: Vec<bool>,
    /// Texto del comentario `//` de cada línea, si lo hay.
    comments: Vec<Option<String>>,
}

fn push_blank(out: &mut String, c: char) {
    for _ in 0..c.len_utf8() {
        out.push(' ');
    }
}

fn lex_c_like(lang: Lang, src: &str) -> Lexed {
    let mut state = Lex::Code;
    let mut lexed = Lexed { code: Vec::new(), starts_in_code: Vec::new(), comments: Vec::new() };

    for line in src.lines() {
        lexed.starts_in_code.push(state == Lex::Code);
        let mut code = String::with_capacity(line.len());
        let mut comment = None;
        let chars: Vec<(usize, char)> = line.char_indices().collect();
        let mut k = 0;
        while k < chars.len() {
            let (pos, c) = chars[k];
            let rest = &line[pos..];
            match state {
                Lex::Code => {
                    if rest.starts_with("//") {
                        comment = Some(rest.trim_start_matches('/').trim().to_string());
                        code.push_str(&" ".repeat(rest.len()));
                        break;
                    } else if rest.starts_with("/*") {
                        state = Lex::Block(1);
                        code.push_str("  ");
                        k += 2;
                    } else if rest.starts_with("\"\"\"") {
                        state = Lex::TextBlock;
                        code.push_str("\"\"\"");
                        k += 3;
                    } else if c == '"' {
                        let prev = code.trim_end_matches('"');
                        let verbatim = lang == Lang::CSharp
                            && (prev.ends_with('@') || prev.ends_with("@$") || prev.ends_with("$@"));
                        state = if verbatim { Lex::Verbatim } else { Lex::Str };
                        code.push('"');
                        k += 1;
                    } else if c == '\'' {
                        state = Lex::Char;
                        code.push('\'');
                        k += 1;
                    } else {
                        code.push(c);
                        k += 1;
                    }
                }
                Lex::Block(depth) => {
                    if rest.starts_with("*/") {
                        state = if depth <= 1 { Lex::Code } else { Lex::Block(depth - 1) };
                        code.push_str("  ");
                        k += 2;
                    } else if lang == Lang::Kotlin && rest.starts_with("/*") {
                        state = Lex::Block(depth + 1);
                        code.push_str("  ");
                        k += 2;
                    } else {
                        push_blank(&mut code, c);
                        k += 1;
                    }
                }
                Lex::Str | Lex::Char | Lex::TextBlock => {
                    let closes = match state {
                        Lex::Str => c == '"',
                        Lex::Char => c == '\'',
                        _ => rest.starts_with("\"\"\""),
                    };
                    if c == '\\' {
                        push_blank(&mut code, c);
                        if let Some(&(_, next)) = chars.get(k + 1) {
                            push_blank(&mut code, next);
                        }
                        k += 2;
                    } else if closes && state == Lex::TextBlock {
                        state = Lex::Code;
                        code.push_str("\"\"\"");
                        k += 3;
                    } else if closes {
                        state = Lex::Code;
                        code.push(c);
                        k += 1;
                    } else {
                        push_blank(&mut code, c);
                        k += 1;
                    }
                }
                Lex::Verbatim => {
                    if rest.starts_with("\"\"") {
                        code.push_str("  ");
                        k += 2;
                    } else if c == '"' {
                        state = Lex::Code;
                        code.push('"');
                        k += 1;
                    } else {
                        push_blank(&mut code, c);
                        k += 1;
                    }
                }
            }
        }
        // Las cadenas y caracteres normales no cruzan líneas: un literal sin cerrar
        // (archivo mal formado) no debe contaminar el resto del archivo.
        if matches!(state, Lex::Str | Lex::Char) {
            state = Lex::Code;
        }
        debug_assert_eq!(code.len(), line.len());
        lexed.code.push(code);
        lexed.comments.push(comment);
    }
    lexed
}

/// Longitud (bytes) del prefijo de espacios + anotaciones/atributos de una línea enmascarada.
fn annotation_prefix_len(lang: Lang, code: &str) -> usize {
    let re = if lang == Lang::CSharp { &*CS_ATTRIBUTES_RE } else { &*JVM_ANNOTATIONS_RE };
    re.find(code).map(|m| m.end()).unwrap_or(0)
}

fn is_annotation_start(lang: Lang, code: &str) -> bool {
    let t = code.trim_start();
    if lang == Lang::CSharp {
        t.starts_with('[')
    } else {
        t.starts_with('@')
    }
}

/// Saldo de `(`/`[` abiertos en una línea enmascarada.
fn bracket_balance(code: &str) -> i32 {
    code.chars().fold(0, |acc, c| match c {
        '(' | '[' => acc + 1,
        ')' | ']' => acc - 1,
        _ => acc,
    })
}

/// Salta las líneas de solo anotaciones (también multilínea, como `@Table(\n name = "x"\n)`).
fn skip_annotations(lang: Lang, code: &[String], mut j: usize) -> usize {
    while j < code.len() && is_annotation_start(lang, &code[j]) {
        let mut balance = bracket_balance(&code[j]);
        if balance > 0 {
            j += 1;
            while j < code.len() && balance > 0 {
                balance += bracket_balance(&code[j]);
                j += 1;
            }
            continue;
        }
        if code[j][annotation_prefix_len(lang, &code[j])..].trim().is_empty() {
            j += 1;
        } else {
            break; // la declaración está en la misma línea que la anotación
        }
    }
    j
}

/// Nombre de la clase/interfaz/enum/record/object/struct declarada en la línea, si la hay.
fn class_decl(lang: Lang, code: &str) -> Option<(String, String)> {
    let decl = &code[annotation_prefix_len(lang, code)..];
    CLASS_RE.captures(decl).map(|c| (c[1].to_string(), c[2].to_string()))
}

/// Profundidad de llaves y clase contenedora al comienzo de cada línea.
struct Structure {
    depth_at: Vec<i32>,
    /// Clase más interna que contiene la línea y profundidad de su cuerpo.
    container_at: Vec<Option<(String, i32)>>,
}

fn structure(lang: Lang, code: &[String]) -> Structure {
    let mut depth = 0i32;
    let mut parens = 0i32;
    let mut stack: Vec<(String, i32)> = Vec::new();
    let mut pending: Option<String> = None;
    let mut s = Structure { depth_at: Vec::with_capacity(code.len()), container_at: Vec::with_capacity(code.len()) };

    for (i, line) in code.iter().enumerate() {
        s.depth_at.push(depth);
        s.container_at.push(stack.last().cloned());
        if let Some((_, name)) = class_decl(lang, line) {
            pending = Some(name);
        }
        for ch in line.chars() {
            match ch {
                '{' => {
                    depth += 1;
                    if let Some(name) = pending.take() {
                        stack.push((name, depth));
                    }
                }
                '}' => {
                    depth -= 1;
                    while stack.last().is_some_and(|(_, d)| *d > depth) {
                        stack.pop();
                    }
                }
                '(' => parens += 1,
                ')' => parens -= 1,
                // `record Point(int X, int Y);`: declaración sin cuerpo.
                ';' => pending = None,
                _ => {}
            }
        }
        // `data class P(val x: Int)` sin cuerpo: la clase pendiente no debe quedarse
        // con la llave de la siguiente función.
        if pending.is_some() && parens <= 0 && !line.trim_end().ends_with('{') && !next_is_continuation(code, i + 1) {
            pending = None;
        }
    }
    s
}

/// La línea siguiente con código continúa una declaración (llave en otra línea, herencia…).
fn next_is_continuation(code: &[String], idx: usize) -> bool {
    code.iter().skip(idx).map(|l| l.trim_start()).find(|t| !t.is_empty()).is_some_and(|t| {
        t.starts_with('{')
            || t.starts_with(':')
            || t.starts_with(',')
            || ["throws", "where", "extends", "implements", "permits"].iter().any(|k| t.starts_with(k))
    })
}

struct DocComment {
    description: String,
    params: Vec<(String, String)>,
    returns: Option<String>,
}

fn parse_c_like(lang: Lang, src: &str) -> Vec<DocItem> {
    let lines: Vec<&str> = src.lines().collect();
    let lexed = lex_c_like(lang, src);
    let st = structure(lang, &lexed.code);
    let mut items = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        if !lexed.starts_in_code[i] {
            i += 1;
            continue;
        }
        let t = lines[i].trim_start();
        let whole_line_comment = lexed.code[i].trim().is_empty();
        let (doc, next) = if t.starts_with("/**") && !t.starts_with("/**/") {
            // Busca el cierre `*/` (en la misma línea, tras el `/**`, o en las siguientes).
            let mut end = i;
            loop {
                let l = lines[end];
                let from = if end == i { l.find("/**").map_or(0, |p| p + 3) } else { 0 };
                if l[from..].contains("*/") || end + 1 >= lines.len() {
                    break;
                }
                end += 1;
            }
            (parse_javadoc(&lines[i..=end]), end + 1)
        } else if t.starts_with("///") && whole_line_comment {
            let mut end = i;
            while end < lines.len() && lines[end].trim_start().starts_with("///") {
                end += 1;
            }
            (parse_xml_doc(&lines[i..end]), end)
        } else if t.starts_with("//") && whole_line_comment {
            let mut end = i;
            while end < lines.len() && lines[end].trim_start().starts_with("//") && lexed.code[end].trim().is_empty() {
                end += 1;
            }
            (parse_line_comments(&lines[i..end], "//"), end)
        } else {
            i += 1;
            continue;
        };

        if doc.description.is_empty() && doc.params.is_empty() {
            i = next;
            continue;
        }

        let j = skip_annotations(lang, &lexed.code, next);
        if j >= lines.len() {
            break;
        }
        if let Some(item) = declaration(lang, &lines, &lexed, &st, j, &doc) {
            items.push(item);
        }
        i = j.max(next);
    }
    items
}

fn declaration(lang: Lang, lines: &[&str], lexed: &Lexed, st: &Structure, j: usize, doc: &DocComment) -> Option<DocItem> {
    let code = &lexed.code[j];
    if !lexed.starts_in_code[j] || code.trim().is_empty() {
        return None;
    }
    let offset = annotation_prefix_len(lang, code);
    let decl = &code[offset..];

    if let Some((kind, name)) = class_decl(lang, code) {
        return Some(DocItem {
            kind: ItemKind::Class(kind),
            name,
            container: None,
            description: doc.description.clone(),
            params: doc.params.clone(),
            returns: None,
            signature: signature_from(lines, &lexed.code, j, offset),
            body: None,
            inline_comments: vec![],
        });
    }

    // Solo declaraciones a nivel de clase (o de archivo): nunca código dentro de un método.
    let container = st.container_at[j].clone();
    if let Some((_, level)) = &container {
        if st.depth_at[j] != *level {
            return None;
        }
    }

    let name = match lang {
        Lang::Kotlin => KT_FUN_RE.captures(decl).map(|c| c[1].to_string()),
        _ => C_METHOD_RE.captures(decl).and_then(|c| {
            let first = c[1].split_whitespace().next().unwrap_or("");
            let name = c[2].to_string();
            if KEYWORDS.contains(&first) || KEYWORDS.contains(&name.as_str()) {
                None
            } else {
                Some(name)
            }
        }),
    }?;

    let signature = signature_from(lines, &lexed.code, j, offset);
    let (body, inline_comments) = body_from(lines, lexed, j, offset);
    Some(DocItem {
        kind: ItemKind::Method,
        name,
        container: container.map(|(n, _)| n),
        description: doc.description.clone(),
        params: doc.params.clone(),
        returns: doc.returns.clone(),
        signature,
        body,
        inline_comments,
    })
}

/// Línea original desde `offset` (tras las anotaciones), conservando la sangría.
fn from_offset(line: &str, offset: usize) -> String {
    let indent_len = line.len() - line.trim_start().len();
    if offset <= indent_len {
        return line.to_string();
    }
    format!("{}{}", &line[..indent_len], line.get(offset..).unwrap_or("").trim_start())
}

/// Posición tras el `)` que cierra la lista de parámetros (primer `(` de la línea).
fn params_end(code: &str) -> Option<usize> {
    let start = code.find('(')?;
    let mut depth = 0;
    for (i, c) in code[start..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(start + i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// Firma: desde la declaración hasta `{`, `;`, `=` o `=>` (máx. 6 líneas).
fn signature_from(lines: &[&str], code: &[String], start: usize, offset: usize) -> String {
    let mut sig = Vec::new();
    for k in start..lines.len().min(start + 6) {
        let (orig, masked) = if k == start {
            (from_offset(lines[k], offset), from_offset(&code[k], offset))
        } else {
            (lines[k].to_string(), code[k].clone())
        };
        let masked = masked.trim_end();
        let orig = &orig[..masked.len()];
        if let Some(pos) = masked.find('{') {
            sig.push(orig[..pos].trim_end().to_string());
            break;
        }
        // Función de expresión (`fun f(x: Int): Int = x * 2`, `int F() => 1;`): corta antes.
        let anchor = params_end(masked).unwrap_or(0);
        if let Some(eq) = masked[anchor..].find(" = ").or_else(|| masked[anchor..].find(" =>")) {
            sig.push(orig[..anchor + eq].trim_end().to_string());
            break;
        }
        sig.push(orig.to_string());
        if masked.ends_with(';') || (masked.ends_with(')') && !next_is_continuation(code, k + 1)) {
            break;
        }
    }
    let sig = dedent(&sig.join("\n"));
    sig.trim().trim_end_matches(';').trim_end().to_string()
}

/// Cuerpo con llaves balanceadas (sobre el código enmascarado) + comentarios internos.
fn body_from(lines: &[&str], lexed: &Lexed, start: usize, offset: usize) -> (Option<String>, Vec<String>) {
    let mut depth: i32 = 0;
    let mut opened = false;
    let mut collected: Vec<String> = Vec::new();
    let mut comments = Vec::new();
    let mut truncated = false;

    for k in start..lines.len() {
        if k > start {
            if let Some(c) = lexed.comments[k].as_ref().filter(|c| !c.is_empty()) {
                comments.push(c.clone());
            }
        }
        let (orig, code) = if k == start {
            (from_offset(lines[k], offset), from_offset(&lexed.code[k], offset))
        } else {
            (lines[k].to_string(), lexed.code[k].clone())
        };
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
            collected.push(orig);
        } else {
            truncated = true;
        }
        if opened && depth <= 0 {
            break;
        }
        let ct = code.trim_end();
        // Funciones de expresión (Kotlin `= …`, C# `=> …`) o métodos abstractos.
        let expression = k == start && (ct.contains(" = ") || ct.contains("=>")) && !ct.ends_with('{');
        if !opened && (ct.ends_with(';') || expression) {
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

#[derive(Clone, Copy, PartialEq)]
enum DocSection {
    Description,
    Param,
    Returns,
    Throws,
    /// Etiqueta no soportada (`@see`, `@since`…): sus líneas se ignoran.
    Other,
}

fn parse_javadoc(block: &[&str]) -> DocComment {
    let mut desc: Vec<String> = Vec::new();
    let mut params: Vec<(String, String)> = Vec::new();
    let mut returns: Option<String> = None;
    let mut section = DocSection::Description;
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
                    section = DocSection::Param;
                }
                "return" | "returns" => {
                    returns = Some(rest.to_string());
                    section = DocSection::Returns;
                }
                _ => {
                    desc.push(format!("Lanza {rest}"));
                    section = DocSection::Throws;
                }
            }
        } else if l.starts_with('@') {
            section = DocSection::Other;
        } else {
            // Línea de continuación: se añade a la sección en curso.
            let append = |s: &mut String| {
                if !s.is_empty() {
                    s.push(' ');
                }
                s.push_str(&l);
            };
            match section {
                DocSection::Description => desc.push(l.clone()),
                DocSection::Param => {
                    if let Some(p) = params.last_mut() {
                        append(&mut p.1);
                    }
                }
                DocSection::Returns => {
                    if let Some(r) = returns.as_mut() {
                        append(r);
                    }
                }
                DocSection::Throws => {
                    if let Some(d) = desc.last_mut() {
                        append(d);
                    }
                }
                DocSection::Other => {}
            }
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

/// Quita la sangría común. Seguro con espacios Unicode (nunca corta un carácter).
fn dedent(s: &str) -> String {
    let indent = |l: &str| l.len() - l.trim_start().len();
    let min = s.lines().filter(|l| !l.trim().is_empty()).map(indent).min().unwrap_or(0);
    s.lines()
        .map(|l| if indent(l) >= min { l.get(min..).unwrap_or_else(|| l.trim_start()) } else { l.trim_start() })
        .collect::<Vec<_>>()
        .join("\n")
}

// ───────────────────────────────── SQL ─────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum SqlLex {
    Code,
    /// Literal entre comillas simples, dobles (identificador) o acentos graves.
    Quoted(char),
    Block,
    /// Cuerpo `$tag$ … $tag$` de PostgreSQL.
    Dollar(String),
}

struct SqlParser {
    items: Vec<DocItem>,
    /// Comentarios justo encima de la sentencia (su descripción).
    pending: Vec<String>,
    /// Comentarios dentro de la sentencia.
    inline: Vec<String>,
    /// Texto original de la sentencia (con comentarios internos).
    text: String,
    /// Sentencia sin comentarios, para clasificarla.
    code: String,
    comment: String,
    state: SqlLex,
    delimiter: String,
    /// Anidamiento `BEGIN`/`CASE` … `END`.
    depth: i32,
    word: String,
    prev_word: String,
    /// Línea en la que terminó la última sentencia que generó un elemento.
    last_item_line: Option<usize>,
}

impl SqlParser {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            pending: Vec::new(),
            inline: Vec::new(),
            text: String::new(),
            code: String::new(),
            comment: String::new(),
            state: SqlLex::Code,
            delimiter: ";".into(),
            depth: 0,
            word: String::new(),
            prev_word: String::new(),
            last_item_line: None,
        }
    }

    fn started(&self) -> bool {
        !self.code.trim().is_empty()
    }

    fn push(&mut self, s: &str, is_code: bool) {
        if is_code {
            self.code.push_str(s);
        }
        if self.started() {
            self.text.push_str(s);
        }
    }

    fn add_comment(&mut self, raw: &str, line_no: usize) {
        let c = raw
            .lines()
            .map(|l| l.trim().trim_start_matches('*').trim())
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if c.is_empty() || c.chars().all(|ch| matches!(ch, '-' | '=' | '*' | '#')) {
            return;
        }
        if self.started() {
            self.inline.push(c);
        } else if self.last_item_line == Some(line_no) && self.text.is_empty() {
            // `SELECT …; -- comentario`: pertenece a la sentencia que acaba de terminar.
            if let Some(item) = self.items.last_mut() {
                item.inline_comments.push(c);
            }
        } else {
            self.pending.push(c);
        }
    }

    fn flush_word(&mut self) {
        if self.word.is_empty() {
            return;
        }
        let w = std::mem::take(&mut self.word);
        match w.as_str() {
            "BEGIN" => self.depth += 1,
            "CASE" if self.prev_word != "END" => self.depth += 1,
            "END" => self.depth -= 1,
            // `END IF`, `END LOOP`…: esos bloques no abrieron nivel, así que se compensa.
            "IF" | "LOOP" | "WHILE" | "REPEAT" | "FOR" if self.prev_word == "END" => self.depth += 1,
            // `BEGIN TRANSACTION` no abre un bloque.
            "TRANSACTION" | "TRAN" | "WORK" if self.prev_word == "BEGIN" => self.depth -= 1,
            _ => {}
        }
        self.prev_word = w;
    }

    fn finish(&mut self, line_no: usize) {
        self.flush_word();
        let text = std::mem::take(&mut self.text);
        let code = std::mem::take(&mut self.code);
        if let Some(item) = sql_item(&text, &code, &self.pending, &self.inline) {
            self.items.push(item);
            self.last_item_line = Some(line_no);
        }
        self.pending.clear();
        self.inline.clear();
        self.depth = 0;
        self.prev_word.clear();
    }

    fn line(&mut self, line: &str, line_no: usize) {
        let trimmed = line.trim();
        if self.state == SqlLex::Code && !self.started() {
            if trimmed.is_empty() {
                self.pending.clear();
                return;
            }
            let upper = trimmed.to_ascii_uppercase();
            if upper == "DELIMITER" || upper.starts_with("DELIMITER ") {
                let d = trimmed[9..].trim();
                self.delimiter = if d.is_empty() { ";".into() } else { d.to_string() };
                return;
            }
            if let Some(c) = trimmed.strip_prefix('#') {
                // Comentario de MySQL a principio de línea.
                self.add_comment(c, line_no);
                return;
            }
        }
        if self.state == SqlLex::Code && self.started() && trimmed.eq_ignore_ascii_case("GO") {
            // Separador de lotes de SQL Server.
            self.finish(line_no);
            return;
        }

        let chars: Vec<(usize, char)> = line.char_indices().collect();
        let mut k = 0;
        while k < chars.len() {
            let (pos, c) = chars[k];
            let rest = &line[pos..];
            match self.state.clone() {
                SqlLex::Block => {
                    if rest.starts_with("*/") {
                        self.state = SqlLex::Code;
                        let comment = std::mem::take(&mut self.comment);
                        self.push("*/", false);
                        self.add_comment(&comment, line_no);
                        k += 2;
                    } else {
                        self.comment.push(c);
                        self.push(&c.to_string(), false);
                        k += 1;
                    }
                }
                SqlLex::Quoted(q) => {
                    let mut s = c.to_string();
                    if c == '\\' && q == '\'' {
                        if let Some(&(_, n)) = chars.get(k + 1) {
                            s.push(n);
                            k += 1;
                        }
                    } else if c == q {
                        if chars.get(k + 1).map(|&(_, n)| n) == Some(q) {
                            s.push(q); // comilla escapada duplicándola
                            k += 1;
                        } else {
                            self.state = SqlLex::Code;
                        }
                    }
                    self.push(&s, true);
                    k += 1;
                }
                SqlLex::Dollar(tag) => {
                    if rest.starts_with(&tag) {
                        self.state = SqlLex::Code;
                        self.push(&tag, true);
                        k += tag.chars().count();
                    } else {
                        self.push(&c.to_string(), true);
                        k += 1;
                    }
                }
                SqlLex::Code => {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        self.word.push(c.to_ascii_uppercase());
                        self.push(&c.to_string(), true);
                        k += 1;
                        continue;
                    }
                    self.flush_word();
                    if rest.starts_with(self.delimiter.as_str()) {
                        let delim = self.delimiter.clone();
                        let in_block = SQL_BLOCK_HEAD_RE.is_match(&self.code) && self.depth > 0 && delim == ";";
                        if self.started() && !in_block {
                            self.push(&delim, true);
                            self.finish(line_no);
                            k += delim.chars().count();
                            continue;
                        }
                    }
                    if let Some(comment) = rest.strip_prefix("--") {
                        self.push(rest, false);
                        self.add_comment(comment, line_no);
                        break;
                    } else if rest.starts_with("/*") {
                        self.state = SqlLex::Block;
                        self.comment.clear();
                        self.push("/*", false);
                        k += 2;
                    } else if c == '\'' || c == '"' || c == '`' {
                        self.state = SqlLex::Quoted(c);
                        self.push(&c.to_string(), true);
                        k += 1;
                    } else if let Some(m) = SQL_DOLLAR_TAG_RE.find(rest).filter(|_| c == '$') {
                        let tag = m.as_str().to_string();
                        self.state = SqlLex::Dollar(tag.clone());
                        self.push(&tag, true);
                        k += tag.chars().count();
                    } else {
                        self.push(&c.to_string(), true);
                        k += 1;
                    }
                }
            }
        }
        self.flush_word();
        if self.state == SqlLex::Block {
            self.comment.push('\n');
        }
        if self.started() {
            self.text.push('\n');
            self.code.push('\n');
        } else if self.state == SqlLex::Code {
            // Restos de espacios antes de que empiece la sentencia.
            self.text.clear();
            self.code.clear();
        }
    }
}

fn parse_sql(src: &str) -> Vec<DocItem> {
    let mut p = SqlParser::new();
    let lines: Vec<&str> = src.lines().collect();
    for (n, line) in lines.iter().enumerate() {
        p.line(line, n);
    }
    if p.started() {
        p.finish(lines.len());
    }
    p.items
}

/// Separa `código -- comentario` ignorando `--` dentro de literales '...'.
fn split_sql_comment(line: &str) -> (String, Option<String>) {
    let mut in_str = false;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\'' => in_str = !in_str,
            '-' if !in_str && chars.get(i + 1) == Some(&'-') => {
                let code: String = chars[..i].iter().collect();
                let comment: String = chars[i + 2..].iter().collect();
                return (code, Some(comment.trim().to_string()));
            }
            _ => {}
        }
        i += 1;
    }
    (line.to_string(), None)
}

fn sql_item(text: &str, code: &str, pending: &[String], inline: &[String]) -> Option<DocItem> {
    let full = dedent(text).trim().to_string();
    let code = code.trim();
    if full.is_empty() || code.is_empty() {
        return None;
    }
    let (kind, name) = if let Some(c) = SQL_CREATE_RE.captures(code) {
        let k = c[1].to_ascii_uppercase().split_whitespace().collect::<Vec<_>>().join(" ");
        (format!("CREATE {k}"), c[2].trim_matches(['`', '"', '[', ']']).to_string())
    } else {
        let kw = code.split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("").to_ascii_uppercase();
        if !["SELECT", "WITH", "INSERT", "UPDATE", "DELETE", "ALTER", "MERGE", "GRANT", "DROP"].contains(&kw.as_str()) {
            return None;
        }
        let has_join = code.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric() && c != '_').any(|w| w == "JOIN");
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

/// Elimina los comentarios de un fragmento para usarlo como pregunta (sin pistas).
fn strip_comments(lang: Lang, code: &str) -> String {
    if lang == Lang::Sql {
        return code
            .lines()
            .filter_map(|l| {
                let (c, comment) = split_sql_comment(l);
                if comment.is_some() && c.trim().is_empty() {
                    None
                } else {
                    Some(c.trim_end().to_string())
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    let lexed = lex_c_like(lang, code);
    code.lines()
        .zip(&lexed.code)
        .filter_map(|(orig, masked)| {
            let kept = masked.trim_end().len();
            if kept == 0 && !orig.trim().is_empty() {
                None // línea solo de comentario
            } else {
                Some(orig[..kept].to_string())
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

    fn names(items: &[DocItem]) -> Vec<&str> {
        items.iter().map(|i| i.name.as_str()).collect()
    }

    fn sql_kinds(items: &[DocItem]) -> Vec<&str> {
        items
            .iter()
            .map(|i| match &i.kind {
                ItemKind::Sql(k) => k.as_str(),
                _ => "?",
            })
            .collect()
    }

    // ── Casos reales ──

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
        assert_eq!(names(&items), vec!["AlumnoDao", "findById"], "{items:#?}");

        let m = &items[1];
        assert_eq!(m.container.as_deref(), Some("AlumnoDao"));
        assert_eq!(m.signature, "public Alumno findById(int id) throws SQLException");
        assert!(m.description.contains("`PreparedStatement`"));
        assert!(m.description.contains("Lanza SQLException"));
        assert_eq!(m.params, vec![("id".to_string(), "clave primaria del alumno".to_string())]);
        assert_eq!(m.returns.as_deref(), Some("el alumno o `null` si no existe"));
        let body = m.body.as_ref().unwrap();
        assert!(body.trim_end().ends_with('}') && body.contains("return null;"));
        assert!(body.starts_with("public Alumno"), "el cuerpo empieza sin sangría: {body}");
        assert_eq!(m.inline_comments, vec!["Consulta parametrizada para evitar inyección SQL", "no concatenar"]);

        let cards = extract_cards(Lang::Java, JAVA);
        let d2c = cards.iter().find(|c| c.card_type == "doc_to_code" && c.front.contains("AlumnoDao`")).unwrap();
        assert!(d2c.back.contains("```java"));
        let c2p = cards.iter().find(|c| c.card_type == "code_to_purpose").unwrap();
        assert!(!c2p.front.contains("no concatenar"), "el anverso no debe revelar los comentarios");
        assert!(!c2p.front.contains("Consulta parametrizada"));
        assert!(c2p.front.contains("\"SELECT * FROM alumno WHERE id = ?\""), "el código se conserva");
        assert!(c2p.back.contains("Pasos clave"));
    }

    #[test]
    fn kotlin_kdoc_and_line_comments() {
        let items = parse(Lang::Kotlin, KOTLIN);
        assert_eq!(names(&items), vec!["NotaRepository", "guardar", "media"]);
        assert_eq!(items[1].signature, "suspend fun guardar(nota: Nota)");
        assert_eq!(items[1].container.as_deref(), Some("NotaRepository"));
        assert_eq!(items[1].inline_comments, vec!["Room exige ejecutar fuera del hilo principal"]);
        assert_eq!(items[2].description, "Calcula la media de las notas");
        assert_eq!(items[2].signature, "fun media(notas: List<Double>): Double", "sin el cuerpo de expresión");
        assert!(items[2].body.as_ref().unwrap().contains("notas.average()"));
    }

    #[test]
    fn csharp_xml_doc_with_attribute() {
        let items = parse(Lang::CSharp, CSHARP);
        assert_eq!(names(&items), vec!["MainViewModel", "OnPropertyChanged"]);
        let m = &items[1];
        assert_eq!(m.description, "Notifica a la vista que una propiedad cambió.");
        assert_eq!(m.params, vec![("name".to_string(), "Nombre de la propiedad".to_string())]);
        assert_eq!(m.container.as_deref(), Some("MainViewModel"));
        assert_eq!(m.signature, "protected void OnPropertyChanged(string name)");
    }

    #[test]
    fn sql_statements_and_triggers() {
        let items = parse(Lang::Sql, SQL);
        assert_eq!(sql_kinds(&items), vec!["CREATE TABLE", "SELECT con JOIN", "CREATE TRIGGER"], "{items:#?}");
        assert_eq!(items[0].name, "alumno");
        assert_eq!(items[0].inline_comments, vec!["nombre completo"]);
        assert_eq!(items[1].description, "Alumnos con su ciclo: ejemplo de INNER JOIN");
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

    // ── Casos límite: Java ──

    #[test]
    fn java_annotations_on_same_line_and_multiline() {
        let src = r#"
/** Entidad alumno. */
@Entity
@Table(
    name = "alumno",
    indexes = { @Index(columnList = "dni") }
)
public class Alumno {
    /** Representación legible. */
    @Override public String toString() { return "Alumno"; }

    /**
     * Ruta REST.
     */
    @GetMapping("/alumnos/{id}") @ResponseBody
    public Alumno get(@PathVariable("id") long id) {
        return repo.find(id);
    }
}
"#;
        let items = parse(Lang::Java, src);
        assert_eq!(names(&items), vec!["Alumno", "toString", "get"], "{items:#?}");
        assert_eq!(items[0].kind, ItemKind::Class("class".into()));
        assert_eq!(items[1].signature, "public String toString()");
        assert_eq!(items[1].body.as_deref(), Some("public String toString() { return \"Alumno\"; }"));
        assert_eq!(items[2].signature, "public Alumno get(@PathVariable(\"id\") long id)");
        assert!(items.iter().skip(1).all(|i| i.container.as_deref() == Some("Alumno")));
    }

    #[test]
    fn java_char_literals_text_blocks_and_strings_do_not_break_braces() {
        let src = r#"
class P {
    /** Cuenta llaves abiertas. */
    int count(String s) {
        int n = 0;
        for (char c : s.toCharArray()) { if (c == '{') n++; }
        char q = '"'; // comilla
        String url = "http://x.org/{id}"; // no es comentario dentro de la cadena
        return n;
    }

    /** Consulta con text block. */
    String sql() {
        return """
            SELECT '{' FROM t // no es comentario
            """;
    }

    /** Siguiente método. */
    void otro() { }
}
"#;
        let items = parse(Lang::Java, src);
        assert_eq!(names(&items), vec!["count", "sql", "otro"], "{items:#?}");
        let count = items[0].body.as_ref().unwrap();
        assert!(count.trim_end().ends_with("return n;\n}"), "el cuerpo termina en su llave: {count}");
        assert!(!count.contains("sql()"), "no se cuela el método siguiente");
        assert_eq!(items[0].inline_comments, vec!["comilla", "no es comentario dentro de la cadena"]);
        assert!(items[1].body.as_ref().unwrap().contains("SELECT '{'"));
        assert!(items[1].inline_comments.is_empty(), "`//` dentro del text block no es comentario");
        assert_eq!(items[2].container.as_deref(), Some("P"));
    }

    #[test]
    fn javadoc_multiline_tags_and_unknown_tags() {
        let src = r#"
/**
 * Suma dos números.
 * @param a primer
 *        sumando largo
 * @param b segundo
 * @return la suma
 *         sin desbordamiento
 * @since 1.2
 *        texto de since ignorado
 * @see Math#addExact
 */
static int sum(int a, int b) { return a + b; }
"#;
        let items = parse(Lang::Java, src);
        assert_eq!(items.len(), 1);
        let m = &items[0];
        assert_eq!(m.description, "Suma dos números.");
        assert_eq!(m.params[0], ("a".to_string(), "primer sumando largo".to_string()));
        assert_eq!(m.params[1], ("b".to_string(), "segundo".to_string()));
        assert_eq!(m.returns.as_deref(), Some("la suma sin desbordamiento"));
    }

    #[test]
    fn java_generics_nested_classes_and_block_comments() {
        let src = r#"
public class Outer {
    /* Código comentado que no debe contar:
    class Fantasma {
    */
    static class Inner {
        /** Dentro de Inner. */
        void dentro() {}
    }

    /** Máximo genérico. */
    public static <T extends Comparable<? super T>> T max(List<? extends T> xs) {
        return Collections.max(xs);
    }

    /** Mapa anidado. */
    private Map<String, List<Integer>> indice(String texto) { return null; }
}
"#;
        let items = parse(Lang::Java, src);
        assert_eq!(names(&items), vec!["dentro", "max", "indice"], "{items:#?}");
        assert_eq!(items[0].container.as_deref(), Some("Inner"));
        assert_eq!(items[1].container.as_deref(), Some("Outer"), "tras cerrar Inner vuelve a Outer");
        assert_eq!(items[1].signature, "public static <T extends Comparable<? super T>> T max(List<? extends T> xs)");
        assert_eq!(items[2].container.as_deref(), Some("Outer"));
    }

    #[test]
    fn local_code_inside_methods_is_not_a_declaration() {
        let src = r#"
class Svc {
    void run() {
        // Paso 1: preparar
        helper(1);
        // Crea la lista
        List<String> lista = new ArrayList<>();
        // Bucle local
        Runnable r = new Runnable() { public void run() { } };
    }
}
"#;
        assert!(parse(Lang::Java, src).is_empty());
    }

    #[test]
    fn malformed_sources_do_not_panic() {
        for src in [
            "",
            "/**",
            "/** sin cerrar\n * nunca\n",
            "/** Doc. */",
            "/** Doc. */\npublic void roto( {\n  if (x {\n",
            "class A {\n  /** Doc. */\n  void m() {\n    \"cadena sin cerrar\n  }\n}\n",
            "/* bloque sin cerrar\nclass X {}\n",
            "/// <summary>Sin cerrar\npublic class",
            "// ñandú ünicode «»\n  void método() { }",
            "\u{a0}\u{a0}/** Doc con NBSP. */\n\u{a0}\u{a0}void m() {}\n",
        ] {
            for lang in [Lang::Java, Lang::Kotlin, Lang::CSharp, Lang::Sql] {
                let _ = extract_cards(lang, src);
            }
        }
        // Un `/* … */` sin cerrar oculta lo que sigue (es comentario).
        assert!(parse(Lang::Java, "/* bloque sin cerrar\n/** Doc. */\nclass X {}\n").is_empty());
    }

    // ── Casos límite: Kotlin ──

    #[test]
    fn kotlin_enum_class_generics_and_annotations() {
        let src = r#"
/** Colores disponibles. */
enum class Color { RED, GREEN }

/** Datos de un punto. */
data class Punto(val x: Int, val y: Int)

/** Utilidades. */
object Utils {
    /** Máximo genérico. */
    fun <T : Comparable<T>> max(a: T, b: T): T = if (a > b) a else b

    /**
     * Pantalla principal.
     */
    @Composable
    @Suppress("UNUSED_PARAMETER")
    fun Pantalla(modifier: Modifier = Modifier) {
        Text("Hola { }")
    }

    /* comentario /* anidado */ todavía comentario
       class Fantasma { */
    /** Tras el comentario anidado. */
    fun despues() = 1
}
"#;
        let items = parse(Lang::Kotlin, src);
        assert_eq!(names(&items), vec!["Color", "Punto", "Utils", "max", "Pantalla", "despues"], "{items:#?}");
        assert_eq!(items[0].kind, ItemKind::Class("enum".into()), "`enum class` no se llama «class»");
        assert_eq!(items[3].signature, "fun <T : Comparable<T>> max(a: T, b: T): T");
        assert_eq!(items[4].signature, "fun Pantalla(modifier: Modifier = Modifier)");
        assert!(items[3..].iter().all(|i| i.container.as_deref() == Some("Utils")), "{items:#?}");
    }

    // ── Casos límite: C# ──

    #[test]
    fn csharp_records_verbatim_strings_and_expression_bodies() {
        let src = r#"
namespace App;

/// <summary>Punto inmutable.</summary>
public readonly record struct Point(int X, int Y);

/// <summary>Servicio de rutas.</summary>
public sealed class Rutas
{
    /// <summary>Carpeta de datos.</summary>
    public string Carpeta() => @"C:\datos\{x}"" // no es comentario";

    /// <summary>Doble.</summary>
    /// <param name="x">Valor</param>
    /// <returns>El doble de <paramref name="x"/></returns>
    [Pure, MethodImpl(MethodImplOptions.AggressiveInlining)] public int Doble(int x) => x * 2;

    /// <summary>Genérico.</summary>
    public async Task<List<T>> Cargar<T>(string ruta) where T : new()
    {
        var s = $"{ruta}/{{escapado}}";
        return await Leer<T>(s);
    }
}
"#;
        let items = parse(Lang::CSharp, src);
        assert_eq!(names(&items), vec!["Point", "Rutas", "Carpeta", "Doble", "Cargar"], "{items:#?}");
        assert_eq!(items[0].kind, ItemKind::Class("record".into()), "`record struct` → nombre Point");
        assert_eq!(items[2].signature, "public string Carpeta()");
        assert_eq!(items[3].signature, "public int Doble(int x)");
        assert_eq!(items[3].returns.as_deref(), Some("El doble de `x`"));
        assert_eq!(items[4].signature, "public async Task<List<T>> Cargar<T>(string ruta) where T : new()");
        assert!(items[4].body.as_ref().unwrap().trim_end().ends_with('}'));
        assert!(items[2..].iter().all(|i| i.container.as_deref() == Some("Rutas")));
    }

    // ── Casos límite: SQL ──

    #[test]
    fn sql_mysql_procedure_with_nested_blocks_and_delimiter() {
        let src = r#"
DELIMITER //
-- Sube el sueldo a los empleados de un departamento
CREATE DEFINER=`root`@`localhost` PROCEDURE subir_sueldo(IN p_dep INT, IN p_pct DECIMAL(5,2))
BEGIN
    DECLARE fin INT DEFAULT 0;
    IF p_pct > 0 THEN
        UPDATE empleado SET sueldo = sueldo * (1 + p_pct / 100) WHERE dep = p_dep; -- aplica la subida
    END IF;
    bucle: LOOP
        LEAVE bucle;
    END LOOP;
    SELECT CASE WHEN fin = 0 THEN 'ok' ELSE 'ko' END AS estado;
END //
DELIMITER ;

-- Consulta posterior
SELECT * FROM empleado;
"#;
        let items = parse(Lang::Sql, src);
        assert_eq!(sql_kinds(&items), vec!["CREATE PROCEDURE", "SELECT"], "{items:#?}");
        assert_eq!(items[0].name, "subir_sueldo");
        let body = items[0].body.as_ref().unwrap();
        assert!(body.contains("END LOOP;") && body.trim_end().ends_with("END //"), "{body}");
        assert_eq!(items[0].inline_comments, vec!["aplica la subida"]);
        assert_eq!(items[1].description, "Consulta posterior");
    }

    #[test]
    fn sql_trigger_without_delimiter_tracks_begin_end() {
        let src = "-- Controla el stock\nCREATE TRIGGER t BEFORE INSERT ON linea FOR EACH ROW\nBEGIN\n  IF NEW.cant > 10 THEN\n    SET NEW.cant = 10;\n  END IF;\nEND;\n-- Otra\nDELETE FROM linea WHERE cant = 0;\n";
        let items = parse(Lang::Sql, src);
        assert_eq!(sql_kinds(&items), vec!["CREATE TRIGGER", "DELETE"], "{items:#?}");
        assert!(items[0].body.as_ref().unwrap().trim_end().ends_with("END;"));
    }

    #[test]
    fn sql_postgres_dollar_quoting() {
        let src = "-- Audita los cambios\nCREATE OR REPLACE FUNCTION audita() RETURNS trigger AS $$\nBEGIN\n  INSERT INTO log VALUES (NEW.id); -- registra\n  RETURN NEW;\nEND;\n$$ LANGUAGE plpgsql;\n";
        let items = parse(Lang::Sql, src);
        assert_eq!(sql_kinds(&items), vec!["CREATE FUNCTION"]);
        assert!(items[0].body.as_ref().unwrap().trim_end().ends_with("$$ LANGUAGE plpgsql;"));
    }

    #[test]
    fn sql_comment_styles_and_multiple_statements_per_line() {
        let src = "/* Alumnos aprobados */ SELECT * FROM a WHERE nota >= 5;\n\n# Comentario MySQL\nUPDATE a SET nota = 5 WHERE id = 1; -- redondea\n\n/*\n * Bloque\n * multilínea\n */\nINSERT INTO a VALUES ('x;y', 'it''s'); INSERT INTO b VALUES (1);\n\nBEGIN TRANSACTION;\n";
        let items = parse(Lang::Sql, src);
        assert_eq!(sql_kinds(&items), vec!["SELECT", "UPDATE", "INSERT"], "{items:#?}");
        assert_eq!(items[0].description, "Alumnos aprobados");
        assert_eq!(items[0].signature, "SELECT * FROM a WHERE nota >= 5;");
        assert_eq!(items[1].description, "Comentario MySQL");
        assert_eq!(items[1].inline_comments, vec!["redondea"], "comentario tras el `;` de la misma línea");
        assert_eq!(items[2].description, "Bloque multilínea");
        assert!(items[2].body.as_ref().unwrap().contains("'x;y', 'it''s'"), "`;` y comillas dentro de literales");
    }

    #[test]
    fn sql_server_go_batches() {
        let src = "-- Procedimiento de T-SQL\nCREATE PROCEDURE dbo.Listar AS\nBEGIN\n  SELECT 1\nEND\nGO\n";
        let items = parse(Lang::Sql, src);
        assert_eq!(sql_kinds(&items), vec!["CREATE PROCEDURE"]);
        assert_eq!(items[0].name, "dbo.Listar");
        assert!(items[0].body.as_ref().unwrap().trim_end().ends_with("END"));
    }

    #[test]
    fn sql_without_documentation_generates_nothing() {
        assert!(parse(Lang::Sql, "SELECT 1;\nUPDATE t SET a = 1;").is_empty());
        assert!(parse(Lang::Sql, "-- solo un comentario\n").is_empty());
    }

    #[test]
    fn extension_mapping() {
        assert_eq!(Lang::from_extension("KT"), Some(Lang::Kotlin));
        assert_eq!(Lang::from_extension("kts"), Some(Lang::Kotlin));
        assert_eq!(Lang::from_extension("cs").map(Lang::label), Some("C#"));
        assert_eq!(Lang::from_extension("md"), None);
    }
}
