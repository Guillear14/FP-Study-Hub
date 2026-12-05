import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { AlertTriangle, Bot, CheckCircle2, FolderOpen, FolderSearch, GitBranch, Loader2, Sparkles, X } from "lucide-react";
import { Badge, Button, Card, Input, Label, PageHeader, Select, Tabs, cx } from "../components/ui";
import { useApp } from "../context/AppContext";
import { api } from "../lib/api";
import { EXTENSIONS } from "../lib/languages";
import type { AiStatus, ImportProgress, ImportSummary } from "../lib/types";

type SourceType = "git" | "folder";

export default function ImportPage() {
  const { modules, toastError, setView, importState, startImport, cancelImport } = useApp();
  const [sourceType, setSourceType] = useState<SourceType>("git");
  const [url, setUrl] = useState("");
  const [folder, setFolder] = useState("");
  const [exts, setExts] = useState<string[]>([...EXTENSIONS]);
  const [target, setTarget] = useState<number | "auto">("auto");
  const [useAi, setUseAi] = useState(false);
  const [endpoint, setEndpoint] = useState("http://localhost:11434");
  const [model, setModel] = useState("llama3.2");
  const [apiKey, setApiKey] = useState("");
  const [aiStatus, setAiStatus] = useState<AiStatus | null>(null);
  const [checking, setChecking] = useState(false);
  const { running: importing, cancelling, progress, summary } = importState;

  useEffect(() => {
    api
      .getSettings()
      .then((s) => {
        if (s.ai_endpoint) setEndpoint(s.ai_endpoint);
        if (s.ai_model) setModel(s.ai_model);
        if (s.import_extensions) setExts(s.import_extensions.split(",").filter(Boolean));
      })
      .catch(toastError);
  }, [toastError]);

  const pickFolder = async () => {
    try {
      const selected = await open({ directory: true, multiple: false, title: "Selecciona la carpeta de apuntes o código" });
      if (typeof selected === "string") setFolder(selected);
    } catch (e) {
      toastError(e);
    }
  };

  const checkAi = async () => {
    setChecking(true);
    try {
      const st = await api.checkAi(endpoint, apiKey);
      setAiStatus(st);
      if (st.available && st.models.length > 0 && !st.models.includes(model)) setModel(st.models[0]);
    } catch (e) {
      toastError(e);
    } finally {
      setChecking(false);
    }
  };

  useEffect(() => {
    if (useAi && !aiStatus) void checkAi();
    // Solo al activar la casilla: `checkAi` cambia en cada render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [useAi]);

  const toggleExt = (e: string) => setExts((cur) => (cur.includes(e) ? cur.filter((x) => x !== e) : [...cur, e]));

  const canImport = exts.length > 0 && (sourceType === "git" ? url.trim().length > 0 : folder.trim().length > 0);

  const run = async () => {
    // Guardar preferencias no debe bloquear la importación, pero un fallo se notifica.
    const saves = [api.setSetting("import_extensions", exts.join(","))];
    if (useAi) saves.push(api.setSetting("ai_endpoint", endpoint), api.setSetting("ai_model", model));
    Promise.all(saves).catch(toastError);
    await startImport({
      source: sourceType === "git" ? { type: "git", url: url.trim() } : { type: "folder", path: folder.trim() },
      extensions: exts,
      targetModuleId: target === "auto" ? null : target,
      useAi,
      ai: useAi ? { endpoint, model, apiKey: apiKey || null } : null,
    });
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader title="Importar" subtitle="Repositorios Git o carpetas locales → apuntes navegables + flashcards automáticas" />
      <div className="min-h-0 flex-1 overflow-y-auto p-6">
        <div className="mx-auto grid max-w-6xl gap-5 xl:grid-cols-[1fr_400px]">
          <Card className="p-6">
            <div className="mb-5 flex items-center justify-between">
              <h2 className="font-semibold text-white">Origen</h2>
              <Tabs
                value={sourceType}
                onChange={setSourceType}
                items={[
                  { id: "git", label: "Repositorio Git", icon: <GitBranch className="size-3.5" /> },
                  { id: "folder", label: "Carpeta local", icon: <FolderOpen className="size-3.5" /> },
                ]}
              />
            </div>

            {sourceType === "git" ? (
              <div>
                <Label hint="se clona con --depth 1 o se actualiza con git pull">URL del repositorio</Label>
                <Input value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://github.com/usuario/apuntes-dam.git" className="font-mono" />
              </div>
            ) : (
              <div>
                <Label>Carpeta</Label>
                <div className="flex gap-2">
                  <Input value={folder} onChange={(e) => setFolder(e.target.value)} placeholder="C:\Users\tu-usuario\Documentos\DAM" className="font-mono" />
                  <Button onClick={pickFolder} icon={<FolderSearch className="size-4" />}>
                    Seleccionar carpeta
                  </Button>
                </div>
              </div>
            )}

            <div className="mt-6">
              <Label hint="se ignoran .git, target, bin, obj, build, .gradle, .idea, node_modules">Extensiones</Label>
              <div className="flex flex-wrap gap-2">
                {EXTENSIONS.map((e) => (
                  <button
                    key={e}
                    onClick={() => toggleExt(e)}
                    className={cx(
                      "rounded-lg border px-3 py-1.5 font-mono text-xs transition-colors cursor-pointer",
                      exts.includes(e) ? "border-accent bg-accent-strong/15 text-white" : "border-line text-muted hover:text-fg",
                    )}
                  >
                    *.{e}
                  </button>
                ))}
              </div>
            </div>

            <div className="mt-6">
              <Label>Destino</Label>
              <Select value={target} onChange={(e) => setTarget(e.target.value === "auto" ? "auto" : Number(e.target.value))}>
                <option value="auto">Automático: cada subcarpeta principal → un módulo</option>
                {modules.map((m) => (
                  <option key={m.id} value={m.id}>
                    Todo al módulo «{m.name}»
                  </option>
                ))}
              </Select>
            </div>

            <div className="mt-6 rounded-xl border border-line bg-panel-2 p-4">
              <label className="flex items-center gap-2.5 text-sm font-medium text-fg cursor-pointer">
                <input type="checkbox" checked={useAi} onChange={(e) => setUseAi(e.target.checked)} className="accent-indigo-500" />
                <Bot className="size-4 text-accent" /> Enriquecer con Ollama
                <span className="font-normal text-faint">(opcional · IA local)</span>
              </label>
              {useAi && (
                <div className="mt-4 flex flex-col gap-3">
                  <div className="grid grid-cols-[1fr_180px] gap-3">
                    <div>
                      <Label hint="o URL …/v1 compatible OpenAI">Endpoint</Label>
                      <Input value={endpoint} onChange={(e) => setEndpoint(e.target.value)} className="font-mono" />
                    </div>
                    <div>
                      <Label>Modelo</Label>
                      {aiStatus?.available ? (
                        <Select value={model} onChange={(e) => setModel(e.target.value)}>
                          {aiStatus.models.map((m) => (
                            <option key={m}>{m}</option>
                          ))}
                        </Select>
                      ) : (
                        <Input value={model} onChange={(e) => setModel(e.target.value)} className="font-mono" />
                      )}
                    </div>
                  </div>
                  {endpoint.replace(/\/$/, "").endsWith("/v1") && (
                    <div>
                      <Label hint="no se guarda en disco">API key</Label>
                      <Input type="password" value={apiKey} onChange={(e) => setApiKey(e.target.value)} />
                    </div>
                  )}
                  <div className="flex items-center gap-3 text-xs">
                    <Button size="sm" onClick={checkAi} loading={checking}>
                      Comprobar conexión
                    </Button>
                    {aiStatus && (
                      <span className={aiStatus.available ? "text-ok" : "text-warn"}>
                        {aiStatus.available ? "● " : "○ "}
                        {aiStatus.message}
                      </span>
                    )}
                  </div>
                  <p className="text-xs text-faint">
                    Genera tarjetas conceptuales y de «detecta el error» para hasta 8 archivos nuevos. Si el servicio no responde, se usa solo la generación determinista offline.
                  </p>
                </div>
              )}
            </div>

            <Button variant="primary" size="lg" className="mt-6 w-full" disabled={!canImport} loading={importing} onClick={run} icon={<Sparkles className="size-4" />}>
              {importing ? "Importando…" : "Importar y generar flashcards"}
            </Button>
          </Card>

          <div className="flex flex-col gap-5">
            {importing && <ProgressCard progress={progress} cancelling={cancelling} onCancel={cancelImport} />}
            {summary ? <SummaryCard summary={summary} onGo={() => setView("flashcards")} /> : !importing && <Conventions />}
          </div>
        </div>
      </div>
    </div>
  );
}

const STAGES: Record<ImportProgress["stage"], string> = {
  git: "Sincronizando repositorio",
  scan: "Analizando archivos",
  ai: "Generando tarjetas con IA",
  save: "Guardando",
  done: "Terminado",
};

function ProgressCard({ progress, cancelling, onCancel }: { progress: ImportProgress | null; cancelling: boolean; onCancel: () => void }) {
  const determinate = !!progress && progress.total > 0;
  const pct = determinate ? Math.min(100, Math.round((progress.current / progress.total) * 100)) : 0;
  return (
    <Card className="p-5 text-sm" aria-live="polite">
      <div className="flex items-center gap-3">
        <Loader2 className="size-5 shrink-0 animate-spin text-accent" />
        <div className="min-w-0 flex-1">
          <div className="font-medium text-white">{cancelling ? "Cancelando…" : progress ? STAGES[progress.stage] : "Preparando…"}</div>
          {progress && (
            <div className="truncate font-mono text-[11px] text-faint" title={progress.message}>
              {progress.message}
              {progress.stage === "scan" && !determinate && progress.current > 0 && ` · ${progress.current} archivos`}
            </div>
          )}
        </div>
        <Button size="sm" variant="ghost" onClick={onCancel} disabled={cancelling} icon={<X className="size-4" />}>
          Cancelar
        </Button>
      </div>
      <div
        className="mt-4 h-1.5 overflow-hidden rounded-full bg-panel-3"
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={determinate ? pct : undefined}
      >
        <div
          className={cx("h-full rounded-full bg-accent transition-all", !determinate && "w-1/3 animate-pulse")}
          style={determinate ? { width: `${pct}%` } : undefined}
        />
      </div>
      <p className="mt-3 text-xs text-faint">Puedes cambiar de pestaña: la importación sigue en segundo plano.</p>
    </Card>
  );
}

function SummaryCard({ summary: s, onGo }: { summary: ImportSummary; onGo: () => void }) {
  return (
    <Card className="animate-in p-5">
      <div className="mb-4 flex items-center gap-2 font-semibold text-white">
        <CheckCircle2 className="size-5 text-ok" /> Resumen de importación
      </div>
      <p className="mb-4 rounded-lg bg-panel-2 p-3 text-sm leading-relaxed text-fg">
        <b>{s.markdownNotes}</b> apuntes Markdown, <b>{s.codeFiles}</b> archivos de código analizados, <b>{s.flashcards + s.aiFlashcards}</b> flashcards generadas
        {s.aiFlashcards > 0 && <> ({s.aiFlashcards} con IA)</>}.
      </p>
      <dl className="grid grid-cols-2 gap-y-1.5 text-[13px]">
        <dt className="text-muted">Archivos encontrados</dt>
        <dd className="text-right tabular-nums text-fg">{s.filesScanned}</dd>
        <dt className="text-muted">Sin cambios / duplicados (SHA-256)</dt>
        <dd className="text-right tabular-nums text-fg">{s.duplicatesSkipped}</dd>
        {s.notesUpdated > 0 && (
          <>
            <dt className="text-muted">Apuntes actualizados</dt>
            <dd className="text-right tabular-nums text-fg">{s.notesUpdated}</dd>
          </>
        )}
        {s.cardsRemoved > 0 && (
          <>
            <dt className="text-muted">Tarjetas sin repasar sustituidas</dt>
            <dd className="text-right tabular-nums text-fg">{s.cardsRemoved}</dd>
          </>
        )}
        {s.cardsMarkedStale > 0 && (
          <>
            <dt className="text-muted" title="Se conservan con su historial; revísalas o edítalas">
              Tarjetas con «origen modificado»
            </dt>
            <dd className="text-right tabular-nums text-warn">{s.cardsMarkedStale}</dd>
          </>
        )}
        {s.gitAction && (
          <>
            <dt className="text-muted">Repositorio</dt>
            <dd className="text-right text-fg">{s.gitAction}</dd>
          </>
        )}
      </dl>
      <div className="mt-3 truncate font-mono text-[11px] text-faint" title={s.root}>
        {s.root}
      </div>
      {(s.modulesCreated.length > 0 || s.modulesUsed.length > 0) && (
        <div className="mt-4 flex flex-wrap gap-1.5">
          {s.modulesUsed.map((m) => (
            <Badge key={m} color={s.modulesCreated.includes(m) ? "#34d399" : undefined}>
              {s.modulesCreated.includes(m) ? "+ " : ""}
              {m}
            </Badge>
          ))}
        </div>
      )}
      {s.warnings.length > 0 && (
        <div className="mt-4 max-h-40 overflow-y-auto rounded-lg border border-amber-500/30 bg-amber-500/5 p-3 text-xs text-amber-200">
          {s.warnings.map((w, i) => (
            <div key={i} className="flex gap-1.5 py-0.5">
              <AlertTriangle className="mt-0.5 size-3 shrink-0" /> <span className="selectable">{w}</span>
            </div>
          ))}
        </div>
      )}
      <Button className="mt-4 w-full" onClick={onGo}>
        Ir a repasar
      </Button>
    </Card>
  );
}

function Conventions() {
  return (
    <Card className="p-5 text-[13px] leading-relaxed text-muted">
      <h3 className="mb-3 font-semibold text-white">Cómo se generan las tarjetas</h3>
      <ul className="flex list-disc flex-col gap-2 pl-4">
        <li>
          <b className="text-fg">Markdown:</b> cada sección <code className="text-accent">##</code>/<code className="text-accent">###</code> con su párrafo o código, líneas{" "}
          <code className="text-accent">Q:</code>/<code className="text-accent">A:</code> y definiciones <code className="text-accent">- **Término**: definición</code>.
        </li>
        <li>
          <b className="text-fg">Java/Kotlin:</b> <code className="text-accent">/** … */</code> (con <code>@param</code>/<code>@return</code>) o <code className="text-accent">//</code> justo encima de clases y métodos.
        </li>
        <li>
          <b className="text-fg">C#:</b> comentarios XML <code className="text-accent">/// &lt;summary&gt;</code>.
        </li>
        <li>
          <b className="text-fg">SQL:</b> comentarios <code className="text-accent">--</code> justo encima de <code>SELECT</code>, <code>CREATE TABLE</code>, vistas, triggers o procedimientos.
        </li>
        <li>Los comentarios internos (<code>//</code>, <code>--</code>) se convierten en los «pasos clave» de las tarjetas código → propósito.</li>
      </ul>
    </Card>
  );
}
