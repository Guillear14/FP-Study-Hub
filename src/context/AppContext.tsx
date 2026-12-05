import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, errorMessage } from "../lib/api";
import type { Module } from "../lib/types";

export type View = "dashboard" | "notes" | "flashcards" | "exams" | "import";

export interface Toast {
  id: number;
  kind: "ok" | "error" | "info";
  text: string;
}

export type PomodoroPhase = "work" | "break";

export interface PomodoroState {
  phase: PomodoroPhase;
  remaining: number;
  running: boolean;
  workMin: number;
  breakMin: number;
  completedToday: number;
}

interface Ctx {
  view: View;
  setView: (v: View) => void;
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
    /* sin audio disponible */
  }
}

export function AppProvider({ children }: { children: ReactNode }) {
  const [view, setView] = useState<View>("dashboard");
  const [modules, setModules] = useState<Module[]>([]);
  const [activeModuleId, setActiveState] = useState<number | null>(() => {
    const v = localStorage.getItem(ACTIVE_KEY);
    return v ? Number(v) : null;
  });
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [dataVersion, setDataVersion] = useState(0);
  const toastId = useRef(0);

  const toast = useCallback((text: string, kind: Toast["kind"] = "ok") => {
    const id = ++toastId.current;
    setToasts((t) => [...t, { id, kind, text }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), kind === "error" ? 6000 : 3200);
  }, []);
  const toastError = useCallback((e: unknown) => toast(errorMessage(e), "error"), [toast]);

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
  const [pomodoro, setPomodoro] = useState<PomodoroState>({
    phase: "work",
    remaining: 25 * 60,
    running: false,
    workMin: 25,
    breakMin: 5,
    completedToday: 0,
  });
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
        setPomodoro((p) => (p.running ? p : { ...p, workMin: w, breakMin: b, remaining: (p.phase === "work" ? w : b) * 60 }));
      })
      .catch(() => {});
  }, []);

  // Fin de fase: se detecta fuera del updater para no lanzar efectos secundarios dentro de setState.
  useEffect(() => {
    if (!pomodoro.running) return;
    const t = setInterval(() => setPomodoro((p) => (p.running && p.remaining > 0 ? { ...p, remaining: p.remaining - 1 } : p)), 1000);
    return () => clearInterval(t);
  }, [pomodoro.running]);

  useEffect(() => {
    if (!pomodoro.running || pomodoro.remaining > 0) return;
    beep();
    if (pomodoro.phase === "work") {
      api
        .logStudySession(activeRef.current, "pomodoro", pomodoro.workMin)
        .then(() => setDataVersion((v) => v + 1))
        .catch(() => {});
      toast(`¡Pomodoro completado! Descanso de ${pomodoro.breakMin} min`, "info");
      setPomodoro((p) => ({ ...p, phase: "break", remaining: p.breakMin * 60, completedToday: p.completedToday + 1 }));
    } else {
      toast("Descanso terminado. ¡A por otro bloque!", "info");
      setPomodoro((p) => ({ ...p, phase: "work", remaining: p.workMin * 60, running: false }));
    }
  }, [pomodoro.remaining, pomodoro.running, pomodoro.phase, pomodoro.workMin, pomodoro.breakMin, toast]);

  const pomodoroToggle = useCallback(() => setPomodoro((p) => ({ ...p, running: !p.running })), []);
  const pomodoroReset = useCallback(
    () => setPomodoro((p) => ({ ...p, running: false, phase: "work", remaining: p.workMin * 60 })),
    [],
  );
  const pomodoroSkip = useCallback(
    () =>
      setPomodoro((p) =>
        p.phase === "work"
          ? { ...p, phase: "break", remaining: p.breakMin * 60 }
          : { ...p, phase: "work", remaining: p.workMin * 60 },
      ),
    [],
  );

  const activeModule = useMemo(() => modules.find((m) => m.id === activeModuleId) ?? null, [modules, activeModuleId]);

  const value: Ctx = {
    view,
    setView,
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
    dataVersion,
    bumpData,
  };
  return <AppCtx.Provider value={value}>{children}</AppCtx.Provider>;
}
