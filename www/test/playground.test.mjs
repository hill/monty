/** The module the browser runs, through the code that runs it there. */
import { expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { start } from "./start.mjs";

const HERE = import.meta.dir;
const read = (name) => readFileSync(join(HERE, "../src/examples", name), "utf8");

for (const name of readdirSync(join(HERE, "../src/examples")).filter((n) => n !== "error_branch.mt")) {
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
  const { errors } = start().enter(read("error_branch.mt"));
  expect(errors).toHaveLength(1);
  expect(errors[0].line).toBe(5);
  expect(errors[0].col).toBeGreaterThan(0);
  expect(errors[0].hint).toContain("@ 0.9");
});

test("a posterior needs no threads", () => {
  const m = start();
  const { errors, text } = m.enter(`use "infer"
type P = {mu: num}
let y = [1, 2, 4, 3]
let priors: Dist[P] = {mu: gauss(0, 10)}
let found = infer.posterior(priors, fn(p: P) => y.map(fn(v) => gauss(p.mu, 1)), y)
let c = infer.trusted(found)
abs(mean(c.mu) - 10 / 4.01) < 0.05 and abs(sd(c.mu) - 0.499) < 0.05`);
  expect(errors).toBeUndefined();
  expect(text).toBe("true");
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
  const drawn = 'use "imaging"\nlet g = imaging.blank(20, 20).disc(10, 10, 5, 200)\n';
  for (const save of ['imaging.save(g, "a.tif")', 'g.picture().save("a.png")']) {
    expect(m.enter(drawn + save).errors[0].message).toContain("a browser has no disk");
  }
  expect(m.enter("1 + 1").text).toBe("2");
});

test("a program that calls itself for ever is told so", () => {
  const m = start();
  const { errors } = m.enter("fn f(n: num) -> num => f(n + 1)\nf(0)");
  expect(errors).toHaveLength(1);
  expect(m.enter("1 + 1").text).toBe("2");
});

for (const name of readdirSync(join(import.meta.dir, "../src/shown"))) {
  test(`${name} on the front page runs`, () => {
    const answer = start().enter(readFileSync(join(import.meta.dir, "../src/shown", name), "utf8"));
    expect(answer.errors).toBeUndefined();
  });
}
