//! Extractor de Markdown basado en el AST (eventos) de `pulldown-cmark`.
//!
//! Genera tarjetas a partir de:
//! - Secciones `##` / `###` + su primer párrafo, viñetas y primer bloque de código.
//! - Patrones `Q:` / `A:` (también `P:` / `R:`).
//! - Definiciones `- **Término**: definición` y `Término\n: definición`.

use std::collections::HashSet;
use std::sync::LazyLock;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use regex::Regex;

use crate::models::CardDraft;

const MAX_PARAGRAPH: usize = 700;
const MAX_BULLETS: usize = 8;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Section {
    pub level: u8,
    /// Encabezado con su contexto (`H2 › H3`).
    pub heading: String,
    pub paragraph: String,
    pub bullets: Vec<String>,
    pub code: Option<(String, String)>,
}

impl Section {
    fn is_empty(&self) -> bool {
        self.paragraph.trim().is_empty() && self.bullets.is_empty() && self.code.is_none()
    }
}

static CALLOUT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*\[!(note|tip|important|warning|caution)\]\s*").unwrap());
static Q_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:[-*]\s+)?(?:\*\*)?(?:Q|P|Pregunta)\s*:\s*(?:\*\*)?\s*(.+?)\s*$").unwrap()
});
static A_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:[-*]\s+)?(?:\*\*)?(?:A|R|Respuesta)\s*:\s*(?:\*\*)?\s*(.*?)\s*$").unwrap()
});
static BOLD_DEF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*[-*]\s+\*\*([^*]{2,80}?)\*\*\s*(?::|—|–| - )\s*(.{8,})$").unwrap()
});
static DL_DEF_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^:\s+(.{8,})$").unwrap());

/// Recorre el AST y devuelve las secciones H2/H3 con su contenido principal.
pub fn sections(md: &str) -> Vec<Section> {
    let parser = Parser::new_ext(md, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH);

    let mut out: Vec<Section> = Vec::new();
    let mut current: Option<Section> = None;
    let mut last_h2: Option<String> = None;

    let mut heading_level: Option<HeadingLevel> = None;
    let mut heading_buf = String::new();
    let mut para_depth = 0usize;
    let mut para_buf = String::new();
    let mut list_depth = 0usize;
    let mut item_buf: Option<String> = None;
    let mut code: Option<(String, String)> = None;
    let mut in_table = false;

    fn flush(out: &mut Vec<Section>, cur: &mut Option<Section>) {
        if let Some(s) = cur.take() {
            if !s.is_empty() {
                out.push(s);
            }
        }
    }

    for event in parser {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                heading_level = Some(level);
                heading_buf.clear();
            }
            Event::End(TagEnd::Heading(level)) => {
                heading_level = None;
                let text = heading_buf.trim().trim_end_matches(':').to_string();
                match level {
                    HeadingLevel::H1 => {
                        flush(&mut out, &mut current);
                        last_h2 = None;
                    }
                    HeadingLevel::H2 => {
                        flush(&mut out, &mut current);
                        last_h2 = Some(text.clone());
                        current = Some(Section { level: 2, heading: text, ..Default::default() });
                    }
                    HeadingLevel::H3 => {
                        flush(&mut out, &mut current);
                        let heading = match &last_h2 {
                            Some(h2) => format!("{h2} › {text}"),
                            None => text,
                        };
                        current = Some(Section { level: 3, heading, ..Default::default() });
                    }
                    _ => {}
                }
            }
            Event::Start(Tag::Table(_)) => in_table = true,
            Event::End(TagEnd::Table) => in_table = false,
            Event::Start(Tag::Paragraph) => {
                para_depth += 1;
            }
            Event::End(TagEnd::Paragraph) => {
                para_depth = para_depth.saturating_sub(1);
                if item_buf.is_none() {
                    if let Some(sec) = current.as_mut() {
                        let text = CALLOUT_RE.replace(para_buf.trim(), "").to_string();
                        if !text.is_empty() && sec.paragraph.chars().count() < MAX_PARAGRAPH {
                            if !sec.paragraph.is_empty() {
                                sec.paragraph.push_str("\n\n");
                            }
                            sec.paragraph.push_str(&text);
                        }
                    }
                }
                para_buf.clear();
            }
            Event::Start(Tag::List(_)) => list_depth += 1,
            Event::End(TagEnd::List(_)) => list_depth = list_depth.saturating_sub(1),
            Event::Start(Tag::Item) if list_depth == 1 => item_buf = Some(String::new()),
            // Sublista: su texto se une a la viñeta padre con un separador.
            Event::Start(Tag::Item) => {
                if let Some(item) = item_buf.as_mut() {
                    let trimmed = item.trim_end();
                    let sep = if trimmed.is_empty() || trimmed.ends_with(':') { " " } else { "; " };
                    item.truncate(trimmed.len());
                    item.push_str(sep);
                }
            }
            Event::End(TagEnd::Item) if list_depth == 1 => {
                if let (Some(text), Some(sec)) = (item_buf.take(), current.as_mut()) {
                    let text = text.trim().to_string();
                    if !text.is_empty() && sec.bullets.len() < MAX_BULLETS {
                        sec.bullets.push(text);
                    }
                }
                item_buf = None;
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(l) => l.split_whitespace().next().unwrap_or("").to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some((lang, String::new()));
            }
            Event::End(TagEnd::CodeBlock) => {
                if let (Some((lang, body)), Some(sec)) = (code.take(), current.as_mut()) {
                    if sec.code.is_none() && !body.trim().is_empty() {
                        sec.code = Some((lang, body.trim_end().to_string()));
                    }
                }
            }
            Event::Text(t) => {
                if let Some((_, body)) = code.as_mut() {
                    body.push_str(&t);
                } else if heading_level.is_some() {
                    heading_buf.push_str(&t);
                } else if in_table {
                    // Las tablas se ven en el visor; no se resumen.
                } else if let Some(item) = item_buf.as_mut() {
                    item.push_str(&t);
                } else if para_depth > 0 {
                    para_buf.push_str(&t);
                }
            }
            Event::Code(t) => {
                let wrapped = format!("`{t}`");
                if heading_level.is_some() {
                    heading_buf.push_str(&t);
                } else if let Some(item) = item_buf.as_mut() {
                    item.push_str(&wrapped);
                } else if para_depth > 0 && !in_table {
                    para_buf.push_str(&wrapped);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(item) = item_buf.as_mut() {
                    item.push(' ');
                } else if para_depth > 0 {
                    para_buf.push(' ');
                }
            }
            _ => {}
        }
    }
    flush(&mut out, &mut current);
    out
}

/// Primer título de nivel 1 del documento (`# Título` o subrayado con `===`).
///
/// Usa el AST, así que un `# comentario` dentro de un bloque de código no cuenta.
pub fn title(md: &str) -> Option<String> {
    let mut in_h1 = false;
    let mut buf = String::new();
    for event in Parser::new_ext(md.trim_start_matches('\u{feff}'), Options::empty()) {
        match event {
            Event::Start(Tag::Heading { level: HeadingLevel::H1, .. }) => {
                in_h1 = true;
                buf.clear();
            }
            Event::End(TagEnd::Heading(HeadingLevel::H1)) => {
                let t = buf.split_whitespace().collect::<Vec<_>>().join(" ");
                if !t.is_empty() {
                    return Some(t);
                }
                in_h1 = false;
            }
            Event::Text(t) | Event::Code(t) if in_h1 => buf.push_str(&t),
            Event::SoftBreak | Event::HardBreak if in_h1 => buf.push(' '),
            _ => {}
        }
    }
    None
}

fn section_card(sec: &Section) -> Option<CardDraft> {
    if sec.paragraph.trim().is_empty() && sec.bullets.is_empty() {
        // Sección solo con código: la tarjeta pide reproducir el ejemplo.
        let (lang, code) = sec.code.as_ref()?;
        return Some(CardDraft {
            front: format!("**{}**\n\nEscribe el ejemplo de código de esta sección.", sec.heading),
            back: format!("```{lang}\n{code}\n```"),
            language: "markdown".into(),
            card_type: "concept".into(),
        });
    }
    let mut back = sec.paragraph.trim().to_string();
    if !sec.bullets.is_empty() {
        if !back.is_empty() {
            back.push_str("\n\n");
        }
        back.push_str(&sec.bullets.iter().map(|b| format!("- {b}")).collect::<Vec<_>>().join("\n"));
    }
    if let Some((lang, code)) = &sec.code {
        back.push_str(&format!("\n\n```{lang}\n{code}\n```"));
    }
    Some(CardDraft {
        front: format!("**{}**\n\n¿Qué es y cómo se aplica? Da un ejemplo.", sec.heading),
        back,
        language: "markdown".into(),
        card_type: "concept".into(),
    })
}

/// Recorre las líneas fuera de bloques de código y devuelve los pares Q/A.
fn qa_cards(md: &str) -> Vec<CardDraft> {
    let lines: Vec<&str> = outside_fences(md);
    let mut cards = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if let Some(q) = Q_RE.captures(lines[i]) {
            let question = q[1].to_string();
            // Busca la respuesta en las siguientes líneas no vacías.
            let mut j = i + 1;
            while j < lines.len() && lines[j].trim().is_empty() {
                j += 1;
            }
            if let Some(a) = lines.get(j).and_then(|l| A_RE.captures(l)) {
                let mut answer = a[1].to_string();
                let mut k = j + 1;
                while k < lines.len() && !lines[k].trim().is_empty() && !Q_RE.is_match(lines[k]) {
                    answer.push('\n');
                    answer.push_str(lines[k]);
                    k += 1;
                }
                if !answer.trim().is_empty() {
                    cards.push(CardDraft {
                        front: question,
                        back: answer.trim().to_string(),
                        language: "markdown".into(),
                        card_type: "qa".into(),
                    });
                }
                i = k;
                continue;
            }
        }
        i += 1;
    }
    cards
}

fn definition_cards(md: &str) -> Vec<CardDraft> {
    let lines = outside_fences(md);
    let mut cards = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some(c) = BOLD_DEF_RE.captures(line) {
            cards.push(def_card(&c[1], &c[2]));
        } else if let Some(c) = DL_DEF_RE.captures(line) {
            // Sintaxis de lista de definición: `Término` en la línea anterior.
            if let Some(term) = i.checked_sub(1).map(|p| lines[p].trim()) {
                if !term.is_empty() && !term.starts_with(['#', '-', '*', '>', '|']) && term.len() <= 80 {
                    cards.push(def_card(term, &c[1]));
                }
            }
        }
    }
    cards
}

fn def_card(term: &str, def: &str) -> CardDraft {
    CardDraft {
        front: format!("Define: **{}**", term.trim()),
        back: def.trim().to_string(),
        language: "markdown".into(),
        card_type: "definition".into(),
    }
}

/// Longitud y carácter de una valla de código (```` ``` ```` o `~~~`) al inicio de línea.
fn fence_of(line: &str) -> Option<(char, usize)> {
    let t = line.trim_start();
    if line.len() - t.len() > 3 {
        return None; // con 4+ espacios es código indentado, no una valla
    }
    let c = t.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = t.chars().take_while(|x| *x == c).count();
    (n >= 3).then_some((c, n))
}

/// Líneas del documento, sustituyendo por vacías las que están dentro de bloques de código.
/// Una valla solo se cierra con otra del mismo carácter y al menos la misma longitud
/// (así ```` ```` ```` puede contener ```` ``` ````).
fn outside_fences(md: &str) -> Vec<&str> {
    let mut open: Option<(char, usize)> = None;
    md.lines()
        .map(|l| match (open, fence_of(l)) {
            (None, Some(f)) => {
                open = Some(f);
                ""
            }
            (Some((c, n)), Some((c2, n2))) if c == c2 && n2 >= n && l.trim().chars().all(|x| x == c) => {
                open = None;
                ""
            }
            (Some(_), _) => "",
            (None, None) => l,
        })
        .collect()
}

/// Todas las tarjetas deterministas de un documento Markdown, sin duplicados.
pub fn extract_cards(md: &str) -> Vec<CardDraft> {
    let mut cards: Vec<CardDraft> = sections(md).iter().filter_map(section_card).collect();
    cards.extend(qa_cards(md));
    cards.extend(definition_cards(md));
    let mut seen = HashSet::new();
    cards.retain(|c| seen.insert(c.front.clone()));
    cards
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"# Acceso a Datos

Intro que no pertenece a ninguna sección.

## JDBC

JDBC es la API estándar de Java para conectarse a bases de datos relacionales.

```java
Connection c = DriverManager.getConnection(url, user, pass);
```

### PreparedStatement

Evita la **inyección SQL** precompilando la consulta con `?`.

- Reutilizable
- Más rápido en bucles

## Vacía

## Glosario

- **ORM**: Mapeo objeto-relacional entre clases y tablas.
- **DAO** — Objeto que encapsula el acceso a datos de una entidad.

Transacción
: Conjunto de operaciones que se ejecutan como una unidad atómica.

Q: ¿Qué método confirma una transacción en JDBC?
A: `connection.commit()`
tras desactivar el autocommit.

```text
Q: esto está dentro de un bloque y no cuenta
A: nada
```
"#;

    #[test]
    fn extracts_sections_with_context() {
        let secs = sections(SAMPLE);
        let headings: Vec<_> = secs.iter().map(|s| s.heading.as_str()).collect();
        assert!(headings.contains(&"JDBC"));
        assert!(headings.contains(&"JDBC › PreparedStatement"));
        assert!(!headings.contains(&"Vacía"), "las secciones vacías se descartan");
        let jdbc = secs.iter().find(|s| s.heading == "JDBC").unwrap();
        assert!(jdbc.paragraph.starts_with("JDBC es la API"));
        let (lang, code) = jdbc.code.as_ref().unwrap();
        assert_eq!(lang, "java");
        assert!(code.contains("DriverManager"));
        let ps = secs.iter().find(|s| s.heading.ends_with("PreparedStatement")).unwrap();
        assert!(ps.paragraph.contains("`?`"));
        assert_eq!(ps.bullets, vec!["Reutilizable", "Más rápido en bucles"]);
    }

    #[test]
    fn extracts_qa_and_definitions() {
        let cards = extract_cards(SAMPLE);
        let qa: Vec<_> = cards.iter().filter(|c| c.card_type == "qa").collect();
        assert_eq!(qa.len(), 1, "{qa:?}");
        assert!(qa[0].front.contains("confirma una transacción"));
        assert!(qa[0].back.contains("commit()") && qa[0].back.contains("autocommit"));

        let defs: Vec<_> = cards.iter().filter(|c| c.card_type == "definition").collect();
        let fronts: Vec<_> = defs.iter().map(|c| c.front.as_str()).collect();
        assert!(fronts.contains(&"Define: **ORM**"));
        assert!(fronts.contains(&"Define: **DAO**"));
        assert!(fronts.contains(&"Define: **Transacción**"));

        let concept = cards.iter().find(|c| c.front.starts_with("**JDBC**")).unwrap();
        assert!(concept.back.contains("```java"));
    }

    #[test]
    fn title_is_first_h1() {
        assert_eq!(title(SAMPLE).as_deref(), Some("Acceso a Datos"));
        assert_eq!(title("sin título"), None);
        assert_eq!(title(""), None);
        assert_eq!(title("#"), None, "un H1 vacío no es título");
    }

    #[test]
    fn title_ignores_code_and_accepts_setext_and_bom() {
        let md = "```bash\n# instala dependencias\nnpm i\n```\n\n# Título `real`\n";
        assert_eq!(title(md).as_deref(), Some("Título real"));
        assert_eq!(title("Hilos en Java\n=============\n\nTexto").as_deref(), Some("Hilos en Java"));
        assert_eq!(title("\u{feff}# Con BOM\n").as_deref(), Some("Con BOM"));
        assert_eq!(title("## Solo H2\n").as_deref(), None);
    }

    #[test]
    fn nested_lists_tables_and_callouts() {
        let md = "## Colecciones\n\n> [!TIP] Usa la interfaz, no la implementación.\n\n- Listas:\n  - `ArrayList`\n  - `LinkedList`\n- Conjuntos\n  - `HashSet`\n\n| a | b |\n|---|---|\n| no | resume |\n";
        let secs = sections(md);
        assert_eq!(secs.len(), 1);
        assert_eq!(secs[0].paragraph, "Usa la interfaz, no la implementación.", "sin el marcador del callout");
        assert_eq!(secs[0].bullets, vec!["Listas: `ArrayList`; `LinkedList`", "Conjuntos; `HashSet`"]);
        assert!(!secs[0].paragraph.contains("resume"), "las tablas no se resumen");
    }

    #[test]
    fn fences_need_matching_length_and_unclosed_fences_do_not_leak() {
        let md = "````md\n```\nQ: dentro del bloque externo\nA: no cuenta\n```\n````\n\nP: ¿Qué es un hilo?\nR: Una unidad de ejecución dentro de un proceso.\n";
        let qa: Vec<_> = qa_cards(md);
        assert_eq!(qa.len(), 1, "{qa:?}");
        assert_eq!(qa[0].front, "¿Qué es un hilo?");

        let unclosed = "Q: antes\nA: sí\n\n```\nQ: después de una valla sin cerrar\nA: no";
        assert_eq!(qa_cards(unclosed).len(), 1);
    }

    #[test]
    fn qa_variants_and_malformed_input() {
        let md = "- **Pregunta:** ¿Qué es JPA?\n- **Respuesta:** La especificación de persistencia de Java.\n\nQ: sin respuesta\n\nTexto normal.\n";
        let cards = qa_cards(md);
        assert_eq!(cards.len(), 1, "{cards:?}");
        assert_eq!(cards[0].front, "¿Qué es JPA?");
        assert_eq!(cards[0].back, "La especificación de persistencia de Java.");

        for src in ["", "#", "##", "- ", "Q:", "A:", ": def sin término", "```", "| a |\n|---|", "## H\n\n```\nsin cerrar"] {
            let _ = extract_cards(src);
            let _ = title(src);
        }
        // Una sección que solo tiene código pide reproducir el ejemplo.
        let only_code = extract_cards("## Ejemplo\n\n```kotlin\nval x = 1\n```\n");
        assert_eq!(only_code.len(), 1);
        assert!(only_code[0].back.contains("```kotlin"));
    }

    #[test]
    fn cards_are_deduplicated_by_front() {
        let md = "## JDBC\n\nAPI de Java.\n\n## JDBC\n\nOtra vez.\n";
        assert_eq!(extract_cards(md).len(), 1);
    }
}
