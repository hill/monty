/**
 * One highlighter for the whole site, using the tmLanguage grammar the VS Code
 * extension uses. Sharing the grammar means a broken grammar breaks the editor
 * too and cannot rot quietly here — and it replaces the hand-rolled tokenizer
 * that was drifting from it.
 */
import { createHighlighter } from "shiki";
import montyGrammar from "../../../editors/vscode/syntaxes/monty.tmLanguage.json" with { type: "json" };

let highlighter;

/** A theme in the site's own hue: keywords take the accent, literals are the
 *  same blue held back, comments lighter again. Nothing off-palette. */
export const theme = {
  name: "monty",
  type: "light",
  colors: { "editor.background": "#f5f7fa", "editor.foreground": "#151b26" },
  tokenColors: [
    { scope: ["comment", "punctuation.definition.comment"], settings: { foreground: "#5f6b82" } },
    { scope: ["keyword", "keyword.control", "storage", "storage.type", "keyword.operator.word"],
      settings: { foreground: "#2b5bd7" } },
    { scope: ["string", "string.quoted", "punctuation.definition.string"],
      settings: { foreground: "#4e6b8f" } },
    { scope: ["constant.numeric", "constant.language", "constant.other"],
      settings: { foreground: "#4e6b8f" } },
    { scope: ["entity.name.type", "support.type", "entity.name.class"],
      settings: { foreground: "#1e46a8" } },
    { scope: ["entity.name.function", "support.function"], settings: { foreground: "#151b26", fontStyle: "bold" } },
    { scope: ["variable.parameter"], settings: { foreground: "#151b26" } },
    { scope: ["keyword.operator", "punctuation"], settings: { foreground: "#44506a" } },
  ],
};

/** The same hue after dark, for the slide card: one blue family on ink, with
 *  comments held far enough back to read as annotation and still clear AA. */
export const themeDark = {
  name: "monty-dark",
  type: "dark",
  colors: { "editor.background": "#151b26", "editor.foreground": "#dfe6f0" },
  tokenColors: [
    { scope: ["comment", "punctuation.definition.comment"], settings: { foreground: "#7f8da6" } },
    { scope: ["keyword", "keyword.control", "storage", "storage.type", "keyword.operator.word"],
      settings: { foreground: "#7ba3f5" } },
    { scope: ["string", "string.quoted", "punctuation.definition.string"],
      settings: { foreground: "#9fbde0" } },
    { scope: ["constant.numeric", "constant.language", "constant.other"],
      settings: { foreground: "#9fbde0" } },
    { scope: ["entity.name.type", "support.type", "entity.name.class"],
      settings: { foreground: "#b7cdf2" } },
    { scope: ["entity.name.function", "support.function"], settings: { foreground: "#f2f6fc", fontStyle: "bold" } },
    { scope: ["variable.parameter"], settings: { foreground: "#dfe6f0" } },
    { scope: ["keyword.operator", "punctuation"], settings: { foreground: "#a3b0c6" } },
  ],
};

export async function highlight(code, lang = "monty", themeName = "monty") {
  highlighter ??= await createHighlighter({
    themes: [theme, themeDark],
    langs: [{ ...montyGrammar, name: "monty" }, "json", "bash"],
  });
  const language = lang === "sh" ? "bash" : lang;
  return highlighter.codeToHtml(code, { lang: language, theme: themeName });
}
