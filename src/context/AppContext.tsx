import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, errorMessage, isCancelled } from "../lib/api";
import type { ImportProgress, ImportRequest, ImportSummary, Module } from "../lib/types";

export type View = "dashboard" | "notes" | "flashcards" | "exams" | "import";

export interface Toast {
  id: number;
  kind: "ok" | "error" | "info";
  text: string;
}

export type PomodoroPhase = "work" | "break";

export interface PomodoroState {
  phase: PomodoroPhase;
  /** Segundos restantes de la fase actual. */
  remaining: number;
  running: boolean;
  workMin: number;
  breakMin: number;
  completedToday: number;
}

export interface ImportState {
  running: boolean;
  cancelling: boolean;
  progress: ImportProgress | null;
  summary: ImportSummary | null;
}

/** Devuelve `false` para impedir salir de la vista actual (p. ej. examen en curso). */
export type LeaveGuard = () => boolean;

interface Ctx {
  view: View;
  setView: (v: View) => void;
  setLeaveGuard: (guard: LeaveGuard | null) => void;
  modules: Module[];
  refreshModules: () => Promise<void>;
  activeModuleId: number | null;
  setActiveModuleId: (id: number | null) => void;
  activeModule: Module | null;
  toast: (text: string, kind?: Toast["kind"]) => void;
  toastError: (e: unknown) => void;
  toasts: Toast[];
  pomodoro: PomodoroState;
  pomodoroToggle: () => void;
  pomodoroReset: () => void;
  pomodoroSkip: () => void;
  importState: ImportState;
  startImport: (request: ImportRequest) => Promise<void>;
  cancelImport: () => void;
  clearImportSummary: () => void;
  dataVersion: number;
  bumpData: () => void;
}

const AppCtx = createContext<Ctx | null>(null);

export function useApp(): Ctx {
  const ctx = useContext(AppCtx);
  if (!ctx) throw new Error("useApp fuera de AppProvider");
  return ctx;
}

const ACTIVE_KEY = "fpsh.activeModule";

function beep() {
  try {
    const ac = new AudioContext();
    const o = ac.createOscillator();
    const g = ac.createGain();
    o.frequency.value = 880;
    g.gain.setValueAtTime(0.15, ac.currentTime);
    g.gain.exponentialRampToValueAtTime(0.001, ac.currentTime + 0.8);
    o.connect(g).connect(ac.destination);
    o.start();
    o.stop(ac.currentTime + 0.8);
  } catch {
    /* sin audio disponible: el aviso visual basta */
  }
}

/**
 * Estado interno del pomodoro. Mientras corre se guarda la hora de fin (`endsAt`) en
 * lugar de restar 1 cada segundo: los temporizadores del WebView se ralentizan con la
 * ventana minimizada y el contador se desfasaría.
 */
interface PomodoroCore {
  phase: PomodoroPhase;
  endsAt: number | null;
  pausedMs: number;
  workMin: number;
  breakMin: number;
  completedToday: number;
}

const phaseMs = (p: Pick<PomodoroCore, "phase" | "workMin" | "breakMin">) =>
  (p.phase === "work" ? p.workMin : p.breakMin) * 60_000;

export function AppProvider({ children }: { children: ReactNode }) {
  const [view, setViewState] = useState<View>("dashboard");
  const [modules, setModules] = useState<Module[]>([]);
  const [activeModuleId, setActiveState] = useState<number | null>(() => {
    const v = localStorage.getItem(ACTIVE_KEY);
    const n = v ? Number(v) : NaN;
    return Number.isFinite(n) ? n : null;
  });
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [dataVersion, setDataVersion] = useState(0);
  const toastId = useRef(0);
  const leaveGuard = useRef<LeaveGuard | null>(null);

  const toast = useCallback((text: string, kind: Toast["kind"] = "ok") => {
    const id = ++toastId.current;
    setToasts((t) => [...t.slice(-4), { id, kind, text }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), kind === "error" ? 6000 : 3200);
  }, []);
  const toastError = useCallback((e: unknown) => toast(errorMessage(e), "error"), [toast]);

  const setView = useCallback(
    (v: View) => {
      if (v === view) return;
      const guard = leaveGuard.current;
      if (guard && !guard()) return;
      leaveGuard.current = null;
      setViewState(v);
    },
    [view],
  );
  const setLeaveGuard = useCallback((guard: LeaveGuard | null) => {
    leaveGuard.current = guard;
  }, []);

  const refreshModules = useCallback(async () => {
    try {
      const list = await api.listModules();
      setModules(list);
      setActiveState((cur) => (cur !== null && !list.some((m) => m.id === cur) ? null : cur));
    } catch (e) {
      toastError(e);
    }
  }, [toastError]);

  const bumpData = useCallback(() => {
    setDataVersion((v) => v + 1);
    void refreshModules();
  }, [refreshModules]);

  useEffect(() => {
    void refreshModules();
  }, [refreshModules]);

  const setActiveModuleId = useCallback((id: number | null) => {
    setActiveState(id);
    if (id === null) localStorage.removeItem(ACTIVE_KEY);
    else localStorage.setItem(ACTIVE_KEY, String(id));
  }, []);

  // ───── Pomodoro (global: sigue corriendo al cambiar de vista) ─────
  const [core, setCore] = useState<PomodoroCore>({
    phase: "work",
    endsAt: null,
    pausedMs: 25 * 60_000,
    workMin: 25,
    breakMin: 5,
    completedToday: 0,
  });
  const [now, setNow] = useState(() => Date.now());
  const activeRef = useRef(activeModuleId);
  useEffect(() => {
    activeRef.current = activeModuleId;
  }, [activeModuleId]);

  useEffect(() => {
    api
      .getSettings()
      .then((s) => {
        const w = Number(s.pomodoro_work) || 25;
        const b = Number(s.pomodoro_break) || 5;
        setCore((p) =>
          p.endsAt !== null ? p : { ...p, workMin: w, breakMin: b, pausedMs: (p.phase === "work" ? w : b) * 60_000 },
        );
      })
      .catch(toastError);
  }, [toastError]);

  const running = core.endsAt !== null;
  useEffect(() => {
    if (!running) return;
    setNow(Date.now());
    const t = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(t);
  }, [running]);

  const remainingMs = core.endsAt !== null ? Math.max(0, core.endsAt - now) : core.pausedMs;

  // Fin de fase: se detecta fuera del updater para no lanzar efectos secundarios dentro de setState.
  useEffect(() => {
    if (core.endsAt === null || now < core.endsAt) return;
    beep();
    if (core.phase === "work") {
      api
        .logStudySession(activeRef.current, "pomodoro", core.workMin)
        .then(() => setDataVersion((v) => v + 1))
        .catch(toastError);
      toast(`¡Pomodoro completado! Descanso de ${core.breakMin} min`, "info");
      setCore((p) => ({
        ...p,
        phase: "break",
        endsAt: Date.now() + p.breakMin * 60_000,
        completedToday: p.completedToday + 1,
      }));
    } else {
      toast("Descanso terminado. ¡A por otro bloque!", "info");
      setCore((p) => ({ ...p, phase: "work", endsAt: null, pausedMs: p.workMin * 60_000 }));
    }
  }, [now, core.endsAt, core.phase, core.workMin, core.breakMin, toast, toastError]);

  const pomodoroToggle = useCallback(
    () =>
      setCore((p) =>
        p.endsAt !== null
          ? { ...p, endsAt: null, pausedMs: Math.max(0, p.endsAt - Date.now()) }
          : { ...p, endsAt: Date.now() + p.pausedMs },
      ),
    [],
  );
  const pomodoroReset = useCallback(
    () => setCore((p) => ({ ...p, endsAt: null, phase: "work", pausedMs: p.workMin * 60_000 })),
    [],
  );
  const pomodoroSkip = useCallback(
    () =>
      setCore((p) => {
        const next: PomodoroCore = { ...p, phase: p.phase === "work" ? "break" : "work" };
        const ms = phaseMs(next);
        return p.endsAt !== null ? { ...next, endsAt: Date.now() + ms } : { ...next, pausedMs: ms };
      }),
    [],
  );

  const pomodoro: PomodoroState = {
    phase: core.phase,
    remaining: Math.ceil(remainingMs / 1000),
    running,
    workMin: core.workMin,
    breakMin: core.breakMin,
    completedToday: core.completedToday,
  };

  // ───── Importación (global: sobrevive a los cambios de vista) ─────
  const [importState, setImportState] = useState<ImportState>({
    running: false,
    cancelling: false,
    progress: null,
    summary: null,
  });
  const importingRef = useRef(false);

  const startImport = useCallback(
    async (request: ImportRequest) => {
      if (importingRef.current) return;
      importingRef.current = true;
      setImportState({ running: true, cancelling: false, progress: null, summary: null });
      try {
        const summary = await api.importSource(request, (progress) => setImportState((s) => ({ ...s, progress })));
        setImportState((s) => ({ ...s, summary }));
        bumpData();
        const created = summary.flashcards + summary.aiFlashcards;
        toast(
          summary.notesUpdated > 0
            ? `Importación completada: ${created} flashcards nuevas, ${summary.notesUpdated} apuntes actualizados`
            : `Importación completada: ${created} flashcards generadas`,
        );
      } catch (e) {
        if (isCancelled(e)) toast("Importación cancelada", "info");
        else toastError(e);
      } finally {
        importingRef.current = false;
        setImportState((s) => ({ ...s, running: false, cancelling: false, progress: null }));
      }
    },
    [bumpData, toast, toastError],
  );

  const cancelImport = useCallback(() => {
    setImportState((s) => ({ ...s, cancelling: true }));
    api.cancelImport().catch(toastError);
  }, [toastError]);

  const clearImportSummary = useCallback(() => setImportState((s) => ({ ...s, summary: null })), []);

  const activeModule = useMemo(() => modules.find((m) => m.id === activeModuleId) ?? null, [modules, activeModuleId]);

  const value: Ctx = {
    view,
    setView,
    setLeaveGuard,
    modules,
    refreshModules,
    activeModuleId,
    setActiveModuleId,
    activeModule,
    toast,
    toastError,
    toasts,
    pomodoro,
    pomodoroToggle,
    pomodoroReset,
    pomodoroSkip,
    importState,
    startImport,
    cancelImport,
    clearImportSummary,
    dataVersion,
    bumpData,
  };
  return <AppCtx.Provider value={value}>{children}</AppCtx.Provider>;
}
