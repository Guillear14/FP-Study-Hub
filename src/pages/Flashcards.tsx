import { useCallback, useEffect, useRef, useState } from "react";
import { Brain, CheckCircle2, Layers, Pencil, Plus, RotateCcw, Search, Trash2 } from "lucide-react";
import { Markdown } from "../components/Markdown";
import { Modal } from "../components/Modal";
import { Badge, Button, Card, EmptyState, Input, Kbd, Label, PageHeader, ProgressBar, Select, Spinner, Tabs, Textarea, cx } from "../components/ui";
import { useApp } from "../context/AppContext";
import { api } from "../lib/api";
import { CARD_TYPES, LANGUAGES, languageColor, languageLabel, relativeDay } from "../lib/languages";
import type { Flashcard, FlashcardInput } from "../lib/types";

type Tab = "review" | "manage";

/** Elemento de la cola de repaso. `practice`: re-aparición de una tarjeta «Difícil» que no se envía al backend. */
interface QueueItem {
  card: Flashcard;
  practice: boolean;
}

const STALE_HINT = "El archivo de origen cambió después de que repasaras esta tarjeta. Revísala o edítala.";

function StaleBadge() {
  return (
    <span title={STALE_HINT}>
      <Badge color="#fbbf24">origen modificado</Badge>
    </span>
  );
}

const dayLabel = (d: number) => (d === 1 ? "1 día" : `${d} días`);

export default function Flashcards() {
  const { activeModuleId, setActiveModuleId, modules } = useApp();
  const [tab, setTab] = useState<Tab>("review");
  const [language, setLanguage] = useState<string>("");

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader
        title="Flashcards"
        subtitle="Repetición espaciada con autoevaluación (SM-2)"
        actions={
          <>
            <Select value={activeModuleId ?? ""} onChange={(e) => setActiveModuleId(e.target.value ? Number(e.target.value) : null)} className="w-56">
              <option value="">Todos los módulos</option>
              {modules.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.name}
                </option>
              ))}
            </Select>
            <Select value={language} onChange={(e) => setLanguage(e.target.value)} className="w-36">
              <option value="">Todos los lenguajes</option>
              {LANGUAGES.map((l) => (
                <option key={l.id} value={l.id}>
                  {l.label}
                </option>
              ))}
            </Select>
            <Tabs
              value={tab}
              onChange={setTab}
              items={[
                { id: "review", label: "Repasar", icon: <Brain className="size-3.5" /> },
                { id: "manage", label: "Gestionar", icon: <Layers className="size-3.5" /> },
              ]}
            />
          </>
        }
      />
      {tab === "review" ? <Review moduleId={activeModuleId} language={language || null} /> : <Manage moduleId={activeModuleId} language={language || null} />}
    </div>
  );
}

// ───────────────────────────── Repaso ─────────────────────────────

function Review({ moduleId, language }: { moduleId: number | null; language: string | null }) {
  const { toastError, bumpData } = useApp();
  const [queue, setQueue] = useState<QueueItem[] | null>(null);
  const [index, setIndex] = useState(0);
  const [flipped, setFlipped] = useState(false);
  const [busy, setBusy] = useState(false);
  // Ref además del estado: dos pulsaciones rápidas de «2» no deben enviar dos repasos.
  const busyRef = useRef(false);
  const [stats, setStats] = useState({ hard: 0, good: 0, easy: 0 });
  const [initialSize, setInitialSize] = useState(0);
  const requeued = useRef(new Set<number>());
  const started = useRef(Date.now());
  const logged = useRef(false);

  const load = useCallback(async () => {
    setQueue(null);
    try {
      const q = await api.getReviewQueue(moduleId, language, 100);
      setQueue(q.map((card) => ({ card, practice: false })));
      setInitialSize(q.length);
      setIndex(0);
      setFlipped(false);
      setStats({ hard: 0, good: 0, easy: 0 });
      requeued.current = new Set();
      started.current = Date.now();
      logged.current = false;
    } catch (e) {
      toastError(e);
    }
  }, [moduleId, language, toastError]);

  useEffect(() => {
    void load();
  }, [load]);

  const item = queue?.[index];
  const card = item?.card;
  const finished = queue !== null && index >= queue.length;

  // Registra el tiempo de la sesión de repaso al terminar.
  useEffect(() => {
    if (!finished || logged.current || stats.hard + stats.good + stats.easy === 0) return;
    logged.current = true;
    const minutes = Math.max(1, Math.round((Date.now() - started.current) / 60000));
    api
      .logStudySession(moduleId, "review", minutes)
      .catch(toastError)
      .finally(bumpData);
  }, [finished, stats, moduleId, bumpData, toastError]);

  const rate = useCallback(
    async (rating: 1 | 2 | 3) => {
      if (!item || !flipped || busyRef.current) return;
      const advance = () => {
        setFlipped(false);
        setIndex((i) => i + 1);
      };
      // La re-aparición en la misma sesión es solo práctica: el SM-2 ya registró el fallo.
      if (item.practice) {
        advance();
        return;
      }
      busyRef.current = true;
      setBusy(true);
      try {
        await api.reviewFlashcard(item.card.id, rating);
        setStats((s) => ({ hard: s.hard + (rating === 1 ? 1 : 0), good: s.good + (rating === 2 ? 1 : 0), easy: s.easy + (rating === 3 ? 1 : 0) }));
        // «Difícil» vuelve a salir una vez al final de la sesión, como práctica.
        if (rating === 1 && !requeued.current.has(item.card.id)) {
          requeued.current.add(item.card.id);
          setQueue((q) => (q ? [...q, { card: item.card, practice: true }] : q));
        }
        advance();
      } catch (e) {
        toastError(e);
      } finally {
        busyRef.current = false;
        setBusy(false);
      }
    },
    [item, flipped, toastError],
  );

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement;
      if (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT" || target.isContentEditable) return;
      if (e.ctrlKey || e.metaKey || e.altKey || e.repeat) return;
      if (document.querySelector("[role=dialog]")) return;
      if (e.code === "Space") {
        e.preventDefault();
        if (card) setFlipped((f) => !f);
      } else if (["1", "2", "3"].includes(e.key)) {
        void rate(Number(e.key) as 1 | 2 | 3);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [card, rate]);

  if (!queue) return <Spinner />;
  if (queue.length === 0)
    return (
      <EmptyState icon={<CheckCircle2 className="size-6 text-ok" />} title="¡Todo al día!">
        No hay tarjetas pendientes con estos filtros. Crea nuevas en «Gestionar» o importa apuntes para generarlas.
      </EmptyState>
    );

  if (finished) {
    const total = stats.hard + stats.good + stats.easy;
    return (
      <EmptyState icon={<CheckCircle2 className="size-6 text-ok" />} title="Sesión completada">
        <div className="mb-4">
          {total} respuestas · <span className="text-bad">{stats.hard} difíciles</span> · <span className="text-accent">{stats.good} bien</span> ·{" "}
          <span className="text-ok">{stats.easy} fáciles</span>
        </div>
        <Button icon={<RotateCcw className="size-4" />} onClick={load}>
          Buscar más pendientes
        </Button>
      </EmptyState>
    );
  }

  const done = Math.min(index, initialSize);
  return (
    <div className="flex min-h-0 flex-1 flex-col items-center overflow-y-auto px-6 py-6">
      <div className="mb-4 flex w-full max-w-3xl items-center gap-3">
        <ProgressBar value={(done / Math.max(1, initialSize)) * 100} />
        <span className="shrink-0 font-mono text-xs tabular-nums text-muted">
          {index + 1}/{queue.length}
        </span>
      </div>

      {card && (
        <div className="flip w-full max-w-3xl">
          <div className={cx("flip-inner min-h-[360px]", flipped && "flipped")}>
            <Card className="flip-face min-h-[360px] p-8 cursor-pointer" onClick={() => setFlipped(true)}>
              <CardMeta card={card} side={item?.practice ? "Pregunta · práctica" : "Pregunta"} />
              <Markdown content={card.front} />
            </Card>
            <Card className="flip-face flip-back overflow-y-auto border-accent-strong/40 p-8 cursor-pointer" onClick={() => setFlipped(false)}>
              <CardMeta card={card} side="Respuesta" />
              <Markdown content={card.back} />
            </Card>
          </div>
        </div>
      )}

      <div className="mt-6 flex w-full max-w-3xl items-center justify-center gap-3">
        {!flipped ? (
          <Button variant="primary" size="lg" onClick={() => setFlipped(true)}>
            Mostrar respuesta <Kbd>Espacio</Kbd>
          </Button>
        ) : (
          <>
            {(["Difícil", "Bien", "Fácil"] as const).map((label, i) => (
              <RateButton
                key={label}
                label={label}
                hint={item?.practice ? "práctica" : card ? dayLabel(card.nextIntervals[i]) : ""}
                k={String(i + 1)}
                color={["#f87171", "#818cf8", "#34d399"][i]}
                onClick={() => rate((i + 1) as 1 | 2 | 3)}
                disabled={busy}
              />
            ))}
          </>
        )}
      </div>
    </div>
  );
}

function CardMeta({ card, side }: { card: Flashcard; side: string }) {
  return (
    <div className="mb-5 flex items-center gap-2">
      <span className="text-[11px] font-semibold uppercase tracking-wider text-faint">{side}</span>
      <span className="ml-auto" />
      {card.stale && <StaleBadge />}
      <Badge>{card.moduleName}</Badge>
      <Badge color={languageColor(card.language)}>{languageLabel(card.language)}</Badge>
      <Badge>{CARD_TYPES[card.cardType] ?? card.cardType}</Badge>
    </div>
  );
}

function RateButton({ label, hint, k, color, onClick, disabled }: { label: string; hint: string; k: string; color: string; onClick: () => void; disabled?: boolean }) {
  return (
    <button
      onClick={onClick}
      disabled={disabled}
      className="flex w-36 flex-col items-center gap-1 rounded-xl border bg-panel px-4 py-2.5 transition-colors hover:bg-panel-2 disabled:opacity-50 cursor-pointer"
      style={{ borderColor: `${color}55` }}
    >
      <span className="flex items-center gap-2 text-sm font-semibold" style={{ color }}>
        {label} <Kbd>{k}</Kbd>
      </span>
      <span className="text-[11px] text-faint">{hint}</span>
    </button>
  );
}

// ───────────────────────────── Gestión ─────────────────────────────

function Manage({ moduleId, language }: { moduleId: number | null; language: string | null }) {
  const { toast, toastError, bumpData, dataVersion, modules } = useApp();
  const [cards, setCards] = useState<Flashcard[] | null>(null);
  const [search, setSearch] = useState("");
  const [dueOnly, setDueOnly] = useState(false);
  const [editing, setEditing] = useState<{ id: number | null; input: FlashcardInput } | null>(null);
  const [preview, setPreview] = useState<Flashcard | null>(null);

  const load = useCallback(async () => {
    try {
      setCards(await api.listFlashcards({ moduleId, language, search, dueOnly, limit: 1000 }));
    } catch (e) {
      toastError(e);
    }
  }, [moduleId, language, search, dueOnly, toastError]);

  useEffect(() => {
    const t = setTimeout(load, 150);
    return () => clearTimeout(t);
  }, [load, dataVersion]);

  const save = async () => {
    if (!editing) return;
    try {
      if (editing.id) await api.updateFlashcard(editing.id, editing.input);
      else await api.createFlashcard(editing.input);
      toast(editing.id ? "Flashcard actualizada" : "Flashcard creada");
      setEditing(null);
      bumpData();
    } catch (e) {
      toastError(e);
    }
  };

  const remove = async (c: Flashcard) => {
    if (!confirm("¿Eliminar esta flashcard?")) return;
    try {
      await api.deleteFlashcard(c.id);
      bumpData();
    } catch (e) {
      toastError(e);
    }
  };

  const newCard = () => {
    const mid = moduleId ?? modules[0]?.id;
    if (!mid) return toast("Crea primero un módulo", "info");
    setEditing({ id: null, input: { moduleId: mid, front: "", back: "", language: language ?? "markdown", cardType: "manual" } });
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-3 border-b border-line px-6 py-3">
        <div className="relative w-80">
          <Search className="pointer-events-none absolute left-2.5 top-2.5 size-4 text-faint" />
          <Input value={search} onChange={(e) => setSearch(e.target.value)} placeholder="Buscar en anverso o reverso…" className="pl-8" />
        </div>
        <label className="flex items-center gap-2 text-sm text-muted cursor-pointer">
          <input type="checkbox" checked={dueOnly} onChange={(e) => setDueOnly(e.target.checked)} className="accent-indigo-500" />
          Solo pendientes
        </label>
        <span className="text-xs text-faint">{cards?.length ?? 0} tarjetas</span>
        <Button className="ml-auto" variant="primary" icon={<Plus className="size-4" />} onClick={newCard}>
          Nueva flashcard
        </Button>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto">
        {!cards ? (
          <Spinner />
        ) : cards.length === 0 ? (
          <EmptyState icon={<Layers className="size-6" />} title="Sin flashcards">
            Crea una manualmente o genera tarjetas automáticamente importando apuntes y código.
          </EmptyState>
        ) : (
          <table className="w-full text-[13px]">
            <thead className="sticky top-0 z-10 bg-panel text-left text-[11px] uppercase tracking-wider text-faint">
              <tr>
                <th className="px-6 py-2 font-medium">Anverso</th>
                <th className="px-3 py-2 font-medium">Módulo</th>
                <th className="px-3 py-2 font-medium">Tipo</th>
                <th className="px-3 py-2 font-medium">Próximo</th>
                <th className="w-24 px-3 py-2" />
              </tr>
            </thead>
            <tbody>
              {cards.map((c) => (
                <tr key={c.id} className="group border-t border-line hover:bg-panel/60">
                  <td className="max-w-0 px-6 py-2.5">
                    <button className="block w-full truncate text-left text-fg cursor-pointer" onClick={() => setPreview(c)}>
                      {c.front.replace(/[`*#>]/g, "").replace(/\s+/g, " ").slice(0, 160)}
                    </button>
                  </td>
                  <td className="px-3 py-2.5">
                    <span className="truncate text-muted">{c.moduleName}</span>
                  </td>
                  <td className="px-3 py-2.5">
                    <div className="flex gap-1">
                      {c.stale && <StaleBadge />}
                      <Badge color={languageColor(c.language)}>{languageLabel(c.language)}</Badge>
                      <Badge>{CARD_TYPES[c.cardType] ?? c.cardType}</Badge>
                    </div>
                  </td>
                  <td className="whitespace-nowrap px-3 py-2.5 text-muted">{relativeDay(c.dueDate)}</td>
                  <td className="px-3 py-2.5">
                    <div className="flex justify-end gap-1 opacity-0 transition-opacity group-hover:opacity-100">
                      <Button
                        size="sm"
                        variant="ghost"
                        icon={<Pencil className="size-3.5" />}
                        onClick={() => setEditing({ id: c.id, input: { moduleId: c.moduleId, front: c.front, back: c.back, language: c.language, cardType: c.cardType } })}
                      />
                      <Button size="sm" variant="ghost" icon={<Trash2 className="size-3.5" />} onClick={() => remove(c)} />
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>

      <Modal open={!!preview} onClose={() => setPreview(null)} title="Vista previa" width="max-w-3xl">
        {preview && (
          <div className="flex flex-col gap-4">
            <Markdown content={preview.front} />
            <div className="border-t border-dashed border-line-2" />
            <Markdown content={preview.back} />
            {preview.stale && <p className="text-xs text-warn">{STALE_HINT} Al guardarla editada deja de marcarse.</p>}
            <div className="text-xs text-faint">
              Facilidad {preview.ease.toFixed(2)} · intervalo {preview.intervalDays} d · {preview.repetitions} repeticiones · {preview.lapses} fallos · origen {preview.source}
            </div>
          </div>
        )}
      </Modal>

      <Modal
        open={!!editing}
        onClose={() => setEditing(null)}
        title={editing?.id ? "Editar flashcard" : "Nueva flashcard"}
        width="max-w-5xl"
        footer={
          <>
            <Button variant="ghost" onClick={() => setEditing(null)}>
              Cancelar
            </Button>
            <Button variant="primary" onClick={save} disabled={!editing?.input.front.trim() || !editing?.input.back.trim()}>
              Guardar
            </Button>
          </>
        }
      >
        {editing && (
          <div className="flex flex-col gap-4">
            <div className="grid grid-cols-3 gap-3">
              <div>
                <Label>Módulo</Label>
                <Select value={editing.input.moduleId} onChange={(e) => setEditing({ ...editing, input: { ...editing.input, moduleId: Number(e.target.value) } })}>
                  {modules.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.name}
                    </option>
                  ))}
                </Select>
              </div>
              <div>
                <Label>Lenguaje</Label>
                <Select value={editing.input.language} onChange={(e) => setEditing({ ...editing, input: { ...editing.input, language: e.target.value } })}>
                  {LANGUAGES.map((l) => (
                    <option key={l.id} value={l.id}>
                      {l.label}
                    </option>
                  ))}
                </Select>
              </div>
              <div>
                <Label>Tipo</Label>
                <Select value={editing.input.cardType} onChange={(e) => setEditing({ ...editing, input: { ...editing.input, cardType: e.target.value } })}>
                  {Object.entries(CARD_TYPES).map(([id, label]) => (
                    <option key={id} value={id}>
                      {label}
                    </option>
                  ))}
                </Select>
              </div>
            </div>
            {(["front", "back"] as const).map((side) => (
              <div key={side} className="grid grid-cols-2 gap-3">
                <div>
                  <Label hint="Markdown + ```bloques```">{side === "front" ? "Anverso" : "Reverso"}</Label>
                  <Textarea
                    rows={7}
                    value={editing.input[side]}
                    onChange={(e) => setEditing({ ...editing, input: { ...editing.input, [side]: e.target.value } })}
                    autoFocus={side === "front"}
                  />
                </div>
                <div className="max-h-56 overflow-y-auto rounded-lg border border-line bg-bg p-3">
                  <Markdown content={editing.input[side] || "_Vista previa_"} compact />
                </div>
              </div>
            ))}
          </div>
        )}
      </Modal>
    </div>
  );
}
