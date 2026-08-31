import { defineConfig } from "astro/config";
import tailwindcss from "@tailwindcss/vite";
import { readdirSync } from "node:fs";
import { execSync } from "node:child_process";

import rehypeSourceRefs from "./src/plugins/rehype-source-refs.mjs";
import { theme } from "./src/lib/highlight.mjs";

// The tmLanguage grammar is the one VS Code uses, so a broken grammar breaks
// the editor too and cannot rot quietly.
import montyGrammar from "../editors/vscode/syntaxes/monty.tmLanguage.json" with { type: "json" };

const REPO = "https://github.com/hill/monty";
const commit = (() => {
  try { return execSync("git rev-parse --short HEAD").toString().trim(); }
  catch { return "main"; }
})();
const noteSlugs = readdirSync("../docs/guide")
  .filter((f) => f.endsWith(".md") && f !== "README.md")
  .map((f) => f.replace(/\.md$/, ""));

export default defineConfig({
  site: "https://monty-lang.org",
  vite: { plugins: [tailwindcss()] },
  markdown: {
    rehypePlugins: [[rehypeSourceRefs, { repo: REPO, commit, noteSlugs }]],
    shikiConfig: {
      langs: [
        { ...montyGrammar, name: "monty" },
        // A block the page shows to demonstrate a rejection.
        { ...montyGrammar, name: "monty-error" },
      ],
      theme,
    },
  },
});
