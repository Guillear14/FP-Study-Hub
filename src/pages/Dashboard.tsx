import { useEffect, useState, type ReactNode } from "react";
import { BookOpen, Brain, CalendarClock, ClipboardCheck, Clock, Flame, Layers, Target } from "lucide-react";
import { PomodoroPanel } from "../components/Pomodoro";
import { Badge, Button, Card, PageHeader, ProgressBar, Spinner } from "../components/ui";
import { useApp } from "../context/AppContext";
import { api } from "../lib/api";
import { formatDuration } from "../lib/languages";
import type { Dashboard as DashboardData } from "../lib/types";

function Stat({ icon, label, value, hint, color }: { icon: ReactNode; label: string; value: string | number; hint?: string; color: string }) {
  return (
    <Card className="flex items-center gap-3.5 p-4">
      <div className="rounded-lg p-2.5" style={{ background: `${color}1a`, color }}>
        {icon}
      </div>
      <div className="min-w-0">
        <div className="text-2xl font-semibold tabular-nums leading-tight text-white">{value}</div>
        <div className="truncate text-xs text-muted">
          {label}
          {hint && <span className="text-faint"> · {hint}</span>}
        </div>
      </div>
    </Card>
  );
}

export function scoreColor(score: number) {
  return score >= 7 ? "#34d399" : score >= 5 ? "#fbbf24" : "#f87171";
}

export default function Dashboard() {
  const { dataVersion, setView, setActiveModuleId, toastError, modules } = useApp();
  const [data, setData] = useState<DashboardData | null>(null);

  useEffect(() => {
    api.getDashboard().then(setData).catch(toastError);
  }, [dataVersion, toastError, modules.length]);

  if (!data) return <Spinner />;
  const maxUpcoming = Math.max(1, ...data.upcoming.map((u) => u.count));

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader
        title="Dashboard"
        subtitle={new Date().toLocaleDateString("es-ES", { weekday: "long", day: "numeric", month: "long" })}
        actions={
          data.dueToday > 0 && (
            <Button variant="primary" icon={<Brain className="size-4" />} onClick={() => setView("flashcards")}>
              Repasar {data.dueToday} tarjetas
            </Button>
          )
        }
      />
      <div className="min-h-0 flex-1 overflow-y-auto p-6">
        <div className="grid grid-cols-2 gap-3 xl:grid-cols-4">
          <Stat icon={<Flame className="size-5" />} label="Racha de estudio" value={`${data.streakDays} ${data.streakDays === 1 ? "día" : "días"}`} color="#fb923c" />
          <Stat icon={<Layers className="size-5" />} label="Pendientes hoy" value={data.dueToday} hint={`${data.totalCards} en total`} color="#818cf8" />
          <Stat icon={<Target className="size-5" />} label="Dominio global" value={`${data.overallMastery.toFixed(0)}%`} color="#34d399" />
          <Stat icon={<Clock className="size-5" />} label="Hoy" value={`${data.minutesToday} min`} hint={`${data.reviewsToday} repasos`} color="#f472b6" />
        </div>

        <div className="mt-5 grid gap-5 xl:grid-cols-[1fr_340px]">
          <div className="flex flex-col gap-5">
            <Card className="p-5">
              <div className="mb-4 flex items-center justify-between">
                <h2 className="text-sm font-semibold text-white">Dominio por módulo</h2>
                <span className="text-xs text-faint">intervalo medio de repaso / 21 días</span>
              </div>
              <div className="flex flex-col gap-4">
                {data.modules.length === 0 && <div className="text-sm text-muted">Crea o importa un módulo para empezar.</div>}
                {data.modules.map((m) => (
                  <button
                    key={m.id}
                    onClick={() => {
                      setActiveModuleId(m.id);
                      setView("notes");
                    }}
                    className="group text-left cursor-pointer"
                  >
                    <div className="mb-1.5 flex items-center justify-between gap-3">
                      <div className="flex min-w-0 items-center gap-2">
                        <span className="size-2 shrink-0 rounded-full" style={{ background: m.color }} />
                        <span className="truncate text-[13px] font-medium text-fg group-hover:text-white">{m.name}</span>
                      </div>
                      <div className="flex shrink-0 items-center gap-3 text-[11px] text-faint">
                        <span className="flex items-center gap-1">
                          <BookOpen className="size-3" />
                          {m.noteCount}
                        </span>
                        <span className="flex items-center gap-1">
                          <Layers className="size-3" />
                          {m.cardCount}
                        </span>
                        {m.dueCount > 0 && <Badge color="#818cf8">{m.dueCount} hoy</Badge>}
                        <span className="w-10 text-right font-mono text-xs text-muted">{m.mastery.toFixed(0)}%</span>
                      </div>
                    </div>
                    <ProgressBar value={m.mastery} color={m.color} />
                  </button>
                ))}
              </div>
            </Card>

            <div className="grid gap-5 lg:grid-cols-2">
              <Card className="p-5">
                <h2 className="mb-4 flex items-center gap-2 text-sm font-semibold text-white">
                  <CalendarClock className="size-4 text-accent" /> Próximos repasos (7 días)
                </h2>
                <div className="flex h-32 items-end gap-2">
                  {data.upcoming.map((u) => (
                    <div key={u.date} className="flex flex-1 flex-col items-center gap-1.5" title={`${u.count} tarjetas el ${u.date}`}>
                      <span className="text-[10px] tabular-nums text-muted">{u.count || ""}</span>
                      <div className="w-full rounded-t bg-accent-strong/70" style={{ height: `${(u.count / maxUpcoming) * 80 + 2}px` }} />
                      <span className="text-[10px] capitalize text-faint">
                        {new Date(`${u.date}T00:00:00`).toLocaleDateString("es-ES", { weekday: "short" }).slice(0, 2)}
                      </span>
                    </div>
                  ))}
                </div>
              </Card>

              <Card className="p-5">
                <h2 className="mb-3 flex items-center gap-2 text-sm font-semibold text-white">
                  <ClipboardCheck className="size-4 text-accent" /> Últimos exámenes
                </h2>
                {data.recentAttempts.length === 0 ? (
                  <div className="py-6 text-center text-sm text-muted">
                    Aún no has hecho ningún simulacro.
                    <div className="mt-2">
                      <Button size="sm" onClick={() => setView("exams")}>
                        Hacer un examen
                      </Button>
                    </div>
                  </div>
                ) : (
                  <div className="flex flex-col divide-y divide-line">
                    {data.recentAttempts.map((a) => (
                      <div key={a.id} className="flex items-center justify-between py-2 text-[13px]">
                        <div className="min-w-0">
                          <div className="truncate text-fg">{a.moduleName ?? "Todos los módulos"}</div>
                          <div className="text-[11px] text-faint">
                            {a.createdAt.slice(0, 16)} · {a.correct}/{a.total} · {formatDuration(a.durationSecs)}
                          </div>
                        </div>
                        <span className="font-mono text-base font-semibold" style={{ color: scoreColor(a.score) }}>
                          {a.score.toFixed(1)}
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </Card>
            </div>
          </div>

          <Card className="h-fit p-6">
            <h2 className="mb-5 text-sm font-semibold text-white">Pomodoro</h2>
            <PomodoroPanel />
          </Card>
        </div>
      </div>
    </div>
  );
}
