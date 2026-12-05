import { Channel, invoke } from "@tauri-apps/api/core";
import type {
  AiStatus,
  AppError,
  AppInfo,
  CheatsheetItem,
  Dashboard,
  ExamAttemptSummary,
  ExamResult,
  Flashcard,
  FlashcardFilter,
  FlashcardInput,
  ImportProgress,
  ImportRequest,
  ImportSummary,
  Module,
  ModuleInput,
  Note,
  NoteInput,
  NoteSummary,
  Question,
  QuestionInput,
} from "./types";

/** Texto legible para cualquier error devuelto por un comando. */
export function errorMessage(e: unknown): string {
  if (typeof e === "string") return e;
  if (e && typeof e === "object" && "message" in e) return String((e as AppError).message);
  return "Error desconocido";
}

/** El backend devolvió `AppError::Cancelled`. */
export function isCancelled(e: unknown): boolean {
  return !!e && typeof e === "object" && (e as AppError).kind === "cancelled";
}

// Comunicación exclusiva con el backend Rust mediante invoke(); sin HTTP intermedio.
export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),

  listModules: () => invoke<Module[]>("list_modules"),
  createModule: (input: ModuleInput) => invoke<Module>("create_module", { input }),
  updateModule: (id: number, input: ModuleInput) => invoke<Module>("update_module", { id, input }),
  deleteModule: (id: number) => invoke<void>("delete_module", { id }),

  listNotes: (moduleId: number | null, search?: string) =>
    invoke<NoteSummary[]>("list_notes", { moduleId, search: search || null }),
  getNote: (id: number) => invoke<Note>("get_note", { id }),
  createNote: (input: NoteInput) => invoke<Note>("create_note", { input }),
  updateNote: (id: number, input: NoteInput) => invoke<Note>("update_note", { id, input }),
  deleteNote: (id: number) => invoke<void>("delete_note", { id }),
  getCheatsheet: (moduleId: number) => invoke<CheatsheetItem[]>("get_cheatsheet", { moduleId }),
  generateCardsFromNote: (id: number) => invoke<number>("generate_cards_from_note", { id }),

  listFlashcards: (filter: FlashcardFilter) => invoke<Flashcard[]>("list_flashcards", { filter }),
  getReviewQueue: (moduleId: number | null, language: string | null, limit = 50) =>
    invoke<Flashcard[]>("get_review_queue", { moduleId, language, limit }),
  createFlashcard: (input: FlashcardInput) => invoke<Flashcard>("create_flashcard", { input }),
  updateFlashcard: (id: number, input: FlashcardInput) => invoke<Flashcard>("update_flashcard", { id, input }),
  deleteFlashcard: (id: number) => invoke<void>("delete_flashcard", { id }),
  reviewFlashcard: (id: number, rating: 1 | 2 | 3) => invoke<Flashcard>("review_flashcard", { id, rating }),

  listQuestions: (moduleId: number | null) => invoke<Question[]>("list_questions", { moduleId }),
  createQuestion: (input: QuestionInput) => invoke<Question>("create_question", { input }),
  deleteQuestion: (id: number) => invoke<void>("delete_question", { id }),
  startExam: (moduleId: number | null, count: number) =>
    invoke<Question[]>("start_exam", { config: { moduleId, count } }),
  submitExam: (submission: {
    moduleId: number | null;
    answers: { questionId: number; selectedIndex: number | null }[];
    durationSecs: number;
    timeLimitSecs: number | null;
  }) => invoke<ExamResult>("submit_exam", { submission }),
  getAttempt: (id: number) => invoke<ExamResult>("get_attempt", { id }),
  listAttempts: (limit = 50) => invoke<ExamAttemptSummary[]>("list_attempts", { limit }),
  cardsFromAttempt: (id: number) => invoke<number>("cards_from_attempt", { id }),

  getDashboard: () => invoke<Dashboard>("get_dashboard"),
  logStudySession: (moduleId: number | null, kind: "pomodoro" | "review" | "exam" | "reading", minutes: number) =>
    invoke<void>("log_study_session", { moduleId, kind, minutes }),

  importSource: (request: ImportRequest, onProgress: (p: ImportProgress) => void) => {
    const channel = new Channel<ImportProgress>();
    channel.onmessage = onProgress;
    return invoke<ImportSummary>("import_source", { request, onProgress: channel });
  },
  cancelImport: () => invoke<boolean>("cancel_import"),
  getSettings: () => invoke<Record<string, string>>("get_settings"),
  setSetting: (key: string, value: string) => invoke<void>("set_setting", { key, value }),
  checkAi: (endpoint: string, apiKey?: string) => invoke<AiStatus>("check_ai", { endpoint, apiKey: apiKey || null }),
};
