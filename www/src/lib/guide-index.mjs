/** Titles and summaries for every guide page, read at build time. The
 *  generated pages are listed here too so the sidebar can name them. */
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const DIR = new URL("../../../docs/guide", import.meta.url).pathname;

const front = (text) => {
  const m = /^---\n([\s\S]*?)\n---/.exec(text);
  if (!m) return {};
  const out = {};
  for (const line of m[1].split("\n")) {
    const kv = /^(\w+):\s*(.*)$/.exec(line.trim());
    if (kv) out[kv[1]] = kv[2].replace(/^["']|["']$/g, "");
  }
  return out;
};

export const pageMeta = Object.fromEntries(
  readdirSync(DIR)
    .filter((f) => f.endsWith(".md") && f !== "README.md")
    .map((f) => [f.replace(/\.md$/, ""), front(readFileSync(join(DIR, f), "utf8"))])
);

pageMeta.builtins = {
  title: "Builtins",
  summary: "Every name the language provides without an import.",
};

export const metaFor = (slug) => pageMeta[slug] ?? { title: slug, summary: "" };
