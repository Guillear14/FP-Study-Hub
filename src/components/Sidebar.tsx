import { BookOpen, ClipboardCheck, FolderInput, Layers, LayoutDashboard, Plus } from "lucide-react";
import { useState } from "react";
import { useApp, type View } from "../context/AppContext";
import { ModuleFormModal } from "./ModuleFormModal";
import { PomodoroMini } from "./Pomodoro";
import { Kbd, cx } from "./ui";

const NAV: { id: View; label: string; icon: typeof BookOpen; key: string }[] = [
  { id: "dashboard", label: "Dashboard", icon: LayoutDashboard, key: "1" },
  { id: "notes", label: "Apuntes", icon: BookOpen, key: "2" },
  { id: "flashcards", label: "Flashcards", icon: Layers, key: "3" },
  { id: "exams", label: "Exámenes", icon: ClipboardCheck, key: "4" },
  { id: "import", label: "Importar", icon: FolderInput, key: "5" },
];

export function Sidebar() {
  const { view, setView, modules, activeModuleId, setActiveModuleId } = useApp();
  const [creating, setCreating] = useState(false);
  const totalDue = modules.reduce((s, m) => s + m.dueCount, 0);

  return (
    <aside className="flex w-60 shrink-0 flex-col border-r border-line bg-panel">
      <div className="flex items-center gap-2.5 px-4 pb-3 pt-4">
        <div className="flex size-8 items-center justify-center rounded-lg bg-gradient-to-br from-indigo-400 to-indigo-600 font-mono text-sm font-bold text-white shadow-lg shadow-indigo-950">
          {"</>"}
        </div>
        <div>
          <div className="text-sm font-semibold leading-tight text-white">FP Study Hub</div>
          <div className="text-[11px] text-faint">offline · local-first</div>
        </div>
      </div>

      <nav className="flex flex-col gap-0.5 px-2 py-2">
        {NAV.map(({ id, label, icon: Icon, key }) => (
          <button
            key={id}
            onClick={() => setView(id)}
            className={cx(
              "group flex h-8 items-center gap-2.5 rounded-md px-2.5 text-[13px] font-medium transition-colors cursor-pointer",
              view === id ? "bg-panel-3 text-white" : "text-muted hover:bg-panel-2 hover:text-fg",
            )}
          >
            <Icon className={cx("size-4", view === id ? "text-accent" : "")} />
            <span className="flex-1 text-left">{label}</span>
            {id === "flashcards" && totalDue > 0 && (
              <span className="rounded-full bg-accent-strong/20 px-1.5 text-[10px] font-semibold text-accent">{totalDue}</span>
            )}
            <span className="opacity-0 transition-opacity group-hover:opacity-100">
              <Kbd>Ctrl {key}</Kbd>
            </span>
          </button>
        ))}
      </nav>

      <div className="mt-3 flex items-center justify-between px-4 pb-1.5">
        <span className="text-[11px] font-semibold uppercase tracking-wider text-faint">Módulos</span>
        <button onClick={() => setCreating(true)} className="rounded p-0.5 text-faint hover:bg-panel-3 hover:text-fg cursor-pointer" title="Nuevo módulo">
          <Plus className="size-3.5" />
        </button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
        <button
          onClick={() => setActiveModuleId(null)}
          className={cx(
            "flex h-8 w-full items-center gap-2.5 rounded-md px-2.5 text-[13px] transition-colors cursor-pointer",
            activeModuleId === null ? "bg-panel-2 text-white" : "text-muted hover:bg-panel-2 hover:text-fg",
          )}
        >
          <span className="size-2 rounded-full bg-faint" />
          <span className="flex-1 text-left">Todos</span>
        </button>
        {modules.map((m) => (
          <button
            key={m.id}
            onClick={() => setActiveModuleId(m.id)}
            title={m.description || m.name}
            className={cx(
              "flex min-h-8 w-full items-center gap-2.5 rounded-md px-2.5 py-1.5 text-[13px] transition-colors cursor-pointer",
              activeModuleId === m.id ? "bg-panel-2 text-white" : "text-muted hover:bg-panel-2 hover:text-fg",
            )}
          >
            <span className="size-2 shrink-0 rounded-full" style={{ background: m.color }} />
            <span className="flex-1 text-left leading-snug">{m.name}</span>
            {m.dueCount > 0 && <span className="text-[10px] tabular-nums text-faint">{m.dueCount}</span>}
          </button>
        ))}
      </div>

      <div className="border-t border-line p-3">
        <PomodoroMini />
      </div>
      <ModuleFormModal open={creating} onClose={() => setCreating(false)} />
    </aside>
  );
}
