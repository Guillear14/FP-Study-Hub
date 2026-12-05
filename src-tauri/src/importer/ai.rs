//! Enriquecimiento opcional con un LLM local (Ollama) o una API compatible con OpenAI.
//! Si no hay servicio disponible la importación sigue con la generación determinista.

use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::error::{AppError, AppResult};
use crate::models::{AiConfig, AiStatus, CardDraft};

pub const DEFAULT_ENDPOINT: &str = "http://localhost:11434";
pub const DEFAULT_MODEL: &str = "llama3.2";
const MAX_CHARS: usize = 6_000;
const MAX_CARDS_PER_FILE: usize = 6;

fn is_openai(endpoint: &str) -> bool {
    endpoint.trim_end_matches('/').ends_with("/v1")
}

fn base(endpoint: &str) -> String {
    let e = endpoint.trim().trim_end_matches('/');
    if e.is_empty() { DEFAULT_ENDPOINT.to_string() } else { e.to_string() }
}

pub fn client(timeout: Duration) -> AppResult<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(timeout).connect_timeout(Duration::from_secs(2)).build()?)
}

/// Comprueba si el servicio responde y lista sus modelos.
pub async fn status(endpoint: &str, api_key: Option<&str>) -> AiStatus {
    let endpoint = base(endpoint);
    let result: AppResult<Vec<String>> = async {
        let http = client(Duration::from_secs(3))?;
        if is_openai(&endpoint) {
            #[derive(Deserialize)]
            struct M { id: String }
            #[derive(Deserialize)]
            struct R { data: Vec<M> }
            let mut req = http.get(format!("{endpoint}/models"));
            if let Some(k) = api_key.filter(|k| !k.is_empty()) {
                req = req.bearer_auth(k);
            }
            let r: R = req.send().await?.error_for_status()?.json().await?;
            Ok(r.data.into_iter().map(|m| m.id).collect())
        } else {
            #[derive(Deserialize)]
            struct M { name: String }
            #[derive(Deserialize)]
            struct R { models: Vec<M> }
            let r: R = http.get(format!("{endpoint}/api/tags")).send().await?.error_for_status()?.json().await?;
            Ok(r.models.into_iter().map(|m| m.name).collect())
        }
    }
    .await;

    match result {
        Ok(models) if models.is_empty() => AiStatus {
            available: false,
            endpoint,
            models,
            message: "El servicio responde pero no tiene modelos descargados (ej. `ollama pull llama3.2`).".into(),
        },
        Ok(models) => AiStatus {
            available: true,
            endpoint,
            message: format!("{} modelo(s) disponibles", models.len()),
            models,
        },
        Err(e) => AiStatus { available: false, endpoint, models: vec![], message: format!("No disponible: {e}") },
    }
}

fn prompt(file_name: &str, language: &str, content: &str) -> String {
    let snippet: String = content.chars().take(MAX_CHARS).collect();
    format!(
        "Eres un profesor de Formación Profesional (Desarrollo de Aplicaciones Multiplataforma).\n\
         A partir del archivo `{file_name}` (lenguaje: {language}) genera como máximo {MAX_CARDS_PER_FILE} flashcards en español:\n\
         - Tarjetas conceptuales (qué es, para qué sirve, cuándo usarlo).\n\
         - Al menos una tarjeta \"detecta el error\": en el anverso un fragmento de código con un bug sutil \
           (en bloque ```), en el reverso el error explicado y el código corregido.\n\
         Responde SOLO con JSON válido con esta forma exacta:\n\
         {{\"cards\":[{{\"front\":\"...\",\"back\":\"...\",\"type\":\"concept|spot_the_bug\"}}]}}\n\
         Usa Markdown dentro de front/back.\n\n--- ARCHIVO ---\n{snippet}"
    )
}

#[derive(Deserialize)]
struct AiCards {
    cards: Vec<AiCard>,
}

#[derive(Deserialize)]
struct AiCard {
    front: String,
    back: String,
    #[serde(rename = "type", default)]
    kind: Option<String>,
}

/// Parsea la respuesta del modelo tolerando texto o vallas ``` alrededor del JSON.
pub fn parse_cards(raw: &str, language: &str) -> AppResult<Vec<CardDraft>> {
    let start = raw.find('{').ok_or_else(|| AppError::Ai("la respuesta no contiene JSON".into()))?;
    let end = raw.rfind('}').ok_or_else(|| AppError::Ai("JSON incompleto".into()))?;
    let parsed: AiCards = serde_json::from_str(&raw[start..=end])?;
    Ok(parsed
        .cards
        .into_iter()
        .filter(|c| !c.front.trim().is_empty() && !c.back.trim().is_empty())
        .take(MAX_CARDS_PER_FILE)
        .map(|c| CardDraft {
            front: c.front.trim().to_string(),
            back: c.back.trim().to_string(),
            language: language.to_string(),
            card_type: match c.kind.as_deref() {
                Some("spot_the_bug") => "spot_the_bug".into(),
                _ => "ai".into(),
            },
        })
        .collect())
}

pub async fn generate_cards(
    http: &reqwest::Client,
    cfg: &AiConfig,
    file_name: &str,
    language: &str,
    content: &str,
) -> AppResult<Vec<CardDraft>> {
    let endpoint = base(&cfg.endpoint);
    let model = if cfg.model.trim().is_empty() { DEFAULT_MODEL } else { cfg.model.trim() };
    let prompt = prompt(file_name, language, content);

    let raw = if is_openai(&endpoint) {
        let mut req = http.post(format!("{endpoint}/chat/completions")).json(&json!({
            "model": model,
            "temperature": 0.2,
            "response_format": { "type": "json_object" },
            "messages": [{ "role": "user", "content": prompt }]
        }));
        if let Some(k) = cfg.api_key.as_deref().filter(|k| !k.is_empty()) {
            req = req.bearer_auth(k);
        }
        let v: serde_json::Value = req.send().await?.error_for_status()?.json().await?;
        v["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_string()
    } else {
        let v: serde_json::Value = http
            .post(format!("{endpoint}/api/generate"))
            .json(&json!({
                "model": model,
                "prompt": prompt,
                "stream": false,
                "format": "json",
                "options": { "temperature": 0.2 }
            }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        v["response"].as_str().unwrap_or_default().to_string()
    };
    parse_cards(&raw, language)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fenced_json() {
        let raw = "Aquí tienes:\n```json\n{\"cards\":[{\"front\":\"¿Qué es un DAO?\",\"back\":\"Patrón...\",\"type\":\"concept\"},{\"front\":\"Bug\",\"back\":\"Fix\",\"type\":\"spot_the_bug\"},{\"front\":\"\",\"back\":\"x\"}]}\n```";
        let cards = parse_cards(raw, "java").unwrap();
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].card_type, "ai");
        assert_eq!(cards[1].card_type, "spot_the_bug");
        assert!(parse_cards("sin json", "java").is_err());
    }

    #[test]
    fn detects_api_style() {
        assert!(is_openai("http://localhost:1234/v1"));
        assert!(!is_openai("http://localhost:11434"));
    }
}
