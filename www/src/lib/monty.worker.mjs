/** Runs entries one at a time. The page ends the worker to stop a program. */
import { machine } from "./machine.mjs";
import url from "../wasm/monty.wasm?url";

/** What a page can hold without slowing down. */
const MOST = 1 << 20;

const post = (type, more) => self.postMessage({ type, ...more });

let current = 0;
let printed = 0;
let sent = 0;
let held = "";
let last = 0;

function flush() {
  if (held) post("print", { id: current, text: held });
  held = "";
  last = performance.now();
  sent += 1;
}

/** The first lines go out as they come. After that a loop that prints would
 *  swamp the page, so they go in batches. */
const print = (text) => {
  if (printed > MOST) return;
  printed += text.length;
  held += printed > MOST ? `${text.slice(0, MOST - printed)}\n... and more\n` : text;
  if (sent < 200 || printed > MOST || performance.now() - last > 50) flush();
};

async function compile() {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${response.status} ${response.statusText}`);
  return WebAssembly.compile(await response.arrayBuffer());
}

const starting = compile().then((module) => ({ module, held: machine(module, { print, rest: flush }) }));
starting.then(() => post("ready"), (e) => post("failed", { message: e.message }));

self.onmessage = async ({ data: { id, code } }) => {
  const running = await starting.catch(() => null);
  if (!running) return;
  current = id;
  printed = sent = 0;
  try {
    const answer = running.held.enter(code);
    flush();
    post("done", { id, ...answer });
  } catch (e) {
    flush();
    running.held = machine(running.module, { print, rest: flush });
    post("done", { id, errors: [{ message: e.message }], lost: true });
  }
};
