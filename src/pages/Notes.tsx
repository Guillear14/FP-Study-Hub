import { useCallback, useEffect, useMemo, useState } from "react";
import { BookOpen, Code2, FileText, LayoutGrid, Pencil, Plus, Search, Sparkles, Trash2 } from "lucide-react";
import { CodeBlock } from "../components/CodeBlock";
import { Markdown } from "../components/Markdown";
import { ModuleFormModal } from "../components/ModuleFormModal";
import { Badge, Button, Card, EmptyState, Input, Label, PageHeader, Select, Spinner, Tabs, Textarea, cx } from "../components/ui";
import { useApp } from "../context/AppContext";
import { api } from "../lib/api";
import { LANGUAGES, languageColor, languageLabel } from "../lib/languages";
import type { CheatsheetItem, Note, NoteInput, NoteSummary } from "../lib/types";

type Mode = "notes" | "cheatsheet";

export default function Notes() {
  const { activeModule, activeModuleId, modules, setActiveModuleId, toast, toastError, bumpData, dataVersion } = useApp();
  const [mode, setMode] = useState<Mode>("notes");
  const [notes, setNotes] = useState<NoteSummary[]>([]);
  const [search, setSearch] = useState("");
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [note, setNote] = useState<Note | null>(null);
  const [editing, setEditing] = useState<NoteInput | null>(null);
  const [editingId, setEditingId] = useState<number | null>(null);
  const [editModule, setEditModule] = useState(false);
  const [loading, setLoading] = useState(false);

  const loadNotes = useCallback(async () => {
    try {
      setNotes(await api.listNotes(activeModuleId, search));
    } catch (e) {
      toastError(e);
    }
  }, [activeModuleId, search, toastError]);

  useEffect(() => {
    const t = setTimeout(loadNotes, 150);
    return () => clearTimeout(t);
  }, [loadNotes, dataVersion]);

  useEffect(() => {
    setSelectedId(null);
    setNote(null);
    setEditing(null);
  }, [activeModuleId]);

  useEffect(() => {
    if (selectedId === null) return;
    setLoading(true);
    api
      .getNote(selectedId)
      .then(setNote)
      .catch(toastError)
      .finally(() => setLoading(false));
  }, [selectedId, toastError]);

  const grouped = useMemo(() => {
    const map = new Map<string, NoteSummary[]>();
    for (const n of notes) {
      const key = activeModuleId === null ? `${modules.find((m) => m.id === n.moduleId)?.name ?? "?"} · ${n.topic}` : n.topic;
      map.set(key, [...(map.get(key) ?? []), n]);
    }
    return [...map.entries()];
  }, [notes, activeModuleId, modules]);

  const startNew = () => {
    const moduleId = activeModuleId ?? modules[0]?.id;
    if (!moduleId) {
      toast("Crea primero un módulo", "info");
      return;
    }
    setEditingId(null);
    setEditing({ moduleId, title: "", topic: "", kind: "markdown", language: "markdown", content: "# Nuevo apunte\n\n## Concepto\n\nExplicación…\n" });
  };

  const startEdit = () => {
    if (!note) return;
    setEditingId(note.id);
    setEditing({ moduleId: note.moduleId, title: note.title, topic: note.topic, kind: note.kind, language: note.language, content: note.content });
  };

  const save = async () => {
    if (!editing) return;
    try {
      const saved = editingId ? await api.updateNote(editingId, editing) : await api.createNote(editing);
      toast(editingId ? "Apunte guardado" : "Apunte creado");
      setEditing(null);
      setSelectedId(saved.id);
      setNote(saved);
      bumpData();
    } catch (e) {
      toastError(e);
    }
  };

  const remove = async () => {
    if (!note || !confirm(`¿Eliminar «${note.title}»? Sus flashcards se conservarán.`)) return;
    try {
      await api.deleteNote(note.id);
      setNote(null);
      setSelectedId(null);
      toast("Apunte eliminado");
      bumpData();
    } catch (e) {
      toastError(e);
    }
  };

  const generate = async () => {
    if (!note) return;
    try {
      const n = await api.generateCardsFromNote(note.id);
      toast(n > 0 ? `${n} flashcards nuevas generadas` : "No hay tarjetas nuevas que generar (ya existen o falta documentación)", n > 0 ? "ok" : "info");
      bumpData();
    } catch (e) {
      toastError(e);
    }
  };

  const removeModule = async () => {
    if (!activeModule || !confirm(`¿Eliminar el módulo «${activeModule.name}» con TODOS sus apuntes, flashcards y preguntas?`)) return;
    try {
      await api.deleteModule(activeModule.id);
      setActiveModuleId(null);
      toast("Módulo eliminado");
      bumpData();
    } catch (e) {
      toastError(e);
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader
        title={activeModule?.name ?? "Todos los apuntes"}
        subtitle={activeModule ? activeModule.description || `${activeModule.noteCount} apuntes` : "Selecciona un módulo en la barra lateral para filtrar y usar el modo cheatsheet"}
        actions={
          <>
            {activeModule && (
              <>
                <Button variant="ghost" size="sm" icon={<Pencil className="size-3.5" />} onClick={() => setEditModule(true)}>
                  Módulo
                </Button>
                <Button variant="ghost" size="sm" icon={<Trash2 className="size-3.5" />} onClick={removeModule} title="Eliminar módulo" />
              </>
            )}
            <Tabs
              value={mode}
              onChange={setMode}
              items={[
                { id: "notes", label: "Apuntes", icon: <BookOpen className="size-3.5" /> },
                { id: "cheatsheet", label: "Cheatsheet", icon: <LayoutGrid className="size-3.5" /> },
              ]}
            />
            <Button variant="primary" icon={<Plus className="size-4" />} onClick={startNew}>
              Nuevo apunte
            </Button>
          </>
        }
      />

      {mode === "cheatsheet" ? (
        <Cheatsheet moduleId={activeModuleId} />
      ) : (
        <div className="flex min-h-0 flex-1">
          <div className="flex w-72 shrink-0 flex-col border-r border-line">
            <div className="p-3">
              <div className="relative">
                <Search className="pointer-events-none absolute left-2.5 top-2.5 size-4 text-faint" />
                <Input value={search} onChange={(e) => setSearch(e.target.value)} placeholder="Buscar en apuntes…" className="pl-8" />
              </div>
            </div>
            <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-3">
              {grouped.length === 0 && <div className="p-4 text-center text-sm text-muted">Sin apuntes. Crea uno o importa una carpeta.</div>}
              {grouped.map(([topic, items]) => (
                <div key={topic} className="mb-3">
                  <div className="truncate px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-faint" title={topic}>
                    {topic}
                  </div>
                  {items.map((n) => (
                    <button
                      key={n.id}
                      onClick={() => {
                        setEditing(null);
                        setSelectedId(n.id);
                      }}
                      className={cx(
                        "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[13px] transition-colors cursor-pointer",
                        selectedId === n.id ? "bg-panel-3 text-white" : "text-muted hover:bg-panel-2 hover:text-fg",
                      )}
                    >
                      {n.kind === "code" ? (
                        <Code2 className="size-3.5 shrink-0" style={{ color: languageColor(n.language) }} />
                      ) : (
                        <FileText className="size-3.5 shrink-0 text-faint" />
                      )}
                      <span className="truncate">{n.title}</span>
                    </button>
                  ))}
                </div>
              ))}
            </div>
          </div>

          <div className="min-w-0 flex-1 overflow-hidden">
            {editing ? (
              <NoteEditor value={editing} onChange={setEditing} onSave={save} onCancel={() => setEditing(null)} isNew={!editingId} />
            ) : loading ? (
              <Spinner />
            ) : note ? (
              <div className="h-full overflow-y-auto">
                <div className="mx-auto max-w-4xl px-8 py-6">
                  <div className="mb-5 flex flex-wrap items-center gap-2">
                    <Badge color={languageColor(note.language)}>{languageLabel(note.language)}</Badge>
                    <Badge>{note.topic}</Badge>
                    {note.sourcePath && <span className="truncate font-mono text-[11px] text-faint">{note.sourcePath}</span>}
                    <div className="ml-auto flex gap-1.5">
                      <Button size="sm" variant="ghost" icon={<Sparkles className="size-3.5" />} onClick={generate}>
                        Generar flashcards
                      </Button>
                      <Button size="sm" variant="ghost" icon={<Pencil className="size-3.5" />} onClick={startEdit}>
                        Editar
                      </Button>
                      <Button size="sm" variant="ghost" icon={<Trash2 className="size-3.5" />} onClick={remove} />
                    </div>
                  </div>
                  {note.kind === "code" ? (
                    <>
                      <h1 className="mb-4 font-mono text-xl font-semibold text-white">{note.title}</h1>
                      <CodeBlock code={note.content} lang={note.language} />
                    </>
                  ) : (
                    <Markdown content={note.content} />
                  )}
                  <div className="mt-8 text-[11px] text-faint">Actualizado {note.updatedAt}</div>
                </div>
              </div>
            ) : (
              <EmptyState icon={<BookOpen className="size-6" />} title="Selecciona un apunte">
                Los apuntes Markdown admiten tablas, callouts (<code>&gt; [!TIP]</code>) y bloques de código con botón de copiar.
              </EmptyState>
            )}
          </div>
        </div>
      )}
      <ModuleFormModal open={editModule} onClose={() => setEditModule(false)} module={activeModule} />
    </div>
  );
}

function NoteEditor({
  value,
  onChange,
  onSave,
  onCancel,
  isNew,
}: {
  value: NoteInput;
  onChange: (v: NoteInput) => void;
  onSave: () => void;
  onCancel: () => void;
  isNew: boolean;
}) {
  const { modules } = useApp();
  const set = (patch: Partial<NoteInput>) => onChange({ ...value, ...patch });

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === "s") {
        e.preventDefault();
        onSave();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onSave]);

  return (
    <div className="flex h-full flex-col">
      <div className="grid grid-cols-[2fr_1fr_1fr_1fr] gap-3 border-b border-line p-4">
        <div>
          <Label>Título</Label>
          <Input autoFocus value={value.title} onChange={(e) => set({ title: e.target.value })} placeholder="Ej. Transacciones JDBC" />
        </div>
        <div>
          <Label>Tema</Label>
          <Input value={value.topic ?? ""} onChange={(e) => set({ topic: e.target.value })} placeholder="UT3 · Hilos" />
        </div>
        <div>
          <Label>Módulo</Label>
          <Select value={value.moduleId} onChange={(e) => set({ moduleId: Number(e.target.value) })}>
            {modules.map((m) => (
              <option key={m.id} value={m.id}>
                {m.name}
              </option>
            ))}
          </Select>
        </div>
        <div>
          <Label>Formato</Label>
          <Select
            value={value.kind === "code" ? value.language : "markdown"}
            onChange={(e) => set(e.target.value === "markdown" ? { kind: "markdown", language: "markdown" } : { kind: "code", language: e.target.value })}
          >
            {LANGUAGES.map((l) => (
              <option key={l.id} value={l.id}>
                {l.id === "markdown" ? "Markdown" : `Código ${l.label}`}
              </option>
            ))}
          </Select>
        </div>
      </div>
      <div className="grid min-h-0 flex-1 grid-cols-2">
        <Textarea
          value={value.content}
          onChange={(e) => set({ content: e.target.value })}
          className="h-full rounded-none border-0 border-r border-line bg-bg p-5"
          spellCheck={false}
        />
        <div className="overflow-y-auto p-6">
          {value.kind === "code" ? <CodeBlock code={value.content} lang={value.language} /> : <Markdown content={value.content} />}
        </div>
      </div>
      <div className="flex items-center justify-end gap-2 border-t border-line px-4 py-3">
        <span className="mr-auto text-xs text-faint">Ctrl+S para guardar · vista previa en vivo</span>
        <Button variant="ghost" onClick={onCancel}>
          Cancelar
        </Button>
        <Button variant="primary" onClick={onSave} disabled={!value.title.trim() || !value.content.trim()}>
          {isNew ? "Crear apunte" : "Guardar cambios"}
        </Button>
      </div>
    </div>
  );
}

function Cheatsheet({ moduleId }: { moduleId: number | null }) {
  const { toastError, dataVersion } = useApp();
  const [items, setItems] = useState<CheatsheetItem[] | null>(null);

  useEffect(() => {
    if (moduleId === null) return;
    setItems(null);
    api.getCheatsheet(moduleId).then(setItems).catch(toastError);
  }, [moduleId, toastError, dataVersion]);

  if (moduleId === null)
    return (
      <EmptyState icon={<LayoutGrid className="size-6" />} title="Elige un módulo">
        El cheatsheet condensa los apuntes de un módulo en tarjetas para el repaso rápido antes del examen.
      </EmptyState>
    );
  if (!items) return <Spinner />;
  if (items.length === 0)
    return (
      <EmptyState icon={<LayoutGrid className="size-6" />} title="Nada que resumir todavía">
        Usa secciones <code>##</code> en tus apuntes o documenta tu código con <code>/** … */</code>, <code>///</code> o <code>--</code>.
      </EmptyState>
    );

  return (
    <div className="min-h-0 flex-1 overflow-y-auto p-6">
      <div className="columns-1 gap-4 lg:columns-2 2xl:columns-3">
        {items.map((it, i) => (
          <Card key={`${it.noteId}-${i}`} className="mb-4 break-inside-avoid p-4">
            <div className="mb-1 truncate text-[10px] uppercase tracking-wider text-faint">{it.noteTitle}</div>
            <h3 className="mb-2 text-[14px] font-semibold leading-snug text-white">{it.heading}</h3>
            {it.summary && <Markdown content={it.summary} compact />}
            {it.bullets.length > 0 && <Markdown content={it.bullets.map((b) => `- ${b}`).join("\n")} compact />}
            {it.code && <CodeBlock code={it.code} lang={it.codeLang} />}
          </Card>
        ))}
      </div>
    </div>
  );
}
