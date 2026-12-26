/**
 * What each name in the site's programs is, from the language's own checker.
 *
 * `monty hints` gives the span of every name it knows with its declaration
 * and its doc. Shiki wraps those spans, so a reader hovers `cars`, sees
 * `Dist[num]` and follows it to the page on distributions. An answer is kept
 * on disk by the block and the binary that gave it.
 */
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { BINARY, monty, ROOT } from "./monty.mjs";
import { typeHint, typePage, wordPage } from "./type-pages.mjs";

const CACHE = join(ROOT, "www/.cache/hovers");

let stamp;

function hintsFor(source) {
  stamp ??= existsSync(BINARY) ? String(statSync(BINARY).mtimeMs) : "";
  const key = createHash("sha256").update(stamp).update(source).digest("hex").slice(0, 24);
  const file = join(CACHE, `${key}.json`);
  if (existsSync(file)) return JSON.parse(readFileSync(file, "utf8"));
  let found = [];
  try {
    found = JSON.parse(monty(["hints"], source));
  } catch (error) {
    // A block that shows a fragment may not parse, and reads well enough
    // without hints.
    console.warn(`hovers: ${String(error.stderr || error.message).trim().split("\n").pop()}`);
    return found;
  }
  mkdirSync(CACHE, { recursive: true });
  writeFileSync(file, JSON.stringify(found));
  return found;
}

const sentence = (doc) => doc.replace(/\s+/g, " ").split(/(?<=[.!?])\s/, 1)[0];

function pageOf(h, word) {
  if (h.kind === "package") return h.from && `/packages/${h.from}`;
  if (h.from) return h.from === "builtins" ? `/docs/builtins#${word}` : `/packages/${h.from}#${word}`;
  if (h.kind === "method") return h.text.startsWith("fn ") ? null : typePage(h.text.slice(0, h.text.indexOf(`.${word}(`)));
  if (h.kind === "value" || h.kind === "field") return typePage(h.text.slice(h.text.indexOf(": ") + 2));
  return h.kind === "word" ? wordPage(word) : null;
}

function describe(h, word) {
  if (h.kind === "type" && h.text === word) return typeHint(word);
  const [first, ...rest] = h.text.split("\n");
  const text = rest.length ? first.replace(/ \{$/, "") : first;
  const doc = sentence(h.doc);
  return { hint: doc ? `${text}\n${doc}` : text, href: pageOf(h, word) };
}

/** A shiki transformer that wraps each known name. */
export const hoverTransformer = {
  name: "monty-hovers",
  preprocess(code, options) {
    if (options.lang !== "monty" && options.lang !== "monty-error") return;
    const lines = code.split("\n");
    const decorations = hintsFor(code).flatMap((h) => {
      const said = describe(h, lines[h.line].slice(h.col, h.end));
      if (!said) return [];
      return [{
        start: { line: h.line, character: h.col },
        end: { line: h.line, character: h.end },
        tagName: said.href ? "a" : "span",
        properties: { class: "hov", "data-hint": said.hint, ...(said.href ? { href: said.href } : {}) },
      }];
    });
    options.decorations = [...(options.decorations ?? []), ...decorations];
  },
};
