/** A machine of its own for a test, from the module the browser runs. */
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { machine } from "../src/lib/machine.mjs";

const wasm = join(import.meta.dir, "../src/wasm/monty.wasm");
if (!existsSync(wasm)) throw new Error("there is no src/wasm/monty.wasm, so run just site-wasm");
const module = await WebAssembly.compile(readFileSync(wasm));

export function start() {
  const out = [];
  const held = machine(module, { print: (text) => out.push(text), seed: 7 });
  return { enter: held.enter, printed: () => out.splice(0).join("") };
}
