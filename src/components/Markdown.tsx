import { memo, type MouseEvent } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { CodeBlock } from "./CodeBlock";

// Tipos mínimos de mdast/hast para no depender de paquetes de tipos transitivos.
interface MdNode {
  type: string;
  value?: string;
  children?: MdNode[];
  data?: Record<string, unknown>;
}
interface HNode {
  type: string;
  value?: string;
  tagName?: string;
  properties?: Record<string, unknown>;
  children?: HNode[];
}

const CALLOUT_RE = /^\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\]\s*/i;

/** Plugin remark: convierte `> [!TIP]` en <div class="callout callout-tip">. */
function remarkCallouts() {
  const walk = (node: MdNode) => {
    if (node.type === "blockquote") {
      const p = node.children?.[0];
      const t = p?.type === "paragraph" ? p.children?.[0] : undefined;
      if (t?.type === "text" && t.value) {
        const m = CALLOUT_RE.exec(t.value);
        if (m) {
          t.value = t.value.slice(m[0].length);
          const kind = m[1].toLowerCase();
          node.data = { ...node.data, hName: "div", hProperties: { className: ["callout", `callout-${kind}`] } };
        }
      }
    }
    node.children?.forEach(walk);
  };
  return (tree: MdNode) => walk(tree);
}

function textOf(n: HNode | undefined): string {
  if (!n) return "";
  if (n.type === "text") return n.value ?? "";
  return (n.children ?? []).map(textOf).join("");
}

const components: Components = {
  pre({ node }) {
    const codeEl = (node as unknown as HNode | undefined)?.children?.find((c) => c.tagName === "code");
    const classes = (codeEl?.properties?.className as string[] | undefined) ?? [];
    const lang = classes.find((c) => c.startsWith("language-"))?.slice("language-".length) ?? null;
    return <CodeBlock code={textOf(codeEl)} lang={lang} />;
  },
  a({ href, children }) {
    // En Tauri `target=_blank` no abre nada: los enlaces web se abren en el navegador del
    // sistema (permiso `opener:allow-open-url`, limitado a http/https).
    const external = !!href && /^https?:\/\//i.test(href);
    const onClick = (e: MouseEvent<HTMLAnchorElement>) => {
      e.preventDefault();
      if (external) openUrl(href).catch((err) => console.error("No se pudo abrir el enlace", err));
    };
    return (
      <a href={href} onClick={onClick} title={external ? href : undefined} rel="noreferrer noopener">
        {children}
      </a>
    );
  },
};

export const Markdown = memo(function Markdown({ content, compact }: { content: string; compact?: boolean }) {
  return (
    <div className={`md ${compact ? "compact" : ""}`}>
      <ReactMarkdown remarkPlugins={[remarkGfm, remarkCallouts]} components={components}>
        {content}
      </ReactMarkdown>
    </div>
  );
});
