/**
 * Doc comments are Markdown, but a deliberately small subset of it: a summary
 * line, paragraphs, indented examples, inline `code`, and [name] references
 * that the checker has already proved resolve (monty/check.py check_doc). So
 * this renders that subset rather than pulling in a full Markdown engine.
 */

const esc = (s: string) =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

/** The first line, which is the summary by convention. */
export function summary(doc: string | null): string {
  if (!doc) return "";
  return doc.split("\n")[0].trim();
}

export function renderDoc(doc: string | null, names: Set<string> = new Set()): string {
  if (!doc) return "";
  // `#=>` examples are rendered as a table beside the prose, so drop them
  // here rather than showing every example twice.
  const lines = doc.split("\n").filter((l) => !l.includes("#=>"));
  const out: string[] = [];
  let para: string[] = [];
  let code: string[] = [];

  // Code spans are lifted out first, so a type like `Dist[num]` is never
  // mistaken for a [name] reference and turned into a link.
  const inline = (t: string) => {
    const spans: string[] = [];
    let out = esc(t).replace(/`([^`]+)`/g, (_m, body) => {
      spans.push(body);
      return `\u0000${spans.length - 1}\u0000`;
    });
    out = out.replace(/(?<!\w)\[([A-Za-z_][A-Za-z0-9_.]*)\]/g, (m, n) =>
      names.has(n) ? `<a href="#${n}"><code>${n}</code></a>` : `<code>${n}</code>`
    );
    return out.replace(/\u0000(\d+)\u0000/g, (_m, i) => `<code>${spans[Number(i)]}</code>`);
  };

  const flushPara = () => {
    if (para.length) out.push(`<p>${inline(para.join(" "))}</p>`);
    para = [];
  };
  const flushCode = () => {
    if (code.length) out.push(`<pre class="ex">${esc(code.join("\n"))}</pre>`);
    code = [];
  };

  for (const raw of lines) {
    const isCode = /^\s{2,}\S/.test(raw);
    if (isCode) {
      flushPara();
      code.push(raw.replace(/^\s{2}/, ""));
    } else if (!raw.trim()) {
      flushPara();
      flushCode();
    } else {
      flushCode();
      para.push(raw.trim());
    }
  }
  flushPara();
  flushCode();
  return out.join("\n");
}
