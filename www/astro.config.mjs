import { defineConfig } from "astro/config";
import tailwindcss from "@tailwindcss/vite";
import { readdirSync } from "node:fs";
import { execSync } from "node:child_process";

import rehypeSourceRefs from "./src/plugins/rehype-source-refs.mjs";
import rehypeLabelledBlocks from "./src/plugins/rehype-labelled-blocks.mjs";
import { theme, themeDark } from "./src/lib/highlight.mjs";
import { hoverTransformer } from "./src/lib/hovers.mjs";
import { typeHint } from "./src/lib/type-pages.mjs";
import builtins from "./src/data/builtins.json" with { type: "json" };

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
  vite: { plugins: [tailwindcss()], worker: { format: "es" } },
  markdown: {
    rehypePlugins: [[rehypeSourceRefs, { repo: REPO, commit, noteSlugs, typeHint, builtins }], rehypeLabelledBlocks],
    shikiConfig: {
      langs: [
        { ...montyGrammar, name: "monty" },
        // A block the page shows to demonstrate a rejection.
        { ...montyGrammar, name: "monty-error" },
      ],
      themes: { light: theme, dark: themeDark },
      defaultColor: false,
      transformers: [hoverTransformer],
    },
  },
});
