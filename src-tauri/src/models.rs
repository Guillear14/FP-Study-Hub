//! DTOs compartidos con el frontend (camelCase en JSON).

use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Module {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub color: String,
    pub note_count: i64,
    pub card_count: i64,
    pub due_count: i64,
    pub question_count: i64,
    /// 0-100: media de min(intervalo, 21) / 21 de sus tarjetas.
    pub mastery: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleInput {
    pub name: String,
    pub description: Option<String>,
    pub color: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteSummary {
    pub id: i64,
    pub module_id: i64,
    pub title: String,
    pub topic: String,
    pub kind: String,
    pub language: String,
    pub source_path: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: i64,
    pub module_id: i64,
    pub title: String,
    pub topic: String,
    pub kind: String,
    pub language: String,
    pub content: String,
    pub source_path: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteInput {
    pub module_id: i64,
    pub title: String,
    pub topic: Option<String>,
    pub kind: Option<String>,
    pub language: Option<String>,
    pub content: String,
}

#[derive(Debug, Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CheatsheetItem {
    pub note_id: i64,
    pub note_title: String,
    pub heading: String,
    pub summary: String,
    pub bullets: Vec<String>,
    pub code: Option<String>,
    pub code_lang: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Flashcard {
    pub id: i64,
    pub module_id: i64,
    pub module_name: String,
    pub note_id: Option<i64>,
    pub front: String,
    pub back: String,
    pub language: String,
    pub card_type: String,
    pub source: String,
    pub ease: f64,
    pub interval_days: i64,
    pub repetitions: i64,
    pub lapses: i64,
    pub due_date: String,
    pub last_reviewed: Option<String>,
    /// El archivo de origen cambió tras importar la tarjeta y ya tenía repasos.
    pub stale: bool,
    /// Días hasta el próximo repaso si se pulsa Difícil, Bien o Fácil.
    pub next_intervals: [i64; 3],
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlashcardInput {
    pub module_id: i64,
    pub front: String,
    pub back: String,
    pub language: Option<String>,
    pub card_type: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FlashcardFilter {
    pub module_id: Option<i64>,
    pub language: Option<String>,
    pub due_only: Option<bool>,
    pub search: Option<String>,
    pub limit: Option<i64>,
}

/// Tarjeta generada por un extractor (aún sin persistir).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardDraft {
    pub front: String,
    pub back: String,
    pub language: String,
    pub card_type: String,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: i64,
    pub module_id: i64,
    pub module_name: String,
    pub kind: String,
    pub prompt: String,
    pub code: Option<String>,
    pub language: Option<String>,
    pub options: Vec<String>,
    pub correct_index: i64,
    pub explanation: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionInput {
    pub module_id: i64,
    pub kind: String,
    pub prompt: String,
    pub code: Option<String>,
    pub language: Option<String>,
    pub options: Vec<String>,
    pub correct_index: i64,
    pub explanation: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExamConfig {
    pub module_id: Option<i64>,
    pub count: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExamAnswerInput {
    pub question_id: i64,
    pub selected_index: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExamSubmission {
    pub module_id: Option<i64>,
    pub answers: Vec<ExamAnswerInput>,
    pub duration_secs: i64,
    pub time_limit_secs: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExamMistake {
    pub question: Question,
    pub selected_index: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExamResult {
    pub attempt_id: i64,
    pub module_name: Option<String>,
    pub total: i64,
    pub correct: i64,
    pub score: f64,
    pub duration_secs: i64,
    pub created_at: String,
    pub mistakes: Vec<ExamMistake>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExamAttemptSummary {
    pub id: i64,
    pub module_name: Option<String>,
    pub total: i64,
    pub correct: i64,
    pub score: f64,
    pub duration_secs: i64,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpcomingDay {
    pub date: String,
    pub count: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dashboard {
    pub streak_days: i64,
    pub minutes_today: i64,
    pub reviews_today: i64,
    pub total_cards: i64,
    pub due_today: i64,
    pub overall_mastery: f64,
    pub modules: Vec<Module>,
    pub upcoming: Vec<UpcomingDay>,
    pub recent_attempts: Vec<ExamAttemptSummary>,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ImportSource {
    Git { url: String },
    Folder { path: String },
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AiConfig {
    /// `http://localhost:11434` (Ollama) o una URL terminada en `/v1` (API compatible OpenAI).
    pub endpoint: String,
    pub model: String,
    pub api_key: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportRequest {
    pub source: ImportSource,
    pub extensions: Vec<String>,
    pub target_module_id: Option<i64>,
    pub use_ai: bool,
    pub ai: Option<AiConfig>,
}

#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub root: String,
    pub git_action: Option<String>,
    pub files_scanned: i64,
    pub markdown_notes: i64,
    pub code_files: i64,
    pub flashcards: i64,
    pub ai_flashcards: i64,
    /// Archivos sin cambios desde la última importación (o con contenido idéntico en el módulo).
    pub duplicates_skipped: i64,
    /// Apuntes ya importados cuyo archivo de origen cambió y se han actualizado.
    pub notes_updated: i64,
    /// Tarjetas sin repasar eliminadas porque su archivo de origen cambió.
    pub cards_removed: i64,
    /// Tarjetas con historial de repasos conservadas y marcadas como «origen modificado».
    pub cards_marked_stale: i64,
    pub modules_created: Vec<String>,
    pub modules_used: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    pub available: bool,
    pub endpoint: String,
    pub models: Vec<String>,
    pub message: String,
}

/// Evento de progreso de una importación, enviado por un `tauri::ipc::Channel`.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ImportProgress {
    /// `git`, `scan`, `ai`, `save` o `done`.
    pub stage: &'static str,
    pub message: String,
    pub current: usize,
    pub total: usize,
}
