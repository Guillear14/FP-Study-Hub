import { lazy, Suspense, useEffect } from "react";
import { AlertCircle, CheckCircle2, Info } from "lucide-react";
import { Sidebar } from "./components/Sidebar";
import { Spinner, cx } from "./components/ui";
import { useApp, type View } from "./context/AppContext";
import Dashboard from "./pages/Dashboard";

// El resto de vistas se cargan bajo demanda: el arranque solo necesita el panel.
const Notes = lazy(() => import("./pages/Notes"));
const Flashcards = lazy(() => import("./pages/Flashcards"));
const Exams = lazy(() => import("./pages/Exams"));
const ImportPage = lazy(() => import("./pages/Import"));

const SHORTCUTS: Record<string, View> = { "1": "dashboard", "2": "notes", "3": "flashcards", "4": "exams", "5": "import" };

export default function App() {
  const { view, setView, toasts } = useApp();

  // Ctrl+1…5 para navegar entre vistas.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && SHORTCUTS[e.key]) {
        e.preventDefault();
        setView(SHORTCUTS[e.key]);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [setView]);

  return (
    <div className="flex h-full overflow-hidden">
      <Sidebar />
      <main className="flex min-w-0 flex-1 flex-col overflow-hidden">
        <Suspense fallback={<Spinner />}>
          {view === "dashboard" && <Dashboard />}
          {view === "notes" && <Notes />}
          {view === "flashcards" && <Flashcards />}
          {view === "exams" && <Exams />}
          {view === "import" && <ImportPage />}
        </Suspense>
      </main>

      <div className="pointer-events-none fixed bottom-4 right-4 z-[60] flex w-96 flex-col gap-2">
        {toasts.map((t) => (
          <div
            key={t.id}
            role="status"
            className={cx(
              "animate-in pointer-events-auto flex items-start gap-2.5 rounded-lg border px-3.5 py-2.5 text-sm shadow-xl backdrop-blur",
              t.kind === "error" && "border-red-500/40 bg-red-950/80 text-red-100",
              t.kind === "ok" && "border-emerald-500/30 bg-emerald-950/80 text-emerald-100",
              t.kind === "info" && "border-indigo-500/40 bg-indigo-950/80 text-indigo-100",
            )}
          >
            {t.kind === "error" ? <AlertCircle className="mt-0.5 size-4 shrink-0" /> : t.kind === "ok" ? <CheckCircle2 className="mt-0.5 size-4 shrink-0" /> : <Info className="mt-0.5 size-4 shrink-0" />}
            <span className="selectable">{t.text}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
