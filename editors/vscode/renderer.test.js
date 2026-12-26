const { describe, expect, test } = require("bun:test");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { themed } = require("./renderer.js");

const read = (name) => readFileSync(join(__dirname, name), "utf8");
const svg = '<svg><style>.mp-bg{fill:#fff}.mp-f0{fill:blue}@media (prefers-color-scheme: dark){.mp-bg{fill:#111}.mp-f0{fill:cyan}}</style><rect class="mp-bg"/><text class="mp-f0">.mp-f0</text></svg>';

describe("a chart", () => {
  test("follows the editor's theme and not the system's", () => {
    expect(themed(svg, false)).not.toContain("cyan");
    expect(themed(svg, true)).toMatch(/fill:blue\}.*fill:cyan\}/);
    expect(themed(svg, true)).not.toContain("@media");
  });

  test("has class names of its own", () => {
    const [a, b] = [themed(svg, false), themed(svg, false)];
    const name = (text) => text.match(/class="(mp\d+-)bg"/)[1];
    expect(name(a)).not.toBe(name(b));
    expect(a).toContain(">.mp-f0<");
  });
});

test("every type the editor hands over has a view", () => {
  const declared = JSON.parse(read("package.json")).contributes.notebookRenderer[0].mimeTypes;
  const drawn = [...read("renderer.js").matchAll(/case "(application\/vnd\.monty\.[a-z]+\+json)"/g)].map((match) => match[1]);
  expect(drawn.sort()).toEqual(declared.sort());
});
