/** The module the browser runs, through the code that runs it there. */
import { expect, test } from "bun:test";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { machine } from "../src/lib/machine.mjs";

const HERE = import.meta.dir;
const wasm = join(HERE, "../src/wasm/monty.wasm");
if (!existsSync(wasm)) throw new Error("there is no src/wasm/monty.wasm, so run just site-wasm");
const module = await WebAssembly.compile(readFileSync(wasm));

function start() {
  const out = [];
  const held = machine(module, { print: (text) => out.push(text), seed: 7 });
  return { enter: held.enter, printed: () => out.splice(0).join("") };
}

const read = (name) => readFileSync(join(HERE, "../src/examples", name), "utf8");

for (const name of readdirSync(join(HERE, "../src/examples")).filter((n) => n !== "refused.mt")) {
  test(`${name} runs`, () => {
    const answer = start().enter(read(name));
    expect(answer.errors).toBeUndefined();
  });
}

test("the examples find what they say", () => {
  const m = start();
  expect(m.enter(read("kettle.mt")).html).toContain("<svg");
  expect(m.printed()).toStartWith("26.57 inHg at 204.6 F");
  // What coxph in R's survival package gives for these data, with Efron's ties.
  expect(m.enter(read("remission.mt")).html).toContain("<svg");
  expect(m.printed()).toContain("4.8 times the rate, from 2.1 to 10.8");
  m.enter(read("genotype.mt"));
  expect(m.printed()).toMatch(/^AG .*not settled\nAAG .*not settled\nAAGAG .*one copy of each\n/);
  expect(m.enter(read("planets.mt")).html).toContain("<table");
  expect(m.enter(read("screening.mt")).html).toContain("distribution");
});

test("a refusal carries its place and its hint", () => {
  const { errors } = start().enter(read("refused.mt"));
  expect(errors).toHaveLength(1);
  expect(errors[0].line).toBe(5);
  expect(errors[0].col).toBeGreaterThan(0);
  expect(errors[0].hint).toContain("@ 0.9");
});

test("names last between entries, and an error leaves them", () => {
  const m = start();
  m.enter("let a = 2");
  expect(m.enter("a / nothing").errors[0].message).toContain("unknown name");
  expect(m.enter("a * 21").text).toBe("42");
});

test("files are kept in memory", () => {
  const m = start();
  m.enter('use "sys"\nsys.write("a.txt", "one")');
  expect(m.enter('read("a.txt")').text).toContain("one");
});

test("what a browser cannot do is refused by name", () => {
  const m = start();
  for (const [source, service] of [
    ['use "http"\nhttp.get("http://localhost/")', "Net"],
    ['use "sys"\nsys.sh("ls")', "Proc"],
  ]) {
    expect(m.enter(source).errors[0].message).toContain(service);
  }
  expect(m.enter('use "sqlite"\nsqlite.memory()').errors[0].message).toContain("browser");
  expect(m.enter("1 + 1").text).toBe("2");
});

test("a program that calls itself for ever is told so", () => {
  const m = start();
  const { errors } = m.enter("fn f(n: num) -> num => f(n + 1)\nf(0)");
  expect(errors).toHaveLength(1);
  expect(m.enter("1 + 1").text).toBe("2");
});
