/**
 * The real interpreter, in a worker.
 *
 * monty's core is pure Python with no dependencies, so nothing here is a
 * reimplementation — it is monty/session.py driven from JavaScript. The
 * layout of the tarball matters: modules.search_path ends at the directory
 * above the monty package, so unpacking to /opt/monty makes `use "std"`
 * resolve by the same mechanism it resolves on disk.
 */
import { loadPyodide } from "/pyodide/pyodide.mjs";

let py = null;
let ready = false;

const post = (m) => self.postMessage(m);

async function boot() {
  post({ type: "progress", stage: "runtime" });
  py = await loadPyodide({ indexURL: "/pyodide/" });

  // sqlite3 is vendored in newer Pyodide and a separate package in older
  // ones. monty/cache.py imports it either way, so try and shrug.
  try { await py.loadPackage("sqlite3"); } catch { /* vendored */ }

  post({ type: "progress", stage: "monty" });
  const tar = await (await fetch("/monty-runtime.tar.gz")).arrayBuffer();
  py.unpackArchive(tar, "gztar", { extractDir: "/opt/monty" });

  py.runPython(`
import os, sys

# MONTY_SAMPLES must be set before monty.dist is imported: N_SAMPLES is
# computed at module import (monty/dist.py) and a bad value raises SystemExit.
os.environ["MONTY_SAMPLES"] = "600"
os.environ["MONTY_PATH"] = "/opt/monty"
os.environ["MONTY_FAKE"] = "1"
sys.path.insert(0, "/opt/monty")
os.chdir("/opt/monty")

from monty.cache import Cache
from monty.runtime import Runtime, set_runtime
from monty.providers import base
from monty.providers.fake import FakeProvider

# Wire the stand-ins explicitly rather than leaning on MONTY_FAKE, so the
# runtime never probes for torch or a local model server.
_rt = Runtime(Cache(":memory:"))
for _cap in (base.OCR, base.EMBED, base.DETECT, base.VLM, base.TRANSCRIBE):
    try:
        _rt.set_provider(_cap, FakeProvider())
    except Exception:
        pass
set_runtime(_rt)

from monty.session import SessionStore
STORE = SessionStore()

import json
def _eval(code, session):
    return json.dumps(STORE.get(session).eval(code))
`);

  ready = true;
  post({ type: "ready", version: py.version });
}

const booting = boot().catch((e) =>
  post({ type: "fatal", error: String(e && e.message ? e.message : e) })
);

self.onmessage = async (e) => {
  const { id, type, code, session = "web" } = e.data ?? {};
  if (type === "eval") {
    await booting;
    if (!ready) return post({ id, type: "result", ok: false, error: "interpreter did not start" });
    try {
      const fn = py.globals.get("_eval");
      const raw = fn(code, session);
      fn.destroy?.();
      post({ id, type: "result", ...JSON.parse(raw) });
    } catch (err) {
      post({ id, type: "result", ok: false, printed: "", error: String(err?.message ?? err) });
    }
  }
  if (type === "reset") {
    await booting;
    py.runPython(`STORE.reset(${JSON.stringify(session)})`);
    post({ id, type: "reset-done" });
  }
};
