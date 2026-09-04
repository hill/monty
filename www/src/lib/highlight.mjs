/**
 * One highlighter for the whole site, using the tmLanguage grammar the VS Code
 * extension uses, so a broken grammar breaks the editor too and cannot rot
 * quietly here. The colours are the notebook's: keywords in the accent,
 * strings green, numbers brown, comments muted and italic, builtins bold.
 */
import { createHighlighter } from "shiki";
import montyGrammar from "../../../editors/vscode/syntaxes/monty.tmLanguage.json" with { type: "json" };
import { hoverTransformer } from "./hovers.mjs";

let highlighter;

const palette = (name, type, c) => ({
  name,
  type,
  colors: { "editor.background": c.bg, "editor.foreground": c.fg },
  tokenColors: [
    { scope: ["comment", "punctuation.definition.comment"], settings: { foreground: c.muted, fontStyle: "italic" } },
    { scope: ["keyword", "keyword.control", "storage", "storage.type", "keyword.operator.word"],
      settings: { foreground: c.accent } },
    { scope: ["string", "string.quoted", "punctuation.definition.string"], settings: { foreground: c.string } },
    { scope: ["constant.numeric"], settings: { foreground: c.number } },
    { scope: ["constant.language", "constant.other"], settings: { foreground: c.accent } },
    { scope: ["entity.name.type", "support.type", "entity.name.class"], settings: { foreground: c.fg, fontStyle: "bold" } },
    { scope: ["entity.name.function", "support.function"], settings: { foreground: c.fg, fontStyle: "bold" } },
    { scope: ["variable.parameter"], settings: { foreground: c.fg } },
    { scope: ["keyword.operator", "punctuation"], settings: { foreground: c.fg } },
  ],
});

export const theme = palette("monty", "light", {
  bg: "#f4f4f2", fg: "#1b1b1b", muted: "#6b6b6b", accent: "#2a6db5", string: "#3a7d44", number: "#8a4b08",
});

export const themeDark = palette("monty-dark", "dark", {
  bg: "#1c1c1c", fg: "#e6e6e6", muted: "#9a9a9a", accent: "#8ab8ef", string: "#7fc48c", number: "#d9a066",
});

/** Both themes at once, written to custom properties the stylesheet reads. */
export const themes = { light: "monty", dark: "monty-dark" };

export async function highlight(code, lang = "monty") {
  highlighter ??= await createHighlighter({
    themes: [theme, themeDark],
    langs: [{ ...montyGrammar, name: "monty" }, "json", "bash"],
  });
  const language = lang === "sh" ? "bash" : lang;
  return highlighter.codeToHtml(code, { lang: language, themes, defaultColor: false, transformers: [hoverTransformer] });
}
