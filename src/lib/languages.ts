export const LANGUAGES = [
  { id: "markdown", label: "Markdown", color: "#94a3b8" },
  { id: "java", label: "Java", color: "#f97316" },
  { id: "kotlin", label: "Kotlin", color: "#a855f7" },
  { id: "csharp", label: "C#", color: "#22c55e" },
  { id: "sql", label: "SQL", color: "#06b6d4" },
] as const;

export type LanguageId = (typeof LANGUAGES)[number]["id"];

export function languageLabel(id: string | null | undefined): string {
  return LANGUAGES.find((l) => l.id === id)?.label ?? (id || "Texto");
}

export function languageColor(id: string | null | undefined): string {
  return LANGUAGES.find((l) => l.id === id)?.color ?? "#64748b";
}

export const CARD_TYPES: Record<string, string> = {
  manual: "Manual",
  concept: "Concepto",
  definition: "Definición",
  qa: "Pregunta",
  doc_to_code: "Comentario → código",
  code_to_purpose: "Código → propósito",
  spot_the_bug: "Detecta el error",
  ai: "IA",
  exam_mistake: "Fallo de examen",
};

export const EXTENSIONS = ["md", "java", "kt", "cs", "sql"] as const;

export function formatDuration(secs: number): string {
  const m = Math.floor(secs / 60);
  const s = Math.max(0, Math.floor(secs % 60));
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

export function relativeDay(date: string): string {
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const d = new Date(`${date}T00:00:00`);
  const diff = Math.round((d.getTime() - today.getTime()) / 86_400_000);
  if (diff <= 0) return "hoy";
  if (diff === 1) return "mañana";
  if (diff < 7) return d.toLocaleDateString("es-ES", { weekday: "short" });
  return `en ${diff} días`;
}
