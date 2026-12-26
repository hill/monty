const { describe, expect, test } = require("bun:test");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");

const grammar = JSON.parse(readFileSync(join(__dirname, "syntaxes/monty.tmLanguage.json"), "utf8"));

// Every rule in the grammar, however deep it nests.
const rules = (node) =>
  [node, ...(node.patterns ?? []).flatMap(rules), ...Object.values(node.repository ?? {}).flatMap(rules)];

// The text a repository rule matches in a line, or null.
const found = (name, line) => line.match(new RegExp(grammar.repository[name].match))?.[0] ?? null;

describe("the TextMate grammar", () => {
  test("every include names a rule", () => {
    for (const { include } of rules(grammar)) {
      if (include) expect(grammar.repository).toHaveProperty([include.slice(1)]);
    }
  });

  test("every pattern compiles", () => {
    for (const rule of rules(grammar)) {
      for (const key of ["match", "begin", "end"]) {
        if (rule[key]) expect(() => new RegExp(rule[key])).not.toThrow();
      }
    }
  });

  test("a raw string is tried before a plain one, and ends at the last quotes", () => {
    const listed = rules(grammar).flatMap((r) => (r.patterns ?? []).map((p) => p.include)).filter((i) => /string$/.test(i));
    expect(listed.length).toBeGreaterThan(0);
    listed.forEach((name, i) => expect(name).toBe(i % 2 ? "#string" : "#raw-string"));
    const { begin, end } = grammar.repository["raw-string"];
    const line = '"""say "hi""""';
    expect(line.search(new RegExp(begin))).toBe(0);
    expect(line.slice(3).search(new RegExp(end)) + 6).toBe(line.length);
  });

  test.each([
    ["service", "service Users default Live {", "service Users default"],
    ["service", "layer Fixed(name: str): Users {", "layer Fixed"],
    ["service", "service = 2", null],
    ["provide", "let a = provide Fixed() { f() }", "provide"],
    ["provide", "provide or x", null],
    ["provide", "provide(x)", null],
    ["needs", "fn f() needs { Users }", "needs"],
    ["needs", "let needs = 1", null],
    ["attribute", '  @get("/users/{id}")', "  @get"],
    ["attribute", "guess @ 0.9", null],
    ["bound", "fn f[T: ord, F: lit]()", "T: ord"],
    ["bound", "fn f[F: lit]()", "F: lit"],
    ["bound", "fn f[X: nums]()", "X: nums"],
    ["number", "1_000.5e-3", "1_000.5e-3"],
    ["duration", "1_000s", "1_000s"],
    ["constructor", "Table(rows)", "Table"],
  ])("%s reads %p as %p", (name, line, expected) => {
    expect(found(name, line)).toBe(expected);
  });
});
