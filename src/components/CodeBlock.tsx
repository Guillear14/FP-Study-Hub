import { useMemo, useState } from "react";
import { Check, Copy } from "lucide-react";
import hljs from "highlight.js/lib/core";
import java from "highlight.js/lib/languages/java";
import kotlin from "highlight.js/lib/languages/kotlin";
import csharp from "highlight.js/lib/languages/csharp";
import sql from "highlight.js/lib/languages/sql";
import markdown from "highlight.js/lib/languages/markdown";
import xml from "highlight.js/lib/languages/xml";
import json from "highlight.js/lib/languages/json";
import bash from "highlight.js/lib/languages/bash";
import typescript from "highlight.js/lib/languages/typescript";
import javascript from "highlight.js/lib/languages/javascript";
import python from "highlight.js/lib/languages/python";
import { languageLabel } from "../lib/languages";

hljs.registerLanguage("java", java);
hljs.registerLanguage("kotlin", kotlin);
hljs.registerLanguage("csharp", csharp);
hljs.registerLanguage("sql", sql);
hljs.registerLanguage("markdown", markdown);
hljs.registerLanguage("xml", xml);
hljs.registerLanguage("json", json);
hljs.registerLanguage("bash", bash);
hljs.registerLanguage("typescript", typescript);
hljs.registerLanguage("javascript", javascript);
hljs.registerLanguage("python", python);

function escapeHtml(s: string) {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

export function highlight(code: string, lang?: string | null): string {
  const l = (lang || "").toLowerCase();
  if (l && hljs.getLanguage(l)) {
    return hljs.highlight(code, { language: l, ignoreIllegals: true }).value;
  }
  return escapeHtml(code);
}

export function CodeBlock({
  code,
  lang,
  showHeader = true,
  className,
}: {
  code: string;
  lang?: string | null;
  showHeader?: boolean;
  className?: string;
}) {
  const [copied, setCopied] = useState(false);
  const html = useMemo(() => highlight(code.replace(/\n$/, ""), lang), [code, lang]);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(code);
      setCopied(true);
      setTimeout(() => setCopied(false), 1400);
    } catch {
      /* el portapapeles puede no estar disponible */
    }
  };

  return (
    <div className={`code-block group ${className ?? ""}`}>
      {showHeader && (
        <div className="code-head">
          <span>{lang ? languageLabel(lang) : "texto"}</span>
          <button
            onClick={copy}
            className="flex items-center gap-1 rounded px-1.5 py-0.5 normal-case tracking-normal text-faint hover:bg-panel-3 hover:text-fg cursor-pointer"
            title="Copiar código"
          >
            {copied ? <Check className="size-3.5 text-ok" /> : <Copy className="size-3.5" />}
            {copied ? "Copiado" : "Copiar"}
          </button>
        </div>
      )}
      {/* hljs escapa el contenido: el HTML generado es seguro. */}
      <pre>
        <code className="hljs" dangerouslySetInnerHTML={{ __html: html }} />
      </pre>
    </div>
  );
}
