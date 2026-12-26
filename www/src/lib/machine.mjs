/** Monty itself, out of a compiled module. The worker and the tests run it. */

const text = new TextDecoder();
const bytes = new TextEncoder();

/** Waits without spinning. A page may only do this in a worker. */
const pause = (() => {
  let cell;
  return (seconds) => {
    try {
      // SharedArrayBuffer is hidden from a page served without isolation
      // headers, and the shared memory of a module is not.
      cell ??= new Int32Array(new WebAssembly.Memory({ initial: 1, maximum: 1, shared: true }).buffer);
      Atomics.wait(cell, 0, 0, seconds * 1000);
    } catch {
      const until = performance.now() + seconds * 1000;
      while (performance.now() < until);
    }
  };
})();

export function machine(module, { print, rest = () => {}, seed = Date.now() }) {
  let why = "";
  const read = (at, length) => text.decode(new Uint8Array(wasm.memory.buffer, at, length));
  const { exports: wasm } = new WebAssembly.Instance(module, {
    page: {
      now: () => Date.now() / 1000,
      sleep: (seconds) => {
        rest();
        pause(seconds);
      },
      random: (at, length) => {
        // The browser gives this many at a time.
        for (let i = 0; i < length; i += 65536) {
          crypto.getRandomValues(new Uint8Array(wasm.memory.buffer, at + i, Math.min(65536, length - i)));
        }
      },
      print: (at, length) => print(read(at, length)),
      broke: (at, length) => { why = read(at, length); },
    },
  });
  wasm.start(seed);

  return {
    /** Runs one entry. Once it has thrown, the machine cannot be used again. */
    enter(source) {
      const given = bytes.encode(source);
      const at = wasm.room(given.length);
      new Uint8Array(wasm.memory.buffer, at, given.length).set(given);
      try {
        const length = wasm.enter(at, given.length);
        return JSON.parse(read(wasm.answer(), length));
      } catch (e) {
        throw new Error(why || (e instanceof RangeError ? "this nests too deeply for a browser" : e.message));
      }
    },
  };
}
