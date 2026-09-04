/**
 * Type hints for every program on the site, from the language's own checker.
 *
 * Each block is handed to scripts/site_hovers.py, which returns the span,
 * type and page of every name the checker knows. Shiki then wraps those
 * spans, so a reader hovers `cars` and sees `Dist[num]`, and follows it to
 * the page on distributions. The answers are cached on disk by the block's
 * hash, so a rebuild only pays for programs that changed.
 */
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = new URL("../../..", import.meta.url).pathname;
const CACHE = join(ROOT, "www", ".cache", "hovers");

export function hintsFor(source) {
  const key = createHash("sha256").update(source).digest("hex").slice(0, 24);
  const file = join(CACHE, `${key}.json`);
  if (existsSync(file)) return JSON.parse(readFileSync(file, "utf8"));
  let found = [];
  try {
    const out = execFileSync("uv", ["run", "python", "scripts/site_hovers.py"], {
      cwd: ROOT,
      input: JSON.stringify({ source }),
      encoding: "utf8",
      stdio: ["pipe", "pipe", "pipe"],
    });
    found = JSON.parse(out);
  } catch (error) {
    // A block the checker cannot read still renders, only without hints.
    console.warn(`hovers: ${String(error.stderr || error.message).trim().split("\n").pop()}`);
  }
  mkdirSync(CACHE, { recursive: true });
  writeFileSync(file, JSON.stringify(found));
  return found;
}

/** A shiki transformer that wraps each known name. */
export const hoverTransformer = {
  name: "monty-hovers",
  preprocess(code, options) {
    if (options.lang !== "monty" && options.lang !== "monty-error") return;
    const lines = code.split("\n");
    const decorations = hintsFor(code)
      .filter((h) => h.line < lines.length && h.end <= lines[h.line].length && h.col < h.end)
      .map((h) => ({
        start: { line: h.line, character: h.col },
        end: { line: h.line, character: h.end },
        tagName: h.href ? "a" : "span",
        properties: { class: "hov", "data-hint": h.hint, ...(h.href ? { href: h.href } : {}) },
      }));
    options.decorations = [...(options.decorations ?? []), ...decorations];
  },
};
