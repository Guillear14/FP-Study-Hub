import { Coffee, Pause, Play, RotateCcw, SkipForward, Timer } from "lucide-react";
import { useApp } from "../context/AppContext";
import { formatDuration } from "../lib/languages";
import { Button, cx } from "./ui";

export function PomodoroMini() {
  const { pomodoro, pomodoroToggle, activeModule } = useApp();
  const work = pomodoro.phase === "work";
  return (
    <button
      onClick={pomodoroToggle}
      title={pomodoro.running ? "Pausar pomodoro" : "Iniciar pomodoro"}
      className={cx(
        "flex w-full items-center gap-2.5 rounded-lg border px-3 py-2 text-left transition-colors cursor-pointer",
        pomodoro.running ? (work ? "border-rose-500/40 bg-rose-500/10" : "border-emerald-500/40 bg-emerald-500/10") : "border-line bg-panel-2 hover:bg-panel-3",
      )}
    >
      {work ? <Timer className="size-4 text-rose-400" /> : <Coffee className="size-4 text-emerald-400" />}
      <div className="min-w-0 flex-1">
        <div className="font-mono text-sm font-semibold tabular-nums text-white">{formatDuration(pomodoro.remaining)}</div>
        <div className="truncate text-[11px] text-muted">{activeModule ? activeModule.name : work ? "Enfoque" : "Descanso"}</div>
      </div>
      {pomodoro.running ? <Pause className="size-4 text-muted" /> : <Play className="size-4 text-muted" />}
    </button>
  );
}

export function PomodoroPanel() {
  const { pomodoro, pomodoroToggle, pomodoroReset, pomodoroSkip, activeModule } = useApp();
  const work = pomodoro.phase === "work";
  const total = (work ? pomodoro.workMin : pomodoro.breakMin) * 60;
  const pct = 1 - pomodoro.remaining / total;
  const r = 70;
  const c = 2 * Math.PI * r;
  const color = work ? "#fb7185" : "#34d399";

  return (
    <div className="flex flex-col items-center gap-4">
      <div className="relative size-44">
        <svg viewBox="0 0 160 160" className="size-full -rotate-90">
          <circle cx="80" cy="80" r={r} stroke="#1c2130" strokeWidth="8" fill="none" />
          <circle
            cx="80"
            cy="80"
            r={r}
            stroke={color}
            strokeWidth="8"
            fill="none"
            strokeLinecap="round"
            strokeDasharray={c}
            strokeDashoffset={c * (1 - pct)}
            style={{ transition: "stroke-dashoffset 1s linear" }}
          />
        </svg>
        <div className="absolute inset-0 flex flex-col items-center justify-center">
          <div className="font-mono text-3xl font-semibold tabular-nums text-white">{formatDuration(pomodoro.remaining)}</div>
          <div className="mt-1 text-xs uppercase tracking-wider" style={{ color }}>
            {work ? "Enfoque" : "Descanso"}
          </div>
        </div>
      </div>
      <div className="text-center text-xs text-muted">
        {activeModule ? (
          <>
            Vinculado a <span style={{ color: activeModule.color }}>{activeModule.name}</span>
          </>
        ) : (
          "Elige un módulo activo en la barra lateral para vincular el tiempo"
        )}
        <div className="mt-0.5 text-faint">{pomodoro.completedToday} pomodoros en esta sesión</div>
      </div>
      <div className="flex gap-2">
        <Button variant="primary" onClick={pomodoroToggle} icon={pomodoro.running ? <Pause className="size-4" /> : <Play className="size-4" />}>
          {pomodoro.running ? "Pausar" : "Iniciar"}
        </Button>
        <Button variant="ghost" onClick={pomodoroSkip} title="Saltar fase" icon={<SkipForward className="size-4" />} />
        <Button variant="ghost" onClick={pomodoroReset} title="Reiniciar" icon={<RotateCcw className="size-4" />} />
      </div>
    </div>
  );
}
