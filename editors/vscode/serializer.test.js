const { describe, expect, test } = require("bun:test");
const { readFileSync } = require("node:fs");
const { parseCells, serializeCells, hasCellMarkers } = require("./serializer");

const roundTrip = (text) => {
  const parsed = parseCells(text);
  return serializeCells(parsed.cells, parsed.newline);
};

describe("parseCells", () => {
  test("splits markdown and code cells with names", () => {
    const { cells } = parseCells("# %% [markdown] intro\n# # Title\n#\n# body\n\n# %% one\nlet x = 1\n# %%\nx\n");
    expect(cells.map((cell) => [cell.kind, cell.name, cell.value])).toEqual([
      ["markdown", "intro", "# Title\n\nbody"],
      ["code", "one", "let x = 1"],
      ["code", null, "x"],
    ]);
  });

  test("keeps code before the first marker as an unmarked preamble", () => {
    const { cells } = parseCells("let a = 1\n# %% two\na\n");
    expect(cells[0]).toEqual({ kind: "code", name: null, preamble: true, value: "let a = 1" });
    expect(cells[1].preamble).toBe(false);
  });

  test("drops a blank preamble", () => {
    expect(parseCells("\n\n# %% two\na\n").cells).toHaveLength(1);
  });

  test("ignores markers inside strings", () => {
    const source = 'let s = "\n# %% not a cell\n"\n# %% real\ns\n';
    expect(parseCells(source).cells).toHaveLength(2);
    const raw = 'let s = """\n# %% "not" a cell \\"""\n# %% real\ns\n';
    expect(parseCells(raw).cells).toHaveLength(2);
    expect(hasCellMarkers("let x = 1\n")).toBe(false);
    expect(hasCellMarkers("# %% a\n")).toBe(true);
  });

  test("a plain script is one preamble cell", () => {
    const { cells } = parseCells("print(1)\n");
    expect(cells).toEqual([{ kind: "code", name: null, preamble: true, value: "print(1)" }]);
  });
});

describe("serializeCells", () => {
  test("round trips the example notebook byte for byte", () => {
    const text = readFileSync(`${import.meta.dir}/../../examples/interactive.mt`, "utf8");
    expect(roundTrip(text)).toBe(text);
  });

  test("round trips a plain script without adding a marker", () => {
    expect(roundTrip("print(1)\n")).toBe("print(1)\n");
  });

  test("gives a preamble a marker once it is no longer first", () => {
    const parsed = parseCells("let a = 1\n# %% two\na\n");
    const moved = [parsed.cells[1], parsed.cells[0]];
    expect(serializeCells(moved)).toBe("# %% two\na\n# %%\nlet a = 1\n");
  });

  test("keeps the blank lines an author left between cells", () => {
    const text = "# %% a\nlet x = 1\n\n# %% [markdown]\n# hi\n# %% b\nx\n\n\n# %%\n1\n";
    expect(roundTrip(text)).toBe(text);
    expect(parseCells(text).cells.map((cell) => cell.gap)).toEqual([1, 0, 2, undefined]);
  });

  test("round trips the notebooks in demos", () => {
    for (const name of ["boiling_point", "expression"]) {
      const text = readFileSync(`${import.meta.dir}/../../demos/notebooks/${name}.mt`, "utf8");
      expect(roundTrip(text)).toBe(text);
    }
  });

  test("preserves CRLF line endings", () => {
    const text = "# %% one\r\nlet x = 1\r\n# %% [markdown]\r\n# hi\r\n\r\n";
    expect(roundTrip(text)).toBe(text);
  });

  test("writes empty cells as a bare marker and drops duplicate names", () => {
    const cells = [
      { kind: "code", name: "a", value: "" },
      { kind: "code", name: "a", value: "1" },
    ];
    expect(serializeCells(cells)).toBe("# %% a\n# %%\n1\n");
  });

  test("comments markdown lines and trims trailing blank lines", () => {
    const cells = [{ kind: "markdown", name: null, value: "# Title\n\ntext\n\n" }];
    expect(serializeCells(cells)).toBe("# %% [markdown]\n# # Title\n#\n# text\n\n");
  });
});
