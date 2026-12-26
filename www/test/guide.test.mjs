/**
 * The guide's programs, on the module the browser runs. The native run is held
 * to the page by crates/monty-cli/tests/guide.rs, so a page that agrees here
 * too means the two builds agree with each other.
 */
import { expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { start } from "./start.mjs";

const PAGES = join(import.meta.dir, "../../docs/guide");

/** What a page needs that a browser has not got. */
const OUTSIDE = /\bsqlite\b|examples\/|foreign |sys\.(sh|cwd)|image\(|audio\(|video\(/;

const BLOCK = /^```(monty|monty-error)\n([\s\S]*?)^```$(?:\n\n```text\n([\s\S]*?)^```$)?/gm;

const said = ({ message, line, col, hint }) =>
  `error${line ? ` (line ${line}${col ? `, col ${col}` : ""})` : ""}: ${message}${hint ? `\n  try: ${hint}` : ""}`;

for (const page of readdirSync(PAGES).filter((p) => p.endsWith(".md") && p !== "README.md")) {
  test(page, () => {
    const text = readFileSync(join(PAGES, page), "utf8");
    for (const [, kind, code, shown] of text.matchAll(BLOCK)) {
      if (OUTSIDE.test(code)) continue;
      const m = start();
      const answer = m.enter(code);
      expect({ code, refused: Boolean(answer.errors) && answer.errors.map(said) })
        .toEqual({ code, refused: kind === "monty" ? false : expect.any(Array) });
      if (!shown) continue;
      const got = answer.errors ? answer.errors.map(said).join("\n") : m.printed() + (answer.text ?? "");
      expect(got.trim()).toBe(shown.trim());
    }
  });
}
