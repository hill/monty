/**
 * The order and grouping of the documentation, and the one source of truth
 * for the sidebar and the prev/next links.
 */
export const GROUPS = [
  { title: "start", items: ["tour"] },
  { title: "the language", items: ["values", "collections", "functions", "control-flow", "streams", "types", "tables", "units"] },
  { title: "evidence", items: ["distributions", "statistics", "mechanisms", "genomes"] },
  { title: "images and recordings", items: ["imaging", "media", "pixels", "colour"] },
  { title: "the world outside", items: ["services", "derives", "robots"] },
  { title: "libraries and tools", items: ["packages", "testing", "commands"] },
  { title: "reference", items: ["builtins"] },
];

/** Pages the site generates rather than reads from docs/guide/. */
export const GENERATED = new Set(["builtins"]);

export const ORDER = GROUPS.flatMap((g) => g.items);

export function neighbours(slug) {
  const i = ORDER.indexOf(slug);
  return {
    prev: i > 0 ? ORDER[i - 1] : null,
    next: i >= 0 && i < ORDER.length - 1 ? ORDER[i + 1] : null,
  };
}

/** Fails the build when docs/guide/ and this file disagree, so a new page
 *  cannot be missing from the sidebar and a deleted one cannot leave a dead
 *  link behind. */
export function assertCovers(slugs) {
  const listed = new Set(ORDER.filter((s) => !GENERATED.has(s)));
  const actual = new Set(slugs);
  const missing = [...actual].filter((s) => !listed.has(s));
  const extra = [...listed].filter((s) => !actual.has(s));
  if (missing.length || extra.length) {
    const parts = [];
    if (missing.length) parts.push(`not in the sidebar: ${missing.join(", ")}`);
    if (extra.length) parts.push(`listed but missing from docs/guide/: ${extra.join(", ")}`);
    throw new Error(`src/lib/docs-nav.mjs is out of step with docs/guide/: ${parts.join(". ")}`);
  }
}
