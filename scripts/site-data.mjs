/**
 * What the website shows of the language, read out of the `monty` binary. The
 * output is committed, so a changed doc comment is a diff somebody reviews.
 *
 *     bun scripts/site-data.mjs
 */
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { monty, ROOT } from "../www/src/lib/monty.mjs";

const SOURCES = "crates/monty-std/packages";
const OUT = join(ROOT, "www/src/data");

const doc = (name) => JSON.parse(monty(["doc", "--json", name]));
const write = (name, data) => writeFileSync(join(OUT, name), JSON.stringify(data, null, 2) + "\n");

const names = readdirSync(join(ROOT, SOURCES)).filter((f) => f.endsWith(".mt")).map((f) => f.slice(0, -3)).sort();

rmSync(join(OUT, "packages"), { recursive: true, force: true });
mkdirSync(join(OUT, "packages"), { recursive: true });

const packages = names.map((name) => {
  const page = doc(name);
  page.path = `${SOURCES}/${name}.mt`;
  write(`packages/${name}.json`, page);

  const kinds = {};
  for (const e of page.entries) kinds[e.kind] = (kinds[e.kind] ?? 0) + 1;
  const words = [page.name, page.summary, ...page.entries.map((e) => e.name), ...page.entries.map((e) => (e.doc ?? "").split("\n")[0])];
  return {
    name: page.name,
    summary: page.summary,
    lines: readFileSync(join(ROOT, page.path), "utf8").split("\n").length - 1,
    native: page.native,
    uses: page.uses,
    kinds,
    doctests: page.entries.reduce((n, e) => n + e.doctests.length, 0),
    haystack: words.join(" ").toLowerCase(),
  };
});
write("registry.json", { packages });

const builtins = doc("builtins");
write("builtins.json", builtins);
console.log(`${packages.length} packages, ${builtins.entries.length} builtins`);
