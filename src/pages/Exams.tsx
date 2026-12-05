import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowLeft, ArrowRight, CheckCircle2, ClipboardCheck, History, Library, Play, Plus, Sparkles, Timer, Trash2, XCircle } from "lucide-react";
import { CodeBlock } from "../components/CodeBlock";
import { Markdown } from "../components/Markdown";
import { Modal } from "../components/Modal";
import { Badge, Button, Card, EmptyState, Input, Kbd, Label, PageHeader, ProgressBar, Select, Spinner, Tabs, Textarea, cx } from "../components/ui";
import { useApp } from "../context/AppContext";
import { api } from "../lib/api";
import { formatDuration, LANGUAGES } from "../lib/languages";
import type { ExamAttemptSummary, ExamResult, Question, QuestionInput } from "../lib/types";
import { scoreColor } from "./Dashboard";

type Tab = "new" | "history" | "bank";

interface Running {
  moduleId: number | null;
  questions: Question[];
  answers: (number | null)[];
  current: number;
  startedAt: number;
  timeLimit: number | null;
}

export default function Exams() {
  const [tab, setTab] = useState<Tab>("new");
  const [running, setRunning] = useState<Running | null>(null);
  const [result, setResult] = useState<ExamResult | null>(null);
  const { setLeaveGuard } = useApp();

  // Con un examen en curso, cambiar de vista (barra lateral o Ctrl+1..5) pide confirmación.
  const examRunning = running !== null;
  useEffect(() => {
    if (!examRunning) return;
    setLeaveGuard(() => confirm("Hay un examen en curso. Si sales se perderán las respuestas. ¿Salir?"));
    return () => setLeaveGuard(null);
  }, [examRunning, setLeaveGuard]);

  const header = (
    <PageHeader
      title="Exámenes"
      subtitle="Simulacros tipo test y retos de «interpreta el código / detecta el error»"
      actions={
        !running && (
          <Tabs
            value={tab}
            onChange={(t) => {
              setTab(t);
              setResult(null);
            }}
            items={[
              { id: "new", label: "Nuevo examen", icon: <Play className="size-3.5" /> },
              { id: "history", label: "Historial", icon: <History className="size-3.5" /> },
              { id: "bank", label: "Banco de preguntas", icon: <Library className="size-3.5" /> },
            ]}
          />
        )
      }
    />
  );

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {header}
      {running ? (
        <ExamRunner
          running={running}
          setRunning={setRunning}
          onFinish={(r) => {
            setRunning(null);
            setResult(r);
          }}
        />
      ) : result ? (
        <ResultView result={result} onBack={() => setResult(null)} />
      ) : tab === "new" ? (
        <ExamConfig onStart={setRunning} />
      ) : tab === "history" ? (
        <HistoryView onOpen={setResult} />
      ) : (
        <QuestionBank />
      )}
    </div>
  );
}

// ───────────────────────────── Configuración ─────────────────────────────

function ExamConfig({ onStart }: { onStart: (r: Running) => void }) {
  const { modules, activeModuleId, toastError } = useApp();
  const [moduleId, setModuleId] = useState<number | null>(activeModuleId);
  const [count, setCount] = useState(10);
  const [timed, setTimed] = useState(false);
  const [minutes, setMinutes] = useState(15);
  const [loading, setLoading] = useState(false);
  const available = moduleId === null ? modules.reduce((s, m) => s + m.questionCount, 0) : (modules.find((m) => m.id === moduleId)?.questionCount ?? 0);

  const start = async () => {
    setLoading(true);
    try {
      const questions = await api.startExam(moduleId, count);
      onStart({
        moduleId,
        questions,
        answers: questions.map(() => null),
        current: 0,
        startedAt: Date.now(),
        timeLimit: timed ? minutes * 60 : null,
      });
    } catch (e) {
      toastError(e);
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="flex min-h-0 flex-1 items-start justify-center overflow-y-auto p-8">
      <Card className="w-full max-w-lg p-6">
        <div className="mb-5 flex items-center gap-3">
          <div className="rounded-lg bg-accent-strong/15 p-2.5 text-accent">
            <ClipboardCheck className="size-5" />
          </div>
          <div>
            <h2 className="font-semibold text-white">Configura el simulacro</h2>
            <p className="text-xs text-muted">{available} preguntas disponibles en la selección</p>
          </div>
        </div>
        <div className="flex flex-col gap-4">
          <div>
            <Label>Módulo</Label>
            <Select value={moduleId ?? ""} onChange={(e) => setModuleId(e.target.value ? Number(e.target.value) : null)}>
              <option value="">Todos los módulos (examen mixto)</option>
              {modules.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.name} ({m.questionCount})
                </option>
              ))}
            </Select>
          </div>
          <div>
            <Label hint={`máx. ${available}`}>Número de preguntas</Label>
            <div className="flex gap-2">
              {[5, 10, 15, 20].map((n) => (
                <Button key={n} variant={count === n ? "primary" : "secondary"} onClick={() => setCount(n)} className="flex-1">
                  {n}
                </Button>
              ))}
              <Input type="number" min={1} max={100} value={count} onChange={(e) => setCount(Math.max(1, Number(e.target.value) || 1))} className="w-20" />
            </div>
          </div>
          <div className="flex items-center gap-3">
            <label className="flex items-center gap-2 text-sm text-fg cursor-pointer">
              <input type="checkbox" checked={timed} onChange={(e) => setTimed(e.target.checked)} className="accent-indigo-500" />
              <Timer className="size-4 text-muted" /> Temporizador
            </label>
            {timed && (
              <div className="flex items-center gap-2 text-sm text-muted">
                <Input type="number" min={1} max={180} value={minutes} onChange={(e) => setMinutes(Math.max(1, Number(e.target.value) || 1))} className="w-20" /> minutos
              </div>
            )}
          </div>
          <Button variant="primary" size="lg" loading={loading} disabled={available === 0} onClick={start} icon={<Play className="size-4" />}>
            Empezar examen
          </Button>
        </div>
      </Card>
    </div>
  );
}

// ───────────────────────────── Ejecución ─────────────────────────────

function ExamRunner({
  running,
  setRunning,
  onFinish,
}: {
  running: Running;
  setRunning: (r: Running | null) => void;
  onFinish: (r: ExamResult) => void;
}) {
  const { toastError, bumpData } = useApp();
  const [now, setNow] = useState(Date.now());
  const [submitting, setSubmitting] = useState(false);
  const submitted = useRef(false);
  const q = running.questions[running.current];
  const elapsed = Math.floor((now - running.startedAt) / 1000);
  const remaining = running.timeLimit !== null ? running.timeLimit - elapsed : null;
  const answeredCount = running.answers.filter((a) => a !== null).length;

  const submit = useCallback(async () => {
    if (submitted.current) return;
    submitted.current = true;
    setSubmitting(true);
    try {
      const res = await api.submitExam({
        moduleId: running.moduleId,
        answers: running.questions.map((qq, i) => ({ questionId: qq.id, selectedIndex: running.answers[i] })),
        durationSecs: Math.floor((Date.now() - running.startedAt) / 1000),
        timeLimitSecs: running.timeLimit,
      });
      bumpData();
      onFinish(res);
    } catch (e) {
      submitted.current = false;
      toastError(e);
    } finally {
      setSubmitting(false);
    }
  }, [running, onFinish, toastError, bumpData]);

  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(t);
  }, []);

  useEffect(() => {
    if (remaining !== null && remaining <= 0) void submit();
  }, [remaining, submit]);

  const select = (i: number) => {
    const answers = [...running.answers];
    answers[running.current] = i;
    setRunning({ ...running, answers });
  };
  const go = (delta: number) => {
    const next = Math.min(running.questions.length - 1, Math.max(0, running.current + delta));
    setRunning({ ...running, current: next });
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey || e.repeat || submitting) return;
      const target = e.target as HTMLElement;
      if (["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName) || target.isContentEditable) return;
      if (document.querySelector("[role=dialog]")) return;
      // Enter sobre un botón enfocado ya lo activa: no avanzar además de pregunta.
      if (e.key === "Enter" && target.tagName === "BUTTON") return;
      const n = Number(e.key);
      if (Number.isInteger(n) && n >= 1 && n <= q.options.length) select(n - 1);
      else if (e.key === "ArrowRight" || e.key === "Enter") go(1);
      else if (e.key === "ArrowLeft") go(-1);
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-4 border-b border-line px-6 py-3">
        <span className="text-sm text-muted">
          Pregunta <span className="font-semibold text-white">{running.current + 1}</span> de {running.questions.length}
        </span>
        <ProgressBar value={(answeredCount / running.questions.length) * 100} className="max-w-xs" />
        <span className="text-xs text-faint">{answeredCount} respondidas</span>
        <span className={cx("ml-auto flex items-center gap-1.5 font-mono text-sm tabular-nums", remaining !== null && remaining < 60 ? "text-bad" : "text-muted")}>
          <Timer className="size-4" />
          {remaining !== null ? formatDuration(Math.max(0, remaining)) : formatDuration(elapsed)}
        </span>
        <Button
          variant="ghost"
          size="sm"
          onClick={() => {
            if (confirm("¿Abandonar el examen? No se guardará.")) setRunning(null);
          }}
        >
          Abandonar
        </Button>
        <Button variant="primary" size="sm" loading={submitting} onClick={submit}>
          Entregar
        </Button>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-3xl px-6 py-8">
          <div className="mb-3 flex gap-2">
            <Badge>{q.moduleName}</Badge>
            <Badge color={q.kind === "code" ? "#f59e0b" : "#818cf8"}>{q.kind === "code" ? "Reto de código" : "Tipo test"}</Badge>
          </div>
          <div className="mb-4 text-[16px] font-medium leading-relaxed text-white">
            <Markdown content={q.prompt} />
          </div>
          {q.code && <CodeBlock code={q.code} lang={q.language} />}
          <div className="mt-5 flex flex-col gap-2.5">
            {q.options.map((opt, i) => {
              const sel = running.answers[running.current] === i;
              return (
                <button
                  key={i}
                  onClick={() => select(i)}
                  className={cx(
                    "flex items-start gap-3 rounded-xl border px-4 py-3 text-left text-[14px] transition-colors cursor-pointer",
                    sel ? "border-accent bg-accent-strong/15 text-white" : "border-line bg-panel text-fg hover:border-line-2 hover:bg-panel-2",
                  )}
                >
                  <Kbd>{i + 1}</Kbd>
                  <span className="md flex-1">
                    <Markdown content={opt} compact />
                  </span>
                </button>
              );
            })}
          </div>
          <div className="mt-6 flex justify-between">
            <Button variant="ghost" disabled={running.current === 0} onClick={() => go(-1)} icon={<ArrowLeft className="size-4" />}>
              Anterior
            </Button>
            {running.current < running.questions.length - 1 ? (
              <Button onClick={() => go(1)}>
                Siguiente <ArrowRight className="size-4" />
              </Button>
            ) : (
              <Button variant="primary" loading={submitting} onClick={submit}>
                Entregar examen
              </Button>
            )}
          </div>
          <div className="mt-8 flex flex-wrap gap-1.5">
            {running.questions.map((_, i) => (
              <button
                key={i}
                onClick={() => setRunning({ ...running, current: i })}
                className={cx(
                  "size-8 rounded-md border text-xs font-medium tabular-nums cursor-pointer",
                  i === running.current ? "border-accent text-white" : "border-line text-muted",
                  running.answers[i] !== null && "bg-accent-strong/20",
                )}
              >
                {i + 1}
              </button>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}

// ───────────────────────────── Resultados ─────────────────────────────

function ResultView({ result, onBack }: { result: ExamResult; onBack: () => void }) {
  const { toast, toastError, bumpData } = useApp();
  const [creating, setCreating] = useState(false);
  const color = scoreColor(result.score);

  const toCards = async () => {
    setCreating(true);
    try {
      const n = await api.cardsFromAttempt(result.attemptId);
      toast(n > 0 ? `${n} flashcards creadas a partir de tus fallos` : "Esos fallos ya estaban como flashcards", n > 0 ? "ok" : "info");
      bumpData();
    } catch (e) {
      toastError(e);
    } finally {
      setCreating(false);
    }
  };

  return (
    <div className="min-h-0 flex-1 overflow-y-auto">
      <div className="mx-auto max-w-3xl px-6 py-8">
        <Button variant="ghost" size="sm" icon={<ArrowLeft className="size-4" />} onClick={onBack}>
          Volver
        </Button>
        <Card className="mt-4 flex items-center gap-8 p-6">
          <div className="text-center">
            <div className="font-mono text-6xl font-bold tabular-nums" style={{ color }}>
              {result.score.toFixed(1)}
            </div>
            <div className="text-xs text-muted">sobre 10</div>
          </div>
          <div className="flex-1">
            <div className="text-lg font-semibold text-white">{result.score >= 5 ? "¡Aprobado!" : "Toca repasar"}</div>
            <div className="mt-1 text-sm text-muted">
              {result.correct} de {result.total} correctas · {formatDuration(result.durationSecs)} · {result.moduleName ?? "Examen mixto"}
            </div>
            <ProgressBar value={(result.correct / result.total) * 100} color={color} className="mt-3" />
          </div>
          {result.mistakes.length > 0 && (
            <Button icon={<Sparkles className="size-4" />} loading={creating} onClick={toCards}>
              Crear flashcards de los fallos
            </Button>
          )}
        </Card>

        <h3 className="mb-3 mt-8 text-sm font-semibold text-white">
          {result.mistakes.length === 0 ? "Sin fallos. ¡Perfecto!" : `Desglose de fallos (${result.mistakes.length})`}
        </h3>
        <div className="flex flex-col gap-4">
          {result.mistakes.map(({ question: q, selectedIndex }) => (
            <Card key={q.id} className="p-5">
              <div className="mb-2 flex gap-2">
                <Badge>{q.moduleName}</Badge>
                {selectedIndex === null && <Badge color="#fbbf24">Sin responder</Badge>}
              </div>
              <Markdown content={q.prompt} />
              {q.code && <CodeBlock code={q.code} lang={q.language} />}
              <div className="mt-3 flex flex-col gap-1.5">
                {q.options.map((opt, i) => {
                  const correct = i === q.correctIndex;
                  const chosen = i === selectedIndex;
                  if (!correct && !chosen) return null;
                  return (
                    <div
                      key={i}
                      className={cx(
                        "flex items-start gap-2 rounded-lg border px-3 py-2 text-[13px]",
                        correct ? "border-emerald-500/40 bg-emerald-500/10 text-emerald-100" : "border-red-500/40 bg-red-500/10 text-red-100",
                      )}
                    >
                      {correct ? <CheckCircle2 className="mt-0.5 size-4 shrink-0" /> : <XCircle className="mt-0.5 size-4 shrink-0" />}
                      <span className="md flex-1">
                        <Markdown content={opt} compact />
                      </span>
                    </div>
                  );
                })}
              </div>
              {q.explanation && (
                <div className="mt-3 rounded-lg border border-line bg-panel-2 p-3">
                  <div className="mb-1 text-[11px] font-semibold uppercase tracking-wider text-faint">Explicación</div>
                  <Markdown content={q.explanation} compact />
                </div>
              )}
            </Card>
          ))}
        </div>
      </div>
    </div>
  );
}

// ───────────────────────────── Historial ─────────────────────────────

function HistoryView({ onOpen }: { onOpen: (r: ExamResult) => void }) {
  const { toastError, dataVersion } = useApp();
  const [attempts, setAttempts] = useState<ExamAttemptSummary[] | null>(null);

  useEffect(() => {
    api.listAttempts(200).then(setAttempts).catch(toastError);
  }, [toastError, dataVersion]);

  if (!attempts) return <Spinner />;
  if (attempts.length === 0)
    return (
      <EmptyState icon={<History className="size-6" />} title="Sin intentos todavía">
        Tus simulacros aparecerán aquí con su nota y el desglose de fallos.
      </EmptyState>
    );
  const avg = attempts.reduce((s, a) => s + a.score, 0) / attempts.length;

  return (
    <div className="min-h-0 flex-1 overflow-y-auto p-6">
      <div className="mb-4 text-sm text-muted">
        {attempts.length} intentos · nota media <span style={{ color: scoreColor(avg) }}>{avg.toFixed(2)}</span>
      </div>
      <Card>
        {attempts.map((a, i) => (
          <button
            key={a.id}
            onClick={() => api.getAttempt(a.id).then(onOpen).catch(toastError)}
            className={cx("flex w-full items-center gap-4 px-5 py-3 text-left hover:bg-panel-2 cursor-pointer", i > 0 && "border-t border-line")}
          >
            <span className="w-14 font-mono text-lg font-semibold tabular-nums" style={{ color: scoreColor(a.score) }}>
              {a.score.toFixed(1)}
            </span>
            <span className="flex-1">
              <span className="block text-[13px] text-fg">{a.moduleName ?? "Examen mixto"}</span>
              <span className="text-[11px] text-faint">
                {a.createdAt} · {a.correct}/{a.total} correctas · {formatDuration(a.durationSecs)}
              </span>
            </span>
            <ArrowRight className="size-4 text-faint" />
          </button>
        ))}
      </Card>
    </div>
  );
}

// ───────────────────────────── Banco de preguntas ─────────────────────────────

function QuestionBank() {
  const { modules, activeModuleId, toast, toastError, bumpData, dataVersion } = useApp();
  const [questions, setQuestions] = useState<Question[] | null>(null);
  const [form, setForm] = useState<QuestionInput | null>(null);

  useEffect(() => {
    api.listQuestions(activeModuleId).then(setQuestions).catch(toastError);
  }, [activeModuleId, toastError, dataVersion]);

  const blank = (): QuestionInput => ({
    moduleId: activeModuleId ?? modules[0]?.id ?? 0,
    kind: "mcq",
    prompt: "",
    code: null,
    language: null,
    options: ["", "", "", ""],
    correctIndex: 0,
    explanation: "",
  });

  const save = async () => {
    if (!form) return;
    // Las opciones vacías se descartan: hay que recalcular el índice de la correcta.
    const kept = form.options.map((o, i) => ({ o: o.trim(), i })).filter((x) => x.o);
    const correctIndex = kept.findIndex((x) => x.i === form.correctIndex);
    if (correctIndex < 0) {
      toast("La opción marcada como correcta está vacía", "error");
      return;
    }
    try {
      await api.createQuestion({ ...form, options: kept.map((x) => x.o), correctIndex });
      toast("Pregunta añadida al banco");
      setForm(null);
      bumpData();
    } catch (e) {
      toastError(e);
    }
  };

  const remove = async (q: Question) => {
    if (!confirm("¿Eliminar esta pregunta?")) return;
    try {
      await api.deleteQuestion(q.id);
      bumpData();
    } catch (e) {
      toastError(e);
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center border-b border-line px-6 py-3">
        <span className="text-sm text-muted">{questions?.length ?? 0} preguntas · filtradas por el módulo activo</span>
        <Button className="ml-auto" variant="primary" icon={<Plus className="size-4" />} onClick={() => setForm(blank())} disabled={modules.length === 0}>
          Nueva pregunta
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-6">
        {!questions ? (
          <Spinner />
        ) : (
          <div className="flex flex-col gap-3">
            {questions.map((q) => (
              <Card key={q.id} className="group p-4">
                <div className="flex items-start gap-3">
                  <div className="min-w-0 flex-1">
                    <div className="mb-1.5 flex gap-2">
                      <Badge>{q.moduleName}</Badge>
                      <Badge color={q.kind === "code" ? "#f59e0b" : "#818cf8"}>{q.kind === "code" ? "Código" : "Test"}</Badge>
                    </div>
                    <Markdown content={q.prompt} compact />
                    <div className="mt-1 text-xs text-ok">✓ {q.options[q.correctIndex]}</div>
                  </div>
                  <Button size="sm" variant="ghost" className="opacity-0 group-hover:opacity-100" icon={<Trash2 className="size-3.5" />} onClick={() => remove(q)} />
                </div>
              </Card>
            ))}
          </div>
        )}
      </div>

      <Modal
        open={!!form}
        onClose={() => setForm(null)}
        title="Nueva pregunta"
        width="max-w-3xl"
        footer={
          <>
            <Button variant="ghost" onClick={() => setForm(null)}>
              Cancelar
            </Button>
            <Button variant="primary" onClick={save} disabled={!form?.prompt.trim() || (form?.options.filter((o) => o.trim()).length ?? 0) < 2}>
              Guardar
            </Button>
          </>
        }
      >
        {form && (
          <div className="flex flex-col gap-4">
            <div className="grid grid-cols-3 gap-3">
              <div>
                <Label>Módulo</Label>
                <Select value={form.moduleId} onChange={(e) => setForm({ ...form, moduleId: Number(e.target.value) })}>
                  {modules.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.name}
                    </option>
                  ))}
                </Select>
              </div>
              <div>
                <Label>Tipo</Label>
                <Select value={form.kind} onChange={(e) => setForm({ ...form, kind: e.target.value as "mcq" | "code", language: e.target.value === "code" ? form.language ?? "java" : null })}>
                  <option value="mcq">Tipo test</option>
                  <option value="code">Interpreta el código / detecta el error</option>
                </Select>
              </div>
              {form.kind === "code" && (
                <div>
                  <Label>Lenguaje</Label>
                  <Select value={form.language ?? "java"} onChange={(e) => setForm({ ...form, language: e.target.value })}>
                    {LANGUAGES.filter((l) => l.id !== "markdown").map((l) => (
                      <option key={l.id} value={l.id}>
                        {l.label}
                      </option>
                    ))}
                  </Select>
                </div>
              )}
            </div>
            <div>
              <Label>Enunciado</Label>
              <Textarea rows={2} value={form.prompt} onChange={(e) => setForm({ ...form, prompt: e.target.value })} className="font-sans" />
            </div>
            {form.kind === "code" && (
              <div>
                <Label>Código</Label>
                <Textarea rows={6} value={form.code ?? ""} onChange={(e) => setForm({ ...form, code: e.target.value })} />
              </div>
            )}
            <div>
              <Label hint="marca la correcta">Opciones</Label>
              <div className="flex flex-col gap-2">
                {form.options.map((o, i) => (
                  <div key={i} className="flex items-center gap-2">
                    <input type="radio" name="correct" checked={form.correctIndex === i} onChange={() => setForm({ ...form, correctIndex: i })} className="accent-emerald-500" />
                    <Input
                      value={o}
                      placeholder={`Opción ${i + 1}`}
                      onChange={(e) => setForm({ ...form, options: form.options.map((x, j) => (j === i ? e.target.value : x)) })}
                    />
                  </div>
                ))}
              </div>
            </div>
            <div>
              <Label>Explicación (se muestra al fallar)</Label>
              <Textarea rows={3} value={form.explanation} onChange={(e) => setForm({ ...form, explanation: e.target.value })} className="font-sans" />
            </div>
          </div>
        )}
      </Modal>
    </div>
  );
}
