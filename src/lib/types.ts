// Espejo de src-tauri/src/models.rs (serde camelCase).

export interface Module {
  id: number;
  name: string;
  description: string;
  color: string;
  noteCount: number;
  cardCount: number;
  dueCount: number;
  questionCount: number;
  mastery: number;
}

export interface ModuleInput {
  name: string;
  description?: string;
  color?: string;
}

export type NoteKind = "markdown" | "code";

export interface NoteSummary {
  id: number;
  moduleId: number;
  title: string;
  topic: string;
  kind: NoteKind;
  language: string;
  sourcePath: string | null;
  updatedAt: string;
}

export interface Note extends NoteSummary {
  content: string;
  createdAt: string;
}

export interface NoteInput {
  moduleId: number;
  title: string;
  topic?: string;
  kind?: NoteKind;
  language?: string;
  content: string;
}

export interface CheatsheetItem {
  noteId: number;
  noteTitle: string;
  heading: string;
  summary: string;
  bullets: string[];
  code: string | null;
  codeLang: string | null;
}

export interface Flashcard {
  id: number;
  moduleId: number;
  moduleName: string;
  noteId: number | null;
  front: string;
  back: string;
  language: string;
  cardType: string;
  source: string;
  ease: number;
  intervalDays: number;
  repetitions: number;
  lapses: number;
  dueDate: string;
  lastReviewed: string | null;
  /** El archivo de origen cambió tras importarla y ya tenía repasos. */
  stale: boolean;
  /** Días hasta el próximo repaso si se pulsa Difícil, Bien o Fácil (calculado en Rust). */
  nextIntervals: [number, number, number];
}

export interface FlashcardInput {
  moduleId: number;
  front: string;
  back: string;
  language?: string;
  cardType?: string;
}

export interface FlashcardFilter {
  moduleId?: number | null;
  language?: string | null;
  dueOnly?: boolean;
  search?: string;
  limit?: number;
}

export interface Question {
  id: number;
  moduleId: number;
  moduleName: string;
  kind: "mcq" | "code";
  prompt: string;
  code: string | null;
  language: string | null;
  options: string[];
  correctIndex: number;
  explanation: string;
}

export type QuestionInput = Omit<Question, "id" | "moduleName">;

export interface ExamMistake {
  question: Question;
  selectedIndex: number | null;
}

export interface ExamResult {
  attemptId: number;
  moduleName: string | null;
  total: number;
  correct: number;
  score: number;
  durationSecs: number;
  createdAt: string;
  mistakes: ExamMistake[];
}

export interface ExamAttemptSummary {
  id: number;
  moduleName: string | null;
  total: number;
  correct: number;
  score: number;
  durationSecs: number;
  createdAt: string;
}

export interface Dashboard {
  streakDays: number;
  minutesToday: number;
  reviewsToday: number;
  totalCards: number;
  dueToday: number;
  overallMastery: number;
  modules: Module[];
  upcoming: { date: string; count: number }[];
  recentAttempts: ExamAttemptSummary[];
}

export type ImportSource = { type: "git"; url: string } | { type: "folder"; path: string };

export interface AiConfig {
  endpoint: string;
  model: string;
  apiKey?: string | null;
}

export interface ImportRequest {
  source: ImportSource;
  extensions: string[];
  targetModuleId: number | null;
  useAi: boolean;
  ai: AiConfig | null;
}

export interface ImportSummary {
  root: string;
  gitAction: string | null;
  filesScanned: number;
  markdownNotes: number;
  codeFiles: number;
  flashcards: number;
  aiFlashcards: number;
  duplicatesSkipped: number;
  notesUpdated: number;
  cardsRemoved: number;
  cardsMarkedStale: number;
  modulesCreated: string[];
  modulesUsed: string[];
  warnings: string[];
}

export type ImportStage = "git" | "scan" | "ai" | "save" | "done";

/** Evento de progreso enviado por el backend durante una importación. */
export interface ImportProgress {
  stage: ImportStage;
  message: string;
  current: number;
  total: number;
}

export interface AiStatus {
  available: boolean;
  endpoint: string;
  models: string[];
  message: string;
}

export interface AppInfo {
  version: string;
  dataDir: string;
  reposDir: string;
}

/** Error serializado por AppError en Rust. */
export interface AppError {
  kind: string;
  message: string;
}
